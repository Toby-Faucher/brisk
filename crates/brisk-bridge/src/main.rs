//! brisk-bridge: launches a Sunshine session with the brisk tap and forwards its H.264 or HEVC frames
//! to a browser over WebTransport (one uni stream per frame, see `session.rs`).
//!
//!   brisk-bridge --host HOST (--app ID | --app-name TITLE) --listen IP:PORT --cert PEM --key PEM
//!                [--config DIR] [--secs N] [--page URL] [--take-over]
//!                [--width N] [--height N] [--fps N] [--bitrate-kbps N] [--auto-bitrate] [--codec h264|hevc]
//!
//! --app-name looks the id up in Sunshine's app list by title, ignoring case; without such an app
//! the bridge prints `noapp` and the title, and exits.
//!
//! Stream settings, with defaults: --width and --height 320..=3840 (1920x1080), --fps 24..=144
//! (60), --bitrate-kbps 1000..=150000 (20000), --codec h264 or hevc (h264).
//! --auto-bitrate lowers the bitrate while the link is too slow for it (see `rate.rs`); needs the
//! patched Sunshine's live bitrate, and keeps --bitrate-kbps without it.
//!
//! --listen must be a Tailscale or loopback IP (not 0.0.0.0). --cert/--key: an ECDSA P-256
//! certificate valid for at most 14 days (Chrome's rule for `serverCertificateHashes`; see
//! scripts/brisk-up.sh). The bridge prints the page URL with the session token and the
//! certificate hash. --secs stops after N seconds (default: until SIGINT/SIGTERM/SIGHUP or the
//! host ends the session). At exit it prints the latency report and the M2 gate.

#![forbid(unsafe_code)]

use brisk_bridge::rate::RateControl;
use brisk_bridge::session::{AudioRx, Report, forward};
use brisk_bridge::vesper::Tee;
use brisk_bridge::{input, wt};
use brisk_client::control::ControlSession;
use brisk_client::identity::{ServerCert, default_config_dir, load_identity};
use brisk_client::rtsp::StreamPorts;
use brisk_client::session::{Session, TakeOver};
use brisk_client::stop::Stop;
use brisk_client::stream::{StreamRx, media_setup, race};
use brisk_client::tap::{TapListener, tap_path};
use brisk_client::{Error, StderrLog, SystemRng};
use brisk_proto::http::App;
use brisk_proto::pair::Rng;
use brisk_proto::sdp::{Codec, SS_ENC_AUDIO, StreamConfig};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use sha2::{Digest, Sha256};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

/// Audio datagrams waiting for the forward loop (64 = 160 ms of packets plus parity).
const AUDIO_QUEUE: usize = 64;

const USAGE: &str = "usage: brisk-bridge --host HOST (--app ID | --app-name TITLE) --listen IP:PORT --cert PEM --key PEM [--config DIR] [--secs N] [--page URL] [--take-over] [--width N] [--height N] [--fps N] [--bitrate-kbps N] [--auto-bitrate] [--codec h264|hevc]";

/// Which Sunshine app to stream.
#[derive(Clone, Debug, PartialEq)]
enum AppRef {
    Id(u32),
    Title(String),
}

struct Args {
    host: String,
    app: AppRef,
    listen: SocketAddr,
    cert: PathBuf,
    key: PathBuf,
    config: PathBuf,
    secs: Option<u64>,
    page: String,
    take_over: bool,
    width: u16,
    height: u16,
    fps: u16,
    bitrate_kbps: u32,
    auto_bitrate: bool,
    codec: Codec,
}

fn parse_args() -> Result<Args, String> {
    parse_from(std::env::args().skip(1))
}

fn parse_from(args: impl Iterator<Item = String>) -> Result<Args, String> {
    let (mut host, mut app, mut listen, mut cert, mut key, mut config, mut secs) =
        (None, None, None, None, None, None, None);
    let mut page = "http://localhost:8443/".to_owned();
    let mut take_over = false;
    let mut auto_bitrate = false;
    let (mut width, mut height, mut fps, mut bitrate_kbps) = (1920, 1080, 60, 20000);
    let mut codec = Codec::H264;
    let mut it = args;
    while let Some(a) = it.next() {
        let mut val = || it.next().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--host" => host = Some(val()?),
            "--app" => {
                let id = val()?.parse().map_err(|_| "--app must be a number")?;
                app = Some(AppRef::Id(id));
            }
            "--app-name" => app = Some(AppRef::Title(val()?)),
            "--listen" => listen = Some(val()?.parse().map_err(|_| "--listen must be IP:PORT")?),
            "--cert" => cert = Some(PathBuf::from(val()?)),
            "--key" => key = Some(PathBuf::from(val()?)),
            "--config" => config = Some(PathBuf::from(val()?)),
            "--secs" => secs = Some(val()?.parse().map_err(|_| "--secs must be a number")?),
            "--page" => page = val()?,
            "--take-over" => take_over = true,
            "--width" => width = ranged(&a, val()?, 320, 3840)? as u16,
            "--height" => height = ranged(&a, val()?, 320, 3840)? as u16,
            "--fps" => fps = ranged(&a, val()?, 24, 144)? as u16,
            "--bitrate-kbps" => bitrate_kbps = ranged(&a, val()?, 1000, 150000)?,
            "--auto-bitrate" => auto_bitrate = true,
            "--codec" => {
                codec = match val()?.as_str() {
                    "h264" => Codec::H264,
                    "hevc" => Codec::Hevc,
                    _ => return Err("--codec must be h264 or hevc".into()),
                }
            }
            _ => return Err(format!("unexpected argument {a:?}")),
        }
    }
    let config = config
        .or_else(default_config_dir)
        .ok_or("no --config, XDG_CONFIG_HOME or HOME")?;
    Ok(Args {
        host: host.ok_or("missing --host")?,
        app: app.ok_or("missing --app or --app-name")?,
        listen: listen.ok_or("missing --listen")?,
        cert: cert.ok_or("missing --cert")?,
        key: key.ok_or("missing --key")?,
        config,
        secs,
        page,
        take_over,
        width,
        height,
        fps,
        bitrate_kbps,
        auto_bitrate,
        codec,
    })
}

fn ranged(flag: &str, v: String, lo: u32, hi: u32) -> Result<u32, String> {
    v.parse()
        .ok()
        .filter(|n| (lo..=hi).contains(n))
        .ok_or(format!("{flag} must be a number in {lo}..={hi}"))
}

/// Lower-case hex for the page URL (token, certificate hash).
fn hex_lower(b: &[u8]) -> String {
    brisk_proto::pair::hex(b).to_ascii_lowercase()
}

/// The `stopping` line hostd and people see when a stop request ends the stream.
fn stopping(stop: &Stop) {
    println!(
        "{}: stopping",
        stop.first().expect("only called after a request")
    );
}

/// The id of the app titled `title`, ignoring case. Sunshine derives ids from each app's entry, so
/// they differ between machines; the title does not.
fn find_app(apps: &[App], title: &str) -> Option<u32> {
    apps.iter()
        .find(|a| a.title.trim().eq_ignore_ascii_case(title.trim()))
        .map(|a| a.id)
}

async fn run(a: Args) -> brisk_client::Result<()> {
    let mut stop = Stop::on_signals()?;
    let setup = |e: String| Error::Setup(e);
    let certs: Vec<CertificateDer<'static>> = CertificateDer::pem_file_iter(&a.cert)
        .and_then(|i| i.collect())
        .map_err(|e| setup(format!("--cert {}: {e}", a.cert.display())))?;
    let key = PrivateKeyDer::from_pem_file(&a.key)
        .map_err(|e| setup(format!("--key {}: {e}", a.key.display())))?;
    let hash = hex_lower(&Sha256::digest(
        certs
            .first()
            .ok_or(setup("--cert has no certificate".into()))?,
    ));
    let ep = wt::endpoint(a.listen, certs, key)?;
    let mut t = [0u8; 16];
    SystemRng.fill(&mut t);
    let token = hex_lower(&t);
    let wt_url = format!("https://{}/{token}", a.listen);
    println!("listening\t{} (udp)", a.listen);
    println!("page\t{}?wt={wt_url}&hash={hash}", a.page);

    let dir = a.config.join("identity");
    let server = ServerCert::load(&dir)?;
    let ident = load_identity(&dir)?;
    let mut s = Session::new(&a.host);
    let info = s.serverinfo(None).await?;
    // H.264 is not checked, so its path stays as it was.
    if a.codec == Codec::Hevc && !info.supports(Codec::Hevc) {
        return Err(setup(format!(
            "Sunshine reports no HEVC support on this GPU (ServerCodecModeSupport {:#x})",
            info.codec_mode_support
        )));
    }
    let app = match &a.app {
        AppRef::Id(id) => *id,
        AppRef::Title(title) => {
            let apps = s.applist(&ident, &server).await?;
            find_app(&apps, title).ok_or_else(|| {
                println!("noapp\t{title}"); // hostd tells the page
                let have: Vec<&str> = apps.iter().map(|a| a.title.as_str()).collect();
                setup(format!("Sunshine has no app {title:?}, only {have:?}"))
            })?
        }
    };
    let cfg = StreamConfig {
        width: a.width,
        height: a.height,
        fps: a.fps,
        bitrate_kbps: a.bitrate_kbps,
        codec: a.codec,
        packet_size: 1392,
        fec_percent: 20,
        enc_flags: SS_ENC_AUDIO,
        tap: true,
    };
    let path = tap_path().ok_or(setup("no BRISK_TAP_SOCK or XDG_RUNTIME_DIR".into()))?;
    // Bound before the launch: Sunshine connects right after the first video ping.
    let listener = TapListener::bind(&path)?;
    let mut report = Report::default();
    let start = Instant::now();
    let deadline = start
        + a.secs
            .map_or(Duration::from_secs(365 * 86400), Duration::from_secs);
    let (host, ep, token, asked, rep) = (a.host.clone(), &ep, &token, &cfg, &mut report);
    let during = |p: StreamPorts, mut stop: Stop| async move {
        let mut id = [0u8; 4];
        SystemRng.fill(&mut id);
        let up = stop.unless(async {
            let (addr, cd, av) = media_setup(&host, &p).await?;
            let c =
                ControlSession::connect(addr, cd, p.key.rikey, u32::from_le_bytes(id), Some(av))
                    .await?;
            Ok::<_, Error>((c, cd))
        });
        let Some(up) = up.await else {
            stopping(&stop);
            return Ok(());
        };
        let (mut c, cd) = up?;
        let r = async {
            let mut rx = StreamRx::new(p.enc_flags, p.key.rikey, p.key.rikeyid, None)?;
            let Some(raced) = stop.unless(race(&mut c, &listener, cd, cfg.codec, &mut rx)).await
            else {
                stopping(&stop);
                return Ok(());
            };
            let Some(mut tap) = raced? else {
                return Err(Error::Setup(
                    "Sunshine sent RTP, not the tap: is the brisk build running? (scripts/sunshine-brisk.sh status)".into(),
                ));
            };
            println!("tap\tconnected at {:.1}s", start.elapsed().as_secs_f32());
            let h = c.handle();
            let inp = std::sync::Arc::new(input::Shared::default());
            c.on_feedback({
                let inp = inp.clone();
                move |m| inp.rumble(m) // to the viewer's input stream (input::write_rumble)
            });
            // Audio stays on Sunshine's RTP path; RTP video must stay at 0 in tap mode.
            let (atx, mut arx_q) = tokio::sync::mpsc::channel(AUDIO_QUEUE);
            let mut queue_full = 0;
            let mut sink = |i: usize, d: &[u8], _: Instant| {
                if i == 1 && atx.try_send(bytes::Bytes::copy_from_slice(d)).is_err() {
                    queue_full += 1;
                }
                false
            };
            let run = c.run_until_with(deadline, &mut sink);
            let mut arx = AudioRx::new(p.enc_flags, p.key.rikey, p.key.rikeyid);
            let rate = a.auto_bitrate.then(|| RateControl::new(cfg.fps));
            let tee = Tee::from_env(asked, &inp);
            let r = tokio::select! {
                r = run => r,
                r = forward(&mut tap, ep, token, &h, &mut arx_q, &mut arx, &inp, cfg.fps, rate, tee, rep) => r,
                r = input::send_loop(&inp, |ev| h.send_input(ev)) => r,
                _ = stop.requested() => {
                    stopping(&stop);
                    Ok(())
                }
            };
            rep.audio.queue_full = queue_full;
            // No stuck keys on the host: release what the browser still holds (Sunshine also
            // resets its input state when the session ends, input.cpp `reset`).
            for ev in inp.with(input::InputQueue::shutdown) {
                if !c.is_open() || c.send_input(&ev).await.is_err() {
                    break;
                }
            }
            rep.input = inp.with(|q| q.stats);
            r
        }
        .await;
        let r = r.and_then(|()| match c.is_open() {
            true => Ok(()),
            false => Err(Error::Session(format!(
                "host ended the session: {:?}",
                c.stats.termination
            ))),
        });
        let d = c.disconnect().await;
        r?;
        d.map(|_| ())
    };
    let r = s
        .launch_session_until(
            &mut stop,
            &ident,
            &server,
            app,
            &info.app_version,
            &cfg,
            if a.take_over {
                TakeOver::Replace
            } else {
                TakeOver::Refuse
            },
            during,
        )
        .await;
    wt::shut_down(ep).await;
    println!("{report}");
    if s.launch_confirmed() {
        println!("session\tended after {:.1}s", start.elapsed().as_secs_f32());
    }
    r
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let _ = tracing::subscriber::set_global_default(StderrLog);
    let a = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match run(a).await {
        Ok(()) => ExitCode::SUCCESS,
        // Same exit status as brisk-probe: a second stop request cut the cleanup short.
        Err(e @ Error::Abandoned(_)) => {
            eprintln!("error: {e}");
            ExitCode::from(130)
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(extra: &[&str]) -> Result<Args, String> {
        let base = "--host h --app 1 --listen 127.0.0.1:4433 --cert c --key k --config /x";
        let v = base
            .split(' ')
            .chain(extra.iter().copied())
            .map(String::from);
        parse_from(v.collect::<Vec<_>>().into_iter())
    }

    #[test]
    fn parses_quality_flags() {
        let a = parse(&[
            "--width",
            "2560",
            "--height",
            "1440",
            "--fps",
            "120",
            "--bitrate-kbps",
            "40000",
        ])
        .unwrap();
        assert_eq!(
            (a.width, a.height, a.fps, a.bitrate_kbps),
            (2560, 1440, 120, 40000)
        );
    }

    #[test]
    fn the_app_is_an_id_or_a_title() {
        assert_eq!(parse(&[]).unwrap().app, AppRef::Id(1));
        let named = parse(&["--app-name", "Desktop"]).unwrap().app;
        assert_eq!(named, AppRef::Title("Desktop".into()));
        let app = |id, title: &str| App {
            id,
            title: title.into(),
        };
        let apps = [app(7, "Steam Big Picture"), app(9, "desktop ")];
        assert_eq!(find_app(&apps, "Desktop"), Some(9));
        assert_eq!(find_app(&apps, "Desk"), None);
    }

    #[test]
    fn rejects_out_of_range_fps() {
        assert!(parse(&["--fps", "500"]).is_err());
        assert!(parse(&["--bitrate-kbps", "999"]).is_err());
        assert!(parse(&["--width", "abc"]).is_err());
    }

    #[test]
    fn auto_bitrate_is_off_unless_asked() {
        assert!(!parse(&[]).unwrap().auto_bitrate);
        assert!(parse(&["--auto-bitrate"]).unwrap().auto_bitrate);
    }

    #[test]
    fn codec_flag_defaults_to_h264() {
        assert_eq!(parse(&[]).unwrap().codec, Codec::H264);
        assert_eq!(parse(&["--codec", "h264"]).unwrap().codec, Codec::H264);
        assert_eq!(parse(&["--codec", "hevc"]).unwrap().codec, Codec::Hevc);
        assert!(parse(&["--codec", "av1"]).is_err());
        assert!(parse(&["--codec"]).is_err());
    }

    #[test]
    fn defaults_are_1080p60_20mbps() {
        let a = parse(&[]).unwrap();
        assert_eq!(
            (a.width, a.height, a.fps, a.bitrate_kbps),
            (1920, 1080, 60, 20000)
        );
    }
}
