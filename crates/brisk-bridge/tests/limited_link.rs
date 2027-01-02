//! Fixed against automatic bitrate over a link that gets cut and comes back: the real `forward`
//! loop, real QUIC and a real tap socket. Synthetic: the encoder (frames of the right size, no
//! video), the browser (a quinn client with the page's key-frame rule) and the link (a UDP relay on
//! loopback with a speed, a delay, a queue and random loss).
//!
//! `short` runs in the normal test list. The full measurement takes 110 s (all cases at once):
//!
//!     cargo test --release -p brisk-bridge --test limited_link measure -- --ignored --nocapture
//!
//! `round_trips` (26 s) is the same for long paths: fixed and automatic at round trips up to 200 ms,
//! a round trip that changes, a link that is too slow and one that goes silent.

mod common;

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::os::fd::AsFd;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use brisk_bridge::rate::RateControl;
use brisk_bridge::session::{AudioRx, FLAG_IDR, HEADER_LEN, MSG_WANT_KEY, Report, forward};
use brisk_client::control::{ControlHandle, TestCmds};
use brisk_client::tap::TapListener;
use brisk_proto::sdp::Codec;
use brisk_proto::tap::FLAG_LIVE_BITRATE;
use common::*;
use socket2::{Domain, SockAddr, Socket, Type};
use tokio::net::UdpSocket;
use tokio::time::{Instant, sleep, sleep_until};
use web_transport_proto::ConnectResponse;

const CONNECT_DATA: u32 = 77;

#[derive(Clone, Copy)]
struct Case {
    name: &'static str,
    /// The encoder's full video bitrate.
    kbps: u64,
    fps: u16,
    auto: bool,
    /// The Sunshine side takes bitrate messages.
    live: bool,
    link_kbps: u64,
    cut_kbps: u64,
    /// One way.
    delay: Duration,
    /// ... and during the cut.
    cut_delay: Duration,
    /// Per 1000 packets, each way.
    loss: u64,
    good_s: u64,
    cut_s: u64,
    after_s: u64,
}

/// What the "page" saw.
#[derive(Default)]
struct Seen {
    /// (when the frame was complete, its index, bytes, header flags) of every frame it can decode.
    shown: Vec<(Instant, u32, usize, u8)>,
    /// How old each of them was: from its capture until it was complete.
    age_ms: Vec<u64>,
}

struct Rng(u64);
impl Rng {
    fn next(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

/// Longest the relay's queue may take to drain: a home router's worth.
const QUEUE: Duration = Duration::from_millis(200);

/// The link now.
struct Link {
    /// 0: nothing gets through, either way.
    kbps: AtomicU64,
    delay_us: AtomicU64,
}

impl Link {
    fn set(&self, kbps: u64, delay: Duration) {
        self.kbps.store(kbps, Ordering::Relaxed);
        (self.delay_us).store(delay.as_micros() as u64, Ordering::Relaxed);
    }
}

/// A relay in front of `server`: to the client through a queue at `kbps`, back only delayed.
async fn relay(server: SocketAddr, link: Arc<Link>, loss: u64) -> SocketAddr {
    let front = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
    let back = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
    back.connect(server).await.unwrap();
    let addr = front.local_addr().unwrap();
    let client = Arc::new(Mutex::new(None::<SocketAddr>));
    let pump = |down: bool| {
        let (front, back, client, link) =
            (front.clone(), back.clone(), client.clone(), link.clone());
        async move {
            let mut rng = Rng(0x9e37_79b9 + u64::from(down));
            let mut q: VecDeque<(Instant, Vec<u8>)> = VecDeque::new();
            let mut free = Instant::now();
            let mut b = vec![0u8; 65536];
            loop {
                let due = q.front().map(|p| p.0);
                let n = tokio::select! {
                    n = async {
                        if down {
                            back.recv(&mut b).await
                        } else {
                            let (n, from) = front.recv_from(&mut b).await?;
                            *client.lock().unwrap() = Some(from);
                            Ok(n)
                        }
                    } => n.unwrap_or(0),
                    () = sleep_until(due.unwrap_or_else(Instant::now)), if due.is_some() => {
                        while q.front().is_some_and(|p| p.0 <= Instant::now()) {
                            let p = q.pop_front().unwrap().1;
                            let to = *client.lock().unwrap();
                            let _ = match (down, to) {
                                (true, Some(to)) => front.send_to(&p, to).await,
                                _ => back.send(&p).await,
                            };
                        }
                        continue;
                    }
                };
                let now = Instant::now();
                let kbps = link.kbps.load(Ordering::Relaxed);
                if n == 0 || kbps == 0 || rng.next(1000) < loss {
                    continue;
                }
                let mut out = now;
                if down {
                    if free.saturating_duration_since(now) > QUEUE {
                        continue; // full
                    }
                    let us = (n as u64 + 28) * 8000 / kbps;
                    free = free.max(now) + Duration::from_micros(us);
                    out = free;
                }
                let delay = Duration::from_micros(link.delay_us.load(Ordering::Relaxed));
                q.push_back((out + delay, b[..n].to_vec()));
            }
        }
    };
    tokio::spawn(pump(true));
    tokio::spawn(pump(false));
    addr
}

/// The patched Sunshine's side of the tap: frames at the bitrate, a key frame of three
/// times the size when asked, and for a bitrate change a pause (the new encoder) and a key frame.
/// `asked` keeps the lowest bitrate it was sent, whether or not it takes it.
async fn encoder(path: std::path::PathBuf, c: Case, mut idr: TestCmds, asked: Arc<AtomicU64>) {
    let s = Socket::new(Domain::UNIX, Type::SEQPACKET, None).unwrap();
    s.connect(&SockAddr::unix(path).unwrap()).unwrap();
    s.set_nonblocking(true).unwrap();
    s.set_send_buffer_size(4 << 20).unwrap();
    let mut rng = Rng(42);
    let (mut permille, mut key) = (1000, true);
    let mut next = Instant::now();
    for idx in 1u64.. {
        next += Duration::from_secs(1) / u32::from(c.fps);
        sleep_until(next).await;
        let mut m = [0u8; 8];
        while rustix::net::recv(s.as_fd(), &mut m, rustix::net::RecvFlags::DONTWAIT).is_ok()
            && m[..4] == *b"BRAT"
        {
            let sent = u64::from(u32::from_le_bytes(m[4..].try_into().unwrap()));
            asked.fetch_min(sent, Ordering::Relaxed);
            if !c.live {
                continue;
            }
            permille = sent;
            sleep(Duration::from_millis(30)).await;
            next = Instant::now();
            key = true;
        }
        key |= idr.idr();
        let mut n = c.kbps * permille / 8 / u64::from(c.fps) * (80 + rng.next(41)) / 100;
        if key {
            n *= 3;
        }
        let now = brisk_client::tap::monotonic_ns();
        let mut b = Vec::with_capacity(44 + n as usize);
        b.extend_from_slice(b"BTAP\x01");
        b.push(u8::from(key) | if c.live { FLAG_LIVE_BITRATE } else { 0 });
        b.extend_from_slice(&44u16.to_le_bytes());
        b.extend_from_slice(&CONNECT_DATA.to_le_bytes());
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(&idx.to_le_bytes());
        b.extend_from_slice(&now.to_le_bytes());
        b.extend_from_slice(&now.to_le_bytes());
        b.extend_from_slice(&0u32.to_le_bytes());
        b.resize(44 + n as usize, 0x55);
        // As the patch: a full socket drops the frame, and only a key frame may follow.
        match s.send(&b) {
            Ok(_) => key = false,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => key = true,
            Err(_) => return,
        }
    }
}

/// The page: reads every stream, shows a frame when it follows the last one or is a key frame, and
/// asks for a key frame (at most every 100 ms) while it cannot.
async fn page(c: quinn::Connection, seen: Arc<Mutex<Seen>>) {
    let state = Arc::new(Mutex::new((0u32, true, None::<Instant>)));
    while let Ok(mut s) = c.accept_uni().await {
        let (c, seen, state) = (c.clone(), seen.clone(), state.clone());
        tokio::spawn(async move {
            let Ok(b) = s.read_to_end(8 << 20).await else {
                return;
            };
            let Some(b) = b.get(3..).filter(|b| b.len() > HEADER_LEN) else {
                return; // the HTTP/3 control stream
            };
            let idx = u32::from_le_bytes(b[..4].try_into().unwrap());
            let ask = {
                let (last, need, asked) = &mut *state.lock().unwrap();
                if idx <= *last {
                    return;
                }
                if b[4] & FLAG_IDR != 0 || (!*need && idx == *last + 1) {
                    (*last, *need) = (idx, false);
                    let mut s = seen.lock().unwrap();
                    s.shown.push((Instant::now(), idx, b.len(), b[4]));
                    let captured = u64::from_le_bytes(b[5..13].try_into().unwrap());
                    let age = brisk_client::tap::monotonic_ns() - captured;
                    s.age_ms.push(age / 1_000_000);
                    false
                } else {
                    *need = true;
                    let due = asked.is_none_or(|t| t.elapsed() >= Duration::from_millis(100));
                    if due {
                        *asked = Some(Instant::now());
                    }
                    due
                }
            };
            if ask && let Ok(mut u) = c.open_uni().await {
                let _ = u.write_all(&[0x40, 0x54, 0, MSG_WANT_KEY]).await;
                let _ = u.finish();
            }
        });
    }
}

struct Outcome {
    /// Frames shown a second in each phase.
    fps: [f64; 3],
    /// Frames of each phase (good, cut, after) that were never shown.
    missed: [u64; 3],
    freeze_ms: [u64; 3],
    /// From the cut until the last gap over 100 ms in it.
    settle_ms: u64,
    /// From the link's return until the full bitrate; None: never.
    climb_s: Option<f64>,
    /// Bitrate shown over the last 10 s of the cut.
    cut_mbps: f64,
    /// Lowest step reached.
    low: u8,
    /// Smallest frame shown, against the average one at the full bitrate. The encoder's own spread
    /// ends at 0.8, so less means it took a lower bitrate.
    smallest: f64,
    /// Lowest bitrate the bridge sent the encoder, in thousandths; 1000: it sent none.
    asked: u64,
}

async fn run(c: Case) -> Outcome {
    let (ep, dir) = server();
    let link = Arc::new(Link {
        kbps: AtomicU64::new(0),
        delay_us: AtomicU64::new(0),
    });
    link.set(c.link_kbps, c.delay);
    let addr = relay(ep.local_addr().unwrap(), link.clone(), c.loss).await;
    let sock = dir.path().join("tap/tap.sock");
    let listener = TapListener::bind(&sock).unwrap();
    let (ctl, idr) = ControlHandle::for_test();
    let asked = Arc::new(AtomicU64::new(1000));
    let enc = tokio::spawn(encoder(sock, c, idr, asked.clone()));
    let mut tap = listener.accept(CONNECT_DATA, Codec::H264).await.unwrap();

    let report = Arc::new(tokio::sync::Mutex::new(Report::default()));
    let r = report.clone();
    let bridge = tokio::spawn(async move {
        let (_atx, mut audio) = tokio::sync::mpsc::channel(1);
        let mut arx = AudioRx::new(0, [0; 16], 0);
        let input = Arc::default();
        let mut r = r.lock().await;
        let rate = c.auto.then(|| RateControl::new(c.fps));
        let e = forward(
            &mut tap, &ep, TOKEN, &ctl, &mut audio, &mut arx, &input, c.fps, rate, None, &mut r,
        )
        .await;
        println!("bridge ended: {:?}", e.err());
    });
    let (_cep, conn) = connect(addr).await;
    let conn = conn.unwrap();
    let (_s, mut rx) = send_connect(&conn, &format!("/{TOKEN}")).await;
    ConnectResponse::read(&mut rx).await.unwrap();
    let seen = Arc::new(Mutex::new(Seen::default()));
    tokio::spawn(page(conn.clone(), seen.clone()));

    sleep(Duration::from_secs(1)).await; // the start is not measured
    let t0 = Instant::now();
    sleep(Duration::from_secs(c.good_s)).await;
    let t1 = Instant::now();
    link.set(c.cut_kbps, c.cut_delay);
    sleep(Duration::from_secs(c.cut_s)).await;
    let t2 = Instant::now();
    link.set(c.link_kbps, c.delay);
    sleep(Duration::from_secs(c.after_s)).await;
    let t3 = Instant::now();
    enc.abort();
    bridge.abort();
    let p = report.lock().await.pacer_now;

    let seen = seen.lock().unwrap();
    let mut o = Outcome {
        fps: [0.0; 3],
        missed: [0; 3],
        freeze_ms: [0; 3],
        settle_ms: 0,
        climb_s: None,
        cut_mbps: 0.0,
        low: 0,
        smallest: 0.0,
        asked: asked.load(Ordering::Relaxed),
    };
    let gap = |a: Instant, b: Instant| b.saturating_duration_since(a).as_millis() as u64;
    for (p, (from, to)) in [(t0, t1), (t1, t2), (t2, t3)].into_iter().enumerate() {
        let v: Vec<_> = (seen.shown.iter())
            .filter(|f| f.0 >= from && f.0 < to)
            .collect();
        o.fps[p] = v.len() as f64 / (to - from).as_secs_f64().max(0.001);
        let mut at = from;
        for w in v.windows(2) {
            o.missed[p] += u64::from(w[1].1 - w[0].1 - 1);
        }
        for t in v.iter().map(|f| f.0).chain([to]) {
            o.freeze_ms[p] = o.freeze_ms[p].max(gap(at, t));
            if p == 1 && gap(at, t) > 100 {
                o.settle_ms = gap(t1, t);
            }
            at = t;
        }
    }
    let last = t2 - Duration::from_secs(c.cut_s.min(10));
    let bytes: usize = (seen.shown.iter())
        .filter(|f| f.0 >= last && f.0 < t2)
        .map(|f| f.2)
        .sum();
    o.cut_mbps = bytes as f64 * 8.0 / (t2 - last).as_secs_f64() / 1e6;
    let rung = |f: &(Instant, u32, usize, u8)| ((f.3 >> 1) & 15).saturating_sub(1);
    o.low = seen.shown.iter().map(rung).max().unwrap_or(0);
    let least = seen.shown.iter().map(|f| f.2 - HEADER_LEN).min();
    o.smallest = least.unwrap_or(0) as f64 / (c.kbps * 1000 / 8 / u64::from(c.fps)) as f64;
    // Every step change, from the headers (what the page can show).
    let mut steps = vec![];
    for f in seen.shown.iter().filter(|f| f.0 >= t0) {
        if steps.last().is_none_or(|s: &(f64, u8)| s.1 != rung(f)) {
            steps.push(((f.0 - t1.min(f.0)).as_secs_f64(), rung(f)));
        }
    }
    let low_after = (seen.shown.iter()).rfind(|f| f.0 >= t2 && rung(f) > 0);
    o.climb_s = match low_after {
        None => Some(0.0),
        Some(f) if seen.shown.last().is_some_and(|l| rung(l) == 0) => {
            Some((f.0 - t2).as_secs_f64())
        }
        _ => None,
    };
    let steps: Vec<_> = steps
        .iter()
        .map(|s| format!("{:.1}s:{}", s.0, s.1))
        .collect();
    // Until the cut, in it and after it: the median and the 95th percentile.
    let ages = [(t0, t1), (t1, t2), (t2, t3)].map(|(from, to)| {
        let mut v: Vec<_> = (seen.shown.iter().zip(&seen.age_ms))
            .filter(|(f, _)| f.0 >= from && f.0 < to)
            .map(|(_, &age)| age)
            .collect();
        v.sort_unstable();
        let pct = |p: usize| v.get(v.len() * p / 100).map_or("-".into(), u64::to_string);
        format!("{}/{}", pct(50), pct(95))
    });
    let ages = format!("age_ms p50/p95 [{}]", ages.join(", "));
    println!(
        "{:<22} fps [{:.0}, {:.0}, {:.0}] {ages} reset {} dropped {} missed {:?} freeze_ms {:?} settle_ms {} climb_s {:?} cut_mbps {:.1} lowest step {}  steps after the cut: {}",
        c.name,
        o.fps[0],
        o.fps[1],
        o.fps[2],
        p.reset,
        p.dropped,
        o.missed,
        o.freeze_ms,
        o.settle_ms,
        o.climb_s,
        o.cut_mbps,
        o.low,
        steps.join(" ")
    );
    o
}

/// "20 Mbps" is 16 Mbps of video: Sunshine keeps a fifth back.
const BASE: Case = Case {
    name: "",
    kbps: 16_000,
    fps: 60,
    auto: true,
    live: true,
    link_kbps: 50_000,
    cut_kbps: 8000,
    delay: Duration::from_millis(5),
    cut_delay: Duration::from_millis(5),
    loss: 0,
    good_s: 10,
    cut_s: 30,
    after_s: 68,
};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn short() {
    let c = Case {
        name: "short",
        good_s: 2,
        cut_s: 4,
        after_s: 1,
        ..BASE
    };
    let fixed = Case {
        name: "short, old Sunshine",
        live: false,
        ..c
    };
    let (a, b) = tokio::join!(run(c), run(fixed));
    // No speeds here: a machine short of CPU is a slow link too, and must not fail this.
    assert!(a.low >= 1, "the cut lowered the bitrate");
    assert_eq!(b.low, 0, "without the Sunshine patch it stays");
    assert!(a.smallest < 0.75, "the encoder followed: {}", a.smallest);
    // Not by the frames: without a lower bitrate a starved machine may show none at all.
    assert_eq!(b.asked, 1000, "the encoder was left alone");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 6)]
#[ignore = "110 s measurement; prints a table"]
async fn measure() {
    let fixed = |c: Case, name| Case {
        name,
        auto: false,
        ..c
    };
    let auto = |c: Case, name| Case { name, ..c };
    let far = Case {
        delay: Duration::from_millis(60),
        cut_delay: Duration::from_millis(60),
        ..BASE
    };
    let lossy = Case { loss: 10, ..BASE };
    let steady = Case {
        cut_kbps: BASE.link_kbps,
        ..BASE
    };
    tokio::join!(
        run(fixed(BASE, "5 ms, fixed")),
        run(auto(BASE, "5 ms, automatic")),
        run(fixed(far, "60 ms, fixed")),
        run(auto(far, "60 ms, automatic")),
        run(fixed(lossy, "1% loss, fixed")),
        run(auto(lossy, "1% loss, automatic")),
        run(fixed(steady, "no cut, fixed")),
        run(auto(steady, "no cut, automatic")),
    );
}

/// A fixed 16 Mbps at 60 fps over a fast link with a round trip of `rtt_ms`, `cut_ms` in the cut.
fn path(name: &'static str, rtt_ms: u64, cut_ms: u64) -> Case {
    Case {
        name,
        auto: false,
        cut_kbps: BASE.link_kbps,
        delay: Duration::from_micros(rtt_ms * 500),
        cut_delay: Duration::from_micros(cut_ms * 500),
        ..BASE
    }
}

/// A fixed quality on a long path plays, and goes on when the path gets longer in the middle.
/// The bitrate is low and the bounds are wide because a machine short of CPU drops frames too; a
/// pacer that does not allow for the path shows next to nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fixed_quality_plays_on_a_long_path() {
    let short = |c: Case| Case {
        kbps: 2000,
        good_s: 3,
        cut_s: 3,
        after_s: 0,
        ..c
    };
    let (far, longer) = tokio::join!(
        run(short(path("100 ms", 100, 100))),
        run(short(path("20 to 150 ms", 20, 150))),
    );
    assert!(far.fps[0] > 20.0, "{:?} fps at 100 ms", far.fps);
    assert!(far.fps[1] > 20.0, "{:?} fps at 100 ms", far.fps);
    assert!(longer.fps[1] > 20.0, "{:?} fps from 20 to 150", longer.fps);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 12)]
#[ignore = "26 s measurement; prints a table"]
async fn round_trips() {
    let t = |c: Case| Case {
        good_s: 5,
        cut_s: 5,
        after_s: 5,
        ..c
    };
    let auto = |c: Case, name| Case {
        name,
        auto: true,
        ..c
    };
    let f120 = |c: Case, name| Case {
        name,
        fps: 120,
        ..c
    };
    let slow = |c: Case, name| Case {
        name,
        cut_kbps: 8000,
        after_s: 15,
        ..t(c)
    };
    let silent = |c: Case, name| Case {
        name,
        cut_kbps: 0,
        after_s: 15,
        ..t(c)
    };
    let (ms5, ms100, ms200) = (
        path("5 ms", 5, 5),
        path("100 ms", 100, 100),
        path("200 ms", 200, 200),
    );
    let jump = path("20, 150, 20 ms", 20, 150);
    tokio::join!(
        run(t(ms5)),
        run(t(path("50 ms", 50, 50))),
        run(t(ms100)),
        run(t(path("150 ms", 150, 150))),
        run(t(ms200)),
        run(t(jump)),
        run(t(f120(ms5, "120 fps, 5 ms"))),
        run(t(f120(ms100, "120 fps, 100 ms"))),
        run(t(f120(ms200, "120 fps, 200 ms"))),
        run(t(auto(ms200, "auto, 200 ms"))),
        run(t(auto(f120(ms200, ""), "auto, 120 fps, 200 ms"))),
        run(t(auto(jump, "auto, 20, 150, 20 ms"))),
        run(slow(ms5, "too slow, 5 ms")),
        run(slow(ms100, "too slow, 100 ms")),
        run(silent(ms5, "silent, 5 ms")),
        run(silent(ms100, "silent, 100 ms")),
        run(silent(auto(ms100, ""), "auto, silent, 100 ms")),
        run(slow(auto(ms100, ""), "auto, slow, 100 ms")),
    );
}
