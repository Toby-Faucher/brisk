//! The way to a Vesper call: frames and sound out to a stand-in for `brisk-vesper`, one gamepad back.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use brisk_bridge::input::{HOLD_TIMEOUT, InputQueue, Shared};
use brisk_bridge::vesper::{
    HELLO, IDR, PAD, PAD_GONE, PICTURE, SLOT, SOUND, Tee, VERSION, WANT_KEY,
};
use brisk_client::tap::TapFrame;
use brisk_proto::audio::OpusFrame;
use brisk_proto::input::InputEvent;
use brisk_proto::sdp::{Codec, StreamConfig};
use bytes::Bytes;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::time::{sleep, timeout};

const WAIT: Duration = Duration::from_secs(5);
const A: u16 = 0x1000;
const GUIDE: u16 = 0x0400;

fn cfg(codec: Codec) -> StreamConfig {
    StreamConfig {
        width: 1920,
        height: 1080,
        fps: 60,
        bitrate_kbps: 20_000,
        codec,
        packet_size: 1392,
        fec_percent: 20,
        enc_flags: 0,
        tap: true,
    }
}

fn pic(idx: u64, idr: bool) -> TapFrame {
    TapFrame {
        idx,
        idr,
        capture_ns: 1000 + idx,
        tap_ns: 2000 + idx,
        dropped: 0,
        annexb: Bytes::from(vec![idx as u8; 3000]),
    }
}

async fn read(s: &mut UnixStream) -> Option<Vec<u8>> {
    let n = s.read_u32_le().await.ok()?;
    let mut m = vec![0; n as usize];
    s.read_exact(&mut m).await.ok()?;
    Some(m)
}
async fn next(s: &mut UnixStream) -> Vec<u8> {
    timeout(WAIT, read(s)).await.unwrap().unwrap()
}
async fn say(s: &mut UnixStream, m: &[u8]) {
    s.write_u32_le(m.len() as u32).await.unwrap();
    s.write_all(m).await.unwrap();
}
fn pad(buttons: u16) -> Vec<u8> {
    let mut m = vec![PAD];
    m.extend_from_slice(&buttons.to_le_bytes());
    m.extend_from_slice(&[0; 10]);
    m
}

struct Rig {
    _dir: tempfile::TempDir,
    path: PathBuf,
    l: UnixListener,
    input: Arc<Shared>,
    tee: Tee,
}

impl Rig {
    fn new() -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vesper.sock");
        let input = Arc::<Shared>::default();
        Rig {
            l: UnixListener::bind(&path).unwrap(),
            tee: Tee::start(path.clone(), &cfg(Codec::H264), input.clone()),
            _dir: dir,
            path,
            input,
        }
    }

    /// The bridge's next connection, after its hello.
    async fn accept(&mut self) -> UnixStream {
        let mut s = timeout(WAIT, self.l.accept()).await.unwrap().unwrap().0;
        let m = next(&mut s).await;
        assert_eq!(m[..2], [HELLO, VERSION]);
        assert_eq!(m.len(), 12);
        assert_eq!(m[8..], 20_000u32.to_le_bytes());
        // The bridge says hello first and takes frames right after.
        sleep(Duration::from_millis(20)).await;
        s
    }

    /// The buttons of slot [`SLOT`] once something new is queued for the host; `None`: the pad is taken out.
    async fn host_gets(&self) -> Option<u32> {
        timeout(WAIT, async {
            loop {
                match self.input.with(InputQueue::pop) {
                    Some(InputEvent::Gamepad {
                        index,
                        active_mask,
                        buttons,
                        ..
                    }) => {
                        assert_eq!(index, SLOT);
                        return (active_mask & 1 << SLOT != 0).then_some(buttons);
                    }
                    Some(e) => panic!("not a pad: {e:?}"),
                    None => sleep(Duration::from_millis(1)).await,
                }
            }
        })
        .await
        .unwrap()
    }
}

#[tokio::test]
async fn frames_go_out_from_a_key_frame_on_and_sound_beside_them() {
    let mut rig = Rig::new();
    assert!(!rig.tee.picture(&pic(0, true)), "nobody is there");
    let mut s = rig.accept().await;
    assert!(
        rig.tee.picture(&pic(1, false)),
        "it starts with a key frame"
    );
    assert!(!rig.tee.picture(&pic(2, false)), "asked for already");
    assert!(!rig.tee.picture(&pic(3, true)));
    rig.tee.sound(&OpusFrame {
        seq: 7,
        ts: 35,
        data: vec![9; 80],
    });
    assert!(!rig.tee.picture(&pic(4, false)));
    let m = next(&mut s).await;
    assert_eq!(m[..2], [PICTURE, IDR]);
    assert_eq!(m[2..10], 1003u64.to_le_bytes());
    assert_eq!(m[10..], [3; 3000]);
    let m = next(&mut s).await;
    assert_eq!((m[0], &m[1..5]), (SOUND, &35u32.to_le_bytes()[..]));
    assert_eq!(m[5..], [9; 80]);
    assert_eq!(next(&mut s).await[..2], [PICTURE, 0]);

    // A viewer needs one later on.
    say(&mut s, &[WANT_KEY]).await;
    sleep(Duration::from_millis(400)).await;
    assert!(rig.tee.picture(&pic(5, false)));
    assert!(!rig.tee.picture(&pic(6, false)));
}

#[tokio::test]
async fn a_reader_that_stops_costs_the_stream_nothing() {
    let mut rig = Rig::new();
    let mut s = rig.accept().await;
    let mut asked = 0;
    for i in 1..=300 {
        asked += u32::from(rig.tee.picture(&pic(i, i == 1)));
        tokio::task::yield_now().await;
    }
    // Longer than a key frame may be asked for again.
    for i in 1..=10 {
        sleep(Duration::from_millis(100)).await;
        asked += u32::from(rig.tee.picture(&pic(i, false)));
    }
    assert_eq!(asked, 0, "a key frame it could not take");
    // What it reads now has no hole before the next key frame.
    let mut last = 0;
    while let Ok(Some(m)) = timeout(Duration::from_millis(200), read(&mut s)).await {
        assert_eq!(m[10], last + 1, "a frame is missing");
        last = m[10];
    }
    assert!(last > 0);
    assert!(rig.tee.picture(&pic(200, false)), "it reads again");
    assert!(!rig.tee.picture(&pic(201, false)), "asked for already");
    assert!(!rig.tee.picture(&pic(202, true)));
    assert_eq!(next(&mut s).await[..2], [PICTURE, IDR]);
}

#[tokio::test]
async fn only_a_pad_comes_back() {
    let mut rig = Rig::new();
    let mut s = rig.accept().await;
    say(&mut s, &pad(A | GUIDE)).await;
    assert_eq!(rig.host_gets().await, Some(A.into()), "without Guide");
    // The frames of the page's own input stream, a pad of a wrong length, and nothing at all.
    for m in [
        &[0x10, 0x41, 1, 0][..],
        &[0x12, 1, 1],
        &[0x17, 0, 0, 0, 0],
        &pad(A)[..12],
        &[PAD_GONE, 0],
        &[],
    ] {
        say(&mut s, m).await;
    }
    say(&mut s, &[PAD_GONE]).await;
    assert_eq!(rig.host_gets().await, Some(0));
    assert_eq!(rig.host_gets().await, None, "the pad is taken out");
    // A length that cannot be ends the connection, and the next one works.
    s.write_u32_le(1 << 30).await.unwrap();
    assert!(timeout(WAIT, read(&mut s)).await.unwrap().is_none());
    let mut s = rig.accept().await;
    say(&mut s, &pad(A)).await;
    assert_eq!(rig.host_gets().await, Some(A.into()));
}

#[tokio::test]
async fn a_held_button_is_let_go_when_the_other_side_is_silent_or_gone() {
    let mut rig = Rig::new();
    let mut s = rig.accept().await;
    say(&mut s, &pad(A)).await;
    assert_eq!(rig.host_gets().await, Some(A.into()));
    let t = std::time::Instant::now();
    assert_eq!(rig.host_gets().await, Some(0), "silent");
    assert!(t.elapsed() >= HOLD_TIMEOUT - Duration::from_millis(100));
    say(&mut s, &pad(A)).await;
    assert_eq!(rig.host_gets().await, Some(A.into()));
    drop(s);
    assert_eq!(rig.host_gets().await, Some(0));
    assert_eq!(rig.host_gets().await, None);
}

#[tokio::test]
async fn the_stream_does_not_need_anyone_there_and_its_end_ends_the_line() {
    let mut rig = Rig::new();
    let mut s = rig.accept().await;
    drop(rig.tee);
    assert!(timeout(WAIT, read(&mut s)).await.unwrap().is_none());
    // A path nobody listens on.
    std::fs::remove_file(&rig.path).unwrap();
    rig.tee = Tee::start(rig.path.clone(), &cfg(Codec::H264), rig.input.clone());
    sleep(Duration::from_millis(50)).await;
    assert!(!rig.tee.picture(&pic(1, false)));
}
