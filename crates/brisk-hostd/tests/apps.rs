//! A Flatpak app as a game (`app:sober`): its card, start and quit, against a fake /proc, a fake
//! sway and a fake Signaller. No real Flatpak, sway or process is touched. The launch watch of a
//! desktop stream is in desktop.rs.

mod common;

use axum::http::StatusCode;
use brisk_hostd::http::{AppState, router};
use brisk_hostd::running::{Sent, Sig, Signaller};
use common::{SECRET, call, data_cfg, send_raw};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SOBER: &str = "org.vinegarhq.Sober";
const WS: &str = "brisk-app";
/// What one instance looks like on the real machine: two `bwrap`s over the app's processes, and
/// a second pair for its D-Bus proxy. `sober_services` (915) owns the window.
const INSTANCE: &[(u32, &str)] = &[
    (910, "bwrap"),
    (911, "bwrap"),
    (912, "sober"),
    (915, "sober_services"),
    (920, "bwrap"),
    (921, "xdg-dbus-proxy"),
];

/// What makes the app exit: its windows closing, or only Flatpak's own kill.
#[derive(Clone, Copy, PartialEq)]
enum Exits {
    Close,
    FlatpakKill,
}

#[derive(Clone)]
struct Win {
    id: u64,
    pid: u32,
    app: &'static str,
    title: &'static str,
    ws: String,
    floating: bool,
}

/// Just enough sway: windows on workspaces.
struct Sway {
    wins: Vec<Win>,
    ws: String,
    focus: Option<u64>,
}

impl Sway {
    fn tree(&self) -> String {
        let mut names: Vec<&str> = self.wins.iter().map(|w| w.ws.as_str()).collect();
        names.push(&self.ws);
        names.sort_unstable();
        names.dedup();
        let spaces: Vec<Value> = names
            .iter()
            .map(|n| {
                let of = |floating: bool| -> Vec<Value> {
                    self.wins
                        .iter()
                        .filter(|w| w.ws == *n && w.floating == floating)
                        .map(|w| {
                            let kind = if floating { "floating_con" } else { "con" };
                            // Native Wayland windows: an app id and no X11 class.
                            json!({"id": w.id, "type": kind, "pid": w.pid, "app_id": w.app,
                                "name": w.title, "focused": self.focus == Some(w.id)})
                        })
                        .collect()
                };
                // As sway has it: one node is focused, a window or else the workspace on screen.
                let none = !self
                    .wins
                    .iter()
                    .any(|w| w.ws == *n && self.focus == Some(w.id));
                json!({"type": "workspace", "name": n, "focused": none && *n == self.ws,
                    "nodes": of(false), "floating_nodes": of(true)})
            })
            .collect();
        json!({"type": "root", "nodes": [{"type": "output", "nodes": spaces}]}).to_string()
    }

    fn command(&mut self, cmd: &str) {
        if let Some(name) = cmd.strip_prefix("workspace --no-auto-back-and-forth ") {
            self.ws = name.trim_matches('"').into();
            self.focus = None;
            return;
        }
        if cmd.starts_with("exec ") {
            return;
        }
        let (id, what) = cmd
            .strip_prefix("[con_id=")
            .and_then(|c| c.split_once("] "))
            .unwrap_or_else(|| panic!("unknown sway command: {cmd}"));
        let i = self
            .wins
            .iter()
            .position(|w| w.id.to_string() == id)
            .unwrap_or_else(|| panic!("no such window: {cmd}"));
        let to = "move --no-auto-back-and-forth container to workspace ";
        if let Some(name) = what.strip_prefix(to) {
            self.wins[i].ws = name.trim_matches('"').into();
        } else if what == "floating disable, border none, fullscreen disable" {
            self.wins[i].floating = false;
        } else if what == "floating enable, move position center" {
            self.wins[i].floating = true;
        } else if what == "focus" {
            self.focus = Some(self.wins[i].id);
            self.ws = self.wins[i].ws.clone();
        } else if what != "fullscreen disable" && what != "kill" {
            panic!("unknown sway command: {cmd}");
        }
    }
}

struct Fake {
    proc: PathBuf,
    exits: Exits,
    sway: Mutex<Sway>,
    calls: Mutex<Vec<String>>,
}

impl Fake {
    fn note(&self, line: String) {
        self.calls.lock().unwrap().push(line);
    }
    fn stop(&self) {
        for (pid, _) in INSTANCE {
            let _ = std::fs::remove_dir_all(self.proc.join(pid.to_string()));
        }
        self.sway.lock().unwrap().wins.clear();
    }
}

impl brisk_hostd::host::Runner for Fake {
    fn run(&self, prog: &str, args: &[&str]) -> Option<String> {
        if prog == "flatpak" {
            self.note(format!("flatpak {}", args.join(" ")));
            self.stop();
            return Some(String::new());
        }
        if args.ends_with(&["-t", "get_tree"]) {
            return Some(self.sway.lock().unwrap().tree());
        }
        let cmd = (*args.last()?).to_string();
        self.note(cmd.clone());
        self.sway.lock().unwrap().command(&cmd);
        if cmd.ends_with("] kill") && self.exits == Exits::Close {
            self.stop();
        }
        Some(String::new())
    }
    fn spawn(&self, prog: &str, args: &[&str], _: &[(String, String)]) -> bool {
        // `env -u NAME... flatpak run ...` starts the same thing (see `apps::command`); the test
        // runner itself sets one of those names.
        let line = match args.iter().position(|a| *a == "flatpak") {
            Some(i) if prog == "env" => args[i..].join(" "),
            _ => format!("{prog} {}", args.join(" ")),
        };
        self.note(format!("spawn {line}"));
        true
    }
}

impl Signaller for Fake {
    fn signal(&self, pid: u32, sig: Sig, _: &dyn Fn() -> bool) -> Sent {
        // Never wanted for a Flatpak app: `flatpak kill` stops it.
        self.note(format!(
            "kill -{} {pid}",
            if sig == Sig::Term { "TERM" } else { "KILL" }
        ));
        Sent::Signalled
    }
}

fn assert_portal(call: &str) {
    assert!(call.starts_with("exec "), "{call}");
    assert!(
        call.contains("import-environment WAYLAND_DISPLAY"),
        "{call}"
    );
    assert!(
        call.ends_with("systemctl --user start xdg-desktop-portal-gtk.service"),
        "{call}"
    );
}

struct Rig {
    app: axum::Router,
    fake: Arc<Fake>,
    proc: PathBuf,
    flatpak: PathBuf,
    _d: tempfile::TempDir,
}

fn rig(exits: Exits) -> Rig {
    let d = tempfile::tempdir().unwrap();
    let mut cfg = data_cfg(&d.path().join("data"));
    std::fs::create_dir_all(&cfg.data_dir).unwrap();
    cfg.steam_dir = d.path().join("nosteam");
    cfg.steam_key_file = d.path().join("nokey");
    cfg.steam_api_base = "http://127.0.0.1:1".into();
    cfg.steam_store_base = "http://127.0.0.1:1".into();
    cfg.proc_dir = d.path().join("proc");
    cfg.flatpak_dirs = vec![d.path().join("flatpak")];
    let (proc, flatpak) = (cfg.proc_dir.clone(), cfg.flatpak_dirs[0].clone());
    std::fs::create_dir_all(&proc).unwrap();
    let fake = Arc::new(Fake {
        proc: proc.clone(),
        exits,
        sway: Mutex::new(Sway {
            wins: Vec::new(),
            ws: "1".into(),
            focus: None,
        }),
        calls: Mutex::default(),
    });
    let clock = Arc::new(brisk_hostd::host::SystemClock::default());
    let mut st = AppState::with_host(cfg, fake.clone(), clock);
    st.quit.as_root = false;
    st.quit.signaller = fake.clone();
    st.stream.focus_poll = Duration::from_millis(10);
    st.stream.limits.gone = Duration::from_millis(50);
    Rig {
        app: router(Arc::new(st)),
        fake,
        proc,
        flatpak,
        _d: d,
    }
}

fn process(proc: &Path, pid: u32, comm: &str, argv: &[&str], scope: bool) {
    let d = proc.join(pid.to_string());
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("cmdline"), argv.join("\0") + "\0").unwrap();
    let stat = format!("{pid} ({comm}) S 1 1 1 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 {pid} 0 0");
    std::fs::write(d.join("stat"), stat).unwrap();
    if scope {
        let c = format!("0::/user.slice/app.slice/app-flatpak-{SOBER}-77.scope\n");
        std::fs::write(d.join("cgroup"), c).unwrap();
    }
}

impl Rig {
    fn install(&self) {
        let d = self.flatpak.join("app").join(SOBER).join("current/active");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("metadata"), "[Application]\n").unwrap();
    }
    fn uninstall(&self) {
        std::fs::remove_dir_all(self.flatpak.join("app").join(SOBER)).unwrap();
    }
    /// The app is up, with its window.
    fn running(&self) {
        for (pid, comm) in INSTANCE {
            process(&self.proc, *pid, comm, &[comm], true);
        }
        self.open(50, "Sober");
    }
    /// A window of the app's, opened where the focus is, as sway does it.
    fn open(&self, id: u64, title: &'static str) {
        self.window(id, SOBER, title);
    }
    fn window(&self, id: u64, app: &'static str, title: &'static str) {
        let mut s = self.fake.sway.lock().unwrap();
        let ws = s.ws.clone();
        s.wins.push(Win {
            id,
            pid: 915,
            app,
            title,
            ws,
            floating: false,
        });
    }
    fn close(&self, id: u64) {
        self.fake.sway.lock().unwrap().wins.retain(|w| w.id != id);
    }
    fn win(&self, id: u64) -> Win {
        let s = self.fake.sway.lock().unwrap();
        s.wins.iter().find(|w| w.id == id).unwrap().clone()
    }
    fn focused(&self) -> Option<u64> {
        self.fake.sway.lock().unwrap().focus
    }
    fn shown(&self) -> String {
        self.fake.sway.lock().unwrap().ws.clone()
    }
    async fn call(&self, method: &str, path: &str, body: Value) -> (StatusCode, Value) {
        let body = (!body.is_null()).then(|| body.to_string());
        call(&self.app, method, path, true, body).await
    }
    /// The app's card in `/api/games`, if there is one.
    async fn card(&self) -> Option<Value> {
        let (st, v) = self.call("GET", "/api/games", Value::Null).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        let games = v["games"].as_array().unwrap();
        games.iter().find(|g| g["id"] == "app:sober").cloned()
    }
    async fn launch(&self) -> StatusCode {
        self.call("POST", "/api/launch", json!({"id": "app:sober"}))
            .await
            .0
    }
    async fn quit(&self, force: bool) -> (StatusCode, Value) {
        self.call(
            "POST",
            "/api/quit",
            json!({"id": "app:sober", "force": force}),
        )
        .await
    }
    fn calls(&self) -> Vec<String> {
        self.fake.calls.lock().unwrap().clone()
    }
    async fn until(&self, what: &str, f: impl Fn(&Rig) -> bool) {
        for _ in 0..300 {
            if f(self) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("never {what}: {:?}", self.calls());
    }
    async fn until_called(&self, what: &str) {
        self.until(what, |r| r.calls().iter().any(|c| c == what))
            .await;
    }
}

#[tokio::test]
async fn not_installed_there_is_no_card_and_nothing_to_start() {
    let r = rig(Exits::Close);
    assert_eq!(r.card().await, None);
    assert_eq!(r.launch().await, StatusCode::BAD_REQUEST);
    assert_eq!(r.quit(false).await.0, StatusCode::BAD_REQUEST);
    assert!(r.calls().is_empty(), "{:?}", r.calls());
}

#[tokio::test]
async fn the_card_comes_and_goes_with_the_flatpak() {
    let r = rig(Exits::Close);
    r.install();
    let g = r.card().await.unwrap();
    assert_eq!(
        (&g["name"], &g["source"], &g["via"]),
        (&json!("Roblox"), &json!("app"), &json!("Sober"))
    );
    assert_eq!(
        (&g["installed"], &g["running"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(
        g["caps"],
        json!({"install": false, "controls": false, "achievements": false, "launchOptions": false,
            "saves": false, "screenshots": true, "art": false})
    );
    assert_eq!((&g["update"], &g["legacyId"]), (&Value::Null, &Value::Null));
    let (st, _) = r
        .call("POST", "/api/install", json!({"id": "app:sober"}))
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    r.uninstall();
    assert_eq!(r.card().await, None);
}

#[tokio::test]
async fn start_runs_the_flatpak_and_lays_out_its_windows() {
    let r = rig(Exits::Close);
    r.install();
    assert_eq!(r.launch().await, StatusCode::NO_CONTENT);
    r.until_called(&format!("spawn flatpak run {SOBER}")).await;
    // The session is made ready for the desktop portal before the app starts.
    assert_portal(&r.calls()[0]);
    r.running();
    // Alone on its own workspace, tiled: fullscreen would hide the windows it opens.
    r.until("the main window in front", |r| r.focused() == Some(50))
        .await;
    assert_eq!((r.win(50).ws.as_str(), r.shown().as_str()), (WS, WS));
    assert!(!r.win(50).floating);
    r.open(51, "Servers");
    r.until("the pop-up in front", |r| r.focused() == Some(51))
        .await;
    assert!(r.win(51).floating && !r.win(50).floating);
    r.close(51);
    r.until("the main window again", |r| r.focused() == Some(50))
        .await;
    // Only changes are acted on.
    let before = r.calls();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(r.calls(), before);
    assert!(
        !before.iter().any(|c| c.contains("fullscreen enable")),
        "{before:?}"
    );
    let g = r.card().await.unwrap();
    assert_eq!(g["running"], true);
    assert!(g["lastPlayed"].as_u64().is_some());
    // Gone: back to where it was started from.
    r.fake.stop();
    r.until("back", |r| r.shown() == "1").await;
}

#[tokio::test]
async fn a_pop_up_already_open_floats_and_the_main_window_is_known_by_its_title() {
    let r = rig(Exits::Close);
    r.install();
    r.running();
    r.close(50);
    r.open(40, "Servers");
    r.open(41, "Sober");
    assert_eq!(r.launch().await, StatusCode::NO_CONTENT);
    r.until("the pop-up in front", |r| r.focused() == Some(40))
        .await;
    assert!(r.win(40).floating && !r.win(41).floating);
    assert_eq!(r.win(41).ws, WS);
}

#[tokio::test]
async fn one_already_running_is_only_brought_to_the_front() {
    let r = rig(Exits::Close);
    r.install();
    r.running();
    // Started from Steam's own shortcut: Steam's reaper sits above the sandbox.
    let argv = [
        "reaper",
        "SteamLaunch",
        "AppId=3985792764",
        "--",
        "/usr/bin/flatpak",
        "run",
        SOBER,
    ];
    process(&r.proc, 900, "reaper", &argv, false);
    assert_eq!(r.card().await.unwrap()["running"], true);
    assert_eq!(r.launch().await, StatusCode::NO_CONTENT);
    r.until("in front", |r| r.focused() == Some(50)).await;
    let calls = r.calls();
    assert!(!calls.iter().any(|c| c.starts_with("spawn")), "{calls:?}");
}

#[tokio::test]
async fn a_lone_crash_box_is_not_running_and_play_starts_anew() {
    let r = rig(Exits::Close);
    r.install();
    r.running();
    r.close(50);
    r.window(60, "sober_services", "");
    assert_eq!(r.card().await.unwrap()["running"], false);
    assert_eq!(r.launch().await, StatusCode::NO_CONTENT);
    let calls = r.calls();
    assert_eq!(calls.len(), 3, "{calls:?}");
    assert_eq!(calls[0], format!("flatpak kill {SOBER}"));
    assert_portal(&calls[1]);
    assert_eq!(calls[2], format!("spawn flatpak run {SOBER}"));
}

#[tokio::test]
async fn a_crash_box_left_by_a_game_is_stopped() {
    let r = rig(Exits::Close);
    r.install();
    assert_eq!(r.launch().await, StatusCode::NO_CONTENT);
    r.running();
    r.until("in front", |r| r.focused() == Some(50)).await;
    r.window(60, "sober_services", "");
    r.close(50);
    r.until_called(&format!("flatpak kill {SOBER}")).await;
    r.until("back", |r| r.shown() == "1").await;
}

#[tokio::test]
async fn a_crash_before_any_window_is_stopped_too() {
    let r = rig(Exits::Close);
    r.install();
    assert_eq!(r.launch().await, StatusCode::NO_CONTENT);
    r.running();
    r.close(50);
    r.window(60, "sober_services", "");
    r.until_called(&format!("flatpak kill {SOBER}")).await;
}

#[tokio::test(start_paused = true)]
async fn quit_closes_the_window_and_that_is_all() {
    let r = rig(Exits::Close);
    r.install();
    r.running();
    let (st, v) = r.quit(false).await;
    assert_eq!((st, v), (StatusCode::OK, json!({"state": "closed"})));
    assert_eq!(r.calls(), ["[con_id=50] kill"]);
    assert_eq!(r.card().await.unwrap()["running"], false);
    assert_eq!(r.quit(false).await.0, StatusCode::CONFLICT);
}

#[tokio::test(start_paused = true)]
async fn a_window_close_that_is_not_enough_ends_with_flatpak_kill_and_no_signals() {
    let r = rig(Exits::FlatpakKill);
    r.install();
    r.running();
    let (_, v) = r.quit(false).await;
    assert_eq!(v, json!({"state": "closed"}));
    assert_eq!(
        r.calls(),
        ["[con_id=50] kill".into(), format!("flatpak kill {SOBER}")]
    );
}

#[tokio::test(start_paused = true)]
async fn force_quit_is_flatpak_kill_at_once() {
    let r = rig(Exits::FlatpakKill);
    r.install();
    r.running();
    let (_, v) = r.quit(true).await;
    assert_eq!(v, json!({"state": "closed"}));
    assert_eq!(r.calls(), [format!("flatpak kill {SOBER}")]);
}

#[tokio::test]
async fn stream_screenshots_are_kept_with_the_app() {
    let r = rig(Exits::Close);
    r.install();
    let list = "/api/games/app%3Asober/screenshots";
    let (st, v) = r.call("GET", list, Value::Null).await;
    assert_eq!((st, v), (StatusCode::OK, json!([])));
    let (st, v) = r
        .call("GET", "/api/games/app%3Asober/local", Value::Null)
        .await;
    assert_eq!(
        (st, v),
        (StatusCode::OK, json!({"screenshots": [], "saves": null}))
    );
    for gone in ["saves", "info", "news", "achievements"] {
        let path = format!("/api/games/app%3Asober/{gone}");
        let (st, _) = send_raw(&r.app, "GET", &path, Some(SECRET), None).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{gone}");
    }
}
