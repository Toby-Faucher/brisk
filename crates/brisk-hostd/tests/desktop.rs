//! Playing without Big Picture: the toggle, the launch watch and Steam's workspace, against a fake
//! sway that keeps its windows in memory, a fake /proc and the fake bridge. No real Steam or sway.

mod common;

use axum::http::StatusCode;
use brisk_hostd::http::{AppState, router};
use brisk_hostd::steam::{Game, GamesResult};
use common::{call, data_cfg};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const FAKE_BRIDGE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/fake-bridge.sh");
const STEAM_WS: &str = "brisk-steam";

#[derive(Clone, Debug)]
struct Win {
    id: u64,
    class: String,
    title: String,
    pid: u32,
    ws: String,
    fullscreen: bool,
    floating: bool,
}

/// Just enough sway: windows on workspaces, and the commands hostd sends.
#[derive(Default)]
struct Sway {
    wins: Vec<Win>,
    ws: String,
    focus: Option<u64>,
    calls: Vec<String>,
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
                let nodes: Vec<Value> = self
                    .wins
                    .iter()
                    .filter(|w| w.ws == *n)
                    .map(|w| {
                        let kind = if w.floating { "floating_con" } else { "con" };
                        let mut v = json!({"id": w.id, "type": kind, "name": w.title,
                            "pid": w.pid, "fullscreen_mode": u8::from(w.fullscreen)});
                        // A dotted name is a native Wayland window: an app id, no X11 class.
                        if w.class.contains('.') || w.class == "sober_services" {
                            v["app_id"] = json!(w.class);
                        } else {
                            v["window_properties"] = json!({"class": w.class});
                        }
                        v
                    })
                    .collect();
                json!({"type": "workspace", "name": n, "focused": *n == self.ws, "nodes": nodes})
            })
            .collect();
        json!({"type": "root", "nodes": [{"type": "output", "nodes": spaces}]}).to_string()
    }

    fn command(&mut self, cmd: &str) {
        if let Some(name) = cmd.strip_prefix("workspace --no-auto-back-and-forth ") {
            self.ws = name.trim_matches('"').into();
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
            (self.wins[i].floating, self.wins[i].fullscreen) = (false, false);
        } else if what == "floating enable, move position center" {
            self.wins[i].floating = true;
        } else if what == "fullscreen disable" {
            self.wins[i].fullscreen = false;
        } else if what == "focus" {
            self.ws = self.wins[i].ws.clone();
            self.focus = Some(self.wins[i].id);
        } else if what == "focus, fullscreen enable" {
            self.ws = self.wins[i].ws.clone();
            self.wins[i].fullscreen = true;
        } else if what == "kill" {
            self.wins.remove(i);
        } else {
            panic!("unknown sway command: {cmd}");
        }
    }
}

/// Holds one `get_tree` back: it says it got there, then waits to be let go.
type Hold = (
    tokio::sync::oneshot::Sender<()>,
    std::sync::mpsc::Receiver<()>,
);

struct Fake(Mutex<Sway>, Mutex<Option<Hold>>);

impl brisk_hostd::host::Runner for Fake {
    fn run(&self, prog: &str, args: &[&str]) -> Option<String> {
        if args.contains(&"get_tree") {
            let hold = self.1.lock().unwrap().take();
            if let Some((reached, go)) = hold {
                reached.send(()).unwrap();
                let _ = go.recv();
            }
        }
        let mut s = self.0.lock().unwrap();
        if prog == "flatpak" {
            s.calls.push(format!("{prog} {}", args.join(" ")));
        }
        if prog != "swaymsg" || args.contains(&"get_outputs") || args.contains(&"output") {
            return Some("[]".into());
        }
        if args.contains(&"get_tree") {
            return Some(s.tree());
        }
        let cmd = args.last().unwrap();
        s.calls.push((*cmd).to_string());
        s.command(cmd);
        Some(String::new())
    }
    fn spawn(&self, prog: &str, args: &[&str], _: &[(String, String)]) -> bool {
        let mut s = self.0.lock().unwrap();
        // `env -u NAME... flatpak run ...` starts the same thing (see `apps::command`).
        let line = match args.iter().position(|a| *a == "flatpak") {
            Some(i) if prog == "env" => args[i..].join(" "),
            _ => format!("{prog} {}", args.join(" ")),
        };
        s.calls.push(line);
        true
    }
}

struct Rig {
    app: axum::Router,
    state: Arc<AppState>,
    sway: Arc<Fake>,
    proc: PathBuf,
    data: PathBuf,
    bridge_log: PathBuf,
    _dir: tempfile::TempDir,
}

/// The bridge script for `mode` (see fake-bridge.sh); `noapp` is a Sunshine without the app.
fn write_bridge(dir: &Path, mode: &str) -> (PathBuf, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let (bin, log) = (dir.join("bridge.sh"), dir.join("bridge.log"));
    let body = if mode == "noapp" {
        "printf 'page\\thttp://x/?wt=https://100.64.0.1:4433/token123&hash=ab\\n'; sleep 0.2; printf 'noapp\\tDesktop\\n'; exit 1".to_string()
    } else {
        format!(
            "FAKE_BRIDGE_LOG='{}' FAKE_BRIDGE_MODE='{mode}' exec '{FAKE_BRIDGE}' \"$@\"",
            log.display()
        )
    };
    std::fs::write(&bin, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    (bin, log)
}

fn rig(bridge: &str) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = data_cfg(&dir.path().join("data"));
    std::fs::create_dir_all(&cfg.data_dir).unwrap();
    let (bin, bridge_log) = write_bridge(dir.path(), bridge);
    cfg.bridge_bin = bin;
    cfg.bridge_listen = Some("100.64.0.1:4433".into());
    cfg.tls_dir = dir.path().join("tls");
    std::fs::create_dir_all(&cfg.tls_dir).unwrap();
    for f in ["bridge.key.pem", "bridge.pem"] {
        std::fs::write(cfg.tls_dir.join(f), "-----BEGIN fake\n").unwrap();
    }
    cfg.app_id = 42;
    cfg.desktop_app = "Desktop".into();
    cfg.steam_dir = dir.path().join("steam");
    cfg.steam_key_file = dir.path().join("nokey");
    cfg.steam_api_base = "http://127.0.0.1:1".into();
    cfg.steam_store_base = "http://127.0.0.1:1".into();
    cfg.proc_dir = dir.path().join("proc");
    cfg.flatpak_dirs = vec![dir.path().join("flatpak")];
    let iso = dir.path().join("mk.iso");
    std::fs::write(&iso, "x").unwrap();
    std::fs::write(
        cfg.data_dir.join("emulators.json"),
        json!([{"name": "Mario Kart Wii", "emulator": "dolphin", "file": iso}]).to_string(),
    )
    .unwrap();
    let sway = Sway {
        ws: "1".into(),
        ..Sway::default()
    };
    let sway = Arc::new(Fake(Mutex::new(sway), Mutex::default()));
    let (data, proc) = (cfg.data_dir.clone(), cfg.proc_dir.clone());
    let clock = Arc::new(brisk_hostd::host::SystemClock::default());
    let mut state = AppState::with_host(cfg, sway.clone(), clock);
    state.stream.focus_poll = Duration::from_millis(10);
    state.stream.limits = brisk_hostd::play::Limits {
        start: Duration::from_millis(400),
        settle: Duration::from_secs(60),
        gone: Duration::from_millis(100),
        early: Duration::from_millis(100),
        linger: Duration::from_millis(300),
        alert: Duration::from_millis(50),
    };
    let mut game = Game::steam(10, "Half-Life");
    game.installed = true;
    let mut games = vec![game];
    let recs = brisk_hostd::emu::load(&data);
    games.extend(brisk_hostd::emu::games(&recs, &proc, &data));
    *state.games.lock().unwrap() = Some(GamesResult {
        games,
        owned_available: true,
        id_scheme: 1,
    });
    let state = Arc::new(state);
    let r = Rig {
        app: router(state.clone()),
        state,
        sway,
        proc,
        data,
        bridge_log,
        _dir: dir,
    };
    r.open(6, "steam", "Steam", 400);
    r
}

impl Rig {
    async fn call(&self, method: &str, path: &str, body: Value) -> (StatusCode, Value) {
        let body = (!body.is_null()).then(|| body.to_string());
        call(&self.app, method, path, true, body).await
    }
    async fn play(&self) -> Value {
        self.call("GET", "/api/stream/play", Value::Null).await.1
    }
    async fn toggle(&self, on: bool) {
        let (st, v) = self
            .call("PUT", "/api/stream/desktop", json!({"on": on}))
            .await;
        assert_eq!((st, &v["desktop"]), (StatusCode::OK, &json!(on)), "{v}");
    }
    async fn start(&self, id: Option<&str>) {
        let mut body = json!({"preset": "balanced"});
        if let Some(id) = id {
            body["id"] = json!(id);
        }
        let (st, v) = self.call("POST", "/api/stream", body).await;
        assert_eq!(st, StatusCode::OK, "{v}");
    }
    async fn stream_state(&self) -> String {
        let v = self.call("GET", "/api/stream", Value::Null).await.1;
        v["state"].as_str().unwrap().into()
    }
    /// Polls until the game is in `phase`.
    async fn phase(&self, phase: &str) -> Value {
        for _ in 0..200 {
            let v = self.play().await;
            if v["game"]["phase"] == phase {
                return v;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("never {phase}: {}", self.play().await);
    }
    /// Waits for a whole look of the launch watch that began after this call, so it has seen
    /// the processes set up so far. The watch reads sway before /proc and alone says whether
    /// Steam is on screen: a change there coming back means it has looked.
    async fn looked(&self) {
        let was = std::mem::replace(&mut self.sway.0.lock().unwrap().ws, STEAM_WS.into());
        for _ in 0..200 {
            if self.play().await["steamShown"] == true {
                self.sway.0.lock().unwrap().ws = was;
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("the watch never looked: {}", self.play().await);
    }
    async fn until(&self, what: &str, f: impl Fn(&Rig) -> bool) {
        for _ in 0..200 {
            if f(self) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("never: {what}");
    }
    async fn idle(&self) {
        for _ in 0..200 {
            if self.stream_state().await == "idle" {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("the stream never stopped");
    }
    fn open(&self, id: u64, class: &str, title: &str, pid: u32) {
        let mut s = self.sway.0.lock().unwrap();
        // Like sway: a new window opens on the workspace that has the focus.
        let ws = s.ws.clone();
        s.wins.push(Win {
            id,
            class: class.into(),
            title: title.into(),
            pid,
            ws,
            fullscreen: false,
            floating: false,
        });
    }
    fn close(&self, id: u64) {
        self.sway.0.lock().unwrap().wins.retain(|w| w.id != id);
    }
    /// Polls until the page is told that Steam needs `what`.
    async fn needs(&self, what: Value) -> Value {
        for _ in 0..200 {
            let v = self.play().await;
            if v["steamNeeds"] == what {
                return v;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("never {what}: {}", self.play().await);
    }
    fn window_log(&self) -> String {
        std::fs::read_to_string(self.data.join("steam-windows.jsonl")).unwrap_or_default()
    }
    fn win(&self, id: u64) -> Win {
        let s = self.sway.0.lock().unwrap();
        s.wins.iter().find(|w| w.id == id).unwrap().clone()
    }
    fn shown(&self) -> String {
        self.sway.0.lock().unwrap().ws.clone()
    }
    fn calls(&self) -> Vec<String> {
        self.sway.0.lock().unwrap().calls.clone()
    }
    fn called(&self, what: &str) -> usize {
        self.calls().iter().filter(|c| *c == what).count()
    }
    fn bridge_starts(&self) -> Vec<String> {
        let log = std::fs::read_to_string(&self.bridge_log).unwrap_or_default();
        log.lines()
            .filter(|l| l.starts_with("start"))
            .map(String::from)
            .collect()
    }
    fn process(&self, pid: u32, ppid: u32, comm: &str, argv: &[&str]) {
        let d = self.proc.join(pid.to_string());
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("cmdline"), argv.join("\0") + "\0").unwrap();
        std::fs::write(d.join("stat"), format!("{pid} ({comm}) S {ppid} 1 1 0")).unwrap();
    }
    /// Steam started game 10: its reaper, its process and its Proton window.
    fn game_starts(&self) {
        let reaper = ["reaper", "SteamLaunch", "AppId=10", "--", "proton"];
        self.process(500, 400, "reaper", &reaper);
        self.process(502, 500, "hl.exe", &["hl.exe"]);
        self.open(16, "steam_app_10", "Half-Life", 502);
    }
    fn game_exits(&self, pids: &[u32], window: u64) {
        for p in pids {
            std::fs::remove_dir_all(self.proc.join(p.to_string())).unwrap();
        }
        let mut s = self.sway.0.lock().unwrap();
        s.wins.retain(|w| w.id != window);
    }
}

#[tokio::test]
async fn off_by_default_and_then_nothing_changes() {
    let r = rig("");
    let v = r.play().await;
    assert_eq!(v["desktop"], false);
    r.start(Some("steam:10")).await;
    r.until("Steam is asked", |r| {
        r.called("steam steam://rungameid/10") == 1
    })
    .await;
    r.game_starts();
    r.until("the game is fullscreen", |r| r.win(16).fullscreen)
        .await;
    assert!(r.bridge_starts()[0].contains("--app 42 "));
    let want = [
        "steam steam://rungameid/10",
        "[con_id=16] focus, fullscreen enable",
    ];
    assert_eq!(r.calls(), want);
    let v = r.play().await;
    assert_eq!((&v["live"], &v["game"]), (&json!(false), &Value::Null));
    // The game ends: the stream stays, as it always did.
    r.game_exits(&[500, 502], 16);
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(r.stream_state().await, "live");
    let (st, _) = r
        .call("POST", "/api/stream/view", json!({"show": "steam"}))
        .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert!(!r.data.join("desktop.json").exists());
}

#[tokio::test]
async fn a_game_runs_beside_steam_and_its_end_stops_the_stream() {
    let r = rig("");
    r.toggle(true).await;
    assert!(r.calls().is_empty(), "the toggle alone leaves sway alone");
    r.start(Some("steam:10")).await;
    assert!(r.bridge_starts()[0].contains("--app-name Desktop "));
    assert_eq!(r.win(6).ws, STEAM_WS);
    let v = r.phase("starting").await;
    assert_eq!(v["live"], true);
    assert_eq!(v["game"]["name"], "Half-Life");
    r.game_starts();
    r.phase("running").await;
    assert!(r.win(16).fullscreen);
    assert_eq!((r.win(16).ws, r.shown()), ("1".into(), "1".into()));
    // A Steam window that opens during play is put away, without touching the focus.
    r.open(30, "steam", "Friends List", 400);
    r.until("it is moved", |r| r.win(30).ws == STEAM_WS).await;
    assert_eq!((r.win(30).ws, r.shown()), (STEAM_WS.into(), "1".into()));
    assert_eq!(r.win(16).ws, "1", "a Proton window is not Steam's");
    assert_eq!(r.called("[con_id=16] focus, fullscreen enable"), 1);

    r.game_exits(&[500, 502], 16);
    r.phase("ended").await;
    r.idle().await;
    let v = r.play().await;
    assert_eq!(
        (&v["live"], &v["game"]["phase"]),
        (&json!(false), &json!("ended"))
    );
    // The row is closed a moment after the state turns idle.
    let mut ended = false;
    for _ in 0..200 {
        let v = r.call("GET", "/api/sessions", Value::Null).await.1;
        ended = v["sessions"][0]["ended"].is_u64();
        if ended {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(ended, "the session has no end");
    // The toggle is still on, so Steam stays on its workspace for the next game.
    assert_eq!(r.win(6).ws, STEAM_WS);
}

#[tokio::test]
async fn show_steam_and_back_leaves_the_game_alone() {
    let r = rig("");
    r.toggle(true).await;
    r.start(Some("steam:10")).await;
    r.game_starts();
    r.phase("running").await;
    let (st, v) = r
        .call("POST", "/api/stream/view", json!({"show": "steam"}))
        .await;
    assert_eq!((st, &v["steamShown"]), (StatusCode::OK, &json!(true)));
    assert_eq!(r.shown(), STEAM_WS);
    assert!(r.win(16).fullscreen);
    let (st, v) = r
        .call("POST", "/api/stream/view", json!({"show": "game"}))
        .await;
    assert_eq!((st, &v["steamShown"]), (StatusCode::OK, &json!(false)));
    assert_eq!(r.shown(), "1");
    assert_eq!(r.called("[con_id=16] focus, fullscreen enable"), 1);
    assert_eq!(r.called("steam steam://open/games"), 0);
    let (st, _) = r
        .call("POST", "/api/stream/view", json!({"show": "x"}))
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_game_window_that_opens_beside_steam_comes_to_its_own_workspace() {
    let r = rig("");
    r.toggle(true).await;
    r.start(Some("steam:10")).await;
    r.phase("starting").await;
    // Steam asks something, the person answers it there, and the game opens on that workspace.
    r.call("POST", "/api/stream/view", json!({"show": "steam"}))
        .await;
    r.game_starts();
    r.phase("running").await;
    assert_eq!((r.win(16).ws, r.shown()), ("1".into(), "1".into()));
}

#[tokio::test]
async fn a_launch_that_gets_nowhere_times_out_and_can_still_start() {
    let r = rig("");
    r.toggle(true).await;
    r.start(Some("steam:10")).await;
    r.phase("timed-out").await;
    assert_eq!(r.stream_state().await, "live", "Steam may need an answer");
    r.game_starts();
    r.phase("running").await;
    assert_eq!(r.called("steam steam://rungameid/10"), 1);
}

#[tokio::test]
async fn a_steam_question_during_a_launch_is_an_alert_without_its_title() {
    let r = rig("");
    r.toggle(true).await;
    r.start(Some("steam:10")).await;
    r.phase("starting").await;
    r.open(30, "steam", "Half-Life EULA for jane_doe", 400);
    let v = r.needs(json!("agreement")).await;
    assert!(!v.to_string().contains("jane_doe"), "{v}");
    assert!(r.window_log().contains("Half-Life EULA for jane_doe"));
    assert_eq!(r.shown(), "1", "the alert does not switch the view");
    r.close(30);
    r.needs(Value::Null).await;
    r.game_starts();
    r.phase("running").await;
}

#[tokio::test]
async fn steam_windows_during_a_game_never_move_the_focus() {
    let r = rig("");
    r.toggle(true).await;
    r.start(Some("steam:10")).await;
    r.game_starts();
    r.phase("running").await;
    let before = r.calls().len();
    r.open(30, "steam", "Half-Life EULA", 400);
    r.open(31, "steam", "Sign in to Steam", 400);
    r.needs(json!("sign-in")).await;
    assert!(r.window_log().contains("\"game_fullscreen\":true"));
    let put_away = |id| {
        format!("[con_id={id}] move --no-auto-back-and-forth container to workspace \"{STEAM_WS}\"")
    };
    assert_eq!(r.calls().split_off(before), [put_away(30), put_away(31)]);
    assert!(r.win(16).fullscreen);
    assert_eq!(r.shown(), "1");
}

#[tokio::test]
async fn steams_windows_are_only_watched_while_the_toggle_is_on() {
    let r = rig("");
    r.open(30, "steam", "Sign in to Steam", 400);
    r.start(Some("steam:10")).await;
    r.game_starts();
    r.until("the game is fullscreen", |r| r.win(16).fullscreen)
        .await;
    assert_eq!(r.play().await["steamNeeds"], Value::Null);
    assert_eq!(r.window_log(), "");
    r.call("DELETE", "/api/stream", Value::Null).await;
    // Turned off during a stream without Big Picture: that stream goes on, the watching stops.
    r.toggle(true).await;
    r.start(Some("steam:10")).await;
    r.needs(json!("sign-in")).await;
    r.toggle(false).await;
    r.needs(Value::Null).await;
    let log = r.window_log();
    r.open(32, "steam", "Friends List", 400);
    r.until("it is put away", |r| r.win(32).ws == STEAM_WS)
        .await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(r.window_log(), log);
}

#[tokio::test]
async fn a_steam_update_is_not_a_timeout() {
    let r = rig("");
    let apps = r.data.parent().unwrap().join("steam/steamapps");
    std::fs::create_dir_all(&apps).unwrap();
    let manifest = |flags: u32| {
        let acf = format!(
            "\"AppState\"\n{{\n\"appid\" \"10\"\n\"name\" \"Half-Life\"\n\"StateFlags\" \"{flags}\"\n}}\n"
        );
        std::fs::write(apps.join("appmanifest_10.acf"), acf).unwrap();
    };
    manifest(4 | 1024);
    r.toggle(true).await;
    r.start(Some("steam:10")).await;
    r.phase("updating").await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    r.phase("updating").await;
    manifest(4);
    r.phase("starting").await;
    r.game_starts();
    r.phase("running").await;
}

#[tokio::test]
async fn an_emulator_game_ends_the_stream_too() {
    let r = rig("");
    r.toggle(true).await;
    r.start(Some("emu:dolphin:mario-kart-wii")).await;
    r.phase("starting").await;
    let iso = r.data.parent().unwrap().join("mk.iso");
    let argv = ["dolphin-emu", "-b", "-e", iso.to_str().unwrap()];
    r.process(800, 1, "dolphin-emu", &argv);
    r.open(40, "dolphin-emu", "Dolphin", 800);
    r.phase("running").await;
    assert!(r.win(40).fullscreen);
    r.game_exits(&[800], 40);
    r.phase("ended").await;
    r.idle().await;
}

#[tokio::test]
async fn a_game_that_dies_at_once_is_reported() {
    let r = rig("");
    r.toggle(true).await;
    r.start(Some("steam:10")).await;
    let reaper = ["reaper", "SteamLaunch", "AppId=10", "--", "proton"];
    r.process(500, 400, "reaper", &reaper);
    r.looked().await;
    std::fs::remove_dir_all(r.proc.join("500")).unwrap();
    let v = r.phase("failed").await;
    assert_eq!(v["game"]["message"], "It closed before its window opened");
    assert_eq!(r.stream_state().await, "live");
}

#[tokio::test]
async fn turning_it_off_puts_steam_back() {
    let r = rig("");
    r.open(7, "steam", "Steam Big Picture Mode", 400);
    r.toggle(true).await;
    r.start(Some("steam:10")).await;
    assert_eq!(r.called("steam steam://close/bigpicture"), 1);
    r.game_starts();
    r.phase("running").await;
    // Off during a stream: this stream goes on as it is, a quality change included.
    r.toggle(false).await;
    assert_eq!(r.win(6).ws, STEAM_WS);
    r.start(None).await;
    assert!(r.bridge_starts()[1].contains("--app-name Desktop "));
    assert_eq!(r.win(6).ws, STEAM_WS);
    r.call("DELETE", "/api/stream", Value::Null).await;
    assert_eq!((r.win(6).ws, r.win(7).ws), ("1".into(), "1".into()));
    assert_eq!(r.shown(), "1");
    assert_eq!(r.called("steam steam://open/bigpicture"), 1);
    let before = r.calls().len();
    r.start(Some("steam:10")).await;
    assert!(r.bridge_starts()[2].contains("--app 42 "));
    assert_eq!(r.win(6).ws, "1");
    r.call("DELETE", "/api/stream", Value::Null).await;
    let extra: Vec<String> = r.calls().split_off(before);
    assert!(
        extra.iter().all(|c| !c.contains("workspace")),
        "nothing left to put back: {extra:?}"
    );
}

#[tokio::test]
async fn a_look_that_ends_after_the_stop_leaves_steam_where_it_was_put_back() {
    let r = rig("");
    r.toggle(true).await;
    r.start(Some("steam:10")).await;
    r.game_starts();
    r.phase("running").await;
    r.toggle(false).await;
    // The watch's next look waits for sway while the stream stops.
    let (reached, got_there) = tokio::sync::oneshot::channel();
    let (go, wait) = std::sync::mpsc::channel();
    *r.sway.1.lock().unwrap() = Some((reached, wait));
    got_there.await.unwrap();
    r.call("DELETE", "/api/stream", Value::Null).await;
    assert_eq!(r.win(6).ws, "1");
    go.send(()).unwrap();
    // Time for the look to finish; a machine too slow for it can only miss a fault, not make one.
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(r.win(6).ws, "1");
}

#[tokio::test]
async fn off_while_idle_puts_steam_back_at_once_even_after_a_restart() {
    let r = rig("");
    r.toggle(true).await;
    r.start(Some("steam:10")).await;
    r.call("DELETE", "/api/stream", Value::Null).await;
    assert_eq!(r.win(6).ws, STEAM_WS);
    // A new hostd reads what the old one changed.
    let mut state = AppState::with_host(
        r.state.cfg.clone(),
        r.sway.clone(),
        Arc::new(brisk_hostd::host::SystemClock::default()),
    );
    state.stream.focus_poll = Duration::from_millis(10);
    assert!(state.stream.play_info().desktop);
    state.stream.leave_desktop().await;
    assert_eq!(r.win(6).ws, STEAM_WS, "still on: nothing to put back");
    let app = router(Arc::new(state));
    let off = Some(json!({"on": false}).to_string());
    let (st, _) = call(&app, "PUT", "/api/stream/desktop", true, off).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(r.win(6).ws, "1");
}

#[tokio::test]
async fn without_a_game_the_stream_opens_on_steam() {
    let r = rig("");
    r.sway.0.lock().unwrap().wins.clear();
    r.toggle(true).await;
    r.start(None).await;
    assert_eq!(r.shown(), STEAM_WS);
    assert_eq!(r.called("steam steam://open/games"), 1);
    let v = r.play().await;
    assert_eq!((&v["live"], &v["game"]), (&json!(true), &Value::Null));
    r.call("DELETE", "/api/stream", Value::Null).await;
}

#[tokio::test]
async fn a_sunshine_without_the_desktop_app_says_so() {
    let r = rig("noapp");
    r.toggle(true).await;
    // The bridge may be gone before or after the answer; either way the page can read why.
    r.call(
        "POST",
        "/api/stream",
        json!({"preset": "fast", "id": "steam:10"}),
    )
    .await;
    r.idle().await;
    let v = r.play().await;
    let why = v["error"].as_str().unwrap_or_default();
    assert!(why.contains("no app called \"Desktop\""), "{v}");
    r.toggle(false).await;
    assert_eq!(r.play().await["error"], Value::Null);
}

#[tokio::test]
async fn the_routes_need_the_secret_and_a_good_body() {
    let r = rig("");
    let (st, _) = call(&r.app, "GET", "/api/stream/play", false, None).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    for bad in [json!({}), json!({"on": "yes"}), json!({"on": true, "x": 1})] {
        let (st, _) = r.call("PUT", "/api/stream/desktop", bad).await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
    }
}

const SOBER: &str = "org.vinegarhq.Sober";
const RUN_SOBER: &str = "flatpak run org.vinegarhq.Sober";
const KILL_SOBER: &str = "flatpak kill org.vinegarhq.Sober";
const APP_WS: &str = "brisk-app";

impl Rig {
    /// Sober is installed and the library has read it.
    async fn install_sober(&self) {
        let flatpak = self.data.parent().unwrap().join("flatpak");
        let d = flatpak.join("app").join(SOBER).join("current/active");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("metadata"), "[Application]\n").unwrap();
        let (st, v) = self.call("GET", "/api/games", Value::Null).await;
        assert_eq!(st, StatusCode::OK, "{v}");
    }
    /// A process inside Sober's sandbox.
    fn sandboxed(&self, pid: u32, comm: &str) {
        self.process(pid, 1, comm, &[comm]);
        let c = format!("0::/user.slice/app.slice/app-flatpak-{SOBER}-7.scope\n");
        std::fs::write(self.proc.join(pid.to_string()).join("cgroup"), c).unwrap();
    }
}

impl Rig {
    fn focused(&self) -> Option<u64> {
        self.sway.0.lock().unwrap().focus
    }
    /// Sober is up: its sandbox and its main window.
    fn sober_starts(&self) {
        self.sandboxed(600, "bwrap");
        self.sandboxed(601, "sober_services");
        // A native Wayland window: no X11 class to go by.
        self.open(30, SOBER, "Sober", 601);
    }
    fn sober_exits(&self) {
        for pid in [600, 601] {
            std::fs::remove_dir_all(self.proc.join(pid.to_string())).unwrap();
        }
    }
}

#[tokio::test]
async fn an_app_on_the_desktop_has_its_own_workspace_and_the_stream_ends_with_it() {
    let r = rig("");
    r.install_sober().await;
    r.toggle(true).await;
    r.start(Some("app:sober")).await;
    r.until("flatpak run", |r| r.called(RUN_SOBER) == 1).await;
    r.sober_starts();
    let v = r.phase("running").await;
    assert_eq!(v["game"]["name"], "Roblox");
    r.until("in front", |r| r.focused() == Some(30)).await;
    assert_eq!((r.win(30).ws.as_str(), r.shown()), (APP_WS, APP_WS.into()));
    assert!(!r.win(30).floating && !r.win(30).fullscreen);
    // Its own windows float over it, whatever they are named; a pid finds them.
    r.open(31, "org.roblox.Player", "Servers", 601);
    r.until("the pop-up in front", |r| r.focused() == Some(31))
        .await;
    assert!(r.win(31).floating && !r.win(31).fullscreen);
    assert!(!r.win(30).floating && !r.win(30).fullscreen);
    r.close(31);
    r.until("the main window again", |r| r.focused() == Some(30))
        .await;
    r.close(30);
    r.sober_exits();
    r.phase("ended").await;
    r.idle().await;
    r.until("back", |r| r.shown() != APP_WS).await;
}

#[tokio::test]
async fn game_on_the_view_switch_is_the_app_even_with_a_window_at_home() {
    let r = rig("");
    r.install_sober().await;
    r.open(7, "foot", "a terminal", 700);
    r.toggle(true).await;
    r.start(Some("app:sober")).await;
    r.until("flatpak run", |r| r.called(RUN_SOBER) == 1).await;
    r.sober_starts();
    r.phase("running").await;
    r.until("in front", |r| r.focused() == Some(30)).await;
    for (show, ws) in [("steam", STEAM_WS), ("game", APP_WS)] {
        let (st, v) = r
            .call("POST", "/api/stream/view", json!({"show": show}))
            .await;
        assert_eq!(st, StatusCode::OK, "{v}");
        r.until(show, |r| r.shown() == ws).await;
    }
}

#[tokio::test]
async fn an_app_that_runs_already_is_streamed_without_a_second_start() {
    let r = rig("");
    r.install_sober().await;
    r.sober_starts();
    r.toggle(true).await;
    r.start(Some("app:sober")).await;
    r.phase("running").await;
    r.until("in front", |r| r.focused() == Some(30)).await;
    assert_eq!(r.shown(), APP_WS);
    assert_eq!(r.called(RUN_SOBER), 0);
}

#[tokio::test]
async fn an_app_left_with_its_crash_box_has_ended_and_is_stopped() {
    let r = rig("");
    r.install_sober().await;
    r.toggle(true).await;
    r.start(Some("app:sober")).await;
    r.until("flatpak run", |r| r.called(RUN_SOBER) == 1).await;
    r.sober_starts();
    r.phase("running").await;
    r.open(32, "sober_services", "", 601);
    r.close(30);
    r.phase("ended").await;
    r.until("flatpak kill", |r| r.called(KILL_SOBER) > 0).await;
    r.idle().await;
}

#[tokio::test]
async fn an_app_that_dies_at_start_has_failed() {
    let r = rig("");
    r.install_sober().await;
    r.toggle(true).await;
    r.start(Some("app:sober")).await;
    r.until("flatpak run", |r| r.called(RUN_SOBER) == 1).await;
    r.process(600, 1, "flatpak", &["/usr/bin/flatpak", "run", SOBER]);
    r.looked().await;
    std::fs::remove_dir_all(r.proc.join("600")).unwrap();
    let v = r.phase("failed").await;
    assert_eq!(v["game"]["message"], "It closed before its window opened");
    assert_eq!(r.stream_state().await, "live");
}

#[tokio::test]
async fn an_app_that_crashes_before_its_window_has_failed() {
    let r = rig("");
    r.install_sober().await;
    r.toggle(true).await;
    r.start(Some("app:sober")).await;
    r.until("flatpak run", |r| r.called(RUN_SOBER) == 1).await;
    r.sandboxed(601, "sober_services");
    r.open(32, "sober_services", "", 601);
    let v = r.phase("failed").await;
    assert_eq!(v["game"]["message"], "It crashed");
    r.until("the box is stopped", |r| r.called(KILL_SOBER) > 0)
        .await;
    r.close(32);
    std::fs::remove_dir_all(r.proc.join("601")).unwrap();
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert_eq!(r.play().await["game"]["message"], "It crashed");
    assert_eq!(r.stream_state().await, "live");
}
