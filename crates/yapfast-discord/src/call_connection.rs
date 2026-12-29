//! A call's media connection: this account's microphone out as Opus, and
//! everyone else's in, each to a playout of their own for Gabbro to play
//! (`voices.rs`); and cameras both ways (`call_video.rs`). It runs on a
//! thread of its own with a small runtime, as a Go Live stream does, over the
//! same voice connection (`voice_connection.rs`).

use std::{
    collections::HashMap,
    io,
    sync::{Arc, mpsc as channel},
    time::Duration,
};

use anyhow::Result;
use serde_json::{Value, json};
use tokio::{
    sync::{mpsc, oneshot},
    time::Instant,
};
use tokio_tungstenite::tungstenite::{Error as WebSocketError, error::ProtocolError};

use crate::{
    call_stats::{CallStats, PING_EVERY, Reported},
    call_video::{self, Camera, Receiving, VideoFrame},
    dave::Dave,
    opus, rtp,
    voice::{Connected, FRAME, Listener, MOVE_GRACE, Recorded, Sending},
    voice_connection::{Closed, Connection, Identity, receive, send_json},
    voices::Voices,
};

/// 20 ms of Opus silence, which Discord's clients send five of when they
/// stop talking.
const SILENCE: [u8; 3] = [0xf8, 0xff, 0xfe];
const SILENT_FRAMES: u8 = 5;
/// Op 5's flag for a microphone.
const MICROPHONE: u8 = 1;
/// The speaking flag of someone talking as a priority speaker: while they
/// talk, everyone else in the call plays quieter.
const PRIORITY: u64 = 4;
/// How often UDP carries a keepalive, so a quiet connection stays open
/// through NAT, as songbird, which ran calls before, sent one.
const KEEPALIVE: Duration = Duration::from_secs(5);
/// A frame of sound, and how often the call looks at what needs a clock: the
/// silent frames after speech, cameras' missing packets, and a listener that
/// doesn't play the call itself.
const TURN: Duration = Duration::from_millis(20);
/// A turn this late starts the count again from now instead of rushing out
/// what it missed.
const STALLED: Duration = Duration::from_millis(100);
/// Frames of the microphone this far apart were recorded with a pause between
/// them, which their timestamps show.
const PAUSED: Duration = Duration::from_millis(80);
/// At most this many datagrams waiting in the socket are read before the
/// call looks at anything else.
const AT_ONCE: usize = 32;
/// While a speaker's audio is dropped for one reason, it's logged again
/// after this many more packets: 10 s.
const STILL_DROPPING: u32 = 500;
/// The most SSRCs whose audio is dropped that a call keeps count of.
const MAX_DROPPED: usize = 64;
/// Recovery attempts before a call ends.
pub(crate) const RETRIES: u32 = 3;
/// How long a connection holds before its drop no longer counts with
/// those before.
pub(crate) const STEADY: Duration = Duration::from_secs(60);
/// How much longer each recovery attempt after the first waits.
pub(crate) const RECOVERY_WAIT: Duration = Duration::from_secs(1);
/// How often the log hears how everyone's sound came.
const REPORT_EVERY: Duration = Duration::from_secs(60);

/// Orders for a running call.
pub(crate) enum Order {
    /// Send this microphone, in place of any before it.
    Speak(Sending),
    /// Connect to another voice server, as for another channel.
    Move(Identity, oneshot::Sender<Result<()>>),
    /// Send the camera's frames, or stop.
    Film(Option<Camera>),
    /// Ask for these people's cameras, at a quality from 0 to 100 and the
    /// pixels they show at; no others.
    Want(HashMap<u64, (u8, u32)>),
    Leave,
}

/// Starts a call on a thread of its own. The receiver says whether the
/// first connection succeeded.
pub(crate) fn start(
    identity: Identity,
    listener: Arc<dyn Listener>,
    video: channel::SyncSender<VideoFrame>,
    stats: Arc<CallStats>,
    connected: Arc<Connected>,
) -> Result<(mpsc::UnboundedSender<Order>, oneshot::Receiver<Result<()>>)> {
    let (orders, ordered) = mpsc::unbounded_channel();
    let (ready, first) = oneshot::channel();
    std::thread::Builder::new()
        .name("yapfast-discord-call".into())
        .spawn(move || {
            listener.on_call_thread();
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(error) => {
                    let _ = ready.send(Err(error.into()));
                    return;
                }
            };
            runtime.block_on(run(
                identity, listener, video, stats, connected, ordered, ready,
            ));
        })?;
    Ok((orders, first))
}

/// Why the media loop stopped.
enum Ended {
    Left,
    Moved(Identity, oneshot::Sender<Result<()>>),
    Dropped(anyhow::Error),
}

async fn run(
    mut identity: Identity,
    listener: Arc<dyn Listener>,
    video: channel::SyncSender<VideoFrame>,
    stats: Arc<CallStats>,
    connected: Arc<Connected>,
    mut orders: mpsc::UnboundedReceiver<Order>,
    mut ready: oneshot::Sender<Result<()>>,
) {
    // A cancelled join drops its receiver. Do not keep its handshake or
    // its media thread alive until the transport deadline.
    let opened = tokio::select! {
        biased;
        _ = ready.closed() => return,
        opened = Connection::open(&identity, codecs(), &[], true) => opened,
    };
    let mut connection = match opened {
        Ok(connection) => {
            if ready.send(Ok(())).is_err() {
                return;
            }
            connection
        }
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    let mut media = Media::new(video, stats, connected);
    media.played = listener.plays(&media.voices);
    let mut attempts = 0;
    let mut interrupted = None;
    'call: loop {
        let up = std::time::Instant::now();
        let mut ended = match interrupted.take() {
            Some(ended) => ended,
            None => {
                media
                    .run(&mut connection, &*listener, &mut orders)
                    .await
            }
        };
        // Disconnected from the call: kicked from voice, or moved to a
        // channel on another voice server, which Discord names just after.
        // The call waits a while for the move before it ends.
        if let Ended::Dropped(error) = &ended
            && closed(error) == Some(4014)
        {
            ended = tokio::select! {
                biased;
                order = media.wait_for_order(connection.video, &mut orders) => order,
                () = tokio::time::sleep(MOVE_GRACE) => {
                    orders.close();
                    listener.disconnected(&format!("{error:#}"));
                    Ended::Left
                }
            };
        }
        match ended {
            Ended::Left => {
                let _ =
                    tokio::time::timeout(Duration::from_secs(1), connection.ws.close(None)).await;
                return;
            }
            Ended::Moved(to, mut reply) => {
                drop(connection);
                let opened = tokio::select! {
                    biased;
                    _ = reply.closed() => return,
                    opened = Connection::open(&to, codecs(), &[], true) => opened,
                };
                match opened {
                    Ok(moved) => {
                        connection = moved;
                        identity = to;
                        media.reset();
                        attempts = 0;
                        let _ = reply.send(Ok(()));
                    }
                    Err(error) => {
                        let reason = format!("{error:#}");
                        let _ = reply.send(Err(error));
                        listener.disconnected(&reason);
                        return;
                    }
                }
            }
            Ended::Dropped(error) => {
                if up.elapsed() >= STEADY {
                    attempts = 0;
                }
                if crate::voice::invalid_session(&error) {
                    listener.invalidated();
                    return;
                }
                if stops_recovery(&error) || attempts >= RETRIES {
                    listener.disconnected(&format!("{error:#}"));
                    return;
                }
                attempts += 1;
                tracing::info!(
                    close_code = closed(&error),
                    failure = crate::websocket::failure(&error),
                    attempt = attempts,
                    "recovering the Discord call connection"
                );
                let video = connection.video;
                let recover = async {
                    // The first try goes at once. Later tries give the server time.
                    tokio::time::sleep(RECOVERY_WAIT * (attempts - 1)).await;
                    let resume = match connection.resume(&identity).await {
                        Ok(()) => return Ok(None),
                        Err(resume) => resume,
                    };
                    if crate::voice::invalid_session(&resume) || stops_recovery(&resume) {
                        return Err(resume);
                    }
                    tracing::info!(
                        close_code = closed(&resume),
                        "couldn't resume the call; connecting again"
                    );
                    loop {
                        let again = match Connection::open(&identity, codecs(), &[], true).await {
                            Ok(again) => return Ok(Some(again)),
                            Err(again) => again,
                        };
                        if attempts >= RETRIES || !retryable_open(&again) {
                            return Err(again);
                        }
                        tracing::info!(code = ?closed(&again), "retrying the call's voice connection");
                        attempts += 1;
                        tokio::time::sleep(RECOVERY_WAIT * (attempts - 1)).await;
                    }
                };
                let recovered = tokio::select! {
                    biased;
                    order = media.wait_for_order(video, &mut orders) => {
                        interrupted = Some(order);
                        continue 'call;
                    }
                    result = recover => result,
                };
                match recovered {
                    Ok(None) => {}
                    Ok(Some(again)) => {
                        connection = again;
                        media.reset();
                    }
                    Err(again) if crate::voice::invalid_session(&again) => {
                        listener.invalidated();
                        return;
                    }
                    Err(again) if closed(&again) == Some(4014) => {
                        interrupted = Some(Ended::Dropped(again));
                    }
                    Err(again) => {
                        listener.disconnected(&format!("{error:#}; then {again:#}"));
                        return;
                    }
                }
            }
        }
    }
}

/// The voice gateway's close code, when it closed with one.
pub(crate) fn closed(error: &anyhow::Error) -> Option<u16> {
    error
        .downcast_ref::<Closed>()
        .and_then(|closed| closed.code)
}

/// A kick, a terminal close or a rate limit ends recovery on this assignment.
pub(crate) fn stops_recovery(error: &anyhow::Error) -> bool {
    matches!(
        closed(error),
        Some(4004 | 4011 | 4012 | 4014 | 4016 | 4017 | 4020 | 4021 | 4022)
    ) || matches!(websocket_error(error), Some(WebSocketError::Http(response)) if response.status().as_u16() == 429)
}

pub(crate) fn websocket_error(error: &anyhow::Error) -> Option<&WebSocketError> {
    error
        .downcast_ref()
        .or_else(|| error.downcast_ref::<Box<WebSocketError>>().map(Box::as_ref))
}

/// A new handshake is worth another try after a transport failure or a crash.
pub(crate) fn retryable_open(error: &anyhow::Error) -> bool {
    fn network(error: &io::Error) -> bool {
        use io::ErrorKind::*;
        // Winsock does not map WSAHOST_NOT_FOUND to an ErrorKind we retry.
        // DNS can briefly fail while the network comes back.
        if cfg!(windows) && error.raw_os_error() == Some(11001) {
            return true;
        }
        matches!(
            error.kind(),
            ConnectionRefused
                | ConnectionReset
                | ConnectionAborted
                | NotConnected
                | BrokenPipe
                | TimedOut
                | UnexpectedEof
                | HostUnreachable
                | NetworkUnreachable
        )
    }

    if let Some(closed) = error.downcast_ref::<Closed>() {
        return matches!(closed.code, None | Some(4015));
    }
    match websocket_error(error) {
        Some(WebSocketError::Io(error)) => network(error),
        Some(WebSocketError::Http(response)) => response.status().is_server_error(),
        Some(
            WebSocketError::ConnectionClosed
            | WebSocketError::Protocol(ProtocolError::ResetWithoutClosingHandshake),
        ) => true,
        Some(_) => false,
        None => {
            error.is::<tokio::time::error::Elapsed>() || error.downcast_ref().is_some_and(network)
        }
    }
}

/// What a call offers: Opus, H264 for the camera both ways, and VP8 to
/// receive.
fn codecs() -> Value {
    json!([
        {"name": "opus", "type": "audio", "priority": 1000, "payload_type": rtp::OPUS},
        {"name": "H264", "type": "video", "priority": 1000, "payload_type": rtp::H264,
         "rtx_payload_type": rtp::H264_RTX, "encode": true, "decode": true},
        {"name": "VP8", "type": "video", "priority": 2000, "payload_type": rtp::VP8,
         "rtx_payload_type": rtp::VP8_RTX, "encode": false, "decode": true},
    ])
}

/// How the microphone's encoder is set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Encoding {
    channels: u16,
    bitrate: i32,
    constant: bool,
}

impl Encoding {
    /// An encoder set so, as Discord's app sets one: a voice in one channel,
    /// each packet carrying enough of the one before to rebuild it; two
    /// channels, a stereo microphone's, as music.
    fn encoder(self) -> Result<opus::Encoder> {
        let mut encoder = if self.channels == 1 {
            let mut encoder = opus::Encoder::new(1, opus::Application::Voice, self.bitrate)?;
            encoder.expect_loss(crate::voice::EXPECTED_LOSS)?;
            encoder
        } else {
            opus::Encoder::new(self.channels, opus::Application::Audio, self.bitrate)?
        };
        encoder.set_constant_bitrate(self.constant)?;
        Ok(encoder)
    }
}

/// The call's audio and video, kept across moves and reconnections.
struct Media {
    /// The microphone, once it plays.
    microphone: Option<Sending>,
    /// Its encoder and how that was last set, from the first frame on.
    encoder: Option<(opus::Encoder, Encoding)>,
    /// One frame of the microphone, as it was recorded, and its Opus packet.
    pcm: Vec<f32>,
    packet: Vec<u8>,
    /// The RTP packet the microphone's sound goes out in, which keeps its
    /// room from one frame to the next.
    out: Vec<u8>,
    sequence: u16,
    clock: Clock,
    /// Whether op 5 says this account is speaking, and the silent frames
    /// still to send since it stopped.
    speaking: bool,
    silent: u8,
    /// Everyone else's sound, whether the listener plays it itself, and whose
    /// each audio SSRC is.
    voices: Arc<Voices>,
    played: bool,
    users: HashMap<u32, u64>,
    /// Why each SSRC's audio is being dropped and how many packets have
    /// gone, and whether the microphone was last sent end-to-end encrypted,
    /// as logged.
    dropped: HashMap<u32, (&'static str, u32)>,
    encrypting: Option<bool>,
    /// This account's camera, while it films, and everyone else's.
    filming: Option<call_video::Sending>,
    /// The camera stopped while the call was disconnected: a resumed
    /// connection still shows it until it hears so.
    camera_stopped: bool,
    watching: Receiving,
    /// How the connection is doing, for Gabbro to show, and what Discord's
    /// last receiver reports said about this account's packets.
    stats: Arc<CallStats>,
    reported: Reported,
    /// Who the voice server says is connected, for Gabbro to list.
    connected: Arc<Connected>,
}

/// The microphone's RTP timestamps: 20 ms on from one frame to the next, and
/// as far on as time went where it paused. WebRTC's jitter buffer, which plays
/// this account in Discord's clients, takes a pause the timestamps don't show
/// for packets arriving that much late, raises its delay to match, and holds
/// back the start of what comes after the pause.
struct Clock {
    /// The first frame's timestamp and when it was recorded, and how many
    /// frames' time after it the last one was.
    first: u32,
    start: Option<Instant>,
    frames: u64,
}

impl Clock {
    fn new() -> Self {
        Self {
            first: rand::random(),
            start: None,
            frames: 0,
        }
    }

    /// The timestamp of the next frame, `recorded` then.
    fn stamp(&mut self, recorded: Instant) -> u32 {
        match self.start {
            None => self.start = Some(recorded),
            Some(start) => {
                let next = self.frames + 1;
                let passed = recorded.saturating_duration_since(start);
                let now = ((passed + TURN / 2).as_millis() / TURN.as_millis()) as u64;
                // Frames a little early or late are the microphone's own
                // clock, or a thread that woke late, not a pause.
                let paused = now >= next + (PAUSED.as_millis() / TURN.as_millis()) as u64;
                self.frames = if paused { now } else { next };
            }
        }
        self.timestamp()
    }

    /// The timestamp of a frame right after the last.
    fn next(&mut self) -> u32 {
        self.frames += 1;
        self.timestamp()
    }

    fn timestamp(&self) -> u32 {
        self.first
            .wrapping_add((self.frames as u32).wrapping_mul(FRAME as u32))
    }
}

/// The length of a datagram that came, or none for one that can't be read: an
/// answer that nobody listened for an earlier packet, which Windows hands to
/// the next receive, or a datagram longer than any of Discord's.
fn arrived(received: io::Result<usize>) -> io::Result<Option<usize>> {
    match received {
        Ok(length) => Ok(Some(length)),
        Err(error)
            if error.kind() == io::ErrorKind::ConnectionReset
                || cfg!(windows) && error.raw_os_error() == Some(10040) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

impl Media {
    fn new(
        video: channel::SyncSender<VideoFrame>,
        stats: Arc<CallStats>,
        connected: Arc<Connected>,
    ) -> Self {
        Self {
            microphone: None,
            encoder: None,
            pcm: Vec::with_capacity(FRAME * 2),
            packet: vec![0; 1500],
            out: Vec::new(),
            sequence: rand::random(),
            clock: Clock::new(),
            speaking: false,
            silent: 0,
            voices: Arc::default(),
            played: false,
            users: HashMap::new(),
            dropped: HashMap::new(),
            encrypting: None,
            filming: None,
            camera_stopped: false,
            watching: Receiving::new(video),
            stats,
            reported: Reported::default(),
            connected,
        }
    }

    /// A new connection: speakers, cameras and their SSRCs start over.
    fn reset(&mut self) {
        self.connected.reset();
        self.voices.clear();
        self.users.clear();
        self.dropped.clear();
        self.encrypting = None;
        self.camera_stopped = false;
        self.speaking = false;
        self.silent = 0;
        self.watching.reset();
        self.reported.reset();
    }

    async fn run(
        &mut self,
        connection: &mut Connection,
        listener: &dyn Listener,
        orders: &mut mpsc::UnboundedReceiver<Order>,
    ) -> Ended {
        for (op, data) in std::mem::take(&mut connection.early) {
            self.learn(op, &data);
            self.watching.learn(op, &data);
        }
        self.connected.set(connection.dave.users());
        // Each heartbeat measures the ping, which Discord's web client
        // measures this often.
        let interval = connection.interval.min(PING_EVERY);
        let mut heartbeat = tokio::time::interval_at(Instant::now() + interval, interval);
        let mut keepalive = tokio::time::interval(KEEPALIVE);
        let mut report = tokio::time::interval_at(Instant::now() + REPORT_EVERY, REPORT_EVERY);
        // When the next turn is due, while something needs one. Sound doesn't:
        // the microphone's goes out as it's recorded, and everyone else's is
        // taken by the speakers.
        let mut turn: Option<Instant> = None;
        let mut datagram = vec![0u8; 2048];
        let result: Result<Ended> = async {
            // A new connection hears about the camera again, and what's
            // wanted of others'.
            let stopped = std::mem::take(&mut self.camera_stopped);
            if let Some(filming) = self.filming.as_mut() {
                filming.announce(connection).await?;
            } else if stopped {
                call_video::Sending::clear(connection).await?;
            }
            self.watching.ask(connection).await?;
            loop {
                let hushing = self.hushing();
                let ticking = hushing || !self.played || self.watching.busy();
                let due = if ticking {
                    *turn.get_or_insert_with(|| Instant::now() + TURN)
                } else {
                    turn = None;
                    Instant::now()
                };
                let recording = self.microphone.as_ref().map(Sending::recording);
                tokio::select! {
                    order = orders.recv() => match order {
                        None | Some(Order::Leave) => return Ok(Ended::Left),
                        Some(Order::Move(to, reply)) => return Ok(Ended::Moved(to, reply)),
                        Some(Order::Speak(microphone)) => self.microphone = Some(microphone),
                        Some(Order::Film(Some(camera))) => {
                            let mut filming = call_video::Sending::new(camera, connection.video);
                            filming.announce(connection).await?;
                            self.filming = Some(filming);
                        }
                        Some(Order::Film(None)) => {
                            if self.filming.take().is_some() {
                                call_video::Sending::clear(connection).await?;
                            }
                        }
                        Some(Order::Want(wants)) => {
                            self.watching.want(wants);
                            self.watching.ask(connection).await?;
                        }
                    },
                    () = async {
                        match &recording {
                            Some(recording) => recording.changed().await,
                            None => std::future::pending().await,
                        }
                    } => self.speak(connection).await?,
                    length = connection.udp.recv(&mut datagram) => {
                        // Those that came together are taken together.
                        let mut length = arrived(length)?;
                        for _ in 0..AT_ONCE {
                            if let Some(length) = length {
                                self.receive(connection, &mut datagram[..length]).await?;
                            }
                            length = match connection.udp.try_recv(&mut datagram) {
                                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                                next => arrived(next)?,
                            };
                        }
                        // The last read has nowhere else to go.
                        if let Some(length) = length {
                            self.receive(connection, &mut datagram[..length]).await?;
                        }
                    }
                    frame = async {
                        match self.filming.as_mut() {
                            Some(filming) => filming.next().await,
                            None => std::future::pending().await,
                        }
                    } => match (frame, self.filming.as_mut()) {
                        (Some(frame), Some(filming)) => filming.send(connection, frame).await?,
                        // The camera closed.
                        _ => {
                            self.filming = None;
                            call_video::Sending::clear(connection).await?;
                        }
                    },
                    () = tokio::time::sleep_until(due), if ticking => {
                        let from = if due.elapsed() > STALLED { Instant::now() } else { due };
                        turn = Some(from + TURN);
                        if hushing {
                            self.hush(connection).await?;
                        }
                        if !self.played {
                            self.voices.tick(listener);
                        }
                        if self.watching.busy() {
                            self.watching.repair(connection).await?;
                        }
                    }
                    _ = heartbeat.tick() => {
                        connection.heartbeat().await?;
                        self.secure(connection);
                    }
                    _ = keepalive.tick() => {
                        let mut packet = [0u8; 8];
                        packet[..4].copy_from_slice(&connection.ssrc.to_be_bytes());
                        connection.send_call_packet(&packet).await?;
                    }
                    _ = report.tick() => self.voices.report(),
                    message = receive(&mut connection.ws, &mut connection.seq) => {
                        let handled = connection.handle(message?).await?;
                        // DAVE's messages change the group, and its code,
                        // and say who is connected.
                        self.secure(connection);
                        self.connected.set(connection.dave.users());
                        if let Some((op, data)) = handled {
                            if op == 6 && let Some(round_trip) = Connection::acked(&data) {
                                self.stats.ping(round_trip);
                            }
                            self.learn(op, &data);
                            if self.watching.learn(op, &data) {
                                self.watching.ask(connection).await?;
                            }
                        }
                    }
                }
            }
        }
        .await;
        result.unwrap_or_else(Ended::Dropped)
    }

    /// Waits for a leave or move while disconnected. Camera orders apply
    /// when the call connects again.
    async fn wait_for_order(
        &mut self,
        video: u32,
        orders: &mut mpsc::UnboundedReceiver<Order>,
    ) -> Ended {
        loop {
            match orders.recv().await {
                None | Some(Order::Leave) => return Ended::Left,
                Some(Order::Move(to, reply)) => return Ended::Moved(to, reply),
                Some(Order::Speak(microphone)) => self.microphone = Some(microphone),
                Some(Order::Film(camera)) => {
                    self.camera_stopped |= camera.is_none() && self.filming.is_some();
                    self.filming = camera.map(|camera| call_video::Sending::new(camera, video));
                }
                Some(Order::Want(wants)) => self.watching.want(wants),
            }
        }
    }

    /// Notes whether frames leave end-to-end encrypted, and the group's
    /// privacy code.
    fn secure(&self, connection: &Connection) {
        self.stats
            .encryption(connection.dave.encrypting(), connection.dave.privacy_code());
    }

    /// Learns whose audio each SSRC carries from their speaking messages
    /// and their video ones. Someone already talking when Gabbro joins may
    /// send no speaking message again; their video message, sent for
    /// everyone in the call, names their audio too. Someone who left (13)
    /// takes theirs along, so nothing of them plays or shows them speaking,
    /// and no one else plays quieter for them.
    fn learn(&mut self, op: u64, data: &Value) {
        let ssrc = match op {
            5 => &data["ssrc"],
            12 => &data["audio_ssrc"],
            13 => {
                if let Some(user) = data["user_id"]
                    .as_str()
                    .and_then(|id| id.parse::<u64>().ok())
                {
                    self.users.retain(|_, whose| *whose != user);
                    self.voices.left(user);
                }
                return;
            }
            _ => return,
        };
        let user = data["user_id"].as_str().and_then(|id| id.parse().ok());
        if let (Some(user), Some(ssrc)) = (user, ssrc.as_u64().filter(|&ssrc| ssrc != 0)) {
            self.users.insert(ssrc as u32, user);
        }
        if let (5, Some(user)) = (op, user) {
            // Discord's web client counts a priority speaker only while
            // their flags say they speak by voice too.
            let flags = u64::from(MICROPHONE) | PRIORITY;
            let speaks = data["speaking"].as_u64().unwrap_or(0) & flags == flags;
            self.voices.priority(user, speaks);
        }
    }

    /// Logs why a speaker's audio is dropped when the reason changes, and
    /// every 10 s while it lasts, since it otherwise vanishes unheard. The
    /// first dropped frame's size and Opus TOC byte tell silence from speech.
    fn report_drop(&mut self, ssrc: u32, reason: &'static str, dave: &Dave, frame: &[u8]) {
        let full = self.dropped.len() >= MAX_DROPPED;
        match self.dropped.get_mut(&ssrc) {
            Some((last, count)) if *last == reason => {
                *count += 1;
                if *count % STILL_DROPPING == 0 {
                    tracing::info!(
                        ssrc,
                        reason,
                        dropped = *count,
                        dave = dave.status(),
                        "still dropping a speaker's audio in a call"
                    );
                }
            }
            // Packets can name any SSRC: past this many, a new one isn't
            // kept or logged.
            None if full => {}
            _ => {
                tracing::info!(
                    ssrc,
                    reason,
                    size = frame.len(),
                    toc = frame.first().copied(),
                    dave = dave.status(),
                    "dropping a speaker's audio in a call"
                );
                self.dropped.insert(ssrc, (reason, 1));
            }
        }
    }

    /// Whether the microphone stopped and silent frames are still to go out.
    fn hushing(&self) -> bool {
        self.silent > 0 && !self.microphone.as_ref().is_some_and(Sending::plays)
    }

    /// Encodes the frame in `pcm` into `packet` and says how long it came
    /// out, with what's chosen in Voice settings now. A setting libopus
    /// refuses keeps the last, and says so once, as it isn't asked again
    /// until it changes.
    fn encode(&mut self, channels: u16) -> Result<usize> {
        let wanted = Encoding {
            channels,
            bitrate: crate::voice::bitrate(),
            constant: crate::voice::constant_bitrate(),
        };
        match &mut self.encoder {
            Some((_, now)) if *now == wanted => {}
            Some((encoder, now)) if now.channels == channels => {
                let set = encoder
                    .set_bitrate(wanted.bitrate)
                    .and_then(|()| encoder.set_constant_bitrate(wanted.constant));
                match set {
                    Ok(()) => tracing::info!(?wanted, "the call's microphone bitrate changed"),
                    Err(error) => tracing::warn!(%error, ?wanted, "the call keeps its bitrate"),
                }
                *now = wanted;
            }
            _ => self.encoder = Some((wanted.encoder()?, wanted)),
        }
        let (encoder, _) = self.encoder.as_mut().expect("made above");
        encoder.encode_float(&self.pcm, &mut self.packet)
    }

    /// Sends what the microphone recorded, 20 ms to a packet, as soon as
    /// there's a packet of it: the microphone's own clock paces it, so no
    /// frame waits for a tick or is missed by one. What was kept from before
    /// the voice gate opened goes at once, and others' clients catch up on it.
    async fn speak(&mut self, connection: &mut Connection) -> Result<()> {
        while let Some(Recorded { channels, behind }) = self
            .microphone
            .as_ref()
            .and_then(|microphone| microphone.take(&mut self.pcm))
        {
            let marker = !self.speaking;
            if marker {
                send_json(
                    &mut connection.ws,
                    5,
                    json!({"speaking": MICROPHONE, "delay": 0, "ssrc": connection.ssrc}),
                )
                .await?;
                self.speaking = true;
            }
            if self.encrypting != Some(connection.dave.encrypting()) {
                self.encrypting = Some(connection.dave.encrypting());
                tracing::info!(
                    encrypting = connection.dave.encrypting(),
                    dave = connection.dave.status(),
                    "the call's microphone is sending"
                );
            }
            let now = Instant::now();
            let timestamp = self.clock.stamp(now.checked_sub(behind).unwrap_or(now));
            self.silent = SILENT_FRAMES;
            let length = self.encode(channels)?;
            if let Some(payload) = connection.dave.encrypt_opus(&self.packet[..length]) {
                Self::transmit(
                    &mut self.sequence,
                    timestamp,
                    &mut self.out,
                    connection,
                    &payload,
                    marker,
                )
                .await?;
            }
        }
        Ok(())
    }

    /// Sends one of the silent frames that follow speech, and after the last
    /// says this account stopped speaking.
    async fn hush(&mut self, connection: &mut Connection) -> Result<()> {
        let timestamp = self.clock.next();
        if let Some(payload) = connection.dave.encrypt_opus(&SILENCE) {
            Self::transmit(
                &mut self.sequence,
                timestamp,
                &mut self.out,
                connection,
                &payload,
                false,
            )
            .await?;
        }
        self.silent -= 1;
        if self.silent == 0 {
            self.speaking = false;
            send_json(
                &mut connection.ws,
                5,
                json!({"speaking": 0, "delay": 0, "ssrc": connection.ssrc}),
            )
            .await?;
        }
        Ok(())
    }

    /// Writes `payload` into this account's next audio packet and sends it,
    /// numbered by `sequence`, which goes on to the next packet. The packet is
    /// written into `out`, which the call keeps: a microphone sends 50 frames
    /// a second, and the buffer keeps its room from one to the next.
    async fn transmit(
        sequence: &mut u16,
        timestamp: u32,
        out: &mut Vec<u8>,
        connection: &mut Connection,
        payload: &[u8],
        marker: bool,
    ) -> Result<()> {
        rtp::write_audio_into(out, connection.ssrc, *sequence, timestamp, marker, payload);
        *sequence = sequence.wrapping_add(1);
        let clear = rtp::rtp_clear_len(out).unwrap_or(out.len());
        connection.transport.seal(out, clear)?;
        connection.send_call_packet(out).await?;
        Ok(())
    }

    /// Hands a received Opus packet to its speaker's playout and a camera's
    /// packet on, and reads RTCP about this account's packets: their loss,
    /// and what the camera's viewers ask of it.
    async fn receive(&mut self, connection: &mut Connection, datagram: &mut [u8]) -> Result<()> {
        if rtp::is_rtcp(datagram) {
            if let Some(rtcp) = connection.transport.open(datagram, rtp::RTCP_CLEAR) {
                let ours = [connection.ssrc, connection.video];
                self.reported.learn(&self.stats, rtcp, &ours);
                if let Some(filming) = self.filming.as_mut() {
                    filming.feedback(connection, rtcp).await?;
                }
            }
            return Ok(());
        }
        let Some(clear) = rtp::rtp_clear_len(datagram) else {
            return Ok(());
        };
        let Some(plain) = connection.transport.open(datagram, clear) else {
            return Ok(());
        };
        let Some(packet) = rtp::parse(plain) else {
            return Ok(());
        };
        if packet.payload_type != rtp::OPUS {
            self.watching.receive(connection, &packet).await?;
            return Ok(());
        }
        // DAVE keys each sender's frames by who they are, which only the
        // voice gateway tells.
        let Some(&user) = self.users.get(&packet.ssrc) else {
            self.report_drop(
                packet.ssrc,
                "whose SSRC it is is unknown",
                &connection.dave,
                packet.payload,
            );
            return Ok(());
        };
        // Silence passes in the clear even while sealed audio fails.
        let sealed = packet.payload.ends_with(&[0xfa, 0xfa]);
        let Some(opus) = connection.dave.decrypt_opus(user, packet.payload) else {
            // Its playout goes by timestamps, as Discord's app does: where a
            // dropped packet held sound of its own, it's made up, and where
            // it shared the next one's place nothing is missing.
            let reason = connection.dave.unreadable.take().unwrap_or_default();
            // Discord's app sends packets with nothing in them to try the
            // path, which end-to-end encryption has nothing to seal in.
            if !packet.payload.is_empty() {
                self.report_drop(packet.ssrc, reason, &connection.dave, packet.payload);
            }
            return Ok(());
        };
        if sealed && let Some((reason, dropped)) = self.dropped.remove(&packet.ssrc) {
            tracing::info!(
                ssrc = packet.ssrc,
                user,
                reason,
                dropped,
                "hearing a speaker again in a call"
            );
        }
        if let Err(error) =
            self.voices
                .insert(packet.ssrc, user, packet.sequence, packet.timestamp, &opus)
        {
            tracing::warn!(%error, "couldn't play a speaker");
        }
        Ok(())
    }
}

impl Drop for Media {
    /// Whoever plays the call hears nobody once it's over.
    fn drop(&mut self) {
        self.voices.report();
        self.voices.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expired_credentials_are_not_resumed_or_reidentified() {
        for code in [4006, 4009, 4014, 4015] {
            let error = anyhow::Error::new(Closed {
                code: Some(code),
                reason: String::new(),
            })
            .context("voice resume");
            assert_eq!(
                crate::voice::invalid_session(&error),
                matches!(code, 4006 | 4009)
            );
            assert_eq!(retryable_open(&error), code == 4015);
        }
    }

    #[cfg(windows)]
    #[test]
    fn voice_recovery_retries_after_a_winsock_dns_error() {
        let dns_error = io::Error::from_raw_os_error(11001);
        let error = anyhow::Error::new(Box::new(WebSocketError::Io(dns_error)))
            .context("couldn't reach the voice server");

        assert!(retryable_open(&error));
    }

    fn media() -> Media {
        let (frames, _) = channel::sync_channel(1);
        Media::new(frames, Arc::default(), Arc::default())
    }

    #[test]
    fn learns_whose_audio_from_speaking_and_video_messages() {
        let mut media = media();
        media.learn(5, &json!({"user_id": "7", "ssrc": 100, "speaking": 1}));
        // Already talking when Gabbro joined: only op 12 names their audio.
        media.learn(
            12,
            &json!({"user_id": "8", "audio_ssrc": 200, "video_ssrc": 0, "streams": []}),
        );
        media.learn(
            12,
            &json!({"user_id": "9", "audio_ssrc": 0, "video_ssrc": 0}),
        );
        assert_eq!(media.users, HashMap::from([(100, 7), (200, 8)]));
    }

    /// Someone is a priority speaker only while their last speaking message
    /// said so, by voice.
    #[test]
    fn learns_who_speaks_as_a_priority_speaker() {
        let mut media = media();
        media.learn(5, &json!({"user_id": "7", "ssrc": 100, "speaking": 1 | 4}));
        media.learn(5, &json!({"user_id": "8", "ssrc": 200, "speaking": 1}));
        assert_eq!(media.voices.priorities(), [7]);
        media.learn(5, &json!({"user_id": "7", "ssrc": 100, "speaking": 1}));
        assert!(media.voices.priorities().is_empty(), "no longer one");
        media.learn(5, &json!({"user_id": "7", "ssrc": 100, "speaking": 2 | 4}));
        assert!(media.voices.priorities().is_empty(), "only by voice");
    }

    /// Someone who leaves stops playing and showing as speaking at once,
    /// their SSRC no longer names them, and a priority speaker who left no
    /// longer makes everyone else quieter.
    #[test]
    fn someone_who_left_is_no_longer_heard() {
        let mut media = media();
        media.learn(5, &json!({"user_id": "7", "ssrc": 100, "speaking": 1 | 4}));
        media.learn(5, &json!({"user_id": "8", "ssrc": 200, "speaking": 1}));
        for (ssrc, user) in [(100, 7), (200, 8)] {
            media.voices.insert(ssrc, user, 1, 960, &SILENCE).unwrap();
        }
        media.learn(13, &json!({"user_id": "7"}));
        assert_eq!(media.users, HashMap::from([(200, 8)]));
        assert_eq!(media.voices.users(), [8]);
        assert!(media.voices.priorities().is_empty());
    }

    /// Timestamps go on 20 ms a frame however unevenly the thread wakes, and
    /// show a pause as long as it was.
    #[test]
    fn timestamps_follow_the_microphone_and_its_pauses() {
        let mut clock = Clock::new();
        let start = Instant::now();
        let ms = |ms: u64| start + Duration::from_millis(ms);
        let first = clock.stamp(ms(0));
        let mut at = |recorded: u64| {
            clock.stamp(ms(recorded)).wrapping_sub(first) / FRAME as u32
        };
        // A little late, a little early, then two at once.
        assert_eq!([at(27), at(40), at(75), at(80)], [1, 2, 3, 4]);
        // A second's silence.
        assert_eq!(at(1080), 54);
        // What was kept from before the gate opened was recorded before it.
        assert_eq!([at(2000), at(2020), at(2040)], [100, 101, 102]);
        // The silent frames after speech, then a word right after them.
        assert_eq!(clock.next().wrapping_sub(first) / FRAME as u32, 103);
        assert_eq!(
            clock.stamp(ms(2050)).wrapping_sub(first) / FRAME as u32,
            104
        );
    }

    /// A microphone's clock runs a little off the computer's: a long talk
    /// stays 20 ms a frame, and the next pause sets it right.
    #[test]
    fn a_microphone_whose_clock_drifts_keeps_its_own_time() {
        let mut clock = Clock::new();
        let start = Instant::now();
        let first = clock.stamp(start);
        // Half an hour at 100 ppm slow: 180 ms.
        let mut last = first;
        for frame in 1..90_000u64 {
            let recorded = start + Duration::from_micros(frame * 20_002);
            let stamp = clock.stamp(recorded);
            let step = stamp.wrapping_sub(last) / FRAME as u32;
            assert!(step == 1 || (4..=6).contains(&step), "{step} at {frame}");
            last = stamp;
        }
    }

    /// Discord's own app sends a voice in one channel with each packet
    /// carrying the one before: someone who missed a packet hears it all the
    /// same.
    #[test]
    fn a_voice_carries_enough_to_rebuild_a_lost_packet() {
        let voice = Encoding {
            channels: 1,
            bitrate: crate::voice::DEFAULT_BITRATE,
            constant: false,
        };
        let mut encoder = voice.encoder().unwrap();
        let mut decoder = opus::Decoder::new(1).unwrap();
        let mut packets = vec![];
        for frame in 0..20 {
            // Loud only in the frame that gets lost.
            let loud = if frame == 15 { 0.5 } else { 0.02 };
            let pcm: Vec<f32> = (0..FRAME)
                .map(|at| {
                    let t = (frame * FRAME + at) as f32 / 48_000.0;
                    let buzz: f32 = (1..10)
                        .map(|n| (t * 150.0 * n as f32 * std::f32::consts::TAU).sin() / n as f32)
                        .sum();
                    buzz * loud
                })
                .collect();
            let mut packet = vec![0; 1500];
            let length = encoder.encode_float(&pcm, &mut packet).unwrap();
            packet.truncate(length);
            packets.push(packet);
        }
        let mut pcm = [0i16; FRAME];
        for packet in &packets[..15] {
            decoder.decode(packet, &mut pcm, false).unwrap();
        }
        decoder.decode(&packets[16], &mut pcm, true).unwrap();
        let loudest = pcm.iter().map(|sample| sample.unsigned_abs()).max();
        assert!(loudest.unwrap() > 6000, "{loudest:?}");
    }

    #[test]
    fn a_datagram_nobody_answered_for_isnt_the_end_of_a_call() {
        let refused = io::Error::from(io::ErrorKind::ConnectionReset);
        assert_eq!(arrived(Err(refused)).unwrap(), None);
        assert_eq!(arrived(Ok(7)).unwrap(), Some(7));
        assert!(arrived(Err(io::Error::from(io::ErrorKind::NotConnected))).is_err());
    }
}
