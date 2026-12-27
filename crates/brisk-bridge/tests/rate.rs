//! The automatic bitrate controller and the pacer against a simulated link: 60 frames a second
//! into one queue that drains at the link's speed. No clock and no network, so every run is the same.

use brisk_bridge::rate::{RUNGS, RateControl, Why, permille};
use brisk_bridge::session::Pacer;

const MS: u64 = 1_000_000;
const SEC: u64 = 1000 * MS;
const FRAME: u64 = SEC / 60;
/// Encoder start-up plus its key frame's way through Sunshine.
const APPLY: u64 = 40 * MS;

/// One link state: its speed, round trip, and what random things it does.
#[derive(Clone, Copy)]
struct Link {
    kbps: u64,
    rtt: u64,
    /// Up to this much extra time per frame, at random.
    jitter: u64,
    /// Percent of frames that need a retransmission (one more round trip plus 10 ms).
    loss: u64,
}

const GOOD: Link = Link {
    kbps: 100_000,
    rtt: 8 * MS,
    jitter: 0,
    loss: 0,
};

struct Sim {
    now: u64,
    idx: u64,
    rc: RateControl,
    pacer: Pacer,
    full_kbps: u64,
    /// Bitrate at the encoder, and changes on their way to it.
    enc: u32,
    pending: Option<(u64, u32)>,
    key: bool,
    link_free: u64,
    /// (frame, written, acknowledged)
    flight: Vec<(u64, u64, u64)>,
    rnd: u64,
    /// (time, permille) of every change.
    log: Vec<(u64, u32)>,
}

impl Sim {
    fn new(full_kbps: u64) -> Self {
        let mut rc = RateControl::new(60);
        rc.new_path(GOOD.rtt, SEC);
        Self {
            now: SEC,
            idx: 0,
            rc,
            pacer: Pacer::new(),
            full_kbps,
            enc: 1000,
            pending: None,
            key: true,
            link_free: 0,
            flight: vec![],
            rnd: 7,
            log: vec![],
        }
    }

    fn random(&mut self, n: u64) -> u64 {
        self.rnd ^= self.rnd << 13;
        self.rnd ^= self.rnd >> 7;
        self.rnd ^= self.rnd << 17;
        if n == 0 { 0 } else { self.rnd % n }
    }

    /// Runs `secs` seconds on `l`; returns the frames dropped in them.
    fn run(&mut self, secs: u64, l: Link) -> u64 {
        let before = self.pacer.stats;
        for _ in 0..secs * 60 {
            self.now += FRAME;
            self.frame(l);
        }
        let s = self.pacer.stats;
        (s.dropped - before.dropped) + (s.reset - before.reset)
    }

    fn frame(&mut self, l: Link) {
        let now = self.now;
        let (done, left) = self.flight.iter().partition(|f| f.2 <= now);
        self.flight = left;
        let mut done: Vec<_> = done;
        done.sort_by_key(|f| f.2);
        for (idx, sent, at) in done {
            self.pacer.on_done(idx, true);
            self.rc.on_acked(sent, at);
        }
        if let Some((_, p)) = self.pending.filter(|p| p.0 <= now) {
            (self.enc, self.key, self.pending) = (p, true, None);
        }
        self.pacer.set_path_frames(self.rc.path_frames());
        if let Some(p) = self.rc.tick(now) {
            self.pending = Some((now + APPLY, p));
            self.log.push((now, p));
        }
        self.idx += 1;
        let idr = std::mem::take(&mut self.key);
        let d = self.pacer.on_frame(self.idx, idr, now);
        if !d.reset.is_empty() {
            self.rc.on_give_up(now);
            self.flight.retain(|f| !d.reset.contains(&f.0));
            self.link_free = self.link_free.min(now + 10 * MS); // what QUIC already sent
        }
        self.key |= d.request_idr;
        if d.send {
            let bits = self.full_kbps * 1000 * u64::from(self.enc) / 1000 / 60;
            let bits = bits * (80 + self.random(40)) / 100 * if idr { 3 } else { 1 };
            self.link_free = self.link_free.max(now) + bits * MS / l.kbps;
            let mut ack = self.link_free + l.rtt + self.random(l.jitter);
            if self.random(100) < l.loss {
                ack += l.rtt + 10 * MS;
            }
            self.flight.push((self.idx, now, ack));
        }
    }

    fn rate_kbps(&self) -> u64 {
        self.full_kbps * u64::from(permille(self.rc.rung())) / 1000
    }
}

#[test]
fn ladder_is_three_quarters_a_step_down_to_a_tenth() {
    let all: Vec<u32> = (0..RUNGS).map(permille).collect();
    assert_eq!(all, [1000, 750, 563, 422, 316, 237, 178, 133, 100]);
}

#[test]
fn a_steady_link_never_changes_anything() {
    let mut s = Sim::new(16_000);
    assert_eq!(s.run(600, GOOD), 0);
    assert_eq!(s.log, []);
    assert_eq!((s.rc.rung(), s.rc.why()), (0, Why::Full));
}

#[test]
fn a_long_steady_path_is_not_congestion() {
    // 120 ms there and back holds 7 frames: more than the pacer's own limit of 3.
    let far = Link {
        rtt: 120 * MS,
        ..GOOD
    };
    let mut s = Sim::new(16_000);
    s.rc.new_path(far.rtt, s.now); // QUIC's handshake measured it
    assert_eq!(s.run(60, far), 0);
    assert_eq!(s.rc.rung(), 0);
}

#[test]
fn a_sudden_drop_goes_below_the_link_in_one_move() {
    let mut s = Sim::new(16_000);
    s.run(20, GOOD);
    let (cut, slow) = (s.now, Link { kbps: 8000, ..GOOD });
    s.run(3, slow);
    let (at, _) = s.log[0];
    assert!(at - cut < 250 * MS, "took {} ms", (at - cut) / MS);
    assert!(s.rate_kbps() < 8000, "{} kbps", s.rate_kbps());
    assert!(s.rate_kbps() > 3000, "too far: {} kbps", s.rate_kbps());
    assert!(s.log.len() <= 2, "{:?}", s.log);
    assert_ne!(s.rc.why(), Why::Full);
    assert_eq!(s.run(2, slow), 0, "settled: nothing dropped any more");
}

#[test]
fn a_link_that_fades_is_followed_before_frames_drop() {
    let mut s = Sim::new(16_000);
    s.run(10, GOOD);
    let mut dropped = 0;
    for kbps in (5..=20).rev() {
        dropped += s.run(
            1,
            Link {
                kbps: kbps * 1000,
                ..GOOD
            },
        );
    }
    dropped += s.run(2, Link { kbps: 5000, ..GOOD });
    assert_eq!(dropped, 0, "{:?}", s.log);
    assert!(s.rate_kbps() < 5000);
}

#[test]
fn recovery_climbs_one_step_at_a_time_to_the_top() {
    let mut s = Sim::new(16_000);
    s.run(10, GOOD);
    s.run(30, Link { kbps: 6000, ..GOOD });
    let (low, n, start) = (s.rc.rung(), s.log.len(), s.now);
    assert!(low >= 3);
    assert_eq!(s.run(90, GOOD), 0);
    assert_eq!((s.rc.rung(), s.rc.why()), (0, Why::Full));
    let up = &s.log[n..];
    assert_eq!(up.len(), usize::from(low), "one step each: {up:?}");
    for w in up.windows(2) {
        assert!(w[1].0 - w[0].0 >= 5 * SEC, "{up:?}");
        assert!(w[1].1 > w[0].1, "{up:?}");
    }
    assert!(up.last().unwrap().0 - start < 60 * SEC, "{up:?}");
}

#[test]
fn a_link_that_stays_slow_is_not_probed_all_the_time() {
    let mut s = Sim::new(16_000);
    s.run(10, GOOD);
    let slow = Link { kbps: 7000, ..GOOD };
    s.run(60, slow);
    let n = s.log.len();
    s.run(600, slow);
    let changes: Vec<_> = s.log[n..].iter().map(|l| (l.0 / MS, l.1)).collect();
    assert!(
        changes.len() <= 24,
        "{} changes in 10 min: {changes:?}",
        changes.len()
    );
}

#[test]
fn random_loss_on_a_fast_link_changes_nothing() {
    let lossy = Link { loss: 5, ..GOOD };
    let mut s = Sim::new(16_000);
    s.run(120, lossy);
    assert_eq!(s.log, []);
}

#[test]
fn jitter_without_loss_changes_nothing() {
    let wobbly = Link {
        jitter: 45 * MS,
        ..GOOD
    };
    let mut s = Sim::new(16_000);
    s.run(120, wobbly);
    assert_eq!(s.log, []);
}

#[test]
fn one_hiccup_is_forgiven_two_in_a_second_are_not() {
    let mut rc = RateControl::new(60);
    rc.on_give_up(10 * SEC);
    assert_eq!(rc.tick(10 * SEC), None);
    rc.on_acked(15 * SEC, 15 * SEC + 9 * MS);
    rc.on_give_up(20 * SEC);
    assert_eq!(rc.tick(20 * SEC), None, "10 s apart");
    rc.on_give_up(20 * SEC + 500 * MS);
    assert_eq!(rc.tick(20 * SEC + 500 * MS), Some(563), "two steps");
    assert_eq!(rc.why(), Why::Dropped);
    // The old bitrate's frames still failing right after says nothing new.
    rc.on_give_up(20 * SEC + 600 * MS);
    rc.on_give_up(20 * SEC + 700 * MS);
    assert_eq!(rc.tick(20 * SEC + 700 * MS), None);
}

#[test]
fn a_path_that_got_longer_is_only_a_queue_for_a_while() {
    let mut s = Sim::new(16_000);
    s.run(20, GOOD);
    let relay = Link {
        rtt: 60 * MS,
        ..GOOD
    };
    s.run(60, relay);
    assert_eq!(s.rc.rung(), 0, "back at the top: {:?}", s.log);
    let low = s.log.iter().map(|l| l.1).min();
    assert!(low >= Some(400), "not down to the floor: {:?}", s.log);
}

#[test]
fn the_step_outlives_the_viewer_and_the_floor_holds() {
    let mut s = Sim::new(16_000);
    s.run(10, GOOD);
    s.run(20, Link { kbps: 300, ..GOOD });
    assert_eq!(s.rc.rung(), RUNGS - 1);
    s.rc.new_path(8 * MS, s.now);
    assert_eq!(s.rc.rung(), RUNGS - 1);
    assert_eq!(s.rc.path_frames(), 2);
}
