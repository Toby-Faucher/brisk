//! The Unix socket `brisk-bridge` connects to while a stream runs. The messages are those of
//! `crates/brisk-bridge/src/vesper.rs`, which describes them.

use std::io;
use std::path::Path;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::unix::OwnedWriteHalf;
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::mpsc;

const VERSION: u8 = 1;
const HELLO: u8 = 1;
const PICTURE: u8 = 2;
const SOUND: u8 = 3;
const WANT_KEY: u8 = 1;
const PAD: u8 = 2;
const PAD_GONE: u8 = 3;

/// The largest message: a key frame at the highest bitrate is well under this.
const LONGEST: usize = 16 << 20;
/// Messages read ahead. A call that is slower than the stream backs up to the bridge, which leaves frames out.
const AHEAD: usize = 4;
const HELLO_WAIT: Duration = Duration::from_secs(5);

pub enum Media {
    Picture {
        /// CLOCK_MONOTONIC ns of the capture.
        at_ns: u64,
        data: Vec<u8>,
    },
    /// `ts` in ms, on the sound's own clock.
    Sound { ts: u32, data: Vec<u8> },
}

/// A running stream.
pub struct Bridge {
    pub fps: u16,
    pub kbps: u32,
    media: mpsc::Receiver<Media>,
    w: OwnedWriteHalf,
}

/// Listens at `path`, for this user only.
pub fn listen(path: &Path) -> io::Result<UnixListener> {
    use std::os::unix::fs::PermissionsExt;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let l = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(l)
}

fn bad(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

async fn read(r: &mut (impl AsyncReadExt + Unpin)) -> io::Result<Vec<u8>> {
    let n = r.read_u32_le().await? as usize;
    if n == 0 || n > LONGEST {
        return Err(bad("a message of a length that cannot be"));
    }
    let mut m = vec![0; n];
    r.read_exact(&mut m).await?;
    Ok(m)
}

fn media(mut m: Vec<u8>) -> io::Result<Media> {
    match (m[0], m.len()) {
        (PICTURE, 11..) => {
            let at_ns = u64::from_le_bytes(m[2..10].try_into().expect("8 bytes"));
            m.drain(..10);
            Ok(Media::Picture { at_ns, data: m })
        }
        (SOUND, 6..) => {
            let ts = u32::from_le_bytes(m[1..5].try_into().expect("4 bytes"));
            m.drain(..5);
            Ok(Media::Sound { ts, data: m })
        }
        _ => Err(bad("an unknown message")),
    }
}

impl Bridge {
    /// Reads what kind of stream it is, then its frames in the background.
    pub async fn open(s: UnixStream) -> io::Result<Bridge> {
        let (r, w) = s.into_split();
        let mut r = BufReader::with_capacity(1 << 16, r);
        let m = tokio::time::timeout(HELLO_WAIT, read(&mut r)).await??;
        if m.len() != 12 || m[..2] != [HELLO, VERSION] {
            return Err(bad("the bridge is of another version"));
        }
        let fps = u16::from_le_bytes([m[6], m[7]]);
        let kbps = u32::from_le_bytes(m[8..].try_into().expect("4 bytes"));
        let (tx, media_rx) = mpsc::channel(AHEAD);
        tokio::spawn(async move {
            while let Ok(m) = read(&mut r).await.and_then(media) {
                if tx.send(m).await.is_err() {
                    break;
                }
            }
        });
        Ok(Bridge {
            fps,
            kbps,
            media: media_rx,
            w,
        })
    }

    /// The next frame or packet; `None` when the stream is over.
    pub async fn next(&mut self) -> Option<Media> {
        self.media.recv().await
    }

    async fn say(&mut self, m: &[u8]) -> io::Result<()> {
        let mut f = (m.len() as u32).to_le_bytes().to_vec();
        f.extend_from_slice(m);
        self.w.write_all(&f).await
    }

    pub async fn want_key(&mut self) -> io::Result<()> {
        self.say(&[WANT_KEY]).await
    }

    /// The player's pad as it is now, or `None`: nobody plays.
    pub async fn pad(&mut self, state: Option<[u8; 12]>) -> io::Result<()> {
        match state {
            None => self.say(&[PAD_GONE]).await,
            Some(s) => {
                let mut m = [PAD; 13];
                m[1..].copy_from_slice(&s);
                self.say(&m).await
            }
        }
    }
}
