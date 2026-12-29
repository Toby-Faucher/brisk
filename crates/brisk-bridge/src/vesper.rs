//! Game night: with [`ENV`] set, the running stream also goes to `brisk-vesper`, the program next to
//! this one that shows it in a Vesper call (`vesper/`, docs/game-night.md). It gets the encoded frames
//! and Opus packets as they are and hands back one gamepad, which goes into the same queue as the
//! page's input. Unset, the default, none of this runs.
//!
//! One Unix stream socket, which `brisk-vesper` listens on. A message is `len u32`, then `len` bytes:
//! `kind u8` + fields, little-endian. What comes back is parsed as a pad and nothing else, so
//! whatever happens on the other side cannot become a key press or a mouse move here.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use brisk_client::tap::{TapFrame, monotonic_ns};
use brisk_proto::audio::OpusFrame;
use brisk_proto::sdp::{Codec, StreamConfig};
use bytes::{BufMut, Bytes, BytesMut};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::sync::mpsc;

use crate::input::{KIND_GAMEPAD, KIND_GAMEPAD_GONE, MAX_PADS, Shared, frame, read_stream};

/// Path of the socket. Unset or empty: off.
pub const ENV: &str = "BRISK_VESPER_SOCK";
/// First field of [`HELLO`].
pub const VERSION: u8 = 1;

/// To `brisk-vesper`, first: `version u8, width u16, height u16, fps u16, kbps u32`.
pub const HELLO: u8 = 1;
/// `flags u8` ([`IDR`]), `at u64` (CLOCK_MONOTONIC ns of the capture), then the H.264 access unit in Annex B.
pub const PICTURE: u8 = 2;
/// `ts u32` (ms), then the Opus packet.
pub const SOUND: u8 = 3;
/// A flag of [`PICTURE`]: a key frame.
pub const IDR: u8 = 1;

/// From it: a viewer needs a key frame.
pub const WANT_KEY: u8 = 1;
/// The pad's whole state, [`PAD_LEN`] bytes: `buttons u16, lt u8, rt u8, lx i16, ly i16, rx i16, ry i16`.
/// The player's page repeats it, so with something held a second of silence lets go of everything
/// ([`crate::input::HOLD_TIMEOUT`]).
pub const PAD: u8 = 2;
/// Nobody plays: let go, and take the pad out.
pub const PAD_GONE: u8 = 3;
/// Length of a pad's state.
pub const PAD_LEN: usize = 12;
/// The friend's pad: the last slot, so a pad on the page keeps its own.
pub const SLOT: u8 = MAX_PADS - 1;
/// The buttons a friend's pad has: all of them but Guide (0x0400), which opens Steam's own screen.
/// The Vesper server drops it too.
pub const BUTTONS: u16 = 0xF3FF;

/// Messages waiting for the socket: about 130 ms of frames and sound.
const QUEUE: usize = 32;
const RETRY: Duration = Duration::from_secs(1);
/// At most one key frame per this many ns for the call.
const KEY_EVERY_NS: u64 = 300_000_000;
/// Longer messages from `brisk-vesper` do not exist.
const LONGEST: usize = 64;

/// What the forward loop hands its frames to.
pub struct Tee {
    q: mpsc::Sender<(Bytes, Bytes)>,
    line: Arc<Line>,
    /// A frame was left out, so the ones after it are of no use before the next key frame.
    broken: bool,
    asked_ns: Option<u64>,
}

#[derive(Default)]
struct Line {
    /// `brisk-vesper` is connected.
    up: AtomicBool,
    /// Its side needs a key frame.
    key: AtomicBool,
    /// It has just connected.
    fresh: AtomicBool,
}

impl Tee {
    /// Off unless [`ENV`] is set. Its pad goes to `input`.
    pub fn from_env(cfg: &StreamConfig, input: &Arc<Shared>) -> Option<Tee> {
        let path = std::env::var_os(ENV).filter(|p| !p.is_empty())?;
        if cfg.codec != Codec::H264 {
            tracing::warn!("{ENV}: a call can only show H.264, so this stream is not offered");
            return None;
        }
        Some(Tee::start(path.into(), cfg, input.clone()))
    }

    /// Connects to `path` in the background, again and again until this is dropped.
    pub fn start(path: PathBuf, cfg: &StreamConfig, input: Arc<Shared>) -> Tee {
        let (q, rx) = mpsc::channel(QUEUE);
        let line = Arc::new(Line::default());
        tokio::spawn(run(path, hello(cfg), rx, line.clone(), input));
        Tee {
            q,
            line,
            broken: false,
            asked_ns: None,
        }
    }

    /// The next frame. True: ask the host for a key frame.
    #[must_use]
    pub fn picture(&mut self, f: &TapFrame) -> bool {
        if !self.line.up.load(Ordering::Acquire) {
            return false;
        }
        if self.line.fresh.swap(false, Ordering::AcqRel) {
            self.broken = true;
        }
        if f.idr {
            self.broken = false;
            self.line.key.store(false, Ordering::Release);
        }
        if !self.broken {
            let at = if f.capture_ns == 0 {
                f.tap_ns
            } else {
                f.capture_ns
            };
            let mut head = message(PICTURE, 9 + f.annexb.len());
            head.put_u8(if f.idr { IDR } else { 0 });
            head.put_u64_le(at);
            self.broken = self.q.try_send((head.freeze(), f.annexb.clone())).is_err();
        }
        let now = monotonic_ns();
        let due = self.asked_ns.is_none_or(|t| now - t >= KEY_EVERY_NS);
        // Nobody could take it while the queue is full, and the page's own viewer would pay for it.
        let room = self.q.capacity() >= QUEUE / 2;
        let ask = due && room && (self.line.key.swap(false, Ordering::AcqRel) || self.broken);
        if ask {
            self.asked_ns = Some(now);
        }
        ask
    }

    /// The next Opus packet.
    pub fn sound(&self, f: &OpusFrame) {
        if self.line.up.load(Ordering::Acquire) {
            let mut m = message(SOUND, 4 + f.data.len());
            m.put_u32_le(f.ts);
            m.put_slice(&f.data);
            // A full queue: this packet is a gap, as a lost one is.
            let _ = self.q.try_send((m.freeze(), Bytes::new()));
        }
    }
}

/// The start of a message of `kind` whose fields are `len` bytes.
fn message(kind: u8, len: usize) -> BytesMut {
    let mut m = BytesMut::with_capacity(16 + len.min(2000));
    m.put_u32_le(1 + len as u32);
    m.put_u8(kind);
    m
}

fn hello(cfg: &StreamConfig) -> Bytes {
    let mut m = message(HELLO, 11);
    m.put_u8(VERSION);
    m.put_u16_le(cfg.width);
    m.put_u16_le(cfg.height);
    m.put_u16_le(cfg.fps);
    m.put_u32_le(cfg.bitrate_kbps);
    m.freeze()
}

async fn run(
    path: PathBuf,
    hello: Bytes,
    mut q: mpsc::Receiver<(Bytes, Bytes)>,
    line: Arc<Line>,
    input: Arc<Shared>,
) {
    let mut said = false;
    loop {
        match UnixStream::connect(&path).await {
            Ok(s) => {
                while q.try_recv().is_ok() {} // of the last connection
                println!("vesper\tconnected");
                let ended = link(s, &hello, &mut q, &line, &input).await;
                line.up.store(false, Ordering::Release);
                if ended {
                    return;
                }
                println!("vesper\tgone");
                said = false;
            }
            Err(e) if !said => {
                said = true;
                tracing::warn!("{ENV} {}: {e}; trying again", path.display());
            }
            Err(_) => {}
        }
        tokio::select! {
            _ = tokio::time::sleep(RETRY) => {}
            // Nothing is queued while the line is down, so this is the end of the `Tee`.
            None = q.recv() => return,
        }
    }
}

/// One connection, until either side ends it. True: the stream is over.
async fn link(
    s: UnixStream,
    hello: &Bytes,
    q: &mut mpsc::Receiver<(Bytes, Bytes)>,
    line: &Line,
    input: &Shared,
) -> bool {
    let (r, mut w) = s.into_split();
    let (mut pads, feed) = tokio::io::duplex(256);
    let up = async {
        if w.write_all(hello).await.is_err() {
            return false;
        }
        line.key.store(false, Ordering::Release);
        line.fresh.store(true, Ordering::Release);
        line.up.store(true, Ordering::Release);
        while let Some((head, body)) = q.recv().await {
            if w.write_all(&head).await.is_err() || w.write_all(&body).await.is_err() {
                return false;
            }
        }
        true
    };
    let down = async move {
        let mut r = BufReader::new(r);
        while let Some(m) = read(&mut r).await {
            if m == [WANT_KEY] {
                line.key.store(true, Ordering::Release);
            } else if let Some(f) = pad_frame(&m)
                && pads.write_all(&f).await.is_err()
            {
                break;
            }
        }
        false
    };
    // The end of `down` is the end of the pads' stream, which lets go of the pad.
    let io = async {
        tokio::select! {
            over = up => over,
            over = down => over,
        }
    };
    tokio::join!(io, read_stream(feed, input)).0
}

/// One message, or `None` at the end or for one that cannot be.
async fn read(r: &mut (impl AsyncRead + Unpin)) -> Option<Vec<u8>> {
    let n = r.read_u32_le().await.ok()? as usize;
    if n > LONGEST {
        return None;
    }
    let mut m = vec![0; n];
    r.read_exact(&mut m).await.ok()?;
    Some(m)
}

/// `m` as the page would send it for pad [`SLOT`]; `None` for anything that is no pad.
fn pad_frame(m: &[u8]) -> Option<Vec<u8>> {
    match m.split_first()? {
        (&PAD, state) => {
            let state: &[u8; PAD_LEN] = state.try_into().ok()?;
            let buttons = u16::from_le_bytes([state[0], state[1]]) & BUTTONS;
            let mut b = vec![KIND_GAMEPAD, SLOT];
            b.extend_from_slice(&buttons.to_le_bytes());
            b.extend_from_slice(&state[2..]);
            Some(frame(&b))
        }
        (&PAD_GONE, []) => Some(frame(&[KIND_GAMEPAD_GONE, SLOT])),
        _ => None,
    }
}
