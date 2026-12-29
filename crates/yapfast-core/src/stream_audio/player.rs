//! A watched stream's sound: its Opus packets go through the same playout a
//! call's speakers have ([`Playout`]), and the speakers take 10 ms of it at a
//! time on their own clock.

use std::sync::mpsc;

use yapfast_discord::playout::{BLOCK_SAMPLES, Playout};

use super::*;

/// What the speakers keep queued. A stream's thread has a decoder's work
/// beside it, so a little more than a call's.
const QUEUE: Duration = Duration::from_millis(40);
/// How often a player with nothing to play looks whether to stop.
const LOOK: Duration = Duration::from_millis(100);
/// A stream that gave nothing to hear for this many blocks, 2 s, has no sound
/// now: the player waits for its next packet instead of playing silence.
const QUIET: u32 = 200;
/// How often the log hears how the sound came.
const LOG_EVERY: Duration = Duration::from_secs(5);

/// Plays a watched stream's sound until its Opus frames end or it's
/// dropped, on the speakers the call uses.
pub struct Player {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Player {
    /// Plays `sounds` on `speakers`, or the default output, at `volume`, while
    /// `hearing` is set: being deafened silences streams too.
    pub fn start(
        sounds: mpsc::Receiver<ReceivedSound>,
        speakers: Option<String>,
        hearing: Arc<AtomicBool>,
        volume: Arc<Volume>,
    ) -> Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let thread = play(sounds, speakers, hearing, volume, stop.clone())?;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Where a player's sound goes: the speakers, whose clock paces it, or, in a
/// test, whatever takes it in their place.
trait Speakers {
    /// Plays `block` once there's room for it, `make` filling it only then.
    fn play(&mut self, block: &mut [i16], make: &mut dyn FnMut(&mut [i16]));
}

impl Speakers for LastingOutput<i16> {
    fn play(&mut self, block: &mut [i16], make: &mut dyn FnMut(&mut [i16])) {
        LastingOutput::play(self, block, make);
    }
}

fn play(
    sounds: mpsc::Receiver<ReceivedSound>,
    speakers: Option<String>,
    hearing: Arc<AtomicBool>,
    volume: Arc<Volume>,
    stop: Arc<AtomicBool>,
) -> Result<JoinHandle<()>> {
    let (ready, started) = mpsc::sync_channel(1);
    let thread = std::thread::Builder::new()
        .name("yapfast-stream-player".into())
        .spawn(move || {
            crate::audio_io::raise_thread_priority("stream");
            let output = LastingOutput::<i16>::open(
                speakers.as_deref(),
                "Stream sound",
                RATE,
                CHANNELS as u16,
                Some(QUEUE),
            );
            let mut output = match output {
                Ok(output) => {
                    let _ = ready.send(Ok(()));
                    output
                }
                Err(error) => {
                    let _ = ready.send(Err(error.context("could not open the speakers")));
                    return;
                }
            };
            if let Err(error) = blocks(&sounds, &mut output, &hearing, &volume, &stop) {
                tracing::warn!(%error, "could not play the stream's sound");
            }
        })
        .context("could not start playing the stream's sound")?;
    started
        .recv()
        .context("the stream's sound stopped before it started")??;
    Ok(thread)
}

/// Plays the sound that comes on `sounds` into `output`, 10 ms at a time,
/// until `stop` or the sound ends. Split from [`play`] so a test can run this
/// same loop into speakers of its own.
fn blocks(
    sounds: &mpsc::Receiver<ReceivedSound>,
    output: &mut impl Speakers,
    hearing: &AtomicBool,
    volume: &Volume,
    stop: &AtomicBool,
) -> Result<()> {
    // Made with the first packet to hear, and again after being deafened.
    let mut playout: Option<Playout> = None;
    let mut block = [0i16; BLOCK_SAMPLES];
    let mut quiet = 0;
    let mut ended = false;
    let mut logged = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        let hears = hearing.load(Ordering::Relaxed);
        if !hears || playout.is_none() || quiet >= QUIET {
            // Nothing to play: deafened, which drops what comes, or a stream
            // without sound, until some does come.
            if !hears {
                playout = None;
            }
            match sounds.recv_timeout(LOOK) {
                Ok(sound) if hears => {
                    if playout.is_none() {
                        playout = Some(Playout::new()?);
                    }
                    take(playout.as_mut(), &sound);
                    quiet = 0;
                }
                Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
            continue;
        }
        output.play(&mut block, &mut |block| {
            loop {
                match sounds.try_recv() {
                    Ok(sound) => take(playout.as_mut(), &sound),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        ended = true;
                        break;
                    }
                }
            }
            let block = block.first_chunk_mut().expect("a whole block");
            if playout.as_mut().is_some_and(|playout| playout.take(block)) {
                quiet = 0;
                scale(block, volume.get());
            } else {
                quiet += 1;
                block.fill(0);
            }
        });
        // What's left of a stream that ended plays out first.
        if ended && quiet > 0 {
            break;
        }
        if logged.elapsed() >= LOG_EVERY
            && let Some(playout) = &playout
        {
            logged = Instant::now();
            tracing::debug!(stats = ?playout.stats(), "stream sound played");
        }
    }
    Ok(())
}

fn take(playout: Option<&mut Playout>, sound: &ReceivedSound) {
    if let Some(playout) = playout
        && !sound.opus.is_empty()
    {
        playout.insert(sound.ssrc, sound.sequence, sound.timestamp, &sound.opus);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Speakers a test plays into: every block kept, each taking as long as a
    /// device would.
    #[derive(Default)]
    struct Recorded(Vec<[i16; BLOCK_SAMPLES]>);

    impl Speakers for Recorded {
        fn play(&mut self, block: &mut [i16], make: &mut dyn FnMut(&mut [i16])) {
            std::thread::sleep(Duration::from_millis(10));
            make(block);
            self.0.push(*block.first_chunk().unwrap());
        }
    }

    impl Recorded {
        fn loud(&self) -> usize {
            let loud = |block: &&[i16; BLOCK_SAMPLES]| block.iter().any(|s| s.abs() > 3000);
            self.0.iter().filter(loud).count()
        }
    }

    /// `count` packets of a tone, 20 ms each, as a stream's encoder makes them.
    fn tone(count: usize) -> Vec<ReceivedSound> {
        let mut encoder =
            opus::Encoder::new(CHANNELS as u16, opus::Application::Audio, BITRATE).unwrap();
        (0..count)
            .map(|frame| {
                let pcm: Vec<f32> = (0..FRAME)
                    .map(|at| {
                        let t = (frame * FRAME + at) as f32 / (RATE as f32 * 2.0);
                        (t * 330.0 * std::f32::consts::TAU).sin() * 0.5
                    })
                    .collect();
                let mut opus = vec![0; 4000];
                let length = encoder.encode_float(&pcm, &mut opus).unwrap();
                opus.truncate(length);
                ReceivedSound {
                    opus,
                    sequence: 100 + frame as u16,
                    timestamp: (frame * FRAME / CHANNELS) as u32,
                    ssrc: 7,
                    arrived: Instant::now(),
                }
            })
            .collect()
    }

    /// Sends `packets` 20 ms apart while they play, then ends the stream.
    fn play_all(packets: Vec<ReceivedSound>, hearing: bool, volume: f32) -> Recorded {
        let (sender, sounds) = mpsc::channel();
        let sending = std::thread::spawn(move || {
            for packet in packets {
                sender.send(packet).unwrap();
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        let mut speakers = Recorded::default();
        blocks(
            &sounds,
            &mut speakers,
            &AtomicBool::new(hearing),
            &Volume::new(volume),
            &AtomicBool::new(false),
        )
        .unwrap();
        sending.join().unwrap();
        speakers
    }

    #[test]
    fn a_streams_sound_plays_whole_and_ends_with_it() {
        let played = play_all(tone(25), true, 1.0);
        // Half a second, give or take what the engine stretches at its start
        // and carries on at its end.
        assert!((46..70).contains(&played.loud()), "{}", played.loud());
    }

    #[test]
    fn a_deafened_stream_plays_nothing() {
        assert!(play_all(tone(10), false, 1.0).0.is_empty());
    }

    #[test]
    fn a_stream_plays_as_loud_as_its_set() {
        assert_eq!(play_all(tone(15), true, 0.1).loud(), 0);
    }

    #[test]
    fn a_packet_with_nothing_in_it_is_passed_over() {
        let mut packets = tone(1);
        packets[0].opus.clear();
        assert_eq!(play_all(packets, true, 1.0).loud(), 0);
    }
}
