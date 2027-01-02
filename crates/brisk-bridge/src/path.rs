//! How long the way to the viewer is: the round trip of a packet that met no queue. A frame takes
//! that long to be acknowledged even on a perfect link, so the pacer allows for it
//! ([`Path::frames`]) before it calls the viewer behind.
//!
//! A shorter round trip is always the truth, so it counts at once. A longer one is either a longer
//! path or a queue, and a queue must not raise the limit, or it would feed itself. So [`Path`]
//! checks: after a give-up it holds all frames back until the packets sent before are through. The
//! next ones meet an empty link, and their round trip is the path's.
//!
//! The times come from QUIC's packets ([`Meter`]), because frames that were given up are never
//! acknowledged. Sans-io but for the [`Meter`].

use std::any::Any;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use quinn::congestion::{Controller, ControllerFactory, ControllerMetrics, Cubic, CubicConfig};
use quinn_proto::RttEstimator;

const MS: u64 = 1_000_000;
const SEC: u64 = 1_000 * MS;
/// The longest path allowed for. With half as much again on top, 120 fps has some 75 frames in
/// flight, and the browser's 100 open streams still have room for the spare ones.
const MAX_RTT_NS: u64 = 400 * MS;
/// A check that takes longer than this has failed (the link is dead).
const CHECK_NS: u64 = SEC;
/// At most one check per this: on a link that is too slow each one costs a short stop.
const CHECK_EVERY_NS: u64 = 2 * SEC;

/// Only packets with video in them are this big; sound and keep-alives are not.
const VIDEO_BYTES: u64 = 1200;

/// What the acknowledgements since the last look said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Heard {
    /// The shortest round trip of a packet, in ns.
    pub rtt: u64,
    /// When the newest acknowledged packet was sent.
    pub newest: u64,
    /// Some of it was video.
    pub video: bool,
}

/// The path to one viewer.
pub struct Path {
    frame_ns: u64,
    rtt: u64,
    /// The last round trip heard, queues and all.
    last: u64,
    /// The pacer gave up then, and nothing is sent until a packet sent since is acknowledged.
    check: Option<u64>,
    last_check: Option<u64>,
}

impl Path {
    /// A path with round trip `rtt` (ns) for a stream of `fps` frames a second.
    pub fn new(fps: u16, rtt: u64) -> Self {
        Self {
            frame_ns: SEC / u64::from(fps.max(1)),
            rtt,
            last: rtt,
            check: None,
            last_check: None,
        }
    }

    /// Frames on their way without any being late. Half a round trip on top is for the jitter of
    /// long paths and for browsers that hold an acknowledgement back. A path much shorter than a
    /// frame gets none.
    pub fn frames(&self) -> usize {
        self.frames_in(self.rtt)
    }

    fn frames_in(&self, rtt: u64) -> usize {
        (rtt.min(MAX_RTT_NS) * 3 / 2 / self.frame_ns) as usize
    }

    /// Packets were acknowledged.
    pub fn heard(&mut self, h: Heard) {
        self.last = h.rtt;
        self.rtt = self.rtt.min(h.rtt);
        if self.check.is_some_and(|t| h.newest > t) {
            self.check = None;
            // May still hold some of the queue; the first packet from here on will not.
            self.rtt = h.rtt;
        }
    }

    /// The pacer gave up at `now`. Starts a check if the path seems to have got longer.
    pub fn on_give_up(&mut self, now: u64) {
        let due = self
            .last_check
            .is_none_or(|t| now.saturating_sub(t) >= CHECK_EVERY_NS);
        if due && self.frames_in(self.last) > self.frames() {
            (self.check, self.last_check) = (Some(now), Some(now));
        }
    }

    /// A check is running: send nothing.
    pub fn checking(&mut self, now: u64) -> bool {
        if (self.check).is_some_and(|t| now.saturating_sub(t) > CHECK_NS) {
            self.check = None;
        }
        self.check.is_some()
    }
}

/// QUIC's usual congestion control, which also keeps the round trip of single packets. quinn itself
/// only tells the shortest one ever and a smoothed one.
#[derive(Clone)]
pub struct Meter {
    cubic: Box<Cubic>,
    /// The shortest round trip, the newest sending time and whether there was video, since the last
    /// [`Meter::take`].
    heard: Arc<Mutex<Option<(u64, Instant, bool)>>>,
}

impl Meter {
    /// What `conn` heard since the last call; `None`: nothing. `now` is the time in ns.
    pub fn take(conn: &quinn::Connection, now: u64) -> Option<Heard> {
        let m = conn
            .congestion_state()
            .into_any()
            .downcast::<Meter>()
            .ok()?;
        let (rtt, newest, video) = m.heard.lock().expect("no panic under the lock").take()?;
        Some(Heard {
            rtt,
            newest: now.saturating_sub(newest.elapsed().as_nanos() as u64),
            video,
        })
    }
}

/// Makes a [`Meter`] for each connection.
pub struct MeterFactory;

impl ControllerFactory for MeterFactory {
    fn build(self: Arc<Self>, now: Instant, mtu: u16) -> Box<dyn Controller> {
        Box::new(Meter {
            cubic: Box::new(Cubic::new(Arc::new(CubicConfig::default()), now, mtu)),
            heard: Arc::default(),
        })
    }
}

impl Controller for Meter {
    fn on_sent(&mut self, now: Instant, bytes: u64, last: u64) {
        self.cubic.on_sent(now, bytes, last);
    }

    fn on_ack(&mut self, now: Instant, sent: Instant, bytes: u64, limited: bool, r: &RttEstimator) {
        let rtt = now.saturating_duration_since(sent).as_nanos() as u64;
        let mut h = self.heard.lock().expect("no panic under the lock");
        let (fast, new, video) = h.unwrap_or((rtt, sent, false));
        *h = Some((fast.min(rtt), new.max(sent), video || bytes >= VIDEO_BYTES));
        drop(h);
        self.cubic.on_ack(now, sent, bytes, limited, r);
    }

    fn on_end_acks(&mut self, now: Instant, in_flight: u64, limited: bool, largest: Option<u64>) {
        self.cubic.on_end_acks(now, in_flight, limited, largest);
    }

    fn on_congestion_event(&mut self, now: Instant, sent: Instant, persistent: bool, lost: u64) {
        self.cubic.on_congestion_event(now, sent, persistent, lost);
    }

    fn on_mtu_update(&mut self, mtu: u16) {
        self.cubic.on_mtu_update(mtu);
    }

    fn window(&self) -> u64 {
        self.cubic.window()
    }

    fn metrics(&self) -> ControllerMetrics {
        self.cubic.metrics()
    }

    fn clone_box(&self) -> Box<dyn Controller> {
        Box::new(self.clone())
    }

    fn initial_window(&self) -> u64 {
        self.cubic.initial_window()
    }

    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}
