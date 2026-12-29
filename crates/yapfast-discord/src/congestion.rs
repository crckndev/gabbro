//! How fast a Go Live stream sends: a sender-side controller that keeps the
//! uplink's queue short, by libwebrtc's delay-based control on the
//! transport-wide feedback Discord's stream server sends, as Discord's client
//! does ([`crate::bandwidth`]). Until the server sends any, and for one that
//! never does, it goes by the round trip and the loss from the receiver
//! reports the server sends about the video, which a queue at the sender's
//! router lengthens too, only later:
//!
//! The server passes on reports a viewer made as well as its own, about the
//! same video SSRC, so each end's count is kept apart: what the uplink carried
//! is the fastest of their rates, and a report that lags behind the count it is
//! measured from says nothing rather than saying the path carried nothing.
//!
//! It starts below the cap, raises the target a little each report while
//! the round trip stays near the lowest seen, and lowers it below what the
//! server received when the round trip climbs well over that or packets are
//! lost, then holds. It doesn't rise far past what the encoder sends, so a
//! calm picture can't take it to a rate the uplink never carried, and near
//! the rate it last backed off from it rises slowly. The cap is Discord's
//! for the stream's height, or the server's estimate (REMB) when that's
//! lower.

use std::{
    collections::VecDeque,
    fmt,
    time::{Duration, Instant},
};

pub use crate::bandwidth::{Burst, Part};
use crate::{
    bandwidth::Bandwidth,
    rtp::{Feedback, Reception},
};

/// The lowest bit/s a stream is sent at, what Discord's client gives a
/// screen.
pub const FLOOR: u64 = 500_000;
/// The most a stream starts at, below the cap for 1080p, about what
/// Discord's client trials 1080p30 at for accounts without Nitro.
const START: u64 = 2_500_000;
/// A round trip this far over the lowest is a queue building.
const QUEUING: Duration = Duration::from_millis(60);
/// For this many reports in a row.
const QUEUING_REPORTS: u32 = 2;
/// A round trip within this of the lowest leaves room to send more.
const NEAR: Duration = Duration::from_millis(25);
/// Packets lost since the last report, out of 256, past which the target
/// drops: 10%, as libwebrtc's loss-based control.
const LOSSY: u8 = 26;
/// And past which it doesn't rise: 2%.
const SOME_LOSS: u8 = 5;
/// Each drop takes the target to this share, in hundredths, of what the
/// server received.
const BACK_OFF: u64 = 85;
/// Each rise adds this share, in hundredths: about 17 s from the start to
/// 1080p's cap, with a report a second.
const RAMP: u64 = 8;
/// Near the rate it last backed off from, from this share of it in
/// hundredths, each rise adds a hundredth of that rate instead.
const NEAR_CAPACITY: u64 = 80;
/// Past this share of that rate, in hundredths, the uplink carries more than
/// it did, and the target rises by [`RAMP`] again.
const PAST_CAPACITY: u64 = 115;
/// The target doesn't rise past this share of what was sent, in hundredths.
const HEADROOM: u64 = 150;
/// What was sent is measured over this long, in slices of [`SLICE`], so it
/// follows a picture that gets busy within a report or two.
const SENDING: Duration = Duration::from_millis(500);
const SLICE: Duration = Duration::from_millis(50);
/// What the server received is measured between reports at least this far
/// apart; Discord's come about two a second.
const RECEIVING: Duration = Duration::from_millis(400);
/// A rate received past this many times the cap is a report that doesn't
/// add up, as after the sequence numbers restart.
const UNLIKELY: u64 = 4;
/// After a drop, the target doesn't rise for this long.
const HOLD: Duration = Duration::from_secs(3);
/// Packets the server hasn't spoken of this long past the usual are waiting
/// at a router.
const FULL: Duration = Duration::from_millis(120);
/// The lowest round trip is the lowest of those measured this long ago or
/// since, so a path that changes gets a new one.
const BASELINE: Duration = Duration::from_secs(60);
/// How many times the target the packets a viewer asked for again go out at,
/// in percent: libwebrtc's pacer's 2.5, as a frame's.
pub(crate) const PACE: u64 = 250;
/// The most a copy put on the wire is assumed to still be on its way: half a
/// round trip, and no more than this. A Gabbro viewer asks again every 100 ms
/// while it holds a gap, and libwebrtc's a round trip after the last ask, so
/// an answer held longer than this is one the request after it should get
/// instead.
const IN_FLIGHT: Duration = Duration::from_millis(100);

/// The bit/s a stream starts at under `cap`.
pub fn start(cap: u64) -> u64 {
    cap.clamp(FLOOR, START)
}

/// Why the target changed, for the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// The round trip stayed near the lowest.
    Ramp,
    /// The round trip climbed well over the lowest: a queue is building.
    Queuing,
    /// Receiver reports said packets were lost.
    Loss,
    /// The cap or Discord's estimate fell below the target.
    Cap,
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Ramp => "the round trip stayed short",
            Self::Queuing => "the round trip grew: the uplink is queuing",
            Self::Loss => "packets were lost",
            Self::Cap => "the cap or Discord's estimate is lower",
        })
    }
}

/// What went out in [`SLICE`] from `at`.
struct Slice {
    at: Instant,
    bytes: u64,
    packets: u64,
}

/// Where a receiver report left the server's count of the video: when it
/// came, the highest sequence number received, extended, and the packets
/// lost so far.
#[derive(Clone, Copy)]
struct Received {
    at: Instant,
    highest: u32,
    lost: u32,
}

/// The most ends whose counts of the video are kept apart: Discord's stream
/// server, and the viewers whose reports it passes on.
const REPORTERS: usize = 4;

/// One end's count of the video, the bit/s between its last two reports, and the
/// round trips it measured: the path to one end is its own, and a viewer further
/// away than the server is not a queue on the uplink.
struct Reporter {
    ssrc: u32,
    /// The report the next count is measured from, and when it came.
    counted: Received,
    /// The bit/s its reports measured, while it went on reporting.
    received: Option<u64>,
    /// Round trips this end measured within [`BASELINE`], oldest first.
    trips: VecDeque<(Instant, Duration)>,
    /// Reports from this end in a row whose round trip said a queue was
    /// building.
    queuing: u32,
}

/// How long the server's estimate speaks for the path. Its reports come as often
/// as viewers' receivers send them, so a stream somebody watches never sees it
/// lapse; one that does lapse — a viewer who left, a socket gone quiet — is not
/// news about the path now, and the cap speaks again.
const ESTIMATE_LIFE: Duration = Duration::from_secs(5);

pub struct Controller {
    target: u64,
    /// Discord's cap for the stream's height.
    cap: u64,
    /// The server's estimate (REMB), once it sent one, and when: an estimate
    /// speaks for the path as it was when its report was made, and one the
    /// server stopped repeating is not news about the path now.
    estimate: Option<(u64, Instant)>,
    /// Until when the target doesn't rise.
    held: Option<Instant>,
    /// The bit/s the server received when it last backed off, which is what
    /// the uplink carried then, until the target rises well past it.
    capacity: Option<u64>,
    /// What went out within [`SENDING`], oldest first, video and resends,
    /// and when the first packet did.
    slices: VecDeque<Slice>,
    first: Option<Instant>,
    /// Each end's count of the video, a report at a time: Discord's server and
    /// the viewers it passes on speak about the same SSRC, and one end's count
    /// isn't the next step of another's.
    reporters: Vec<Reporter>,
    /// Discord's own control, and whether the server has given it anything to
    /// go by: from then on the target is its.
    fine: Option<Bandwidth>,
    hears: bool,
    /// The limit it was told last.
    bound: u64,
}

impl Controller {
    pub fn new(cap: u64) -> Self {
        Self {
            target: start(cap),
            cap,
            estimate: None,
            held: None,
            capacity: None,
            slices: VecDeque::new(),
            first: None,
            reporters: Vec::new(),
            fine: Bandwidth::new(Instant::now(), FLOOR, start(cap), cap.max(FLOOR)),
            hears: false,
            bound: cap.max(FLOOR),
        }
    }

    /// Takes a packet of `bytes` sent `now`, video or a resend, numbered
    /// `number` for the server's feedback, as `part` of a burst.
    pub fn sent(&mut self, now: Instant, bytes: usize, number: Option<u16>, part: Option<Part>) {
        if let (Some(fine), Some(number)) = (&mut self.fine, number) {
            fine.sent(now, number, bytes, part);
            fine.tick(now);
        }
        self.forget_sent(now);
        self.first.get_or_insert(now);
        match self.slices.back_mut() {
            Some(slice) if now.duration_since(slice.at) < SLICE => {
                slice.bytes += bytes as u64;
                slice.packets += 1;
            }
            _ => self.slices.push_back(Slice {
                at: now,
                bytes: bytes as u64,
                packets: 1,
            }),
        }
    }

    fn forget_sent(&mut self, now: Instant) {
        while self
            .slices
            .front()
            .is_some_and(|slice| now.duration_since(slice.at) >= SENDING)
        {
            self.slices.pop_front();
        }
    }

    /// The bit/s sent over the last [`SENDING`], once the stream has sent
    /// for that long.
    pub fn sending(&self, now: Instant) -> Option<u64> {
        let first = self.first?;
        if now.duration_since(first) < SENDING {
            return None;
        }
        let bytes: u64 = self
            .slices
            .iter()
            .filter(|slice| now.duration_since(slice.at) < SENDING)
            .map(|slice| slice.bytes)
            .sum();
        Some(bytes * 8 * 1000 / SENDING.as_millis() as u64)
    }

    /// The bytes of the packets sent lately, on average.
    fn packet_size(&self) -> Option<u64> {
        let (bytes, packets) = self.slices.iter().fold((0, 0), |(bytes, packets), slice| {
            (bytes + slice.bytes, packets + slice.packets)
        });
        (packets > 0).then(|| bytes / packets)
    }

    /// The bit/s the reporters' counts say, the fastest of them: what the
    /// uplink carried then, whichever end of the stream measured it. Each is
    /// measured between that end's reports at least [`RECEIVING`] apart.
    pub fn received(&self) -> Option<u64> {
        self.reporters
            .iter()
            .filter_map(|reporter| reporter.received)
            .max()
    }

    /// The bit/s to send at.
    pub fn target(&self) -> u64 {
        self.target
    }

    /// How long a copy of a packet put on the wire is assumed to be on its
    /// way: half the fastest round trip a report measured, so a viewer's
    /// repeat of the request that got it is not answered again. Unknown until
    /// a report has measured one, and then nothing is held back.
    pub fn in_flight(&self) -> Option<Duration> {
        self.baseline().map(|trip| (trip / 2).min(IN_FLIGHT))
    }

    /// The lowest round trip measured lately, among the ends that reported:
    /// the fastest path a report can say is keeping up.
    pub fn baseline(&self) -> Option<Duration> {
        self.reporters
            .iter()
            .flat_map(|reporter| reporter.trips.iter().map(|&(_, trip)| trip))
            .min()
    }

    fn limit(&self, now: Instant) -> u64 {
        self.estimate
            .filter(|(_, at)| now.duration_since(*at) < ESTIMATE_LIFE)
            .map_or(self.cap, |(estimate, _)| estimate.min(self.cap))
            .max(FLOOR)
    }

    /// Tells Discord's control the limit, when it changed.
    fn bound(&mut self, now: Instant) -> u64 {
        let limit = self.limit(now);
        if limit != self.bound
            && let Some(fine) = &mut self.fine
        {
            self.bound = limit;
            fine.bounds(now, FLOOR, limit);
        }
        limit
    }

    /// Takes the server's word of when the stream's packets reached it.
    pub fn feedback(&mut self, now: Instant, feedback: &Feedback) -> Option<Reason> {
        let limit = self.bound(now);
        let fine = self.fine.as_mut()?;
        fine.feedback(now, feedback);
        self.hears = true;
        let target = fine.target().clamp(FLOOR, limit);
        let was = std::mem::replace(&mut self.target, target);
        match target.cmp(&was) {
            std::cmp::Ordering::Less => Some(Reason::Queuing),
            std::cmp::Ordering::Equal => None,
            std::cmp::Ordering::Greater => Some(Reason::Ramp),
        }
    }

    /// A burst to send, to find out whether the path carries more than was
    /// tried: at the start, so a stream has its full rate within a second, and
    /// after it slowed down. It's to be sent: the next one is another.
    pub fn burst(&mut self) -> Option<Burst> {
        self.fine.as_mut()?.burst()
    }

    /// Whether so much of the stream waits on the way that a frame more would
    /// only wait behind it, and a call's voice behind that: the stream leaves
    /// frames out until the line has caught up. A line that got slower all at
    /// once is clear again in the time it takes to carry what's on it, where
    /// sending a little less than it carries would take seconds.
    pub fn full(&self, now: Instant) -> bool {
        self.fine
            .as_ref()
            .and_then(|fine| fine.behind(now))
            .is_some_and(|behind| behind > FULL)
    }

    /// Whether the server says when packets reach it.
    pub fn hears(&self) -> bool {
        self.hears
    }

    /// Lowers the target to the limit when it's past it.
    fn clamp(&mut self, now: Instant) -> Option<Reason> {
        let limit = self.bound(now);
        (self.target > limit).then(|| {
            self.target = limit;
            Reason::Cap
        })
    }

    /// Takes a new cap, for a new frame size.
    pub fn set_cap(&mut self, cap: u64, now: Instant) -> Option<Reason> {
        self.cap = cap;
        self.clamp(now)
    }

    /// Takes the server's bandwidth estimate (REMB).
    pub fn set_estimate(&mut self, estimate: u64, now: Instant) -> Option<Reason> {
        self.estimate = Some((estimate, now));
        self.clamp(now)
    }

    /// Counts the packets the end that reported received since the report it
    /// counts from, as the highest sequence number grew less the packets lost
    /// meanwhile, at the size of those sent lately, and answers which end's slot
    /// it counted in.
    fn count_received(&mut self, now: Instant, reception: &Reception) -> usize {
        let this = Received {
            at: now,
            highest: reception.highest,
            lost: reception.lost,
        };
        let index = self.reporter(reception.reporter, this, now);
        let from = self.reporters[index].counted;
        let elapsed = now.duration_since(from.at);
        if elapsed < RECEIVING {
            return index;
        }
        // A count that hasn't moved past the one it's measured from is a report
        // that came out of order, or one relayed from another end: neither is
        // the next step of this count, and the step read as nothing would say
        // the path carried nothing.
        let step = this.highest.wrapping_sub(from.highest) as i32;
        if step < 0 {
            return index;
        }
        self.reporters[index].counted = this;
        // The count of packets lost is 24 bits, and signed: duplicates can
        // take it down.
        let lost = i64::from(((this.lost.wrapping_sub(from.lost) << 8) as i32) >> 8);
        let arrived = (i64::from(step) - lost).max(0) as u64;
        self.reporters[index].received = self
            .packet_size()
            .map(|size| arrived * size * 8 * 1000 / elapsed.as_millis() as u64)
            .filter(|&received| received <= self.cap * UNLIKELY);
        index
    }

    /// The slot for the end that reported, made for one that hasn't spoken
    /// before and taking the oldest one's when they're all in use: an end that
    /// stopped reporting isn't news about the path now.
    fn reporter(&mut self, ssrc: u32, first: Received, now: Instant) -> usize {
        if let Some(index) = self
            .reporters
            .iter()
            .position(|reporter| reporter.ssrc == ssrc)
        {
            return index;
        }
        self.reporters
            .retain(|reporter| now.duration_since(reporter.counted.at) < ESTIMATE_LIFE);
        if self.reporters.len() >= REPORTERS
            && let Some(oldest) = self
                .reporters
                .iter()
                .enumerate()
                .min_by_key(|(_, reporter)| reporter.counted.at)
                .map(|(index, _)| index)
        {
            self.reporters.swap_remove(oldest);
        }
        self.reporters.push(Reporter {
            ssrc,
            counted: first,
            received: None,
            trips: VecDeque::new(),
            queuing: 0,
        });
        self.reporters.len() - 1
    }

    /// Takes a receiver report about the video, received `now`: the round
    /// trip it measured, if it echoed a sender report this end still
    /// knows, and what it says the server received and lost.
    ///
    /// Each end's round trips are its own series, compared with its own lowest:
    /// a viewer whose path is longer than the server's is a slower path, not a
    /// queue building on this uplink, and read against the fastest end it would
    /// look like one and cut the target to the floor.
    pub fn report(
        &mut self,
        now: Instant,
        trip: Option<Duration>,
        reception: &Reception,
    ) -> Option<Reason> {
        self.forget_sent(now);
        let index = self.count_received(now, reception);
        let over = {
            let reporter = &mut self.reporters[index];
            if let Some(trip) = trip {
                reporter.trips.push_back((now, trip));
                while reporter
                    .trips
                    .front()
                    .is_some_and(|&(at, _)| now.duration_since(at) > BASELINE)
                {
                    reporter.trips.pop_front();
                }
            }
            let baseline = reporter.trips.iter().map(|&(_, trip)| trip).min();
            let over = trip.zip(baseline).map(|(trip, baseline)| trip - baseline);
            if over.is_some_and(|over| over > QUEUING) {
                reporter.queuing += 1;
            } else if trip.is_some() {
                reporter.queuing = 0;
            }
            over
        };
        if self.hears {
            // The server's own round trip, the shortest of those who report.
            let nearest = self.baseline();
            let own = self.reporters[index].trips.iter().map(|&(_, trip)| trip).min();
            if let (Some(fine), Some(trip)) = (&mut self.fine, trip)
                && own == nearest
            {
                fine.round_trip(now, trip);
            }
            return None;
        }
        let queuing = self.reporters[index].queuing;
        let fraction_lost = reception.fraction_lost;
        let drop = if fraction_lost > LOSSY {
            Some(Reason::Loss)
        } else if queuing >= QUEUING_REPORTS {
            Some(Reason::Queuing)
        } else {
            None
        };
        if let Some(reason) = drop {
            self.reporters[index].queuing = 0;
            self.held = Some(now + HOLD);
            // Below what the uplink carried, which is what the server got
            // while the queue built, however much more went out: a picture
            // that turned busy at once sends far past it.
            let carried = self
                .received()
                .or_else(|| self.sending(now))
                .map_or(self.target, |carried| carried.min(self.target));
            self.capacity = Some(carried);
            let lower = (carried * BACK_OFF / 100).max(FLOOR);
            return (lower < self.target).then(|| {
                self.target = lower;
                reason
            });
        }
        // Rising only on a round trip measured: without one, sending more
        // could fill the queue unseen.
        let held = self.held.is_some_and(|until| now < until);
        if held || fraction_lost > SOME_LOSS || !over.is_some_and(|over| over <= NEAR) {
            return None;
        }
        // Only a rate the encoder came near was tried on the uplink.
        let sending = self.sending(now)?;
        if self
            .capacity
            .is_some_and(|capacity| self.target > capacity * PAST_CAPACITY / 100)
        {
            self.capacity = None;
        }
        let step = match self.capacity {
            Some(capacity) if self.target >= capacity * NEAR_CAPACITY / 100 => capacity / 100,
            _ => self.target * RAMP / 100,
        };
        let higher = (self.target + step)
            .min(self.limit(now))
            .min(sending * HEADROOM / 100);
        (higher > self.target).then(|| {
            self.target = higher;
            Reason::Ramp
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAP: u64 = 9_000_000;
    /// The bytes of each packet the tests send.
    const PACKET: u64 = 1200;

    fn ms(milliseconds: u64) -> Duration {
        Duration::from_millis(milliseconds)
    }

    /// A stream on an uplink: what it sends, what the server gets of it,
    /// and the reports the server sends back.
    struct Uplink {
        controller: Controller,
        at: Instant,
        /// Bytes owed to the next packet, so a rate that isn't a whole
        /// number of packets a step still adds up.
        owed: u64,
        /// The server's count: the highest sequence number and packets
        /// lost so far.
        highest: u32,
        lost: u32,
    }

    impl Uplink {
        fn new(cap: u64) -> Self {
            Self {
                controller: Controller::new(cap),
                at: Instant::now(),
                owed: 0,
                highest: 0,
                lost: 0,
            }
        }

        fn target(&self) -> u64 {
            self.controller.target()
        }

        /// Sends `bits` a second for `time`, in 10 ms steps, of which the
        /// server gets `carried` a second; the rest is still queued.
        fn send(&mut self, time: Duration, bits: u64, carried: u64) {
            for _ in 0..time.as_millis() / 10 {
                self.at += ms(10);
                self.owed += bits / 800;
                while self.owed >= PACKET {
                    self.owed -= PACKET;
                    self.controller.sent(self.at, PACKET as usize, None, None);
                }
            }
            let arrived = carried * time.as_millis() as u64 / 1000 / 8 / PACKET;
            self.highest = self.highest.wrapping_add(arrived as u32);
        }

        /// The report the server sends, with `trip` and `lost` packets out
        /// of 256 lost since the last.
        fn report(&mut self, trip: Option<Duration>, lost: u8) -> Option<Reason> {
            let reception = Reception {
                fraction_lost: lost,
                highest: self.highest,
                lost: self.lost,
                ..Reception::default()
            };
            self.controller.report(self.at, trip, &reception)
        }

        /// Seconds of sending `bits` a second, all carried, each followed
        /// by a report with `trip` and `lost`.
        fn seconds(
            &mut self,
            count: usize,
            bits: u64,
            trip: Option<Duration>,
            lost: u8,
        ) -> Vec<Option<Reason>> {
            (0..count)
                .map(|_| {
                    self.send(Duration::from_secs(1), bits, bits);
                    self.report(trip, lost)
                })
                .collect()
        }

        /// Seconds of sending at the target, as a busy picture does.
        fn busy(&mut self, count: usize, trip: Option<Duration>, lost: u8) -> Vec<Option<Reason>> {
            (0..count)
                .map(|_| {
                    let target = self.target();
                    self.seconds(1, target, trip, lost)[0]
                })
                .collect()
        }
    }

    /// Whether `rate` is within a hundredth of `wanted`, as packets of
    /// [`PACKET`] measure it.
    fn near(rate: u64, wanted: u64) -> bool {
        rate.abs_diff(wanted) <= wanted / 100
    }

    #[test]
    fn starts_below_the_cap() {
        assert_eq!(Controller::new(CAP).target(), 2_500_000);
        assert_eq!(Controller::new(3_500_000).target(), 2_500_000);
        assert_eq!(
            Controller::new(1_000_000).target(),
            1_000_000,
            "never past it"
        );
        assert_eq!(Controller::new(100_000).target(), FLOOR);
    }

    #[test]
    fn ramps_up_to_the_cap_while_the_round_trip_stays_short() {
        let mut uplink = Uplink::new(CAP);
        let said = uplink.busy(3, Some(ms(40)), 0);
        assert!(
            said.iter().all(|&said| said == Some(Reason::Ramp)),
            "{said:?}"
        );
        assert_eq!(
            uplink.target(),
            2_500_000 * 108 / 100 * 108 / 100 * 108 / 100
        );
        uplink.busy(30, Some(ms(50)), 0);
        assert_eq!(uplink.target(), CAP, "within NEAR of the lowest");
        assert_eq!(uplink.controller.baseline(), Some(ms(40)));
    }

    #[test]
    fn does_not_ramp_without_a_round_trip() {
        let mut uplink = Uplink::new(CAP);
        let said = uplink.busy(10, None, 0);
        assert!(said.iter().all(Option::is_none));
        assert_eq!(uplink.target(), 2_500_000);
    }

    #[test]
    fn backs_off_when_the_round_trip_stays_up() {
        let mut uplink = Uplink::new(CAP);
        uplink.busy(20, Some(ms(50)), 0);
        let before = uplink.target();
        // Between NEAR and QUEUING: holds.
        assert_eq!(uplink.busy(2, Some(ms(90)), 0), [None, None]);
        assert_eq!(uplink.target(), before);
        // One report over: may be a keyframe; two in a row is a queue.
        assert_eq!(
            uplink.busy(2, Some(ms(300)), 0),
            [None, Some(Reason::Queuing)]
        );
        assert!(
            near(uplink.target(), before * 85 / 100),
            "{}",
            uplink.target()
        );
        // Held a while, even with the round trip short again.
        assert_eq!(uplink.busy(2, Some(ms(50)), 0), [None, None]);
        assert_eq!(uplink.busy(1, Some(ms(50)), 0), [Some(Reason::Ramp)]);
    }

    #[test]
    fn a_lone_slow_report_does_not_back_off() {
        let mut uplink = Uplink::new(CAP);
        uplink.busy(2, Some(ms(50)), 0);
        let said = [
            uplink.busy(1, Some(ms(300)), 0),
            uplink.busy(1, Some(ms(50)), 0),
            uplink.busy(1, Some(ms(300)), 0),
        ];
        assert!(!said.concat().contains(&Some(Reason::Queuing)), "{said:?}");
    }

    #[test]
    fn backs_off_on_loss_and_holds_on_a_little() {
        let mut uplink = Uplink::new(CAP);
        uplink.busy(5, Some(ms(50)), 0);
        let before = uplink.target();
        assert_eq!(uplink.busy(1, Some(ms(50)), 10), [None], "4%: holds");
        assert_eq!(uplink.target(), before);
        assert_eq!(uplink.busy(1, Some(ms(50)), 40), [Some(Reason::Loss)]);
        assert!(
            near(uplink.target(), before * 85 / 100),
            "{}",
            uplink.target()
        );
        assert_eq!(
            uplink.busy(1, None, 40),
            [Some(Reason::Loss)],
            "without a round trip too"
        );
    }

    #[test]
    fn never_goes_below_the_floor() {
        let mut uplink = Uplink::new(CAP);
        let said = uplink.busy(40, None, 255);
        assert_eq!(uplink.target(), FLOOR);
        assert_eq!(said.last(), Some(&None), "nothing left to drop");
    }

    #[test]
    fn an_estimate_that_stops_coming_stops_being_the_ceiling() {
        let mut uplink = Uplink::new(CAP);
        assert_eq!(
            uplink.controller.set_estimate(2_000_000, uplink.at),
            Some(Reason::Cap)
        );
        assert_eq!(uplink.target(), 2_000_000);
        // Ten seconds without a new report: the estimate described the path as it
        // was, not as it is, so it stops being the ceiling and the cap speaks.
        uplink.busy(10, Some(ms(50)), 0);
        assert!(
            uplink.target() > 2_000_000,
            "the lapsed estimate still clamped the rate"
        );
    }

    #[test]
    fn follows_the_cap_and_discords_estimate() {
        let mut uplink = Uplink::new(CAP);
        assert_eq!(
            uplink.controller.set_estimate(2_000_000, uplink.at),
            Some(Reason::Cap)
        );
        assert_eq!(uplink.target(), 2_000_000);
        // Inside the estimate's life, which is what a server that keeps reporting
        // holds: the rate can't pass it.
        uplink.busy(1, Some(ms(50)), 0);
        assert_eq!(uplink.target(), 2_000_000, "never past the estimate");
        assert_eq!(
            uplink.controller.set_estimate(100_000, uplink.at),
            Some(Reason::Cap)
        );
        assert_eq!(uplink.target(), FLOOR, "nor below the floor");
        assert_eq!(uplink.controller.set_estimate(20_000_000, uplink.at), None);
        uplink.busy(40, Some(ms(50)), 0);
        assert_eq!(
            uplink.target(),
            CAP,
            "an estimate past the cap leaves the cap"
        );
        assert_eq!(
            uplink.controller.set_cap(3_500_000, uplink.at),
            Some(Reason::Cap)
        );
        assert_eq!(uplink.target(), 3_500_000);
    }

    #[test]
    fn does_not_rise_far_past_what_is_sent() {
        let mut uplink = Uplink::new(CAP);
        // A calm picture: the encoder sends a fifth of the target.
        uplink.seconds(30, 500_000, Some(ms(40)), 0);
        let sending = uplink.controller.sending(uplink.at).unwrap();
        assert!(near(sending, 500_000), "{sending}");
        assert_eq!(uplink.target(), 2_500_000, "never lowered by it either");
        // Busy again, it rises as the encoder follows.
        uplink.busy(3, Some(ms(40)), 0);
        assert_eq!(
            uplink.target(),
            2_500_000 * 108 / 100 * 108 / 100 * 108 / 100
        );
    }

    #[test]
    fn does_not_rise_without_knowing_what_was_sent() {
        let mut uplink = Uplink::new(CAP);
        assert_eq!(uplink.report(Some(ms(40)), 0), None);
        assert_eq!(uplink.target(), 2_500_000);
    }

    #[test]
    fn follows_what_is_sent_within_half_a_second() {
        let mut uplink = Uplink::new(CAP);
        uplink.send(Duration::from_secs(3), 1_000_000, 1_000_000);
        uplink.send(ms(500), 6_000_000, 6_000_000);
        let sending = uplink.controller.sending(uplink.at).unwrap();
        assert!(near(sending, 6_000_000), "{sending}");
        // And a stream that stopped sending has sent nothing.
        uplink.send(ms(500), 0, 0);
        assert_eq!(uplink.controller.sending(uplink.at), Some(0));
    }

    #[test]
    fn backs_off_below_what_was_received() {
        let mut uplink = Uplink::new(CAP);
        uplink.busy(20, Some(ms(40)), 0);
        assert_eq!(uplink.target(), CAP);
        // The encoder sent 4 Mbit/s of the 9 it may; the uplink didn't carry it.
        uplink.seconds(1, 4_000_000, None, 40);
        assert!(
            near(uplink.target(), 4_000_000 * 85 / 100),
            "{}",
            uplink.target()
        );
    }

    /// A calm picture, then a busy one at once, on an uplink that carries
    /// less than when the target was reached: one back-off takes it below
    /// what the uplink carries, however far past it the jump sent.
    #[test]
    fn backs_off_to_what_the_uplink_carried_after_a_jump() {
        let mut uplink = Uplink::new(CAP);
        uplink.busy(20, Some(ms(40)), 0);
        assert_eq!(uplink.target(), CAP);
        uplink.seconds(20, 1_000_000, Some(ms(40)), 0);
        assert_eq!(uplink.target(), CAP, "a calm picture leaves the target");
        // The uplink now carries 5 Mbit/s; the picture turns busy and sends 9.
        let mut said = vec![];
        for trip in [200, 400] {
            uplink.send(ms(500), CAP, 5_000_000);
            said.push(uplink.report(Some(ms(trip)), 0));
        }
        assert_eq!(said, [None, Some(Reason::Queuing)]);
        let target = uplink.target();
        assert!(near(target, 5_000_000 * 85 / 100), "{target}");
        // It remembers what the uplink carried, and comes back to it slowly.
        uplink.busy(3, Some(ms(40)), 0);
        let after = uplink.target();
        uplink.busy(1, Some(ms(40)), 0);
        let step = uplink.target() - after;
        assert!(near(step, 50_000), "{step}");
    }

    #[test]
    fn rises_slowly_near_the_rate_it_backed_off_from() {
        let mut uplink = Uplink::new(CAP);
        uplink.busy(5, Some(ms(40)), 0);
        let capacity = uplink.target();
        uplink.busy(1, None, 40);
        assert!(near(uplink.target(), capacity * 85 / 100));
        // Held, then a hundredth of that rate a report.
        uplink.busy(3, Some(ms(40)), 0);
        let after = uplink.target();
        uplink.busy(1, Some(ms(40)), 0);
        let step = uplink.target() - after;
        assert!(near(step, capacity / 100), "{step} of {capacity}");
        // Well past it, the uplink carries more, and it rises faster again.
        let mut reached = None;
        for _ in 0..60 {
            let before = uplink.target();
            uplink.busy(1, Some(ms(40)), 0);
            if uplink.target() - before > capacity * 2 / 100 {
                reached = Some(before);
                break;
            }
        }
        let reached = reached.expect("rose faster again");
        assert!(reached > capacity * 115 / 100, "{reached} of {capacity}");
    }

    #[test]
    fn ignores_a_received_count_that_does_not_add_up() {
        let mut uplink = Uplink::new(CAP);
        uplink.busy(2, Some(ms(40)), 0);
        // The sequence numbers jumped, as when the server starts over.
        uplink.highest = uplink.highest.wrapping_add(1 << 30);
        uplink.busy(1, Some(ms(40)), 0);
        assert_eq!(uplink.controller.received(), None);
    }

    #[test]
    fn forgets_round_trips_from_long_ago() {
        let mut uplink = Uplink::new(CAP);
        uplink.busy(1, Some(ms(20)), 0);
        uplink.busy(61, Some(ms(150)), 0);
        assert_eq!(
            uplink.controller.baseline(),
            Some(ms(150)),
            "the path changed"
        );
    }

    #[test]
    fn a_resend_is_assumed_on_its_way_for_half_a_round_trip() {
        let mut uplink = Uplink::new(CAP);
        assert_eq!(uplink.controller.in_flight(), None, "nothing measured yet");
        uplink.busy(1, Some(ms(40)), 0);
        assert_eq!(uplink.controller.in_flight(), Some(ms(20)));
        // A viewer asks again every 100 ms, so no round trip holds an answer
        // back longer than the next ask.
        let mut slow = Uplink::new(CAP);
        slow.busy(1, Some(ms(600)), 0);
        assert_eq!(slow.controller.in_flight(), Some(IN_FLIGHT));
    }

    #[test]
    fn reads_each_ends_count_of_the_video_apart() {
        // The server passes on a viewer's reports about the same video, counted
        // from a point further back than its own. Read as one count, the step
        // goes backwards and the path looks like it carried nothing, which a
        // back-off then takes the target below.
        let mut controller = Controller::new(CAP);
        let mut at = Instant::now();
        let reception = |reporter: u32, highest: u32| Reception {
            reporter,
            highest,
            ..Reception::default()
        };
        for _ in 0..100 {
            at += ms(1);
            controller.sent(at, PACKET as usize, None, None);
        }
        // The server's count, a second apart, all of it received.
        assert_eq!(controller.report(at, None, &reception(0, 0)), None);
        at += ms(1000);
        controller.sent(at, PACKET as usize, None, None);
        controller.report(at, None, &reception(0, 1000));
        let received = controller
            .received()
            .expect("a rate from the server's count");
        assert!(received > 0, "{received}");
        // A viewer's report, relayed in between about the same video.
        at += ms(500);
        controller.sent(at, PACKET as usize, None, None);
        controller.report(at, None, &reception(7, 40));
        assert_eq!(
            controller.received(),
            Some(received),
            "a count from further back took the rate to nothing"
        );
        // And a report about the count it measures from, out of order.
        at += ms(500);
        controller.report(at, None, &reception(0, 900));
        assert_eq!(controller.received(), Some(received));
    }

    /// A viewer's round trip is its own path, not a queue on this uplink. Read
    /// against the fastest end's, a steady 100 ms viewer beside a 30 ms server
    /// looks like a queue building on every report and cuts the target to the
    /// floor for as long as it watches.
    #[test]
    fn a_viewers_slower_round_trip_is_not_a_queue() {
        let mut controller = Controller::new(CAP);
        let mut at = Instant::now();
        for second in 0..10 {
            for _ in 0..100 {
                at += ms(10);
                controller.sent(at, PACKET as usize, None, None);
            }
            // The server's own report, then one a viewer made that the server
            // passed on, at the paths each of them has: a viewer's report that
            // comes twice with the server's between other reports is the shape
            // that read as two queues in a row.
            let mut reported = |at: &mut Instant, reporter: u32, trip: Duration| {
                *at += ms(250);
                let reception = Reception {
                    reporter,
                    fraction_lost: 0,
                    ..Reception::default()
                };
                controller.report(*at, Some(trip), &reception)
            };
            for (reporter, trip, which) in [
                (1, ms(30), "the server's"),
                (2, ms(100), "the viewer's first"),
                (2, ms(100), "the viewer's second"),
            ] {
                let said = reported(&mut at, reporter, trip);
                assert!(
                    !matches!(said, Some(Reason::Queuing | Reason::Loss)),
                    "second {second}, {which}: {said:?}"
                );
            }
        }
        assert!(
            controller.target() >= start(CAP),
            "the viewer's longer path cut the target: {}",
            controller.target()
        );
    }

    /// A sender's way out to Discord's server: a router that sends `carries`
    /// bit/s, or as much as said for each millisecond, and holds what waits.
    struct Line<'a> {
        carries: &'a dyn Fn(u64) -> u64,
        /// The way there, and as much back.
        away: Duration,
        /// When the router is done with what it has.
        free: Duration,
    }

    impl Line<'_> {
        /// Takes `bytes` at `at`, and gives when the last of them is out: as
        /// fast as the line is in each millisecond, not at all in some.
        fn carry(&mut self, at: Duration, bytes: u64) -> Duration {
            let mut now = self.free.max(at).as_micros() as u64;
            // Bits in millionths, as a rate a second takes them a microsecond.
            let mut left = (bytes + 28) * 8 * 1_000_000;
            loop {
                let rate = (self.carries)(now / 1000);
                let slice = 1000 - now % 1000;
                if rate * slice >= left {
                    now += left.div_ceil(rate.max(1));
                    break;
                }
                left -= rate * slice;
                now += slice;
            }
            self.free = Duration::from_micros(now);
            self.free
        }
    }

    /// What a stream did to its line.
    struct Shared {
        /// How long a packet arriving at each 10 ms would wait at the router:
        /// what's added to every ping, and to a call's voice.
        waits: Vec<f64>,
        /// The bit/s that got through, over the second half.
        carried: f64,
        target: u64,
        /// The frames left out while the line was full.
        left_out: u32,
        /// When it first had nearly all it may take.
        full_after: Option<Duration>,
    }

    impl Shared {
        /// The wait only one of `of` times is longer than.
        fn longest(&self, of: usize) -> f64 {
            let mut waits = self.waits.clone();
            waits.sort_by(f64::total_cmp);
            waits[waits.len() - 1 - waits.len() / of]
        }
    }

    /// Shares a busy 60 fps picture over `line` for `seconds`, with the
    /// server's feedback on when each packet came, or with its receiver
    /// reports alone.
    fn share(line: &mut Line, seconds: u64, feedback: bool) -> Shared {
        let start = Instant::now();
        let mut controller = Controller::new(CAP);
        let mut packetizer = 0u16;
        let (mut waits, mut through) = (vec![], 0u64);
        // Packets on the way: when each arrives, by its number.
        let mut coming: VecDeque<(Duration, u16)> = VecDeque::new();
        let mut heard: Vec<(u16, Duration)> = vec![];
        let mut unsaid = 0u16;
        // What's on its way back: feedback, and reports with their round trip.
        let mut back: VecDeque<(Duration, Option<Feedback>, Duration)> = VecDeque::new();
        let (mut highest, mut pending) = (0u32, VecDeque::<(Duration, u64)>::new());
        let mut left_out = 0;
        let mut bursts: VecDeque<(Duration, Part)> = VecDeque::new();
        let mut full_after = None;
        for ms_now in 0..seconds * 1000 {
            let now = ms(ms_now);
            // A frame every 16.7 ms, some of them half again as large, paced
            // as the stream's are.
            let due = ms_now % 50 == 0 || ms_now % 50 == 17 || ms_now % 50 == 33;
            if due && feedback && controller.full(start + now) {
                left_out += 1;
            } else if due {
                let frame = ms_now / 50 * 3 + ms_now % 50 / 16;
                let mean = controller.target() / 60 / 8;
                let bytes = mean * [70, 90, 150, 80, 110, 100][frame as usize % 6] / 100;
                let count = bytes.div_ceil(PACKET).max(1);
                let rate = (controller.target() * 5 / 2).max(bytes * 8 * 30);
                for index in 0..count {
                    let after = if index < 8 { 0 } else { index * PACKET * 8 * 1_000_000 / rate };
                    pending.push_back((now + Duration::from_micros(after), PACKET.min(bytes - index * PACKET)));
                }
            }
            while pending.front().is_some_and(|&(due, _)| due <= now) {
                let (due, bytes) = pending.pop_front().unwrap();
                controller.sent(start + due, bytes as usize, feedback.then_some(packetizer), None);
                coming.push_back((line.carry(due, bytes) + line.away, packetizer));
                packetizer = packetizer.wrapping_add(1);
                if ms_now >= seconds * 500 {
                    through += bytes * 8;
                }
            }
            // The bursts asked for go out between frames, faster than those.
            while feedback
                && ms_now > 0
                && bursts.is_empty()
                && let Some(burst) = controller.burst()
            {
                let count = (burst.bytes as u64).div_ceil(PACKET).max(burst.packets as u64);
                bursts.extend((0..count).map(|index| {
                    let after = index * PACKET * 8 * 1_000_000 / burst.bps as u64;
                    let part = (burst, (index * PACKET) as i32);
                    (now + Duration::from_micros(after), part)
                }));
            }
            while bursts.front().is_some_and(|&(due, _)| due <= now) {
                let (due, part) = bursts.pop_front().unwrap();
                controller.sent(start + due, PACKET as usize, Some(packetizer), Some(part));
                coming.push_back((line.carry(due, PACKET) + line.away, packetizer));
                packetizer = packetizer.wrapping_add(1);
            }
            if controller.target() >= CAP * 9 / 10 {
                full_after.get_or_insert(now);
            }
            if ms_now % 10 == 0 {
                waits.push(line.free.saturating_sub(now).as_secs_f64() * 1000.0);
            }
            while coming.front().is_some_and(|&(at, _)| at <= now) {
                let (at, number) = coming.pop_front().unwrap();
                heard.push((number, at));
                highest += 1;
            }
            // Nine times a second, when each packet came, to 250 us.
            if ms_now % 110 == 0 && !heard.is_empty() {
                let packets = heard
                    .drain(..)
                    .map(|(number, at)| (number, Some(at.as_micros() as i64 / 250 * 250)))
                    .collect();
                let word = Feedback {
                    sender: 1,
                    media: 2,
                    count: unsaid as u8,
                    packets,
                };
                unsaid = unsaid.wrapping_add(1);
                back.push_back((now + line.away, feedback.then_some(word), Duration::ZERO));
            }
            // Twice a second, a report with the round trip as it was.
            if ms_now % 500 == 499 {
                let trip = line.away * 2 + line.free.saturating_sub(now);
                back.push_back((now + line.away, None, trip));
            }
            while back.front().is_some_and(|&(at, ..)| at <= now) {
                let (_, word, trip) = back.pop_front().unwrap();
                match word {
                    Some(word) => {
                        controller.feedback(start + now, &word);
                    }
                    None if !trip.is_zero() => {
                        let reception = Reception {
                            highest,
                            ..Reception::default()
                        };
                        controller.report(start + now, Some(trip), &reception);
                    }
                    None => {}
                }
            }
        }
        Shared {
            waits,
            carried: through as f64 / (seconds as f64 / 2.0),
            target: controller.target(),
            left_out,
            full_after,
        }
    }

    /// Lines as homes have them: how fast each second or millisecond is.
    fn lines() -> Vec<(&'static str, Box<dyn Fn(u64) -> u64>)> {
        vec![
            ("a 5 Mbit/s line", Box::new(|_| 5_000_000)),
            ("a 20 Mbit/s line", Box::new(|_| 20_000_000)),
            // Somebody else's upload takes most of it for a while.
            (
                "a 12 Mbit/s line that drops to 3",
                Box::new(|at| if (20_000..35_000).contains(&at) { 3_000_000 } else { 12_000_000 }),
            ),
            // And one that comes and goes every few seconds.
            (
                "a 10 Mbit/s line somebody else uses half of now and then",
                Box::new(|at| if at / 4_000 % 2 == 1 { 5_000_000 } else { 10_000_000 }),
            ),
            // Wi-Fi that stops for 40 to 90 ms some fifteen times a minute.
            (
                "Wi-Fi at 30 Mbit/s that stops at times",
                Box::new(|at| {
                    let (since, stop) = (at % 4_100, 40 + at / 4_100 * 17 % 50);
                    if since < stop { 0 } else { 30_000_000 }
                }),
            ),
        ]
    }

    /// With the server's feedback the router's queue stays short, where the
    /// reports alone hear of it only once a ping would.
    #[test]
    fn a_share_leaves_the_line_to_everything_else() {
        for (name, carries) in lines() {
            let run = |feedback| {
                let mut line = Line {
                    carries: &*carries,
                    away: ms(15),
                    free: Duration::ZERO,
                };
                share(&mut line, 60, feedback)
            };
            let (reports, fine) = (run(false), run(true));
            let line = |shared: &Shared| {
                format!(
                    "waits {:.0} ms one time in 20, {:.0} in 100, {:.0} at worst; {:.1} Mbit/s got through, target {:.1}, {} frames of 3600 left out, full rate after {:.1?}",
                    shared.longest(20),
                    shared.longest(100),
                    shared.longest(usize::MAX),
                    shared.carried / 1e6,
                    shared.target as f64 / 1e6,
                    shared.left_out,
                    shared.full_after,
                )
            };
            let both = format!("{name}\n  by reports:  {}\n  by feedback: {}", line(&reports), line(&fine));
            eprintln!("{both}");
            // No longer for all but a moment, short most of the time, and a line
            // that got slower all at once is clear again at once.
            for of in [20, 100] {
                assert!(fine.longest(of) <= reports.longest(of) + 10.0, "{both}");
            }
            assert!(fine.longest(20) < 80.0 && fine.longest(usize::MAX) < 800.0, "{both}");
            assert!(fine.carried > reports.carried * 0.95, "{both}");
            // A stream with room for it is sharp in a second, not in fifteen.
            if carries(0) >= 20_000_000 {
                assert!(fine.full_after.is_some_and(|after| after < ms(1_500)), "{both}");
            }
        }
    }

    /// A server whose word stops coming says nothing about the line: the
    /// stream isn't held for it.
    #[test]
    fn a_server_that_falls_silent_holds_nothing_up() {
        let mut controller = Controller::new(CAP);
        let mut at = Instant::now();
        for number in 0..100u16 {
            at += ms(5);
            controller.sent(at, PACKET as usize, Some(number), None);
        }
        assert!(!controller.full(at), "it hasn't spoken yet");
        let word = Feedback {
            sender: 1,
            media: 2,
            count: 0,
            packets: (0..100).map(|number| (number, Some(i64::from(number) * 5_000))).collect(),
        };
        controller.feedback(at + ms(20), &word);
        assert!(controller.hears());
        for number in 100..200u16 {
            at += ms(5);
            controller.sent(at, PACKET as usize, Some(number), None);
        }
        assert!(controller.full(at), "half a second without word of any");
        assert!(!controller.full(at + ms(2_000)), "it stopped speaking");
    }
}
