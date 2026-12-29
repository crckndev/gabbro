//! Discord voice: a call over Gabbro's own voice connection
//! (`call_connection.rs`), with DAVE, using the voice server the gateway
//! assigned. Cameras go both ways in the same connection
//! (`call_video.rs`).

use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicI32, Ordering},
        mpsc as channel,
    },
    time::Duration,
};

use anyhow::{Context, Result, bail};
use serde_json::json;
use tokio::sync::{Notify, mpsc, oneshot};

use crate::{
    call_connection::{self, Order},
    call_stats::CallStats,
    call_video::{self, CameraSender, VideoFrame},
    ready::PRIVATE,
    rtp,
    service::VoiceServer,
    voice_connection::{Identity, lock},
};

pub use crate::voices::Voices;

/// The log target of who is in voice, as the gateway and a call's voice
/// server say: `YAPFAST_LOG=yapfast_discord::voice_presence` shows it.
pub const VOICE_PRESENCE: &str = "yapfast_discord::voice_presence";

/// How long a call whose voice connection Discord ended waits for Discord
/// to say where it moved the call, before the call ends.
pub const MOVE_GRACE: Duration = Duration::from_secs(5);

pub const SAMPLE_RATE: u32 = 48_000;
/// Received audio is interleaved stereo.
pub const CHANNELS: u16 = 2;
/// Samples per channel in one 20 ms frame.
pub const FRAME: usize = SAMPLE_RATE as usize / 50;

/// An expired voice session needs a fresh gateway assignment, even if the
/// close arrived during resume rather than the first identify.
pub fn invalid_session(error: &anyhow::Error) -> bool {
    matches!(call_connection::closed(error), Some(4006 | 4009))
}

/// Receives a call's audio and connection changes, on the call's thread.
pub trait Listener: Send + Sync + 'static {
    /// Every 20 ms, for a listener that doesn't play the call itself: each
    /// speaking user's decoded audio, as interleaved stereo at 48 kHz, by
    /// Discord user id.
    fn tick(&self, voices: &[(u64, &[i16])]);
    /// Once, as the call starts, everyone's sound: a listener that plays the
    /// call takes it from there on the speakers' own clock, 10 ms at a time
    /// ([`Voices::next`]), and says so. [`Self::tick`] never comes then.
    fn plays(&self, voices: &Arc<Voices>) -> bool {
        let _ = voices;
        false
    }
    /// The call ended after a voice failure, including any wait for a move.
    fn disconnected(&self, reason: &str);
    /// The old session cannot be resumed or identified again.
    fn invalidated(&self) {
        self.disconnected("Discord invalidated the voice session.");
    }
    /// Once, on the call's thread, before it connects. The thread decodes
    /// and mixes what plays, so this can raise its priority.
    fn on_call_thread(&self) {}
}

/// Who a call's voice server says is connected to it, by Discord user id,
/// this account too: those it named with op 11 and those whose speaking (5)
/// or video (12) it relayed, until op 13 says they left.
#[derive(Default)]
pub struct Connected(Mutex<(u64, Vec<u64>)>);

impl Connected {
    /// How many times who is connected changed, and who is, in id order.
    pub fn read(&self) -> (u64, Vec<u64>) {
        lock(&self.0).clone()
    }

    /// How many times who is connected changed, without copying them.
    pub fn changes(&self) -> u64 {
        lock(&self.0).0
    }

    pub(crate) fn set(&self, users: &std::collections::HashSet<u64>) {
        let mut connected = lock(&self.0);
        let (changes, known) = &mut *connected;
        if known.len() == users.len() && known.iter().all(|user| users.contains(user)) {
            return;
        }
        known.clear();
        known.extend(users);
        known.sort_unstable();
        *changes += 1;
    }

    /// A new connection: nobody is known connected until it says.
    pub(crate) fn reset(&self) {
        let mut connected = lock(&self.0);
        connected.1.clear();
        connected.0 += 1;
    }
}

pub struct Call {
    orders: mpsc::UnboundedSender<Order>,
    /// The server, or the DM, the connection identifies with.
    server_id: String,
    /// Everyone else's camera frames, until taken.
    video: Option<channel::Receiver<VideoFrame>>,
    stats: Arc<CallStats>,
    connected: Arc<Connected>,
}

/// Cameras' frames waiting to be decoded; beyond this many, decoding is
/// behind and the call waits for a keyframe. A missing packet holds a
/// camera's frames for up to [`rtp::GIVE_UP`], and they come at once when it
/// does: 33 at 30 fps.
const VIDEO_BACKLOG: usize = 48;

impl Call {
    /// Connects to the voice server for a channel in `guild_id`, or with
    /// [`PRIVATE`], for a DM or group DM call.
    pub async fn connect(
        server: &VoiceServer,
        guild_id: &str,
        channel_id: &str,
        listener: Arc<dyn Listener>,
    ) -> Result<Self> {
        // A call identifies with its channel where a server's would its server.
        let server_id = if guild_id == PRIVATE {
            channel_id
        } else {
            guild_id
        };
        let identity = identity(server, server_id, channel_id)?;
        let (frames, video) = channel::sync_channel(VIDEO_BACKLOG);
        let stats = Arc::new(CallStats::default());
        let connected = Arc::new(Connected::default());
        let (orders, started) = call_connection::start(
            identity,
            listener,
            frames,
            stats.clone(),
            connected.clone(),
        )?;
        // Errors say the step that failed; the caller says it was joining.
        started
            .await
            .context("the call stopped while connecting")??;
        Ok(Self {
            orders,
            server_id: server_id.to_owned(),
            video: Some(video),
            stats,
            connected,
        })
    }

    /// Connects to `server` for `channel_id`, as when Discord moves the call
    /// to another voice server, or someone moves this account to another
    /// channel of the server. What plays carries on there.
    pub async fn move_to(&mut self, server: &VoiceServer, channel_id: &str) -> Result<()> {
        let identity = identity(server, &self.server_id, channel_id)?;
        let (reply, replied) = oneshot::channel();
        if self.orders.send(Order::Move(identity, reply)).is_err() {
            bail!("the call has ended");
        }
        replied
            .await
            .context("the call ended while moving")?
            .context("could not connect to Discord voice")
    }

    /// Sends this input's audio from now on, replacing any before it.
    pub fn play(&mut self, input: Input) -> Track {
        let sending = Sending {
            recording: input.0,
            playing: Arc::new(AtomicBool::new(true)),
        };
        let _ = self.orders.send(Order::Speak(sending.clone()));
        Track(sending)
    }

    /// Films from now on: the camera's frames, `width` by `height` at
    /// `fps`, go to the call through the sender, encoded in
    /// [`crate::stream_connection::SEND_CODEC`]. The camera stops when the
    /// sender drops, or with [`Self::stop_filming`].
    pub fn film(&mut self, width: u32, height: u32, fps: u32) -> CameraSender {
        let (sender, camera) = call_video::camera(width, height, fps);
        let _ = self.orders.send(Order::Film(Some(camera)));
        sender
    }

    pub fn stop_filming(&mut self) {
        let _ = self.orders.send(Order::Film(None));
    }

    /// Asks for these people's cameras, by Discord user id: each at a
    /// quality from 0 to 100, for a tile `pixels` in size. No others come.
    pub fn want_video(&mut self, wants: HashMap<u64, (u8, u32)>) {
        let _ = self.orders.send(Order::Want(wants));
    }

    /// How the call's connection is doing, as the call measures it.
    pub fn stats(&self) -> Arc<CallStats> {
        self.stats.clone()
    }

    /// Who the voice server says is connected to the call, this account
    /// too, as it changes.
    pub fn connected(&self) -> Arc<Connected> {
        self.connected.clone()
    }

    /// Everyone else's camera frames, as they come, for one taker.
    pub fn video_frames(&mut self) -> Option<channel::Receiver<VideoFrame>> {
        self.video.take()
    }

    pub fn leave(&mut self) {
        let _ = self.orders.send(Order::Leave);
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        self.leave();
    }
}

/// Who a call's connection identifies as. Its DAVE group is the channel.
fn identity(server: &VoiceServer, server_id: &str, channel_id: &str) -> Result<Identity> {
    Ok(Identity {
        endpoint: server.endpoint.clone(),
        server_id: server_id.to_owned(),
        user_id: server.user_id.clone(),
        session_id: server.session_id.clone(),
        token: server.token.clone(),
        streams: json!([{"type": "video", "rid": rtp::STREAM_RID, "quality": 100}]),
        user: id(&server.user_id)?,
        group: id(channel_id)?,
    })
}

fn id(value: &str) -> Result<u64> {
    match value.parse::<u64>() {
        Ok(id) if id != 0 => Ok(id),
        _ => bail!("{value} isn't a Discord id"),
    }
}

/// Starts and stops a playing input, such as the microphone between words.
/// Stopping sends five silent frames and says this account stopped
/// speaking, as Discord's clients do.
#[derive(Clone)]
pub struct Track(Sending);

impl Track {
    pub fn play(&self) -> Result<()> {
        self.0.playing.store(true, Ordering::Relaxed);
        // What was recorded meanwhile goes now.
        self.0.recording.changed.notify_one();
        Ok(())
    }

    pub fn pause(&self) -> Result<()> {
        self.0.playing.store(false, Ordering::Relaxed);
        self.0.recording.changed.notify_one();
        Ok(())
    }
}

/// Audio for [`Call::play`]: what the microphone records.
pub struct Input(Arc<Recording>);

/// What the microphone sends, and whether it does now.
#[derive(Clone)]
pub(crate) struct Sending {
    recording: Arc<Recording>,
    playing: Arc<AtomicBool>,
}

impl Sending {
    pub fn recording(&self) -> Arc<Recording> {
        self.recording.clone()
    }

    pub fn plays(&self) -> bool {
        self.playing.load(Ordering::Relaxed)
    }

    /// Takes the oldest 20 ms recorded into `pcm`, while it plays; none until
    /// that much waits.
    pub fn take(&self, pcm: &mut Vec<f32>) -> Option<Recorded> {
        self.plays().then(|| self.recording.take(pcm)).flatten()
    }
}

/// The microphone's sound between the thread that records it and the call's,
/// which wakes as soon as there's 20 ms of it to send.
#[derive(Default)]
pub(crate) struct Recording {
    waiting: Mutex<Waiting>,
    changed: Notify,
}

#[derive(Default)]
struct Waiting {
    /// As it was recorded: mono, or interleaved stereo.
    samples: VecDeque<f32>,
    channels: usize,
}

/// 20 ms of the microphone, as [`Recording::take`] gives it: the channels it
/// was recorded in, and how much recorded after it still waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Recorded {
    pub channels: u16,
    pub behind: Duration,
}

impl Recording {
    fn push(&self, samples: &[f32], channels: usize) {
        {
            let mut waiting = lock(&self.waiting);
            if waiting.channels != channels {
                waiting.samples.clear();
                waiting.channels = channels;
            }
            waiting.samples.extend(samples);
            // Whole pairs go, so the channels stay in their places.
            let most = MICROPHONE_BACKLOG * channels;
            let excess = waiting.samples.len().saturating_sub(most).div_ceil(channels) * channels;
            if excess > 0 {
                waiting.samples.drain(..excess);
                tracing::debug!(
                    ms = excess / channels / (SAMPLE_RATE as usize / 1000),
                    "the call took too little of the microphone; its oldest sound is gone"
                );
            }
            if waiting.samples.len() < FRAME * channels {
                return;
            }
        }
        self.changed.notify_one();
    }

    /// Waits until there's more to send, or playing changed.
    pub async fn changed(&self) {
        self.changed.notified().await;
    }

    fn take(&self, pcm: &mut Vec<f32>) -> Option<Recorded> {
        let mut waiting = lock(&self.waiting);
        let frame = FRAME * waiting.channels;
        if frame == 0 || waiting.samples.len() < frame {
            return None;
        }
        pcm.clear();
        pcm.extend(waiting.samples.drain(..frame));
        let left = waiting.samples.len() / waiting.channels;
        Some(Recorded {
            channels: waiting.channels as u16,
            behind: Duration::from_micros(left as u64 * 1_000_000 / u64::from(SAMPLE_RATE)),
        })
    }
}

/// The microphone's Opus bit rate unless changed: 64 kbit/s, a voice
/// channel's unless its server changes it, as Discord's own app sends.
pub const DEFAULT_BITRATE: i32 = 64_000;
/// How many of the microphone's packets, in a hundred, are taken to be lost
/// on the way: what Discord's own app tells its encoder, so each packet
/// carries enough of the one before for others to rebuild it.
pub const EXPECTED_LOSS: i32 = 30;
/// The least and most a call's microphone is encoded at: Discord's client
/// lets a voice channel's bitrate go from 8 kbit/s up to its server's
/// limit, at most 384 kbit/s with three boosts, and sends the channel's.
pub const LEAST_BITRATE: i32 = 8_000;
pub const MOST_BITRATE: i32 = 384_000;

/// The bit rate chosen in Voice settings, or 0 for the call's channel's.
static BITRATE: AtomicI32 = AtomicI32::new(0);
/// The call's channel's.
static CHANNEL_BITRATE: AtomicI32 = AtomicI32::new(DEFAULT_BITRATE);
static CONSTANT_BITRATE: AtomicBool = AtomicBool::new(false);

/// Sets the bit rate every call's microphone is encoded at, in bit/s,
/// within [`LEAST_BITRATE`] and [`MOST_BITRATE`], or with none has each go by
/// its channel, as Discord's own app does; a call going on takes it at its
/// next frame.
pub fn set_bitrate(bits: Option<i32>) {
    BITRATE.store(bits.map_or(0, within_bitrate), Ordering::Relaxed);
}

/// Notes the bit rate the call's channel asks for, in bit/s: 0 where Discord
/// says none, as in a DM, which goes at [`DEFAULT_BITRATE`].
pub fn set_channel_bitrate(bits: u32) {
    let bits = match i32::try_from(bits) {
        Ok(0) | Err(_) => DEFAULT_BITRATE,
        Ok(bits) => within_bitrate(bits),
    };
    CHANNEL_BITRATE.store(bits, Ordering::Relaxed);
}

fn within_bitrate(bits: i32) -> i32 {
    bits.clamp(LEAST_BITRATE, MOST_BITRATE)
}

pub fn bitrate() -> i32 {
    match BITRATE.load(Ordering::Relaxed) {
        0 => CHANNEL_BITRATE.load(Ordering::Relaxed),
        chosen => chosen,
    }
}

/// Spends the bit rate on every frame, silence too, rather than on average,
/// as stereo patches to Discord's own voice module do.
pub fn set_constant_bitrate(on: bool) {
    CONSTANT_BITRATE.store(on, Ordering::Relaxed);
}

pub fn constant_bitrate() -> bool {
    CONSTANT_BITRATE.load(Ordering::Relaxed)
}

/// Where Gabbro writes the microphone at 48 kHz, mono or interleaved
/// stereo; it goes out as it's written.
#[derive(Clone)]
pub struct Microphone(Arc<Recording>);

/// At most this much microphone audio waits to be sent, in samples of each
/// channel; older audio is dropped so a stall never turns into lasting
/// delay. It leaves room for the 100 ms Gabbro sends from just before its
/// voice gate opens.
const MICROPHONE_BACKLOG: usize = SAMPLE_RATE as usize / 4;

impl Microphone {
    /// Mono samples.
    pub fn push(&self, samples: &[f32]) {
        self.0.push(samples, 1);
    }

    /// Interleaved stereo samples, left first.
    pub fn push_stereo(&self, samples: &[f32]) {
        self.0.push(samples, 2);
    }

    pub fn clear(&self) {
        lock(&self.0.waiting).samples.clear();
    }
}

/// A live microphone input for [`Call::play`], and its writer. The call
/// takes each 20 ms of it as soon as they're written, while it plays.
pub fn live_microphone() -> (Microphone, Input) {
    let recording = Arc::new(Recording::default());
    (Microphone(recording.clone()), Input(recording))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A microphone that plays, and the call's end of it.
    fn playing() -> (Microphone, Sending) {
        let (microphone, input) = live_microphone();
        let sending = Sending {
            recording: input.0,
            playing: Arc::new(AtomicBool::new(true)),
        };
        (microphone, sending)
    }

    #[test]
    fn a_backlog_keeps_the_newest_audio() {
        let (microphone, sending) = playing();
        microphone.push(&vec![0.0; MICROPHONE_BACKLOG]);
        microphone.push(&[1.0; FRAME]);
        let (mut pcm, mut frames) = (vec![], 0);
        while sending.take(&mut pcm).is_some() {
            frames += 1;
        }
        assert_eq!(frames, MICROPHONE_BACKLOG / FRAME);
        assert_eq!(pcm.last(), Some(&1.0));
    }

    /// Each frame says how much recorded after it waits, which is how long ago
    /// it was recorded: what was kept from before a gate opened comes at once.
    #[test]
    fn takes_whole_frames_and_says_how_old_they_are() {
        let (microphone, sending) = playing();
        let mut pcm = vec![];
        microphone.push(&[0.1; FRAME / 2]);
        assert_eq!(sending.take(&mut pcm), None, "half a frame");
        microphone.push(&[0.2; FRAME / 2 + 2 * FRAME]);
        let took = |pcm: &mut Vec<f32>| sending.take(pcm).map(|took| took.behind.as_millis());
        assert_eq!(took(&mut pcm), Some(40));
        assert_eq!((pcm.len(), pcm[0], pcm[FRAME - 1]), (FRAME, 0.1, 0.2));
        assert_eq!(took(&mut pcm), Some(20));
        assert_eq!(took(&mut pcm), Some(0));
        assert_eq!(took(&mut pcm), None);
    }

    #[test]
    fn a_paused_microphone_gives_nothing_until_it_plays() {
        let (microphone, sending) = playing();
        let track = Track(sending.clone());
        track.pause().unwrap();
        microphone.push(&[0.5; FRAME]);
        assert_eq!(sending.take(&mut vec![]), None);
        track.play().unwrap();
        assert!(sending.take(&mut vec![]).is_some());
    }

    #[tokio::test]
    async fn the_call_wakes_for_a_whole_frame_and_for_a_pause() {
        let (microphone, sending) = playing();
        let woken = async |wait: u64| {
            let changed = sending.recording.changed();
            tokio::time::timeout(Duration::from_millis(wait), changed)
                .await
                .is_ok()
        };
        microphone.push(&[0.0; FRAME - 1]);
        assert!(!woken(20).await, "less than a frame");
        microphone.push(&[0.0]);
        assert!(woken(1000).await);
        Track(sending.clone()).pause().unwrap();
        assert!(woken(1000).await, "to send what follows speech");
    }

    #[test]
    fn counts_changes_in_who_is_connected() {
        let connected = Connected::default();
        connected.set(&[3, 1, 2].into());
        assert_eq!(connected.read(), (1, vec![1, 2, 3]));
        connected.set(&[2, 3, 1].into());
        assert_eq!(connected.changes(), 1, "the same people");
        connected.set(&[1, 2].into());
        assert_eq!(connected.read(), (2, vec![1, 2]));
        connected.reset();
        assert_eq!(connected.read(), (3, vec![]));
    }

    #[test]
    fn the_bitrate_stays_within_what_discords_app_sends() {
        // Calls going on in other tests read the setting, so this reads
        // what it would keep rather than setting it.
        assert_eq!(within_bitrate(512_000), MOST_BITRATE);
        assert_eq!(within_bitrate(500), LEAST_BITRATE);
        assert_eq!(within_bitrate(DEFAULT_BITRATE), DEFAULT_BITRATE);
    }

    #[test]
    fn sound_goes_out_in_the_channels_it_was_recorded_in() {
        let (microphone, sending) = playing();
        let mut pcm = vec![];
        microphone.push(&[0.5; FRAME]);
        assert_eq!(sending.take(&mut pcm).unwrap().channels, 1);
        let pairs: Vec<f32> = (0..FRAME).flat_map(|_| [-1.0, 1.0]).collect();
        microphone.push_stereo(&pairs);
        assert_eq!(sending.take(&mut pcm).unwrap().channels, 2);
        assert_eq!(pcm, pairs, "left on even places, right on odd");
    }

    #[test]
    fn a_full_stereo_backlog_drops_whole_pairs() {
        let (microphone, sending) = playing();
        let stereo: Vec<f32> = (0..MICROPHONE_BACKLOG).flat_map(|_| [-1.0, 1.0]).collect();
        microphone.push_stereo(&stereo);
        microphone.push_stereo(&[-1.0, 1.0, -1.0, 1.0]);
        let mut pcm = vec![];
        sending.take(&mut pcm).unwrap();
        assert_eq!((pcm.first(), pcm.last()), (Some(&-1.0), Some(&1.0)));
    }

    #[test]
    fn a_dm_call_identifies_with_its_channel_and_keys_dave_by_it() {
        let server = VoiceServer {
            user_id: "1".into(),
            session_id: "s".into(),
            token: "t".into(),
            endpoint: "voice.example".into(),
        };
        let call = identity(&server, "20", "30").unwrap();
        assert_eq!((call.user, call.group), (1, 30));
        assert_eq!(call.server_id, "20");
        assert!(identity(&server, "20", "x").is_err());
    }
}
