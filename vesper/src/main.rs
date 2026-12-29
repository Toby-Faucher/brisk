//! brisk-vesper: shows the running brisk stream in a Vesper call, and hands the player's gamepad to the bridge
//! (docs/game-night.md). It waits for a stream, says to the Vesper server that there is a game, and joins the call that
//! wants it. It has a token of its own there, which is good for this and nothing else.

mod bridge;
mod call;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};

use bridge::{Bridge, Media};
use call::{Call, Event, Send};

type Error = Box<dyn std::error::Error + std::marker::Send + Sync>;

const LOST: &str = "the media connection to the call broke, so the game left the call. In Vesper, bring it in again";
const AGAIN: Duration = Duration::from_secs(5);
/// The most the server takes for a message.
const TAKES: Duration = Duration::from_secs(5);
/// The server pings every 25 s or so.
const SILENT: Duration = Duration::from_secs(90);

/// What the Vesper server says on `/ws/game` (`ToGame` in its `crates/vesper-protocol/src/game.rs`).
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Order {
    Open,
    Close,
    Answer { sdp: String },
    Watchers { count: u32 },
}

/// What it hears (`FromGame` there).
#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Say<'a> {
    Ready,
    Join { offer: &'a str },
    Share { fps: u8, bitrate_kbps: u32 },
}

/// A rate that does not fit the server's field is far over its limit too, and it says so to the host.
fn share(fps: u16, bitrate_kbps: u32) -> Say<'static> {
    let fps = fps.try_into().unwrap_or(u8::MAX);
    Say::Share { fps, bitrate_kbps }
}

struct Config {
    sock: PathBuf,
    url: String,
    token: String,
    media: Option<SocketAddr>,
}

impl Config {
    /// `BRISK_VESPER_SOCK`, `BRISK_VESPER_SERVER`, `BRISK_VESPER_TOKEN_FILE` and `BRISK_VESPER_MEDIA` (docs/env.md).
    fn from_env() -> Result<Config, String> {
        let var = |k: &str| std::env::var(k).map_err(|_| format!("{k} is not set"));
        let url = var("BRISK_VESPER_SERVER")?;
        private(&url)?;
        let file = var("BRISK_VESPER_TOKEN_FILE")?;
        // The error names the file, never what is in it.
        let token = std::fs::read_to_string(&file).map_err(|e| format!("{file}: {e}"))?;
        let media = std::env::var("BRISK_VESPER_MEDIA").ok();
        Ok(Config {
            sock: var("BRISK_VESPER_SOCK")?.into(),
            url,
            token: token.trim().to_owned(),
            media: media
                .map(|v| v.parse().map_err(|_| "BRISK_VESPER_MEDIA is not ip:port"))
                .transpose()?,
        })
    }
}

/// The token is sent to `url`, so it goes over TLS, or stays on this machine.
fn private(url: &str) -> Result<(), String> {
    let uri = url
        .into_client_request()
        .map_err(|e| format!("BRISK_VESPER_SERVER: {e}"))?;
    let host = uri.uri().host().unwrap_or_default();
    match uri.uri().scheme_str() {
        Some("wss") => Ok(()),
        Some("ws") if ["localhost", "127.0.0.1", "[::1]"].contains(&host) => Ok(()),
        _ => Err("BRISK_VESPER_SERVER must start with wss://".into()),
    }
}

/// The answer with the relay's address replaced by `to`, for a machine next to the server that cannot use the public one.
fn nearer(sdp: &str, to: SocketAddr) -> String {
    let line = |l: &str| {
        let mut f: Vec<&str> = l.split(' ').collect();
        let (ip, port) = (to.ip().to_string(), to.port().to_string());
        if l.starts_with("a=candidate:") && f.len() > 5 {
            (f[4], f[5]) = (&ip, &port);
        }
        f.join(" ")
    };
    sdp.split("\r\n").map(line).collect::<Vec<_>>().join("\r\n")
}

/// The call this is in.
struct Show {
    call: Call,
    /// Everyone may see it: the picture runs once the relay is reached.
    shared: bool,
    watchers: u32,
}

impl Show {
    fn start(server: SocketAddr) -> Result<Show, String> {
        Ok(Show {
            call: Call::start(server)?,
            shared: false,
            watchers: 0,
        })
    }
}

async fn event(show: &mut Option<Show>) -> Event {
    match show {
        Some(s) => s.call.event().await,
        None => std::future::pending().await,
    }
}

/// One connection to the server. `Ok`: the stream is over.
async fn session(cfg: &Config, b: &mut Bridge) -> Result<(), Error> {
    let mut req = cfg.url.as_str().into_client_request()?;
    let mut bearer: HeaderValue = format!("Bearer {}", cfg.token).parse()?;
    bearer.set_sensitive(true);
    req.headers_mut().insert("authorization", bearer);
    let host = req.uri().host().ok_or("the server has no name")?;
    let tls = req.uri().scheme_str() == Some("wss");
    let port = req.uri().port_u16().unwrap_or(if tls { 443 } else { 80 });
    let server = match cfg.media {
        Some(m) => m,
        None => tokio::net::lookup_host((host.trim_matches(['[', ']']), port))
            .await?
            .next()
            .ok_or("the server has no address")?,
    };
    let (mut ws, _) = tokio::time::timeout(TAKES, tokio_tungstenite::connect_async(req)).await??;
    macro_rules! say {
        ($m:expr) => {
            tokio::time::timeout(TAKES, ws.send(Message::text(serde_json::to_string(&$m)?)))
                .await??
        };
    }
    say!(Say::Ready);
    println!("ready for a call");

    let mut show: Option<Show> = None;
    let mut heard = Instant::now();
    loop {
        tokio::select! {
            m = b.next() => {
                let Some(m) = m else { return Ok(()) };
                let Some(s) = show.as_ref().filter(|s| s.shared && s.watchers > 0) else { continue };
                s.call.send(match m {
                    Media::Picture { at_ns, data } => Send::Picture { at_ns, data },
                    Media::Sound { ts, data } => Send::Sound { ts, data },
                }).await;
            }
            e = event(&mut show) => match e {
                Event::Connected => {
                    say!(share(b.fps, b.kbps));
                    if let Some(s) = &mut show {
                        s.shared = true;
                    }
                }
                Event::WantKey => b.want_key().await?,
                Event::Pad(p) => b.pad(p).await?,
                // The server takes a game out of the call when it joins twice, so nobody plays on through a break. Leaving
                // says the same sooner.
                Event::Lost => return Err(LOST.into()),
            },
            m = ws.next() => {
                heard = Instant::now();
                let text = match m {
                    Some(Ok(Message::Text(t))) => t,
                    Some(Ok(Message::Close(_))) | None => return Err("the server closed the connection".into()),
                    Some(Ok(_)) => continue,
                    Some(Err(e)) => return Err(e.into()),
                };
                match serde_json::from_str(&text)? {
                    Order::Open => {
                        println!("a call wants the game");
                        let s = show.insert(Show::start(server)?);
                        say!(Say::Join { offer: &s.call.offer });
                    }
                    Order::Close => {
                        println!("the call is done with the game");
                        show = None;
                        b.pad(None).await?;
                    }
                    Order::Answer { sdp } => if let Some(s) = &show {
                        s.call.send(Send::Answer(cfg.media.map_or_else(|| sdp.clone(), |to| nearer(&sdp, to)))).await;
                    },
                    Order::Watchers { count } => if let Some(s) = &mut show {
                        s.watchers = count;
                    },
                }
            }
            _ = tokio::time::sleep_until(heard + SILENT) => return Err("nothing from the server".into()),
        }
    }
}

async fn run(cfg: Config) -> Result<(), String> {
    let l = bridge::listen(&cfg.sock).map_err(|e| format!("{}: {e}", cfg.sock.display()))?;
    println!("waiting for a stream");
    loop {
        let (s, _) = l.accept().await.map_err(|e| e.to_string())?;
        let mut b = match Bridge::open(s).await {
            Ok(b) => b,
            Err(e) => {
                eprintln!("brisk-vesper: {e}");
                continue;
            }
        };
        println!("a stream runs: {} fps, {} kbps", b.fps, b.kbps);
        'stream: while let Err(e) = session(&cfg, &mut b).await {
            eprintln!("brisk-vesper: {e}");
            // Whatever was pressed: the player is out of reach.
            let _ = b.pad(None).await;
            let again = Instant::now() + AGAIN;
            loop {
                match tokio::time::timeout_at(again, b.next()).await {
                    Ok(Some(_)) => {}
                    Ok(None) => break 'stream,
                    Err(_) => break,
                }
            }
        }
        println!("the stream is over");
    }
}

fn main() -> ExitCode {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let r = Config::from_env().and_then(|cfg| {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        rt.block_on(run(cfg))
    });
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("brisk-vesper: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::AsyncWriteExt;

    use super::*;

    #[test]
    fn the_token_never_goes_out_in_the_clear() {
        for ok in [
            "wss://vesper.example/ws/game",
            "ws://127.0.0.1:8080/ws/game",
            "ws://localhost:1/ws/game",
        ] {
            assert_eq!(private(ok), Ok(()), "{ok}");
        }
        for no in [
            "ws://vesper.example/ws/game",
            "ws://127.0.0.1.example/",
            "http://vesper.example/",
            "vesper.example",
        ] {
            assert!(private(no).is_err(), "{no}");
        }
    }

    #[test]
    fn only_the_candidates_address_changes() {
        let sdp = "v=0\r\nc=IN IP4 0.0.0.0\r\na=candidate:1 1 udp 2130706175 203.0.113.9 40000 typ host\r\n";
        let to = "192.0.2.5:40001".parse().unwrap();
        assert_eq!(
            nearer(sdp, to),
            sdp.replace("203.0.113.9 40000", "192.0.2.5 40001")
        );
    }

    #[test]
    fn the_words_are_the_servers() {
        let json = |s: Say| serde_json::to_string(&s).unwrap();
        assert_eq!(json(Say::Ready), r#"{"type":"ready"}"#);
        assert_eq!(
            json(Say::Join { offer: "v=0" }),
            r#"{"type":"join","offer":"v=0"}"#
        );
        assert_eq!(
            json(share(60, 20_000)),
            r#"{"type":"share","fps":60,"bitrate_kbps":20000}"#
        );
        assert_eq!(
            json(share(360, 20_000)),
            r#"{"type":"share","fps":255,"bitrate_kbps":20000}"#
        );
        for (order, want) in [
            (r#"{"type":"open"}"#, "Open"),
            (r#"{"type":"close"}"#, "Close"),
            (r#"{"type":"watchers","count":2}"#, "Watchers { count: 2 }"),
        ] {
            let o: Order = serde_json::from_str(order).unwrap();
            assert_eq!(format!("{o:?}"), want);
        }
    }
    #[tokio::test]
    async fn a_broken_media_connection_ends_the_game_and_is_not_joined_again() {
        let (near, mut far) = tokio::net::UnixStream::pair().unwrap();
        // The bridge's hello: version 1, 1920x1080 at 60 fps and 20 Mbit/s.
        let hello = [12, 0, 0, 0, 1, 1, 128, 7, 56, 4, 60, 0, 32, 78, 0, 0];
        far.write_all(&hello).await.unwrap();
        let mut b = Bridge::open(near).await.unwrap();
        assert_eq!((b.fps, b.kbps), (60, 20_000));

        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let cfg = Config {
            sock: PathBuf::new(),
            url: format!("ws://{}/ws/game", l.local_addr().unwrap()),
            token: "test-token-1".into(),
            media: None,
        };
        // A server that wants the game, and whose answer no connection can come of.
        let server = async {
            let (tcp, _) = l.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
            for order in [r#"{"type":"open"}"#, r#"{"type":"answer","sdp":"none"}"#] {
                ws.send(Message::text(order)).await.unwrap();
            }
            let mut said = Vec::new();
            while let Some(Ok(Message::Text(m))) = ws.next().await {
                let m: serde_json::Value = serde_json::from_str(&m).unwrap();
                said.push(m["type"].as_str().unwrap().to_owned());
                if said.len() > 2 {
                    break;
                }
            }
            said
        };
        let both = async { tokio::join!(session(&cfg, &mut b), server) };
        let (ended, said) = tokio::time::timeout(TAKES, both).await.unwrap();
        assert_eq!(ended.unwrap_err().to_string(), LOST);
        assert_eq!(said, ["ready", "join"]);
    }
}
