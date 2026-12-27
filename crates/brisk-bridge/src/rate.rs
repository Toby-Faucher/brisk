//! Automatic bitrate: which share of the stream's full bitrate the link can carry right now.
//! Sans-io, like the pacer: [`session::forward`](crate::session::forward) feeds it frame
//! acknowledgements and asks [`RateControl::tick`] at every frame.
//!
//! The signal is a *standing queue*. Each frame has a delivery time, from written to fully
//! acknowledged. When even the fastest of the last few frames took much longer than the link's
//! best time, frames are queueing somewhere and the stream is too big for the link. Jitter and
//! random loss make some frames late, never all of them, so they do not count. Loss that really
//! costs throughput shows up here too, because QUIC then holds frames back.
//!
//! The bitrate moves on a ladder of [`RUNGS`] steps, each 3/4 of the one above. Down is at once
//! and as far as the measured rate asks. Up is one step after a quiet time, and that time doubles
//! whenever a step up did not hold and halves when it did.

use std::collections::VecDeque;

/// Steps on the ladder; step 0 is the full bitrate, the last one a tenth of it.
pub const RUNGS: u8 = 9;

const MS: u64 = 1_000_000;
const SEC: u64 = 1_000 * MS;
/// A frame this much later than the link's best delivery time was queueing. The link's usual
/// lateness (its jitter) comes on top, up to as much again.
const LATE_NS: u64 = 25 * MS;
/// The usual lateness is averaged over about this many frames.
const USUAL_FRAMES: u64 = 128;
/// Go down to this share of what the link was measured to carry: the queue has to drain too.
const HEADROOM: f64 = 0.75;
/// Frames that arrive at this share of the pace they were sent at are not queueing up further.
const KEEPS_PACE: f64 = 0.9;
/// Frames in flight beyond the pacer's own limit. Giving up costs a key frame and a visible stop,
/// so a queue gets this much longer for the lower bitrate to arrive. Unused on a good link.
const PATIENCE: usize = 2;
/// The fastest frame of this last stretch must be late for a standing queue.
const WINDOW_NS: u64 = 100 * MS;
/// Acknowledged frames needed in that stretch before it says anything.
const MIN_FRAMES: usize = 3;
/// After a change, frames sent before this has passed say nothing about the new bitrate.
const SETTLE_NS: u64 = 300 * MS;
/// Two give-ups of the pacer within this, or with nothing delivered between them, count as
/// congestion; a single one is a Wi-Fi hiccup.
const BLIP_NS: u64 = SEC;
/// A queue is gone this long after the bitrate went below what the link carries.
const DRAIN_NS: u64 = 2 * SEC;
/// Quiet time before a step up, and the most it grows to.
const CLIMB_NS: u64 = 5 * SEC;
const CLIMB_MAX_NS: u64 = 120 * SEC;
/// Quiet time before a step up that the measured delivery times say will not fit.
const NO_ROOM_NS: u64 = 30 * SEC;
/// A step down within this after a step up means the step up did not hold.
const HELD_NS: u64 = 30 * SEC;
/// The best delivery time is the minimum over the last one to two of these, so a path that got
/// longer (a relay, another network) stops looking like a queue.
const BASE_NS: u64 = 10 * SEC;
/// How long samples are kept.
const KEEP_NS: u64 = SEC;

/// Why the bitrate is what it is (the page shows it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// Nothing is wrong: the full bitrate.
    Full = 0,
    /// Frames queued up on the link.
    Slow = 1,
    /// Frames were dropped because the viewer fell behind.
    Dropped = 2,
    /// Sunshine cannot change the bitrate, so it stays at the full one.
    Fixed = 3,
}

/// The bitrate of step `rung`, in thousandths of the full one.
pub fn permille(rung: u8) -> u32 {
    (1000.0 * 0.75f64.powi(rung.into())).round() as u32
}

struct Sample {
    sent: u64,
    done: u64,
}

impl Sample {
    fn took(&self) -> u64 {
        self.done.saturating_sub(self.sent)
    }
}

/// The controller. One per stream; it outlives a viewer because the encoder does too.
pub struct RateControl {
    frame_ns: u64,
    rung: u8,
    why: Why,
    samples: VecDeque<Sample>,
    /// Best delivery time of the current and the previous [`BASE_NS`] stretch, and when the
    /// current one began.
    best: [u64; 2],
    best_since: u64,
    /// The path's round trip without any queue or frame: QUIC's, until the path gets longer.
    rtt: u64,
    /// Average lateness.
    usual: u64,
    last_give_up: Option<u64>,
    /// A frame was acknowledged since then.
    acked: bool,
    /// Two give-ups close together, not yet acted on.
    dropping: bool,
    changed: u64,
    /// A queue lowered the bitrate and has not been gone for a second since.
    queued: bool,
    /// The last sign of trouble (or change): quiet time counts from here.
    trouble: u64,
    climbed: Option<u64>,
    wait: u64,
}

impl RateControl {
    /// A controller at the full bitrate, for a stream of `fps` frames a second.
    pub fn new(fps: u16) -> Self {
        Self {
            frame_ns: SEC / u64::from(fps.max(1)),
            rung: 0,
            why: Why::Full,
            samples: VecDeque::new(),
            best: [u64::MAX; 2],
            best_since: 0,
            rtt: 0,
            usual: 0,
            last_give_up: None,
            acked: false,
            dropping: false,
            changed: 0,
            queued: false,
            trouble: 0,
            climbed: None,
            wait: CLIMB_NS,
        }
    }

    /// The step now: 0 is the full bitrate.
    pub fn rung(&self) -> u8 {
        self.rung
    }

    /// Why it is there.
    pub fn why(&self) -> Why {
        self.why
    }

    /// Another viewer: a new path with round trip `rtt` (ns), so nothing measured on the old one holds. The step stays,
    /// since the encoder still runs at it.
    pub fn new_path(&mut self, rtt: u64, now: u64) {
        self.samples.clear();
        self.best = [u64::MAX; 2];
        self.best_since = now;
        (self.rtt, self.usual) = (rtt, 0);
        self.last_give_up = None;
        self.dropping = false;
        self.trouble = now;
    }

    /// Frames to allow in flight on top of the pacer's limit: those that are only the path's
    /// length, not a queue, and [`PATIENCE`].
    pub fn path_frames(&self) -> usize {
        let path = match self.base() {
            u64::MAX => self.rtt,
            b => b,
        };
        ((path / self.frame_ns) as usize).min(12) + PATIENCE
    }

    /// The viewer acknowledged a whole frame that was written at `sent`.
    pub fn on_acked(&mut self, sent: u64, now: u64) {
        let s = Sample { sent, done: now };
        if now.saturating_sub(self.best_since) > BASE_NS {
            self.best = [u64::MAX, self.best[0]];
            self.best_since = now;
        }
        self.best[0] = self.best[0].min(s.took());
        let late = s.took() - self.base();
        self.usual = (self.usual * (USUAL_FRAMES - 1) + late) / USUAL_FRAMES;
        self.acked = true;
        self.samples.push_back(s);
    }

    /// The pacer gave up on the frames in flight.
    pub fn on_give_up(&mut self, now: u64) {
        if now < self.settled() {
            return; // the old bitrate's frames
        }
        self.dropping |= self
            .last_give_up
            .is_some_and(|t| now.saturating_sub(t) < BLIP_NS || !self.acked);
        self.last_give_up = Some(now);
        self.acked = false;
        self.trouble = now;
    }

    /// Call at every frame. `Some(permille)`: ask for this bitrate now.
    pub fn tick(&mut self, now: u64) -> Option<u32> {
        while self
            .samples
            .front()
            .is_some_and(|s| now.saturating_sub(s.done) > KEEP_NS)
        {
            self.samples.pop_front();
        }
        let mut queue = self.standing_queue(now);
        if let Some((fastest, share)) = queue {
            if share > KEEPS_PACE && self.queued {
                // Already lowered, and the queue does not grow: let it drain.
                queue = None;
                self.trouble = now;
                if now.saturating_sub(self.changed) > DRAIN_NS {
                    // It did not. The path itself got longer.
                    (self.best, self.best_since) = ([fastest, u64::MAX], now);
                    self.rtt = fastest;
                }
            } else {
                self.queued = true;
            }
        } else if now.saturating_sub(self.trouble) > BLIP_NS {
            self.queued = false;
        }
        let queue = queue.map(|q| q.1);
        if queue.is_some() {
            self.trouble = now;
        }
        if queue.is_some() || std::mem::take(&mut self.dropping) {
            self.why = if queue.is_some() {
                Why::Slow
            } else {
                Why::Dropped
            };
            return self.down(queue.or_else(|| self.pace()), now);
        }
        let wait = if self.has_room() {
            self.wait
        } else {
            self.wait.max(NO_ROOM_NS)
        };
        if self.rung == 0 || self.samples.is_empty() || now.saturating_sub(self.trouble) < wait {
            return None;
        }
        if self.climbed.replace(now).is_some() {
            self.wait = (self.wait / 2).max(CLIMB_NS); // the last step up held
        }
        self.go(self.rung - 1, now)
    }

    fn base(&self) -> u64 {
        self.best[0].min(self.best[1])
    }

    /// While a queue stands: the fastest recent frame, and the share of the frames' own pace the
    /// link delivers (1.0 or less).
    fn standing_queue(&self, now: u64) -> Option<(u64, f64)> {
        let recent = || {
            self.samples
                .iter()
                .filter(|s| now.saturating_sub(s.done) <= WINDOW_NS && s.sent >= self.settled())
        };
        let fastest = recent().map(Sample::took).min()?;
        let limit = LATE_NS + self.usual.min(LATE_NS);
        if recent().count() < MIN_FRAMES || fastest < self.base().saturating_add(limit) {
            return None;
        }
        Some((fastest, self.pace()?))
    }

    /// The share of their own pace the last frames arrived at (1.0 or less): frames written over
    /// 50 ms that took 100 ms to arrive mean the link carries half. None: too few to say.
    fn pace(&self) -> Option<f64> {
        let last = self.samples.back()?;
        let recent = || {
            (self.samples.iter()).filter(|s| {
                last.done - s.done.min(last.done) <= WINDOW_NS && s.sent >= self.settled()
            })
        };
        if recent().count() < MIN_FRAMES {
            return None;
        }
        let first = recent().next()?;
        let sent = last.sent.saturating_sub(first.sent);
        let done = last.done.saturating_sub(first.done);
        Some((sent as f64 / done.max(1) as f64).min(1.0))
    }

    /// Frames written from here on ran at the bitrate now.
    fn settled(&self) -> u64 {
        match self.changed {
            0 => 0,
            t => t + SETTLE_NS,
        }
    }

    /// Would the frames of the next step up still leave the link before the next one comes?
    fn has_room(&self) -> bool {
        // Not `base`, which holds a frame's own time on the link. Browsers may hold an
        // acknowledgement back for a quarter of a round trip, 25 ms at most.
        let base = self.rtt + (self.rtt / 4).min(LATE_NS);
        let mut over: Vec<u64> = self
            .samples
            .iter()
            .map(|s| s.took().saturating_sub(base))
            .collect();
        if over.is_empty() {
            return false;
        }
        // The lower quartile: delayed acknowledgements only ever add time.
        let i = over.len() / 4;
        let quick = *over.select_nth_unstable(i).1;
        quick * 4 / 3 < self.frame_ns * 4 / 5
    }

    fn down(&mut self, share: Option<f64>, now: u64) -> Option<u32> {
        if self.rung + 1 == RUNGS {
            return None;
        }
        // Without a measured rate, two steps: about half.
        let want = f64::from(permille(self.rung)) * share.map_or(0.6, |s| s * HEADROOM);
        let mut to = (self.rung + 1..RUNGS)
            .find(|&r| f64::from(permille(r)) <= want)
            .unwrap_or(RUNGS - 1);
        if self
            .climbed
            .take()
            .is_some_and(|t| now.saturating_sub(t) < HELD_NS)
        {
            self.wait = (self.wait * 2).min(CLIMB_MAX_NS);
            to = self.rung + 1; // the step that held
        }
        self.go(to, now)
    }

    fn go(&mut self, rung: u8, now: u64) -> Option<u32> {
        self.rung = rung;
        if rung == 0 {
            self.why = Why::Full;
        }
        (self.changed, self.trouble) = (now, now);
        self.last_give_up = None;
        Some(permille(rung))
    }
}
