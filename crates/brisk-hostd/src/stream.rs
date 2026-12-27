//! The bridge supervisor: at most one `brisk-bridge` child, start/stop serialized, plus the
//! `steam://` commands. The bridge's wt URL carries its own `--listen` address (`BRISK_LISTEN`,
//! else the tailscale IP looked up at each start, see `resolve_listen`).

use crate::apps::Waits;
use crate::config::Config;
use crate::desktop::{Desktop, Mode, View};
use crate::game::{Game, GameId, Source};
use crate::host::Runner;
use crate::play::{Host, Limits, Play, PlayInfo};
use crate::sessions::{Report, SessionRec, Sessions, now_ms};
use crate::source::of;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::PathBuf;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::{oneshot, watch};

/// A named set of stream quality settings.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Preset {
    /// Balanced's bitrate, which the bridge lowers while the connection is too slow for it.
    Auto,
    Fast,
    Balanced,
    Crisp,
    Custom,
}

/// The bridge's `--codec` value; H.264 unless the page asks for HEVC.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Codec {
    #[default]
    H264,
    Hevc,
}

impl Codec {
    fn flag(self) -> &'static str {
        match self {
            Codec::H264 => "h264",
            Codec::Hevc => "hevc",
        }
    }
}

/// What a client asks for when it starts a stream.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamReq {
    pub preset: Preset,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<u32>,
    pub bitrate_kbps: Option<u32>,
    #[serde(default)]
    pub codec: Codec,
    /// Set on a fresh start from a game; the page omits both for a quality change. `id` is the new
    /// string id (or a bare number); `appid` is the old numeric field, still read.
    pub appid: Option<u32>,
    pub id: Option<RawId>,
}

/// A game id as a request carries it: text (`steam:620`) or a bare number.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum RawId {
    Num(u32),
    Text(String),
}

impl RawId {
    /// The id as text.
    pub fn text(&self) -> String {
        match self {
            RawId::Num(n) => n.to_string(),
            RawId::Text(t) => t.clone(),
        }
    }
}

/// The size a named preset streams at when the page sends none.
const BASE: [u32; 2] = [1920, 1080];
/// The bridge's accepted ranges (brisk-bridge's parse_args).
const PX: std::ops::RangeInclusive<u32> = 320..=3840;
const KBPS: std::ops::RangeInclusive<u32> = 1000..=150000;

/// A named preset's bitrate at 1920x1080, scaled by pixel count to `w`x`h`: linear in pixels,
/// rounded to whole Mbps, inside the bridge's range. Balanced (20 Mbps) at 2560x1440 is 36 Mbps.
pub fn scaled_kbps(base_kbps: u32, w: u32, h: u32) -> u32 {
    let px = u64::from(w) * u64::from(h);
    let base_px = u64::from(BASE[0]) * u64::from(BASE[1]);
    let kbps = u64::from(base_kbps) * px / base_px;
    let mbps = (kbps + 500) / 1000;
    let kbps = u32::try_from(mbps * 1000).unwrap_or(u32::MAX);
    kbps.clamp(*KBPS.start(), *KBPS.end())
}

impl StreamReq {
    /// `[width, height, fps, bitrate_kbps]`, in the bridge's accepted ranges.
    ///
    /// A named preset streams at 1920x1080, or at the page's `width` and `height` when it sends
    /// both (Match my display); its bitrate then scales with the pixel count (`scaled_kbps`).
    /// Named presets always run at 60 fps and ignore `fps` and `bitrateKbps`.
    pub fn flags(&self) -> Result<[u32; 4], String> {
        let base_kbps = match self.preset {
            Preset::Fast => 10000,
            Preset::Auto | Preset::Balanced => 20000,
            Preset::Crisp => 40000,
            Preset::Custom => {
                let f = [
                    self.width.unwrap_or(BASE[0]),
                    self.height.unwrap_or(BASE[1]),
                    self.fps.unwrap_or(60),
                    self.bitrate_kbps.unwrap_or(20000),
                ];
                let ok = PX.contains(&f[0])
                    && PX.contains(&f[1])
                    && (24..=144).contains(&f[2])
                    && KBPS.contains(&f[3]);
                return ok.then_some(f).ok_or_else(|| {
                    "custom quality out of range (320-3840 px, 24-144 fps, 1000-150000 kbps)".into()
                });
            }
        };
        match (self.width, self.height) {
            (None, None) => Ok([BASE[0], BASE[1], 60, base_kbps]),
            (Some(w), Some(h)) if PX.contains(&w) && PX.contains(&h) => {
                Ok([w, h, 60, scaled_kbps(base_kbps, w, h)])
            }
            (Some(_), Some(_)) => Err("display size out of range (320-3840 px)".into()),
            _ => Err("width and height go together".into()),
        }
    }
}

/// Whether a stream is running.
#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Idle,
    Starting,
    Live,
}

/// A snapshot of the current stream for the API.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct StreamInfo {
    pub state: State,
    pub preset: Option<Preset>,
    pub codec: Option<Codec>,
    pub appid: Option<u32>,
    #[serde(rename = "gameId")]
    pub game_id: Option<String>,
    pub wt: Option<String>,
    pub hash: Option<String>,
    /// The live session's id (its record's `started`), for `PUT /api/sessions/<started>/series`.
    pub started: Option<u64>,
    /// Seconds since that session started on hostd's monotonic clock: the page's series time base
    /// (the laptop's wall clock may be off).
    #[serde(rename = "elapsedS")]
    pub elapsed_s: Option<f64>,
    /// What the bridge was started with, so the page can show the real size (Match my display).
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<u32>,
    #[serde(rename = "bitrateKbps")]
    pub bitrate_kbps: Option<u32>,
    /// The size the host's captured output runs at during the stream (Match my display switches
    /// it); None when sway could not be asked or the switch is off.
    #[serde(rename = "hostSize")]
    pub host_size: Option<[u32; 2]>,
}

const IDLE: StreamInfo = StreamInfo {
    state: State::Idle,
    preset: None,
    codec: None,
    appid: None,
    game_id: None,
    wt: None,
    hash: None,
    started: None,
    elapsed_s: None,
    width: None,
    height: None,
    fps: None,
    bitrate_kbps: None,
    host_size: None,
};

/// What the bridge's watcher task and the request path share. `epoch` bumps whenever a request
/// takes over, so a watcher of a replaced bridge leaves the state alone.
struct Shared {
    epoch: u64,
    info: StreamInfo,
    rec: Option<SessionRec>,
    /// `started` of the newest session and the Instant it was taken at.
    clock: Option<(u64, std::time::Instant)>,
}

impl Shared {
    fn view(&self) -> StreamInfo {
        let mut i = self.info.clone();
        if let (Some(id), Some((c, t0))) = (i.started, self.clock) {
            i.elapsed_s = (id == c).then(|| t0.elapsed().as_secs_f64());
        }
        i
    }
}

struct Running {
    pid: u32,
    done: watch::Receiver<bool>,
    /// The bridge's end-of-session report, complete once `done`.
    report: Arc<Mutex<Report>>,
}

/// Starts, watches and stops the bridge process that streams a game.
pub struct Supervisor {
    bin: PathBuf,
    proc_dir: PathBuf,
    data_dir: PathBuf,
    listen: Option<String>,
    app_id: u32,
    desktop_app: String,
    steam_dir: PathBuf,
    tls: PathBuf,
    /// Service mode: bridge lines with the session token are not re-printed (see `bridge_line`).
    pub quiet: bool,
    runner: Arc<dyn Runner>,
    pub sessions: Arc<Sessions>,
    shared: Arc<Mutex<Shared>>,
    /// Set by `shutdown`: no bridge may start after it.
    closing: std::sync::atomic::AtomicBool,
    /// Held for a whole start/stop, so requests run one after another.
    child: tokio::sync::Mutex<Option<Running>>,
    /// SIGTERM to exit: the bridge cancels its Sunshine session (Sunshine lingers ~10 s).
    pub stop_wait: Duration,
    pub page_wait: Duration,
    /// Gap between looks for a launched game's window.
    pub focus_poll: Duration,
    /// Switches the captured output to the stream's size and back.
    output: Arc<crate::output::OutputCtl>,
    /// The Big Picture or plain desktop toggle.
    desktop: Arc<Desktop>,
    play: Arc<Play>,
    /// How long the launch watch of a desktop stream waits.
    pub limits: Limits,
}

impl Supervisor {
    /// A supervisor with no bridge running.
    pub fn new(cfg: &Config, runner: Arc<dyn Runner>) -> Self {
        Supervisor {
            bin: cfg.bridge_bin.clone(),
            proc_dir: cfg.proc_dir.clone(),
            data_dir: cfg.data_dir.clone(),
            listen: cfg.bridge_listen.clone(),
            app_id: cfg.app_id,
            desktop_app: cfg.desktop_app.clone(),
            steam_dir: cfg.steam_dir.clone(),
            tls: cfg.tls_dir.clone(),
            quiet: cfg.service,
            runner: runner.clone(),
            sessions: Arc::new(Sessions::new(cfg.data_dir.join("sessions.jsonl"))),
            shared: Arc::new(Mutex::new(Shared {
                epoch: 0,
                info: IDLE,
                rec: None,
                clock: None,
            })),
            closing: Default::default(),
            child: tokio::sync::Mutex::new(None),
            stop_wait: Duration::from_secs(12),
            page_wait: Duration::from_secs(20),
            focus_poll: Duration::from_secs(1),
            output: Arc::new(crate::output::OutputCtl::new(
                runner.clone(),
                cfg.data_dir.join("output-restore.json"),
                cfg.output_name.clone(),
                cfg.output_mode,
            )),
            desktop: Arc::new(Desktop::load(runner, cfg.data_dir.join("desktop.json"))),
            play: Arc::new(Play::new()),
            limits: Limits::default(),
        }
    }

    /// The toggle, and how the game on a desktop stream is doing.
    pub fn play_info(&self) -> PlayInfo {
        let streaming = self.info().state != State::Idle;
        self.play.info(self.desktop.mode(), streaming)
    }

    /// Stores the toggle for the next stream. Off puts sway and Steam back at once when nothing
    /// streams, else when the stream ends.
    pub async fn set_desktop(&self, mode: Mode) -> std::io::Result<PlayInfo> {
        let d = self.desktop.clone();
        tokio::task::spawn_blocking(move || d.set_mode(mode))
            .await
            .map_err(std::io::Error::other)??;
        self.play.forget_error();
        // Held: no start may set the desktop up while this puts it back. A start or stop that
        // holds it now does the same thing itself.
        if let Ok(_slot) = self.child.try_lock()
            && self.info().state == State::Idle
        {
            self.leave_desktop().await;
        }
        Ok(self.play_info())
    }

    /// Shows Steam or the game on a desktop stream; `None` when none is live, false when sway did
    /// not take it.
    pub async fn show(&self, view: View) -> Option<bool> {
        if !self.play_info().live {
            return None;
        }
        let d = self.desktop.clone();
        let done = tokio::task::spawn_blocking(move || {
            let env = graphical_env();
            d.show(&crate::running::sway_sock(&env), &env, view)
        })
        .await
        .unwrap_or(false);
        if done {
            self.play.set_steam_shown(view == View::Steam);
        }
        Some(done)
    }

    /// The page's Quit closed `id`: a desktop stream of it ends without the usual wait.
    pub fn game_closed(&self, id: &GameId) {
        self.play.game_closed(id);
    }

    /// Puts sway and Steam back if the toggle is off and a desktop stream (or a hostd that died
    /// during one) left them changed.
    pub async fn leave_desktop(&self) {
        leave_desktop(self.desktop.clone()).await;
    }

    /// The bridge arguments that pick the Sunshine app.
    fn app_args(&self, mode: Mode) -> [String; 2] {
        match mode {
            Mode::BigPicture => ["--app".into(), self.app_id.to_string()],
            Mode::Desktop if self.desktop_app.parse::<u32>().is_ok() => {
                ["--app".into(), self.desktop_app.clone()]
            }
            Mode::Desktop => ["--app-name".into(), self.desktop_app.clone()],
        }
    }

    /// Puts the captured output back to the mode it had before a stream, if a stream (or a hostd
    /// that died mid-stream) left it switched. Called at startup and whenever a stream ends.
    pub async fn restore_output(&self) {
        restore_output(self.output.clone()).await;
    }

    /// The current stream state.
    pub fn info(&self) -> StreamInfo {
        self.shared.lock().expect("lock poisoned").view()
    }

    /// `info` without blocking: `None` while the state lock is held (or poisoned).
    pub(crate) fn try_info(&self) -> Option<StreamInfo> {
        self.shared.try_lock().ok().map(|s| s.view())
    }

    /// The `n` newest sessions.
    pub fn sessions(&self, n: usize) -> Vec<SessionRec> {
        self.sessions.latest(n)
    }

    /// Stops any running bridge, starts a new one and waits for its `page` line. `game` names
    /// the session record. Callers validate `req` (flags) and resolve the game first; `game` is
    /// set on a fresh start from a game and None for a quality change or the Desktop.
    pub async fn start(&self, req: StreamReq, game: Option<Game>) -> Result<StreamInfo, String> {
        let [w, h, fps, kbps] = req.flags()?;
        let mut slot = self.child.lock().await;
        if self.shutting_down() {
            return Err("hostd is shutting down".into());
        }
        // Before the old bridge is stopped: a missing tailscale or openssl leaves it running.
        let (r, conf, tls) = (self.runner.clone(), self.listen.clone(), self.tls.clone());
        let (listen, (cert, key)) = tokio::task::spawn_blocking(move || {
            Ok::<_, String>((
                resolve_listen(&*r, conf.as_deref())?,
                ensure_cert(&*r, &tls, std::time::SystemTime::now())?,
            ))
        })
        .await
        .map_err(|e| e.to_string())??;
        let (prev, prev_rec) = self.stop_locked(&mut slot).await;
        let quality_change = game.is_none() && prev.state == State::Live;
        let (appid, game_id) = match &game {
            Some(g) => (Some(g.appid), Some(g.id.to_string())),
            None if quality_change => (prev.appid, prev.game_id.clone()),
            None => (None, None),
        };
        let mut rec = prev_rec;
        if !quality_change && let Some(r) = rec.take() {
            self.sessions.close(r);
        }
        // Before the bridge (so before Sunshine captures and before a game starts): the captured
        // output takes the stream's size. The old bridge's stop did not put it back, so a quality
        // change goes straight from one size to the next.
        // A quality change stays on the app the stream started with, whatever the toggle says now.
        let (mode, turn) = if quality_change {
            (self.play.mode(), self.play.turn())
        } else {
            let mode = self.desktop.mode();
            (mode, self.play.begin(mode, game.as_ref()))
        };
        let (o, d, proc) = (
            self.output.clone(),
            self.desktop.clone(),
            self.proc_dir.clone(),
        );
        let has_game = game.is_some();
        let app_game = game.as_ref().is_some_and(|g| g.source == Source::App);
        let host_size = tokio::task::spawn_blocking(move || {
            let env = graphical_env();
            let sock = crate::running::sway_sock(&env);
            if mode == Mode::BigPicture {
                d.leave(&sock, &env);
                // A Flatpak app left its workspace on screen: another game belongs elsewhere.
                let other = has_game && !app_game;
                if !quality_change && (other || !has_game && !crate::apps::any_running(&proc)) {
                    d.leave_app(&sock);
                }
            } else if !quality_change {
                // Without a game there would only be an empty workspace to look at.
                let game = has_game
                    || !crate::running::running_appids(&proc).is_empty()
                    || crate::apps::any_running(&proc);
                d.enter(&sock, &env, if game { View::Game } else { View::Steam });
            }
            o.apply(&sock, w, h, fps)
        })
        .await
        .ok()
        .flatten();
        let epoch = {
            let mut s = self.shared.lock().expect("lock poisoned");
            s.info = StreamInfo {
                state: State::Starting,
                preset: Some(req.preset),
                codec: Some(req.codec),
                appid,
                game_id: game_id.clone(),
                width: Some(w),
                height: Some(h),
                fps: Some(fps),
                bitrate_kbps: Some(kbps),
                host_size,
                ..IDLE
            };
            s.epoch
        };
        let n = |v: u32| v.to_string();
        let mut cmd = tokio::process::Command::new(&self.bin);
        crate::notify::scrub(cmd.as_std_mut());
        // SAFETY: the hook only makes one raw prctl syscall (rustix, no allocation or locks), which
        // is async-signal-safe after fork; the bridge dies with hostd even on SIGKILL.
        unsafe {
            cmd.pre_exec(|| {
                let _ = rustix::process::set_parent_process_death_signal(Some(
                    rustix::process::Signal::TERM,
                ));
                Ok(())
            });
        }
        let child = cmd
            .args(["--host", "127.0.0.1"])
            .args(self.app_args(mode))
            .args(["--listen", &listen])
            .arg("--cert")
            .arg(&cert)
            .arg("--key")
            .arg(&key)
            .args([
                "--codec",
                req.codec.flag(),
                "--page",
                "http://localhost:8443/",
                "--width",
                &n(w),
                "--height",
                &n(h),
            ])
            .args(["--fps", &n(fps), "--bitrate-kbps", &n(kbps)])
            .args((req.preset == Preset::Auto).then_some("--auto-bitrate"))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn();
        let mut child = match child {
            Ok(c) => c,
            Err(e) => {
                self.fail(rec.take()).await;
                return Err(format!(
                    "couldn't start the bridge ({}): {e}",
                    self.bin.display()
                ));
            }
        };
        let pid = child.id().unwrap_or(0);
        let out = child.stdout.take().expect("piped");
        let (page_tx, page_rx) = oneshot::channel();
        let (done_tx, done_rx) = watch::channel(false);
        let (shared, sessions, runner, output) = (
            self.shared.clone(),
            self.sessions.clone(),
            self.runner.clone(),
            self.output.clone(),
        );
        let mut launch = game
            .as_ref()
            .filter(|_| mode == Mode::BigPicture)
            .map(|g| g.id.clone());
        let (proc, data) = (self.proc_dir.clone(), self.data_dir.clone());
        let desktop = self.desktop.clone();
        let host = Host {
            runner: self.runner.clone(),
            desktop: self.desktop.clone(),
            play: self.play.clone(),
            proc: proc.clone(),
            data: data.clone(),
            steam: self.steam_dir.clone(),
            poll: self.focus_poll,
            limits: self.limits,
        };
        let stop_wait = self.stop_wait;
        let quiet = self.quiet;
        let report = Arc::new(Mutex::new(Report::default()));
        let rep = report.clone();
        // Owns the child: forwards its stdout (keeps the pipe drained), launches the game after
        // the tap connects, and on exit flips to idle unless a request already took over.
        tokio::spawn(async move {
            let mut lines = BufReader::new(out).lines();
            let mut page_tx = Some(page_tx);
            let mut eof = false;
            let mut tok: Option<String> = None;
            // The game on a desktop stream ended: SIGTERM like a stop, SIGKILL if that is ignored.
            let ending = async {
                host.play.ending(turn).await;
                signal(pid, rustix::process::Signal::TERM);
                tokio::time::sleep(stop_wait).await;
                tracing::warn!("bridge {pid} ignored SIGTERM for {stop_wait:?}, killing");
                signal(pid, rustix::process::Signal::KILL);
                std::future::pending::<()>().await
            };
            tokio::pin!(ending);
            // Ends on the child's exit, not on stdout EOF: a grandchild may hold the pipe open.
            loop {
                tokio::select! {
                    _ = &mut ending => {}
                    l = lines.next_line(), if !eof => match l {
                        Ok(Some(l)) => {
                            if let Some(p) = l.strip_prefix("page\t") {
                                if let Some(wh) = parse_page(p) {
                                    tok = wh.0.rsplit('/').next().filter(|t| t.len() >= 8).map(String::from);
                                    if let Some(tx) = page_tx.take() {
                                        let _ = tx.send(wh);
                                    }
                                }
                            } else if l.starts_with("tap\tconnected") {
                                if let Some(id) = launch.take() {
                                    tokio::spawn(launch_and_focus(desktop.clone(), runner.clone(), proc.clone(), data.clone(), id, host.waits()));
                                } else if let Some(id) = host.play.take_pending(turn) {
                                    tokio::spawn(host.clone().watch(turn, id));
                                }
                            } else {
                                no_app(&host.play, turn, &l);
                            }
                            rep.lock().expect("lock poisoned").line(&l);
                            forward(bridge_line(l, quiet, tok.as_deref()));
                        }
                        _ => eof = true,
                    },
                    _ = child.wait() => break,
                }
            }
            drop(page_tx);
            // The exit report may still be in the pipe: read it before the session is handed over.
            let rest = async {
                while let Ok(Some(l)) = lines.next_line().await {
                    no_app(&host.play, turn, &l);
                    rep.lock().expect("lock poisoned").line(&l);
                    forward(bridge_line(l, quiet, tok.as_deref()));
                }
            };
            if !eof {
                let _ = tokio::time::timeout(Duration::from_secs(1), rest).await;
            }
            let (ours, rec) = {
                let mut s = shared.lock().expect("lock poisoned");
                if s.epoch != epoch {
                    (false, None)
                } else {
                    s.info = IDLE;
                    (true, s.rec.take())
                }
            };
            // First: closing the record is quick, asking sway may not be.
            if let Some(mut r) = rec {
                r.add_stats(std::mem::take(
                    &mut rep.lock().expect("lock poisoned").stats,
                ));
                sessions.close(r);
            }
            // The bridge ended on its own (crash, Sunshine gone): the output goes back before
            // `done`, so a start waiting on it sees the restored mode. A stop by a request
            // (epoch moved on) leaves it to that request.
            if ours {
                host.play.over(turn);
                leave_desktop(host.desktop.clone()).await;
                restore_output(output).await;
            }
            let _ = done_tx.send(true);
        });
        *slot = Some(Running {
            pid,
            done: done_rx,
            report,
        });
        let (wt, hash) = match tokio::time::timeout(self.page_wait, page_rx).await {
            Ok(Ok(wh)) => wh,
            res => {
                self.stop_locked(&mut slot).await;
                self.fail(rec).await;
                return Err(match res {
                    Err(_) => "the bridge didn't get ready in time".into(),
                    Ok(_) => "the bridge stopped before it was ready (is port 4433 in use, or Sunshine down?)".into(),
                });
            }
        };
        // The watcher may have seen the bridge exit after it sent the page line. It resets the state
        // under this lock, so a dead bridge shows as done or as a state that is no longer Starting.
        let gone = {
            let s = self.shared.lock().expect("lock poisoned");
            s.info.state != State::Starting || slot.as_ref().is_none_or(|r| *r.done.borrow())
        };
        if gone {
            self.stop_locked(&mut slot).await;
            self.fail(rec).await;
            let why = self.play_info().error;
            return Err(why.unwrap_or_else(|| "the bridge stopped before it was ready".into()));
        }
        let mut fresh = None;
        let rec = match rec {
            Some(mut r) => {
                (r.preset, r.codec, r.bitrate_kbps) = (req.preset, Some(req.codec), Some(kbps));
                r
            }
            None => {
                let r = SessionRec {
                    appid,
                    game_id: game_id.clone(),
                    name: game.map_or_else(|| "Desktop".into(), |g| g.name),
                    started: now_ms(),
                    ended: None,
                    host: crate::host::hostname(),
                    preset: req.preset,
                    codec: Some(req.codec),
                    bitrate_kbps: Some(kbps),
                    stats: None,
                };
                fresh = Some((r.started, std::time::Instant::now()));
                self.sessions.append(&r);
                r
            }
        };
        let mut s = self.shared.lock().expect("lock poisoned");
        s.info = StreamInfo {
            state: State::Live,
            preset: Some(req.preset),
            codec: Some(req.codec),
            appid,
            game_id,
            wt: Some(wt),
            hash: Some(hash),
            started: Some(rec.started),
            elapsed_s: None,
            width: Some(w),
            height: Some(h),
            fps: Some(fps),
            bitrate_kbps: Some(kbps),
            host_size,
        };
        if fresh.is_some() {
            s.clock = fresh;
        }
        s.rec = Some(rec);
        Ok(s.view())
    }

    /// True once shutdown began.
    pub(crate) fn shutting_down(&self) -> bool {
        self.closing.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Refuses further starts, then stops the bridge.
    pub async fn shutdown(&self) -> StreamInfo {
        self.closing
            .store(true, std::sync::atomic::Ordering::SeqCst);
        self.stop().await
    }

    /// Stops the bridge (if any) and closes its session record.
    pub async fn stop(&self) -> StreamInfo {
        let mut slot = self.child.lock().await;
        let (_, rec) = self.stop_locked(&mut slot).await;
        if let Some(r) = rec {
            self.sessions.close(r);
        }
        self.play.clear();
        self.leave_desktop().await;
        restore_output(self.output.clone()).await;
        IDLE
    }

    async fn fail(&self, rec: Option<SessionRec>) {
        self.shared.lock().expect("lock poisoned").info = IDLE;
        if let Some(r) = rec {
            self.sessions.close(r);
        }
        self.play.over(self.play.turn());
        self.leave_desktop().await;
        restore_output(self.output.clone()).await;
    }

    /// Takes over the state (watcher then leaves it alone), SIGTERMs the child and waits for it;
    /// SIGKILL after `stop_wait`. Returns what was running.
    async fn stop_locked(&self, slot: &mut Option<Running>) -> (StreamInfo, Option<SessionRec>) {
        let mut prev = {
            let mut s = self.shared.lock().expect("lock poisoned");
            s.epoch += 1;
            (std::mem::replace(&mut s.info, IDLE), s.rec.take())
        };
        if let Some(mut r) = slot.take() {
            // done is only set after the watcher reaped the child, so the pid is still ours here.
            if !*r.done.borrow() {
                signal(r.pid, rustix::process::Signal::TERM);
            }
            if tokio::time::timeout(self.stop_wait, r.done.wait_for(|d| *d))
                .await
                .is_err()
            {
                tracing::warn!(
                    "bridge {} ignored SIGTERM for {:?}, killing",
                    r.pid,
                    self.stop_wait
                );
                signal(r.pid, rustix::process::Signal::KILL);
                let _ = r.done.wait_for(|d| *d).await;
            }
            if let Some(rec) = &mut prev.1 {
                rec.add_stats(std::mem::take(
                    &mut r.report.lock().expect("lock poisoned").stats,
                ));
            }
        }
        prev
    }

    /// Install through the game's source; None when it has nothing to install. Blocking.
    pub fn install(&self, id: &GameId) -> Option<bool> {
        of(id).install(&*self.runner, id)
    }

    /// Starts the game through its source (an emulator or app already running is left alone), stamps
    /// last-played if the source keeps one, and for a source that names a window class focuses
    /// that window in the background for up to a minute (an app's windows are followed while it
    /// runs). Blocking; needs a tokio runtime context.
    pub fn launch(&self, id: &GameId) -> bool {
        let (src, env) = (of(id), graphical_env());
        if !src.launch(&*self.runner, &self.proc_dir, &self.data_dir, id, &env) {
            return false;
        }
        src.after_launch(&self.data_dir, id);
        if let Some(app) = crate::apps::of(id) {
            tokio::spawn(crate::apps::follow(
                self.desktop.clone(),
                self.runner.clone(),
                self.proc_dir.clone(),
                env,
                app,
                waits(self.focus_poll, self.limits),
            ));
        } else if src.focus_class(&self.data_dir, id).is_some() {
            let (r, p, d, id, poll) = (
                self.runner.clone(),
                self.proc_dir.clone(),
                self.data_dir.clone(),
                id.clone(),
                self.focus_poll,
            );
            tokio::spawn(
                async move { focus(r, p, d, env, id, Duration::from_secs(60), poll).await },
            );
        }
        true
    }
}

/// The bridge's `noapp` line: Sunshine has no app with the asked title, so the stream cannot run.
fn no_app(play: &Play, turn: u64, line: &str) {
    if let Some(app) = line.strip_prefix("noapp\t") {
        play.fail(turn, format!(
            "Sunshine on this machine has no app called \"{app}\". Add it in Sunshine, or turn off \"Play without Big Picture\" in Settings"
        ));
    }
}

/// Puts sway and Steam back (see `Desktop::leave`); sway is asked off the runtime.
async fn leave_desktop(d: Arc<Desktop>) {
    let _ = tokio::task::spawn_blocking(move || {
        let env = graphical_env();
        d.leave(&crate::running::sway_sock(&env), &env);
    })
    .await;
}

/// Puts the captured output back (see `OutputCtl::restore`); sway is asked off the runtime.
async fn restore_output(o: Arc<crate::output::OutputCtl>) {
    let _ = tokio::task::spawn_blocking(move || {
        o.restore(&crate::running::sway_sock(&graphical_env()))
    })
    .await;
}

/// The bridge's address: `BRISK_LISTEN`, else this machine's tailscale IPv4 on :4433, asked at
/// each start (bawn may boot before tailscale is up). Never all interfaces. Blocking.
pub fn resolve_listen(runner: &dyn Runner, configured: Option<&str>) -> Result<String, String> {
    let a = match configured {
        Some(a) => a.to_string(),
        None => {
            let ip = runner
                .run("tailscale", &["ip", "-4"])
                .and_then(|o| o.lines().next().map(|l| l.trim().to_string()))
                .filter(|l| !l.is_empty())
                .ok_or("tailscale gave no IPv4 address (is tailscale up? or set BRISK_LISTEN)")?;
            format!("{ip}:4433")
        }
    };
    match a.parse::<std::net::SocketAddrV4>() {
        Ok(s) if s.ip().is_unspecified() => {
            Err("refusing to listen on all interfaces (0.0.0.0)".into())
        }
        Ok(_) => Ok(a),
        Err(_) => Err(format!("bridge listen address '{a}' is not IPv4:PORT")),
    }
}

const CERT_DAYS: &str = "13"; // Chrome's serverCertificateHashes allows at most 14 days
const CERT_RENEW_S: u64 = 10 * 86400;

/// `bridge.pem` / `bridge.key.pem` in `dir`, made with openssl when missing or older than 10
/// days (the policy scripts/brisk-up.sh had): ECDSA P-256, 13 days, both 0600. The new pair is
/// written next to the old one and renamed over it, so a failed run leaves the old pair. Blocking.
pub fn ensure_cert(
    runner: &dyn Runner,
    dir: &std::path::Path,
    now: std::time::SystemTime,
) -> Result<(PathBuf, PathBuf), String> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    let (cert, key) = (dir.join("bridge.pem"), dir.join("bridge.key.pem"));
    let mtime = |p: &PathBuf| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    // Fresh = both present, the key no newer than its cert (else they are from different runs,
    // e.g. a renewal cut off between the two renames), and the cert's mtime not in the future.
    let fresh = match (mtime(&cert), mtime(&key)) {
        (Some(c), Some(k)) if k <= c => now
            .duration_since(c)
            .is_ok_and(|a| a.as_secs() <= CERT_RENEW_S),
        _ => false,
    };
    if fresh {
        return Ok((cert, key));
    }
    let fail = |e: String| {
        format!(
            "couldn't make the bridge certificate in {}: {e}",
            dir.display()
        )
    };
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(|e| fail(e.to_string()))?;
    let (tc, tk) = (dir.join(".bridge.pem.new"), dir.join(".bridge.key.pem.new"));
    // Made 0600 first: openssl truncates and keeps the mode, so the key is never world-readable.
    for p in [&tc, &tk] {
        std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(p)
            .map_err(|e| fail(e.to_string()))?;
    }
    let (tcs, tks) = (tc.to_string_lossy(), tk.to_string_lossy());
    let ran = runner.run(
        "openssl",
        &[
            "req",
            "-x509",
            "-newkey",
            "ec",
            "-pkeyopt",
            "ec_paramgen_curve:prime256v1",
            "-nodes",
            "-days",
            CERT_DAYS,
            "-subj",
            "/CN=brisk-bridge",
            "-keyout",
            &tks,
            "-out",
            &tcs,
        ],
    );
    let pem = |p: &PathBuf| std::fs::read_to_string(p).is_ok_and(|s| s.contains("-----BEGIN"));
    // Say which step failed; the runner gives no stderr, so this is the most it can tell.
    let step = if ran.is_none() {
        Some("openssl did not run or exited with an error (is it installed?)")
    } else if !pem(&tc) {
        Some("openssl wrote no PEM certificate")
    } else if !pem(&tk) {
        Some("openssl wrote no PEM key")
    } else {
        None
    };
    if let Some(step) = step {
        let _ = (std::fs::remove_file(&tc), std::fs::remove_file(&tk));
        tracing::warn!("bridge certificate: {step}");
        return Err(fail(step.into()));
    }
    // Key first: if we die in between, the old cert's age makes the next start renew again.
    std::fs::rename(&tk, &key)
        .and_then(|_| std::fs::rename(&tc, &cert))
        .map_err(|e| fail(e.to_string()))?;
    // One mtime for the pair, whatever order openssl wrote them in (see `fresh` above).
    if let Some(c) = mtime(&cert)
        && let Err(e) = std::fs::File::options()
            .write(true)
            .open(&key)
            .and_then(|f| f.set_modified(c))
    {
        // Harmless but noisy: the next start sees a mismatched pair and renews once more.
        tracing::warn!(
            "couldn't align {}'s mtime with the cert: {e}",
            key.display()
        );
    }
    tracing::info!(
        "new bridge certificate {} ({CERT_DAYS} days)",
        cert.display()
    );
    Ok((cert, key))
}

/// `pid` is our own unreaped child, so its number cannot have been reused.
fn signal(pid: u32, sig: rustix::process::Signal) {
    if let Some(p) = i32::try_from(pid)
        .ok()
        .and_then(rustix::process::Pid::from_raw)
    {
        let _ = rustix::process::kill_process(p, sig);
    }
}

/// `http://localhost:8443/?wt=<url>&hash=<hex>` -> (url, hex), the URL unchanged.
fn parse_page(p: &str) -> Option<(String, String)> {
    let q = p.split_once("?wt=")?.1;
    let (wt, hash) = q.split_once("&hash=")?;
    (!wt.is_empty() && !hash.is_empty()).then(|| (wt.to_string(), hash.to_string()))
}

/// The waits of a window search: a minute for the window, and `limits.gone` with only an app's
/// crash box on screen.
pub(crate) fn waits(poll: Duration, limits: Limits) -> Waits {
    Waits {
        window: Duration::from_secs(60),
        crash: limits.gone,
        poll,
    }
}

/// Waits up to `wait` for the game's window, then focuses and fullscreens it: found by the
/// source's window class, else through the game's process tree. A miss is only logged.
pub(crate) async fn focus(
    runner: Arc<dyn Runner>,
    proc: PathBuf,
    data: PathBuf,
    env: Vec<(String, String)>,
    id: GameId,
    wait: Duration,
    poll: Duration,
) {
    if let Some(class) = of(&id).focus_class(&data, &id) {
        crate::running::focus_class(runner, env, class, id.to_string(), wait, poll).await;
    } else if let Some(n) = id.steam_appid() {
        crate::running::focus_game(runner, proc, env, n, wait, poll).await;
    }
}

/// A running game is only brought to the front: launching it again does nothing useful and
/// leaves its window small on the desktop. Then waits up to a minute for the window to fullscreen it.
async fn launch_and_focus(
    desktop: Arc<Desktop>,
    runner: Arc<dyn Runner>,
    proc: PathBuf,
    data: PathBuf,
    id: GameId,
    waits: Waits,
) {
    let (r, p, d, i) = (runner.clone(), proc.clone(), data.clone(), id.clone());
    let (ok, env) = tokio::task::spawn_blocking(move || {
        let src = of(&i);
        let env = graphical_env();
        let running = src.scope(&crate::running::procs(&p), &p, &d, &i).is_some();
        // The emulator and app sources skip a spawn for a running game themselves; Steam is told here.
        let ok = if running && i.source() == Source::Steam {
            tracing::info!("game {i} is already running; streaming it without relaunch");
            true
        } else {
            src.launch(&*r, &p, &d, &i, &env)
        };
        if ok {
            src.after_launch(&d, &i);
        }
        (ok, env)
    })
    .await
    .unwrap_or_default();
    if ok {
        // An app's windows are followed while it runs; a game's is looked for once.
        if let Some(app) = crate::apps::of(&id) {
            crate::apps::follow(desktop, runner, proc, env, app, waits).await;
        } else {
            focus(runner, proc, data, env, id, waits.window, waits.poll).await;
        }
    }
}

/// `id` is a u32 validated by the caller, so the URL cannot carry anything else. Detached:
/// true once steam is running (it hands the URL to the running client and exits).
pub(crate) fn steam(runner: &dyn Runner, verb: &str, id: u32) -> bool {
    runner.spawn(
        "steam",
        &[&format!("steam://{verb}/{id}")],
        &graphical_env(),
    )
}

/// Bridge stdout goes to ours through a bounded queue and a thread, so a closed or full stdout
/// never panics (println! does on EPIPE) or blocks the runtime; lines are dropped instead.
fn forwarder<W: Write + Send + 'static>(mut w: W) -> SyncSender<String> {
    let (tx, rx) = sync_channel::<String>(256);
    std::thread::spawn(move || {
        for l in rx {
            let _ = writeln!(w, "bridge\t{l}");
        }
    });
    tx
}

/// What hostd re-prints of a bridge stdout line. `quiet` (service mode: stdout is the journal)
/// keeps the session token out: the `page` line and anything carrying `?wt=` or the token
/// itself (it grants stream and input for the session) become `page <redacted>`.
pub fn bridge_line(l: String, quiet: bool, tok: Option<&str>) -> String {
    let secret = l.starts_with("page\t") || l.contains("wt=") || tok.is_some_and(|t| l.contains(t));
    if quiet && secret {
        "page <redacted>".into()
    } else {
        l
    }
}

fn forward(l: String) {
    static TX: OnceLock<SyncSender<String>> = OnceLock::new();
    let _ = TX.get_or_init(|| forwarder(std::io::stdout())).try_send(l);
}

/// `WAYLAND_DISPLAY`/`XDG_RUNTIME_DIR`/`DISPLAY`/`SWAYSOCK` of the desktop session, read from one of our own
/// `sway` or `steam` processes. [U] On bawn sway's environ is not readable (non-dumpable), so the
/// running steam client is what answers; with neither found hostd's own env is used.
pub(crate) fn graphical_env() -> Vec<(String, String)> {
    let Ok(dir) = std::fs::read_dir("/proc") else {
        return vec![];
    };
    for e in dir.flatten() {
        let p = e.path();
        let comm = std::fs::read_to_string(p.join("comm")).unwrap_or_default();
        if !matches!(comm.trim(), "sway" | "steam") {
            continue;
        }
        let Ok(env) = std::fs::read(p.join("environ")) else {
            continue;
        };
        let vars: Vec<(String, String)> = env
            .split(|b| *b == 0)
            .filter_map(|v| std::str::from_utf8(v).ok()?.split_once('='))
            .filter(|(k, _)| {
                ["WAYLAND_DISPLAY", "XDG_RUNTIME_DIR", "DISPLAY", "SWAYSOCK"].contains(k)
            })
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        if vars.iter().any(|(k, _)| k == "WAYLAND_DISPLAY") {
            return vars;
        }
    }
    vec![]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(preset: Preset, w: Option<u32>, h: Option<u32>) -> StreamReq {
        StreamReq {
            preset,
            width: w,
            height: h,
            fps: Some(30),
            bitrate_kbps: Some(9000),
            codec: Codec::H264,
            appid: None,
            id: None,
        }
    }

    #[test]
    fn bitrate_scales_with_pixel_count() {
        assert_eq!(scaled_kbps(20000, 1920, 1080), 20000);
        assert_eq!(scaled_kbps(20000, 2560, 1440), 36000); // 35556 rounds to 36 Mbps
        assert_eq!(scaled_kbps(10000, 2560, 1440), 18000);
        assert_eq!(scaled_kbps(40000, 2560, 1600), 79000);
        assert_eq!(scaled_kbps(40000, 3840, 2160), 150000); // 160 Mbps capped
        assert_eq!(scaled_kbps(10000, 320, 320), 1000); // 494 kbps floored to the minimum
        assert_eq!(scaled_kbps(20000, 1280, 720), 9000);
    }

    #[test]
    fn named_preset_takes_the_display_size() {
        let at = |p, w, h| req(p, w, h).flags();
        // no size: 1080p, the page's fps and bitrate are ignored
        assert_eq!(
            at(Preset::Balanced, None, None),
            Ok([1920, 1080, 60, 20000])
        );
        assert_eq!(
            at(Preset::Balanced, Some(2560), Some(1440)),
            Ok([2560, 1440, 60, 36000])
        );
        assert_eq!(
            at(Preset::Fast, Some(3840), Some(2160)),
            Ok([3840, 2160, 60, 40000])
        );
        assert!(at(Preset::Crisp, Some(2560), None).is_err());
        assert!(at(Preset::Crisp, None, Some(1440)).is_err());
        assert!(at(Preset::Crisp, Some(5120), Some(2880)).is_err());
        assert!(at(Preset::Crisp, Some(300), Some(1080)).is_err());
        // custom keeps its own numbers
        assert_eq!(
            at(Preset::Custom, Some(2560), Some(1440)),
            Ok([2560, 1440, 30, 9000])
        );
    }

    #[test]
    fn parses_page_line() {
        assert_eq!(
            parse_page("http://localhost:8443/?wt=https://100.1.2.3:4433/ab&hash=0f"),
            Some(("https://100.1.2.3:4433/ab".into(), "0f".into()))
        );
        assert_eq!(parse_page("http://localhost:8443/"), None);
        assert_eq!(parse_page("http://x/?wt=&hash="), None);
    }

    /// A broken or stuck stdout must neither panic the forwarder nor block the sender.
    #[test]
    fn forwarder_survives_broken_and_stuck_stdout() {
        use std::sync::mpsc::TrySendError;
        struct Broken;
        impl Write for Broken {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        struct Stuck;
        impl Write for Stuck {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                std::thread::sleep(Duration::from_secs(3600));
                Ok(0)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let t = std::time::Instant::now();
        let (b, st) = (forwarder(Broken), forwarder(Stuck));
        for i in 0..1000 {
            let _ = b.try_send(i.to_string());
            let _ = st.try_send(i.to_string());
        }
        std::thread::sleep(Duration::from_millis(100));
        assert!(!matches!(
            b.try_send("x".into()),
            Err(TrySendError::Disconnected(_))
        ));
        assert!(t.elapsed() < Duration::from_secs(2));
    }
}
