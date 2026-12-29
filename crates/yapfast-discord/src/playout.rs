//! One speaker's sound on its way to the speakers: Opus packets go in as the
//! network brings them, and 10 ms blocks come out as they're asked for. In
//! between is NetEq, the jitter buffer Discord's own app plays its calls with,
//! from the libwebrtc archive Gabbro links already (`native/playout.cc`). It
//! learns how unevenly the packets come and waits as long as that needs, and
//! gets there by playing a little faster or slower, unheard; a packet that
//! never comes is filled in from the voice around it.

use std::{ffi::c_int, ptr::NonNull};

use anyhow::{Result, bail};
// NetEq is in libwebrtc, which this crate links.
use webrtc_sys as _;

use crate::voice::{CHANNELS, SAMPLE_RATE};

/// Samples of each channel in the 10 ms [`Playout::take`] gives.
pub const BLOCK: usize = SAMPLE_RATE as usize / 100;
/// The same, interleaved.
pub const BLOCK_SAMPLES: usize = BLOCK * CHANNELS as usize;

/// The least a speaker's sound waits, however evenly it comes: two packets, so
/// the first ones held up don't catch it empty, and a lost one can still be
/// rebuilt from the next. Discord's app has none.
const LEAST: std::time::Duration = std::time::Duration::from_millis(40);

#[repr(C)]
struct Raw {
    _private: [u8; 0],
}

/// What a speaker's playout did since it started, in samples of each channel
/// unless it says otherwise. The layout `native/playout.cc` writes.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    /// Everything that came out.
    pub played: u64,
    /// Of that, what was made up for sound that hadn't come, and how much of
    /// it had faded to silence.
    pub concealed: u64,
    pub silent: u64,
    /// How many times it had to.
    pub concealments: u64,
    /// Added by playing slower and dropped by playing faster.
    pub slowed: u64,
    pub hurried: u64,
    /// How long samples waited, in milliseconds summed over
    /// [`Self::waited_for`] samples.
    pub waited_ms: u64,
    pub waited_for: u64,
    /// Packets that came too late to play, and times it gave up on all that
    /// waited.
    pub discarded: u64,
    pub flushes: u64,
    /// Gaps of 150 ms and more, and how long they were together.
    pub interruptions: u32,
    pub interrupted_ms: u32,
    /// How long it aims to have sound wait, and how much waits now.
    pub target_ms: u32,
    pub waiting_ms: u32,
}

unsafe extern "C" {
    fn yapfast_playout_new(least_ms: c_int) -> *mut Raw;
    fn yapfast_playout_free(playout: *mut Raw);
    fn yapfast_playout_insert(
        playout: *mut Raw,
        ssrc: u32,
        sequence: u16,
        timestamp: u32,
        data: *const u8,
        length: usize,
    ) -> c_int;
    fn yapfast_playout_take(playout: *mut Raw, pcm: *mut i16, samples: usize) -> c_int;
    fn yapfast_playout_read(playout: *const Raw, out: *mut Stats);
}

pub struct Playout(NonNull<Raw>);

// SAFETY: used from one thread at a time, through `&mut`, and NetEq locks
// itself besides.
unsafe impl Send for Playout {}

impl Playout {
    pub fn new() -> Result<Self> {
        Self::waiting(LEAST)
    }

    /// One whose sound always waits at least this long.
    pub fn waiting(least: std::time::Duration) -> Result<Self> {
        // SAFETY: a plain call; it gives null when it fails.
        let raw = unsafe { yapfast_playout_new(least.as_millis() as c_int) };
        match NonNull::new(raw) {
            Some(raw) => Ok(Self(raw)),
            None => bail!("could not start a speaker's playout"),
        }
    }

    /// Takes an Opus packet as it came, in whatever order.
    pub fn insert(&mut self, ssrc: u32, sequence: u16, timestamp: u32, opus: &[u8]) {
        // SAFETY: `opus` outlives the call, which copies it.
        let taken = unsafe {
            yapfast_playout_insert(
                self.0.as_ptr(),
                ssrc,
                sequence,
                timestamp,
                opus.as_ptr(),
                opus.len(),
            )
        };
        if taken != 0 {
            tracing::debug!(length = opus.len(), "a call's audio packet wasn't taken");
        }
    }

    /// The next 10 ms, interleaved stereo; false, with `pcm` as it was, when
    /// there's nothing to hear. Called every 10 ms on the clock that plays
    /// it: that's how it tells time.
    pub fn take(&mut self, pcm: &mut [i16; BLOCK_SAMPLES]) -> bool {
        // SAFETY: `pcm` holds BLOCK samples of each channel.
        let took = unsafe { yapfast_playout_take(self.0.as_ptr(), pcm.as_mut_ptr(), BLOCK) };
        if took < 0 {
            tracing::debug!("a speaker's next 10 ms couldn't be made");
        }
        took > 0
    }

    pub fn stats(&self) -> Stats {
        let mut stats = Stats::default();
        // SAFETY: the layouts match, and `stats` outlives the call.
        unsafe { yapfast_playout_read(self.0.as_ptr(), &raw mut stats) };
        stats
    }
}

impl Drop for Playout {
    fn drop(&mut self) {
        // SAFETY: made by yapfast_playout_new, freed once.
        unsafe { yapfast_playout_free(self.0.as_ptr()) };
    }
}
