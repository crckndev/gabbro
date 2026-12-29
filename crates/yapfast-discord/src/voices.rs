//! Everyone else's sound in a call. The call's thread puts each speaker's
//! packets into a playout of their own ([`Playout`]) as they come, and
//! whoever plays the call takes 10 ms of everyone at a time, on the speakers'
//! own clock. Nothing waits in between: no second queue to run dry or fill
//! up, and no clock of the call's own for the sound card's to drift from.

use std::{
    collections::{HashMap, HashSet},
    sync::Mutex,
    time::{Duration, Instant},
};

use anyhow::Result;

use crate::{
    playout::{BLOCK_SAMPLES, Playout, Stats},
    voice::Listener,
    voice_connection::lock,
};

/// How loud everyone else plays under a priority speaker, 20 dB down, as
/// Discord's clients play them.
const DUCKED: f32 = 0.1;
/// A speaker heard from no more in this long gives up their playout, and
/// what it learned of how unevenly their packets come. Discord's app keeps
/// one as long as someone is in the call, which op 13 ends here too; this
/// bounds a big channel where many have said one thing.
const FORGET: Duration = Duration::from_secs(300);
/// The most speakers with a playout of their own at once: the least lately
/// heard makes room.
const MOST: usize = 32;

/// Everyone's sound, from the call's thread to the one that plays it.
#[derive(Default)]
pub struct Voices(Mutex<Everyone>);

#[derive(Default)]
struct Everyone {
    /// By audio SSRC.
    speakers: HashMap<u32, Speaker>,
    /// Who last said they speak as a priority speaker.
    priority: HashSet<u64>,
}

struct Speaker {
    user: u64,
    playout: Playout,
    /// The last 10 ms taken, and whether there was anything in it.
    pcm: Box<[i16; BLOCK_SAMPLES]>,
    sounds: bool,
    heard: Instant,
    /// What the playout had done when the log last said.
    told: Stats,
}

impl Voices {
    /// Takes one of `user`'s Opus packets as it came, in whatever order.
    pub(crate) fn insert(
        &self,
        ssrc: u32,
        user: u64,
        sequence: u16,
        timestamp: u32,
        opus: &[u8],
    ) -> Result<()> {
        // A packet with nothing in it, which Discord's app sends to try the
        // path, holds no sound and no time.
        if opus.is_empty() {
            return Ok(());
        }
        let now = Instant::now();
        let mut everyone = lock(&self.0);
        let speakers = &mut everyone.speakers;
        if !speakers.contains_key(&ssrc) {
            if speakers.len() >= MOST
                && let Some(oldest) = speakers
                    .iter()
                    .min_by_key(|(_, speaker)| speaker.heard)
                    .map(|(&ssrc, _)| ssrc)
            {
                speakers.remove(&oldest);
            }
            speakers.insert(ssrc, Speaker::new(user)?);
        }
        let speaker = speakers.get_mut(&ssrc).expect("made above");
        speaker.user = user;
        speaker.heard = now;
        speaker.playout.insert(ssrc, sequence, timestamp, opus);
        Ok(())
    }

    /// Someone left: nothing of theirs plays any more, and nobody is quieter
    /// for them.
    pub(crate) fn left(&self, user: u64) {
        let mut everyone = lock(&self.0);
        everyone.speakers.retain(|_, speaker| speaker.user != user);
        everyone.priority.remove(&user);
    }

    /// Whether `user` speaks as a priority speaker from now on.
    pub(crate) fn priority(&self, user: u64, speaks: bool) {
        let priority = &mut lock(&self.0).priority;
        if speaks {
            priority.insert(user);
        } else {
            priority.remove(&user);
        }
    }

    /// A new connection, or none: everyone starts over.
    pub(crate) fn clear(&self) {
        *lock(&self.0) = Everyone::default();
    }

    /// The next 10 ms of everyone there's something to hear from: `each`
    /// gets who, their interleaved stereo at 48 kHz, and how loud it plays
    /// beside the others, 1 unless a priority speaker talks over them.
    /// Called every 10 ms on the clock that plays it.
    pub fn next(&self, mut each: impl FnMut(u64, &[i16; BLOCK_SAMPLES], f32)) {
        let mut everyone = lock(&self.0);
        let Everyone { speakers, priority } = &mut *everyone;
        let mut ducking = false;
        for speaker in speakers.values_mut() {
            speaker.sounds = speaker.playout.take(&mut speaker.pcm);
            ducking |= speaker.sounds && priority.contains(&speaker.user);
        }
        for speaker in speakers.values().filter(|speaker| speaker.sounds) {
            let quieter = ducking && !priority.contains(&speaker.user);
            each(
                speaker.user,
                &speaker.pcm,
                if quieter { DUCKED } else { 1.0 },
            );
        }
    }

    /// Hands `listener` everyone's next 20 ms, for one that doesn't take
    /// them itself ([`Listener::plays`]).
    pub(crate) fn tick(&self, listener: &dyn Listener) {
        let mut voices: Vec<(u64, Vec<i16>)> = Vec::new();
        for half in 0..2 {
            self.next(|user, pcm, gain| {
                let at = voices
                    .iter()
                    .position(|(who, _)| *who == user)
                    .unwrap_or_else(|| {
                        voices.push((user, vec![0; BLOCK_SAMPLES * 2]));
                        voices.len() - 1
                    });
                let into = &mut voices[at].1[half * BLOCK_SAMPLES..][..BLOCK_SAMPLES];
                for (into, sample) in into.iter_mut().zip(pcm) {
                    *into = into.saturating_add((f32::from(*sample) * gain) as i16);
                }
            });
        }
        let voices: Vec<(u64, &[i16])> = voices
            .iter()
            .map(|(user, pcm)| (*user, &pcm[..]))
            .collect();
        listener.tick(&voices);
    }

    /// Lets go of those long silent, and says in the log how everyone's
    /// sound came since it last did: at info level when some of it had to be
    /// made up, as a bad connection is heard, and at debug level otherwise.
    pub(crate) fn report(&self) {
        let now = Instant::now();
        let mut everyone = lock(&self.0);
        everyone
            .speakers
            .retain(|_, speaker| now.duration_since(speaker.heard) < FORGET);
        for (ssrc, speaker) in &mut everyone.speakers {
            let stats = speaker.playout.stats();
            let last = std::mem::replace(&mut speaker.told, stats);
            let ms = |now: u64, before: u64| now.saturating_sub(before) / 48;
            let made_up = ms(stats.concealed, last.concealed)
                .saturating_sub(ms(stats.silent, last.silent));
            let waited = stats.waited_for.saturating_sub(last.waited_for);
            if waited == 0 {
                continue;
            }
            macro_rules! say {
                ($level:ident) => {
                    tracing::$level!(
                        ssrc,
                        heard_ms = waited / 48,
                        made_up_ms = made_up,
                        times = stats.concealments - last.concealments,
                        gaps = stats.interruptions - last.interruptions,
                        slowed_ms = ms(stats.slowed, last.slowed),
                        hurried_ms = ms(stats.hurried, last.hurried),
                        late = stats.discarded - last.discarded,
                        waits_ms = stats.waited_ms.saturating_sub(last.waited_ms) / waited,
                        aims_at_ms = stats.target_ms,
                        "how a speaker's sound came"
                    )
                };
            }
            // Past a hundredth of it, a listener may notice.
            if made_up * 100 > waited / 48 {
                say!(info);
            } else {
                say!(debug);
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn users(&self) -> Vec<u64> {
        let mut users: Vec<u64> = lock(&self.0)
            .speakers
            .values()
            .map(|speaker| speaker.user)
            .collect();
        users.sort_unstable();
        users
    }

    #[cfg(test)]
    pub(crate) fn stats(&self, ssrc: u32) -> Stats {
        lock(&self.0).speakers[&ssrc].playout.stats()
    }

    #[cfg(test)]
    pub(crate) fn priorities(&self) -> Vec<u64> {
        lock(&self.0).priority.iter().copied().collect()
    }
}

impl Speaker {
    fn new(user: u64) -> Result<Self> {
        Ok(Self {
            user,
            playout: Playout::new()?,
            pcm: Box::new([0; BLOCK_SAMPLES]),
            sounds: false,
            heard: Instant::now(),
            told: Stats::default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        opus,
        voice::{FRAME, SAMPLE_RATE},
    };

    const SSRC: u32 = 9;

    /// A buzzing voice with syllables, as Discord's app encodes one.
    struct Talker {
        encoder: opus::Encoder,
        frame: usize,
        hertz: f32,
    }

    impl Talker {
        fn new(hertz: f32) -> Self {
            let mut encoder =
                opus::Encoder::new(1, opus::Application::Voice, crate::voice::DEFAULT_BITRATE)
                    .unwrap();
            encoder.expect_loss(crate::voice::EXPECTED_LOSS).unwrap();
            Self {
                encoder,
                frame: 0,
                hertz,
            }
        }

        fn packet(&mut self) -> Vec<u8> {
            let pcm: Vec<f32> = (0..FRAME)
                .map(|at| {
                    let t = (self.frame * FRAME + at) as f32 / SAMPLE_RATE as f32;
                    // A steady buzz passes for noise, which isn't worth
                    // carrying twice.
                    let syllable = 0.3 + 0.7 * (t * 3.7 * std::f32::consts::PI).sin().abs();
                    let buzz: f32 = (1..12)
                        .map(|n| {
                            (t * self.hertz * n as f32 * std::f32::consts::TAU).sin() / n as f32
                        })
                        .sum();
                    buzz * 0.3 * syllable
                })
                .collect();
            self.frame += 1;
            let mut packet = vec![0; 1500];
            let length = self.encoder.encode_float(&pcm, &mut packet).unwrap();
            packet.truncate(length);
            packet
        }
    }

    fn at(frame: usize) -> (u16, u32) {
        (frame as u16, (frame * FRAME) as u32)
    }

    /// Plays `seconds` of someone talking through `arrives`, which says how
    /// late each packet comes in milliseconds, or that it never does, with
    /// the speakers' clock `ppm` faster than theirs.
    fn play(seconds: usize, ppm: f64, mut arrives: impl FnMut(usize) -> Option<f64>) -> Stats {
        let voices = Voices::default();
        let mut talker = Talker::new(140.0);
        let mut due: Vec<(f64, usize, Vec<u8>)> = (0..seconds * 50)
            .filter_map(|frame| {
                let packet = talker.packet();
                Some((frame as f64 * 20.0 + arrives(frame)?, frame, packet))
            })
            .collect();
        due.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut due = due.into_iter().peekable();
        let mut now = 5.0;
        while now < seconds as f64 * 1000.0 {
            while let Some((_, frame, packet)) = due.next_if(|(at, ..)| *at <= now) {
                let (sequence, timestamp) = at(frame);
                voices.insert(SSRC, 7, sequence, timestamp, &packet).unwrap();
            }
            voices.next(|_, _, _| {});
            now += 10.0 / (1.0 + ppm * 1e-6);
        }
        voices.stats(SSRC)
    }

    fn made_up_ms(stats: &Stats) -> u64 {
        stats.concealed / 48
    }

    #[test]
    fn sound_that_comes_on_time_plays_as_it_is() {
        let stats = play(20, 0.0, |_| Some(25.0));
        assert_eq!(made_up_ms(&stats), 0, "{stats:?}");
        assert_eq!(stats.discarded, 0, "{stats:?}");
    }

    /// What the fixed 60 ms wait before this couldn't: packets held up for
    /// 100 ms every other second, as Wi-Fi does, stop being heard once it has
    /// learned that they are.
    #[test]
    fn a_wait_that_grows_covers_packets_that_come_in_clumps() {
        let stats = play(60, 0.0, |frame| {
            let into = frame % 100;
            // The packets of a stall all come as it ends.
            Some(if into < 5 { 100.0 - into as f64 * 20.0 } else { 0.0 } + 25.0)
        });
        assert!(made_up_ms(&stats) < 300, "{stats:?}");
        assert!((60..=160).contains(&stats.target_ms), "{stats:?}");
    }

    #[test]
    fn a_wait_gets_short_again_once_packets_come_evenly() {
        let stats = play(120, 0.0, |frame| {
            let stalls = frame < 1500 && frame % 100 < 5;
            let into = (frame % 100) as f64;
            Some(if stalls { 100.0 - into * 20.0 } else { 0.0 } + 25.0)
        });
        assert!(stats.target_ms <= 60, "{stats:?}");
    }

    #[test]
    fn a_lost_packet_is_rebuilt_from_the_next() {
        // One in twenty never comes: most are heard from the copy their
        // follower carries, which Opus sends along where it hears a voice.
        let stats = play(20, 0.0, |frame| (frame % 20 != 7).then_some(25.0));
        let lost_ms = 20 * 50 / 20 * 20;
        assert!(made_up_ms(&stats) < lost_ms / 2, "{stats:?}");
    }

    /// A sound card and a sender's clock never run quite together. Half an
    /// hour at a real card's 50 ppm drifts 90 ms; 2000 ppm drifts as much in
    /// 45 s.
    #[test]
    fn clocks_that_drift_apart_neither_run_dry_nor_pile_up() {
        for ppm in [2000.0, -2000.0] {
            let stats = play(120, ppm, |frame| Some(25.0 + (frame * 7 % 11) as f64));
            assert!(made_up_ms(&stats) < 60, "{ppm}: {stats:?}");
            assert!(stats.waiting_ms < 140, "{ppm}: {stats:?}");
            // The first packet counts as one.
            assert!(stats.flushes <= 1, "{ppm}: {stats:?}");
        }
    }

    #[test]
    fn someone_silent_costs_nothing_and_comes_back() {
        let voices = Voices::default();
        let mut talker = Talker::new(140.0);
        let mut heard = |voices: &Voices| {
            let mut heard = false;
            voices.next(|_, pcm, _| heard |= pcm.iter().any(|sample| sample.abs() > 600));
            heard
        };
        let mut talk = |voices: &Voices, from: usize| {
            let mut loud = 0;
            for frame in from..from + 50 {
                let (sequence, timestamp) = at(frame);
                voices
                    .insert(SSRC, 7, sequence, timestamp, &talker.packet())
                    .unwrap();
                loud += usize::from(heard(voices)) + usize::from(heard(voices));
            }
            loud
        };
        assert!(talk(&voices, 0) > 90);
        // Nothing comes for ten seconds: it fades out and stays silent.
        for _ in 0..1000 {
            voices.next(|_, _, _| {});
        }
        let mut sounding = false;
        voices.next(|_, _, _| sounding = true);
        assert!(!sounding, "still making something up");
        // The pause shows in the timestamps, and the first word is whole.
        assert!(talk(&voices, 550) > 85);
    }

    #[test]
    fn packets_with_nothing_in_them_dont_start_a_speaker() {
        let voices = Voices::default();
        voices.insert(SSRC, 7, 1, 960, &[]).unwrap();
        assert!(voices.users().is_empty());
    }

    #[test]
    fn a_priority_speaker_plays_everyone_else_quieter() {
        let voices = Voices::default();
        let (mut one, mut two) = (Talker::new(140.0), Talker::new(210.0));
        voices.priority(7, true);
        let gains = |voices: &Voices| {
            let mut gains = HashMap::new();
            voices.next(|user, _, gain| {
                gains.insert(user, gain);
            });
            gains
        };
        let mut last = HashMap::new();
        for frame in 0..10 {
            let (sequence, timestamp) = at(frame);
            voices
                .insert(100, 7, sequence, timestamp, &one.packet())
                .unwrap();
            voices
                .insert(200, 8, sequence, timestamp, &two.packet())
                .unwrap();
            gains(&voices);
            last = gains(&voices);
        }
        assert_eq!(last, HashMap::from([(7, 1.0), (8, DUCKED)]));
        voices.priority(7, false);
        assert_eq!(gains(&voices), HashMap::from([(7, 1.0), (8, 1.0)]));
        voices.priority(7, true);
        voices.left(7);
        assert_eq!(voices.users(), [8]);
        assert_eq!(gains(&voices), HashMap::from([(8, 1.0)]));
    }

    #[test]
    fn a_big_channel_keeps_the_ones_heard_last() {
        let voices = Voices::default();
        let mut talker = Talker::new(140.0);
        let packet = talker.packet();
        for user in 0..MOST as u64 + 3 {
            voices.insert(user as u32, user, 1, 960, &packet).unwrap();
        }
        assert_eq!(voices.users().len(), MOST);
        assert!(voices.users().contains(&(MOST as u64 + 2)));
    }

    /// 20 ms at a time, for a listener that doesn't play the call itself.
    #[test]
    fn a_listener_that_doesnt_play_gets_whole_frames() {
        #[derive(Default)]
        struct Heard(Mutex<Vec<(u64, usize, i16)>>);
        impl Listener for Heard {
            fn tick(&self, voices: &[(u64, &[i16])]) {
                for (user, pcm) in voices {
                    let loudest = pcm.iter().map(|sample| sample.saturating_abs()).max();
                    lock(&self.0).push((*user, pcm.len(), loudest.unwrap()));
                }
            }
            fn disconnected(&self, _: &str) {}
        }
        let voices = Voices::default();
        let mut talker = Talker::new(140.0);
        let heard = Heard::default();
        for frame in 0..20 {
            let (sequence, timestamp) = at(frame);
            voices
                .insert(SSRC, 7, sequence, timestamp, &talker.packet())
                .unwrap();
            voices.tick(&heard);
        }
        let heard = lock(&heard.0);
        assert!(heard.len() >= 18, "{}", heard.len());
        assert!(
            heard
                .iter()
                .all(|&(user, length, _)| (user, length) == (7, FRAME * 2))
        );
        assert!(heard.iter().any(|&(.., loudest)| loudest > 4000));
    }
}
