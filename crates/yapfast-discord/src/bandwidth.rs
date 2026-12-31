//! How fast a stream may send, as Discord's own app finds it: Google
//! congestion control, from the libwebrtc archive Gabbro links already
//! (`native/bandwidth.cc`), on Discord's stream server's word of when each
//! packet reached it ([`crate::rtp::Feedback`], some nine times a second).
//!
//! A queue growing at the sender's router shows in those times as each packet
//! taking a little longer than the one before it. Told of it within a few
//! frames, the stream slows down while the queue is a few milliseconds long,
//! and a game's ping or a friend's voice beside it hardly notices.
//!
//! Wi-Fi that stops for a moment looks the same to it, and each time costs the
//! stream a sixth of its rate, which takes many seconds to come back. But what
//! waited comes in all at once then, faster than a line that's full ever
//! brings it: seeing that, Gabbro tries the rate it had again ([`Hiccup`]).

use std::{
    collections::VecDeque,
    ffi::c_void,
    ptr::NonNull,
    time::{Duration, Instant},
};

use crate::rtp::Feedback;

/// The IP and UDP headers round a packet, which the path carries too.
const HEADERS: usize = 28;
/// How often libwebrtc has its controller look at the time.
const TICK: Duration = Duration::from_millis(25);
/// How often it hears how many packets were lost.
const LOSS_EVERY: Duration = Duration::from_secs(1);
/// How long a packet's leaving is remembered for the server's word of it.
const REMEMBERED: Duration = Duration::from_secs(10);
/// About how often the server says what came.
const SPOKEN_EVERY: Duration = Duration::from_millis(110);
/// A server that hasn't for this long has stopped.
const SILENT: Duration = Duration::from_millis(1500);
/// Added to the server's clock, which counts from any time, below zero too.
const FROM_ZERO: i64 = (1 << 23) * 64_000;

#[repr(C)]
#[derive(Clone, Copy)]
struct Outcome {
    number: i64,
    sent_us: i64,
    arrived_us: i64,
    in_flight: i64,
    bytes: i32,
    news: i32,
    burst: i32,
    burst_packets: i32,
    burst_bytes: i32,
    burst_before: i32,
    burst_bps: i64,
}

/// A burst the controller asks for, at a rate not tried yet: this many
/// packets and bytes, whichever is more.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Burst {
    id: i32,
    pub packets: i32,
    pub bytes: i32,
    pub bps: i64,
}

/// A packet's part in a burst: the burst, and the bytes of it before.
pub type Part = (Burst, i32);

unsafe extern "C" {
    fn yapfast_bandwidth_burst(bandwidth: *mut c_void, burst: *mut Burst) -> std::ffi::c_int;
    fn yapfast_bandwidth_new(now_us: i64, least: i64, start: i64, most: i64) -> *mut c_void;
    fn yapfast_bandwidth_free(bandwidth: *mut c_void);
    fn yapfast_bandwidth_target(bandwidth: *const c_void) -> i64;
    fn yapfast_bandwidth_bounds(bandwidth: *mut c_void, now_us: i64, least: i64, most: i64);
    fn yapfast_bandwidth_tick(bandwidth: *mut c_void, now_us: i64);
    fn yapfast_bandwidth_sent(bandwidth: *mut c_void, one: *const Outcome);
    fn yapfast_bandwidth_feedback(
        bandwidth: *mut c_void,
        now_us: i64,
        outcomes: *const Outcome,
        count: usize,
        in_flight: i64,
        round_trip_us: i64,
    );
    fn yapfast_bandwidth_loss(
        bandwidth: *mut c_void,
        from_us: i64,
        now_us: i64,
        lost: u64,
        received: u64,
    );
    fn yapfast_bandwidth_round_trip(bandwidth: *mut c_void, now_us: i64, round_trip_us: i64);
}

/// A packet that went out.
struct Sent {
    number: i64,
    at_us: i64,
    in_flight: i64,
    bytes: i32,
    part: Option<Part>,
    /// The server said it hasn't come.
    lost: bool,
    /// Or that it has, which it says once.
    came: bool,
}

impl Sent {
    fn outcome(&self, arrived_us: i64, news: bool) -> Outcome {
        let (burst, before) = self.part.unwrap_or_default();
        Outcome {
            number: self.number,
            sent_us: self.at_us,
            arrived_us,
            in_flight: self.in_flight,
            bytes: self.bytes,
            news: i32::from(news),
            burst: self.part.map_or(-1, |(burst, _)| burst.id),
            burst_packets: burst.packets,
            burst_bytes: burst.bytes,
            burst_before: before,
            burst_bps: burst.bps,
        }
    }
}

/// The target fell, maybe for nothing: when, from what, and the fastest run
/// of packets the server got since, in bit/s.
struct Hiccup {
    at: Instant,
    before: u64,
    fastest: u64,
}

impl Hiccup {
    /// How long after the fall the line is judged, and how long at most.
    const SETTLES: Duration = Duration::from_millis(300);
    const PASSES: Duration = Duration::from_secs(3);
    /// The packets a run has, and the least it takes, for the server's clock
    /// to tell.
    const RUN: usize = 12;
    const RUN_LASTS: i64 = 1_500;

    /// The fastest run in what the server got, in bit/s: `arrived` is each
    /// packet's time and size, in the order they left.
    fn fastest(arrived: &[(i64, i32)]) -> u64 {
        arrived
            .windows(Self::RUN)
            .filter_map(|run| {
                let lasted = run[Self::RUN - 1].0 - run[0].0;
                // The first came before it began.
                let bytes: i64 = run[1..].iter().map(|&(_, bytes)| i64::from(bytes)).sum();
                (lasted >= Self::RUN_LASTS).then(|| (bytes * 8_000_000 / lasted) as u64)
            })
            .max()
            .unwrap_or_default()
    }
}

/// The controller, and the packets it waits for word of.
pub(crate) struct Bandwidth {
    inner: NonNull<c_void>,
    origin: Instant,
    sent: VecDeque<Sent>,
    /// The last number sent, and the last the server spoke of.
    last: Option<i64>,
    spoken: Option<i64>,
    in_flight: i64,
    ticked: Instant,
    /// Packets lost and received since the controller last heard of them.
    counted: (u64, u64, Instant),
    round_trip: Option<Duration>,
    /// The shortest one, and when the server last spoke.
    shortest: Option<Duration>,
    heard: Option<Instant>,
    hiccup: Option<Hiccup>,
    /// Bursts of its own it asks for, and how many there were.
    own: Option<Burst>,
    asked: i32,
}

// SAFETY: libwebrtc's controller belongs to whoever holds it, on one thread
// at a time, which `&mut` keeps.
unsafe impl Send for Bandwidth {}

impl Drop for Bandwidth {
    fn drop(&mut self) {
        // SAFETY: made by `yapfast_bandwidth_new`, and freed once.
        unsafe { yapfast_bandwidth_free(self.inner.as_ptr()) };
    }
}

/// `sequence` as the full number nearest `near`.
fn unwrap(sequence: u16, near: i64) -> i64 {
    near + i64::from(sequence.wrapping_sub(near as u16) as i16)
}

impl Bandwidth {
    /// One that starts at `start` bit/s, never under `least` or past `most`.
    pub(crate) fn new(now: Instant, least: u64, start: u64, most: u64) -> Option<Self> {
        // Its clock starts well past zero, so what's before `now` has a time.
        let origin = now.checked_sub(REMEMBERED)?;
        let now_us = now.duration_since(origin).as_micros() as i64;
        // SAFETY: plain numbers; the answer is checked.
        let inner = NonNull::new(unsafe {
            yapfast_bandwidth_new(now_us, least as i64, start as i64, most as i64)
        })?;
        Some(Self {
            inner,
            origin,
            sent: VecDeque::new(),
            last: None,
            spoken: None,
            in_flight: 0,
            ticked: now,
            counted: (0, 0, now),
            round_trip: None,
            shortest: None,
            heard: None,
            hiccup: None,
            own: None,
            asked: 0,
        })
    }

    fn us(&self, at: Instant) -> i64 {
        at.saturating_duration_since(self.origin).as_micros() as i64
    }

    /// The bit/s to send at.
    pub(crate) fn target(&self) -> u64 {
        // SAFETY: `inner` lives as long as this does.
        unsafe { yapfast_bandwidth_target(self.inner.as_ptr()) }.max(0) as u64
    }

    /// Keeps the target within these bit/s from now on.
    pub(crate) fn bounds(&mut self, now: Instant, least: u64, most: u64) {
        let now_us = self.us(now);
        // SAFETY: as above.
        unsafe { yapfast_bandwidth_bounds(self.inner.as_ptr(), now_us, least as i64, most as i64) };
    }

    /// Lets it look at the time, no more often than it cares to.
    pub(crate) fn tick(&mut self, now: Instant) {
        if now.duration_since(self.ticked) >= TICK {
            self.ticked = now;
            let now_us = self.us(now);
            // SAFETY: as above.
            unsafe { yapfast_bandwidth_tick(self.inner.as_ptr(), now_us) };
        }
    }

    /// The next burst it asks for, if it does.
    pub(crate) fn burst(&mut self) -> Option<Burst> {
        if let Some(own) = self.own.take() {
            return Some(own);
        }
        let mut burst = Burst::default();
        // SAFETY: as above, and the place written to outlives the call.
        let asked = unsafe { yapfast_bandwidth_burst(self.inner.as_ptr(), &mut burst) };
        (asked != 0).then_some(burst)
    }

    /// A packet of `bytes` numbered `sequence` in extension 5 went out, as
    /// `part` of a burst.
    pub(crate) fn sent(
        &mut self,
        now: Instant,
        sequence: u16,
        bytes: usize,
        part: Option<Part>,
    ) {
        // Well clear of zero, so the one before the first has a number too.
        let near = self.last.map_or(1 << 32, |last| last + 1);
        let number = unwrap(sequence, near);
        self.last = Some(number);
        let (at_us, bytes) = (self.us(now), (bytes + HEADERS) as i32);
        self.in_flight += i64::from(bytes);
        let old = at_us - REMEMBERED.as_micros() as i64;
        while self.sent.front().is_some_and(|sent| sent.at_us < old) {
            let gone = self.sent.pop_front().expect("there's one");
            if self.spoken.is_none_or(|spoken| gone.number > spoken) {
                self.in_flight -= i64::from(gone.bytes);
            }
        }
        let sent = Sent {
            number,
            at_us,
            in_flight: self.in_flight,
            bytes,
            part,
            lost: false,
            came: false,
        };
        let one = sent.outcome(-1, false);
        self.sent.push_back(sent);
        // SAFETY: as above; what's told of the packet outlives the call.
        unsafe { yapfast_bandwidth_sent(self.inner.as_ptr(), &one) };
    }

    /// The server's word of when packets reached it.
    pub(crate) fn feedback(&mut self, now: Instant, feedback: &Feedback) {
        let Some(last) = self.last else { return };
        let now_us = self.us(now);
        let mut outcomes = Vec::with_capacity(feedback.packets.len());
        let mut trip = None;
        for &(sequence, arrived) in &feedback.packets {
            let number = unwrap(sequence, last);
            let Some(at) = self
                .sent
                .front()
                .and_then(|first| usize::try_from(number - first.number).ok())
                .filter(|&at| at < self.sent.len())
            else {
                continue;
            };
            // Numbers go up by one, but for one that never left.
            let at = match self.sent[at].number.cmp(&number) {
                std::cmp::Ordering::Equal => at,
                _ => match self.sent.binary_search_by_key(&number, |sent| sent.number) {
                    Ok(at) => at,
                    Err(_) => continue,
                },
            };
            if self.spoken.is_none_or(|spoken| number > spoken) {
                // Everything up to it is spoken of, one way or the other.
                let before = self.spoken;
                self.spoken = Some(number);
                let mut from = at + 1;
                while from > 0 {
                    from -= 1;
                    let sent = &self.sent[from];
                    if before.is_some_and(|before| sent.number <= before) {
                        break;
                    }
                    self.in_flight -= i64::from(sent.bytes);
                }
            }
            let sent = &mut self.sent[at];
            if sent.came {
                continue;
            }
            let news = match arrived {
                Some(_) => {
                    sent.came = true;
                    trip = Some(now_us - sent.at_us);
                    sent.lost
                }
                None => !std::mem::replace(&mut sent.lost, true),
            };
            match (arrived, news) {
                (Some(_), recovered) => {
                    self.counted.1 += 1;
                    if recovered {
                        self.counted.0 = self.counted.0.saturating_sub(1);
                    }
                }
                (None, true) => self.counted.0 += 1,
                (None, false) => {}
            }
            let arrived_us = arrived.map_or(-1, |at| (at + FROM_ZERO).max(0));
            outcomes.push(sent.outcome(arrived_us, news));
        }
        self.heard = Some(now);
        if let Some(trip) = trip {
            let trip = Duration::from_micros(trip.max(0) as u64);
            self.shortest = Some(self.shortest.map_or(trip, |shortest| shortest.min(trip)));
            self.round_trip = Some(match self.round_trip {
                Some(smooth) => (smooth * 7 + trip) / 8,
                None => trip,
            });
        }
        if outcomes.is_empty() {
            return;
        }
        let trip_us = self.round_trip.map_or(0, |trip| trip.as_micros() as i64);
        let before = self.target();
        // SAFETY: as above; the outcomes outlive the call, which copies them.
        unsafe {
            yapfast_bandwidth_feedback(
                self.inner.as_ptr(),
                now_us,
                outcomes.as_ptr(),
                outcomes.len(),
                self.in_flight.max(0),
                trip_us,
            );
        }
        let (lost, received, since) = self.counted;
        if now.duration_since(since) >= LOSS_EVERY && lost + received > 0 {
            self.counted = (0, 0, now);
            let since_us = self.us(since);
            // SAFETY: as above.
            unsafe {
                yapfast_bandwidth_loss(self.inner.as_ptr(), since_us, now_us, lost, received);
            }
        }
        self.tick(now);
        let arrived: Vec<(i64, i32)> = outcomes
            .iter()
            .filter(|one| one.arrived_us >= 0)
            .map(|one| (one.arrived_us, one.bytes))
            .collect();
        self.judge(now, before, Hiccup::fastest(&arrived));
    }

    /// After the target fell from `before`, or some time since: whether the
    /// line brought what waited faster than one that's full would, so the
    /// rate it had is worth another try.
    fn judge(&mut self, now: Instant, before: u64, fastest: u64) {
        if self.target() < before * 95 / 100 {
            // One fall after another counts from the first.
            let before = self.hiccup.as_ref().map_or(before, |hiccup| hiccup.before.max(before));
            self.hiccup = Some(Hiccup {
                at: now,
                before,
                fastest,
            });
            return;
        }
        let Some(hiccup) = &mut self.hiccup else {
            return;
        };
        hiccup.fastest = hiccup.fastest.max(fastest);
        let since = now.duration_since(hiccup.at);
        if since < Hiccup::SETTLES {
            return;
        }
        let (before, room) = (hiccup.before, hiccup.fastest > hiccup.before * 3 / 2);
        let clear = self.behind(now).is_some_and(|behind| behind.is_zero());
        if room && clear {
            self.hiccup = None;
            self.asked += 1;
            let bps = before * 11 / 10;
            self.own = Some(Burst {
                // Past any number libwebrtc gives its own.
                id: 1_000_000 + self.asked,
                packets: 5,
                bytes: (bps * 15 / 1000 / 8) as i32,
                bps: bps as i64,
            });
        } else if since > Hiccup::PASSES {
            self.hiccup = None;
        }
    }

    /// How long ago the oldest packet left that the server hasn't spoken of,
    /// past what its word takes to come on a path with nothing waiting on it.
    /// None once its word stops coming, which says nothing about the path.
    pub(crate) fn behind(&self, now: Instant) -> Option<Duration> {
        let heard = self.heard?;
        if now.duration_since(heard) > SILENT {
            return None;
        }
        let spoken = self.spoken?;
        let first = self.sent.partition_point(|sent| sent.number <= spoken);
        let age = self.us(now) - self.sent.get(first)?.at_us;
        let usual = self.shortest.unwrap_or_default() + SPOKEN_EVERY;
        Some(Duration::from_micros(age.max(0) as u64).saturating_sub(usual))
    }

    /// The round trip a receiver report measured.
    pub(crate) fn round_trip(&mut self, now: Instant, trip: Duration) {
        let now_us = self.us(now);
        // SAFETY: as above.
        unsafe {
            yapfast_bandwidth_round_trip(self.inner.as_ptr(), now_us, trip.as_micros() as i64);
        }
    }
}
