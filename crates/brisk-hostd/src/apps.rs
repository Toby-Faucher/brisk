//! Flatpak apps shown as games: a static table, one row each. A second app is a new row.
//! `source.rs` puts them behind `GameSource`.
//!
//! An app has a card only while it is installed (user or system Flatpak). Its processes are found
//! by what Flatpak itself marks them with, not by the pid of `flatpak run`: every process of an
//! instance is in a systemd scope named `app-flatpak-<app id>-<instance>.scope`, and every
//! process inside the sandbox has `/.flatpak-info` naming the app. The scope needs a systemd user
//! session, so both are looked at.
//!
//! An app's windows are not made fullscreen: it opens more of its own, which sway would hide
//! behind a fullscreen one. The main window goes alone on a workspace of its own, where it fills
//! the screen, and the others float on top (see `Desktop::lay_out`).

use crate::desktop::{APP_WORKSPACE, Desktop, Layout, Tree, Window};
use crate::game::{Caps, Game, GameId, Source};
use crate::host::Runner;
use crate::running::{Proc, procs, sway_sock};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A Flatpak app that is played like a game.
pub(crate) struct App {
    /// The id's last part: `app:<slug>`.
    pub(crate) slug: &'static str,
    /// The card's name.
    pub(crate) name: &'static str,
    /// What runs it, shown as the card's badge.
    pub(crate) via: &'static str,
    /// The Flatpak application id.
    pub(crate) flatpak: &'static str,
    /// Window app ids or X11 classes, compared without case. A window is also found by its pid,
    /// so a name missing here does not lose it.
    pub(crate) windows: &'static [&'static str],
    /// The main window's title, which tells it from the app's other windows.
    pub(crate) title: &'static str,
    /// The app id of its crash box. The box keeps the sandbox alive after the game is gone.
    pub(crate) crash_box: &'static str,
}

/// Every app brisk knows.
pub(crate) static APPS: &[App] = &[App {
    slug: "sober",
    name: "Roblox",
    via: "Sober",
    flatpak: "org.vinegarhq.Sober",
    windows: &["org.vinegarhq.Sober", "sober"],
    title: "Sober",
    crash_box: "sober_services",
}];

/// Old numeric ids from here up are apps. Above the emulator range, so a number never means both.
const APPID_BASE: u32 = 0xF000_0000;

/// The row `id` names, if it is an app's.
pub(crate) fn of(id: &GameId) -> Option<&'static App> {
    let slug = id.app_slug()?;
    APPS.iter().find(|a| a.slug == slug)
}

/// `flatpak_dirs` are the user's and the system's Flatpak folders. Two `stat`s at most.
pub(crate) fn installed(flatpak_dirs: &[PathBuf], app: &App) -> bool {
    flatpak_dirs.iter().any(|d| {
        d.join("app")
            .join(app.flatpak)
            .join("current/active/metadata")
            .is_file()
    })
}

/// `flatpak run ... <app>` before it has turned into the sandbox (same pid).
fn is_flatpak_run(argv: &[String], app: &App) -> bool {
    argv.first()
        .is_some_and(|a| Path::new(a).file_name() == Some("flatpak".as_ref()))
        && argv.get(1).is_some_and(|a| a == "run")
        && argv.iter().any(|a| a == app.flatpak)
}

fn belongs(proc: &Path, p: &Proc, app: &App) -> bool {
    if is_flatpak_run(&p.argv, app) {
        return true;
    }
    let dir = proc.join(p.pid.to_string());
    let scope = format!("app-flatpak-{}-", app.flatpak);
    if std::fs::read_to_string(dir.join("cgroup")).is_ok_and(|c| c.contains(&scope)) {
        return true;
    }
    let name = format!("name={}", app.flatpak);
    std::fs::read_to_string(dir.join("root/.flatpak-info"))
        .is_ok_and(|i| i.lines().any(|l| l == name))
}

/// The pids of every process of the app, `flatpak` and `bwrap` included; `None` when it is not
/// running.
pub(crate) fn processes(ps: &[Proc], proc: &Path, app: &App) -> Option<HashSet<u32>> {
    let pids: HashSet<u32> = ps
        .iter()
        .filter(|p| belongs(proc, p, app))
        .map(|p| p.pid)
        .collect();
    (!pids.is_empty()).then_some(pids)
}

/// What sway shows of a running app.
pub(crate) enum Shows<'a> {
    /// No window (yet).
    Nothing,
    /// Its windows, the crash box left out.
    Game(Vec<&'a Window>),
    /// Only the crash box: the game is gone, whatever its processes say.
    Crash,
}

pub(crate) fn shows<'a>(tree: &'a Tree, app: &App, pids: &HashSet<u32>) -> Shows<'a> {
    let is_box = |w: &Window| w.class.eq_ignore_ascii_case(app.crash_box);
    let (boxes, game): (Vec<&Window>, Vec<&Window>) = tree
        .windows
        .iter()
        .filter(|w| {
            is_box(w)
                || w.pid.is_some_and(|p| pids.contains(&p))
                || app.windows.iter().any(|c| c.eq_ignore_ascii_case(&w.class))
        })
        .partition(|w| is_box(w));
    match (game.is_empty(), boxes.is_empty()) {
        (false, _) => Shows::Game(game),
        (true, false) => Shows::Crash,
        (true, true) => Shows::Nothing,
    }
}

/// Only the crash box is left. False when sway does not answer.
pub(crate) fn crashed(
    runner: &dyn Runner,
    env: &[(String, String)],
    app: &App,
    pids: &HashSet<u32>,
) -> bool {
    Tree::read(runner, &sway_sock(env))
        .is_some_and(|t| matches!(shows(&t, app, pids), Shows::Crash))
}

/// True if any app is running.
pub(crate) fn any_running(proc: &Path) -> bool {
    let ps = procs(proc);
    APPS.iter().any(|a| processes(&ps, proc, a).is_some())
}

/// The app's id, for the running playtime and the card.
pub(crate) fn id(app: &App) -> GameId {
    GameId::app(app.slug)
}

/// Steam's own settings for the programs it starts: its overlay and its container's graphics
/// drivers. Sober crashes on joining a game with them.
fn from_steam(name: &str) -> bool {
    matches!(
        name,
        "LD_PRELOAD"
            | "LD_LIBRARY_PATH"
            | "LD_AUDIT"
            | "LIBGL_DRIVERS_PATH"
            | "__EGL_VENDOR_LIBRARY_DIRS"
            | "__EGL_VENDOR_LIBRARY_FILENAMES"
            | "SteamAppId"
            | "SteamGameId"
            | "SteamOverlayGameId"
    ) || [
        "VK_",
        "ENABLE_VK_",
        "DISABLE_VK_",
        "PRESSURE_VESSEL_",
        "STEAM_",
    ]
    .iter()
    .any(|p| name.starts_with(p))
}

/// `flatpak run <app>`, never through Steam. Any of Steam's variables among `vars` (the names
/// in hostd's environment) is taken out with `env -u`.
pub(crate) fn command(
    app: &App,
    vars: impl Iterator<Item = String>,
) -> (&'static str, Vec<String>) {
    let mut args: Vec<String> = vars
        .filter(|v| from_steam(v))
        .flat_map(|v| ["-u".into(), v])
        .collect();
    let program = if args.is_empty() { "flatpak" } else { "env" };
    if program == "env" {
        args.push("flatpak".into());
    }
    args.extend(["run".into(), app.flatpak.into()]);
    (program, args)
}

/// Run by sway, which has the whole session's environment: hands the session's variables to the
/// systemd user manager and starts the GTK desktop portal if it is not up. Without them the
/// portal dies ("cannot open display"), and Sober has crashed on joining a game then. Harmless to
/// repeat. No `;` or `,`: sway would split the command there.
const PORTAL: &str = "exec (systemctl --user import-environment WAYLAND_DISPLAY DISPLAY \
    XDG_CURRENT_DESKTOP XDG_SESSION_TYPE SWAYSOCK || true) \
    && (systemctl --user reset-failed xdg-desktop-portal-gtk.service || true) \
    && systemctl --user start xdg-desktop-portal-gtk.service";

fn ready_portal(runner: &dyn Runner, env: &[(String, String)]) {
    let sock = sway_sock(env);
    let mut args: Vec<&str> = sock.iter().map(String::as_str).collect();
    args.push(PORTAL);
    if runner.run("swaymsg", &args).is_none() {
        tracing::warn!("sway did not take the command that readies the desktop portal");
    }
}

/// Starts the app, detached, unless it runs already; one that is down to its crash box is
/// stopped first. True when it is running afterwards.
pub(crate) fn launch(
    runner: &dyn Runner,
    proc: &Path,
    app: &App,
    env: &[(String, String)],
) -> bool {
    if let Some(pids) = processes(&procs(proc), proc, app) {
        if !crashed(runner, env, app, &pids) {
            tracing::info!("{} is already running; focusing it", app.name);
            return true;
        }
        tracing::warn!("only {}'s crash box is left; stopping it", app.name);
        kill(runner, app);
    }
    ready_portal(runner, env);
    let vars = std::env::vars_os().filter_map(|(k, _)| k.into_string().ok());
    let (program, args) = command(app, vars);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let env: Vec<(String, String)> = env
        .iter()
        .filter(|(k, _)| !from_steam(k))
        .cloned()
        .collect();
    runner.spawn(program, &args, &env)
}

/// Flatpak's own force stop: the whole sandbox gets SIGKILL.
pub(crate) fn kill(runner: &dyn Runner, app: &App) {
    runner.run("flatpak", &["kill", app.flatpak]);
}

/// How long [`follow`] waits.
#[derive(Clone, Copy)]
pub(crate) struct Waits {
    /// For the first window.
    pub(crate) window: Duration,
    /// With only the crash box on screen, before the app is stopped.
    pub(crate) crash: Duration,
    pub(crate) poll: Duration,
}

struct Follow {
    desktop: Arc<Desktop>,
    runner: Arc<dyn Runner>,
    proc: PathBuf,
    sock: Vec<String>,
    app: &'static App,
    waits: Waits,
    layout: Layout,
    /// The workspace to return to was looked for.
    looked: bool,
    ran: bool,
    boxed_since: Option<Instant>,
}

impl Follow {
    /// One look; false when there is nothing left to follow. Blocking.
    fn look(&mut self, late: bool) -> bool {
        let (app, sock) = (self.app, &self.sock);
        let tree = Tree::read(&*self.runner, sock);
        let shown = tree.as_ref().and_then(|t| t.focused.as_deref());
        if !self.looked && tree.is_some() {
            self.looked = true;
            if let Some(w) = shown.filter(|w| *w != APP_WORKSPACE) {
                self.desktop.set_app_back(w);
            }
        }
        let Some(pids) = processes(&procs(&self.proc), &self.proc, app) else {
            if self.ran || late {
                self.desktop.leave_app(sock);
                return false;
            }
            return true;
        };
        self.ran = true;
        match tree.as_ref().map(|t| shows(t, app, &pids)) {
            Some(Shows::Game(windows)) => {
                self.boxed_since = None;
                let on_screen = shown == Some(APP_WORKSPACE);
                self.desktop
                    .lay_out(sock, &windows, app.title, on_screen, &mut self.layout);
            }
            // A while, in case it is a box that goes by itself.
            Some(Shows::Crash) => {
                let since = *self.boxed_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= self.waits.crash {
                    kill(&*self.runner, app);
                    // Once; again only if the box stays.
                    self.boxed_since = None;
                }
            }
            _ => self.boxed_since = None,
        }
        true
    }
}

/// Keeps the app's windows in their places for as long as it runs, whatever the stream does,
/// stops it when only its crash box is left, and goes back to the workspace it came from once it
/// is gone. A later call takes over from an earlier one.
pub(crate) async fn follow(
    desktop: Arc<Desktop>,
    runner: Arc<dyn Runner>,
    proc: PathBuf,
    env: Vec<(String, String)>,
    app: &'static App,
    waits: Waits,
) {
    let turn = desktop.new_follower();
    let end = tokio::time::Instant::now() + waits.window;
    let mut state = Follow {
        desktop: desktop.clone(),
        runner,
        proc,
        sock: sway_sock(&env),
        app,
        waits,
        layout: Layout::default(),
        looked: false,
        ran: false,
        boxed_since: None,
    };
    while desktop.follower_is(turn) {
        let late = tokio::time::Instant::now() >= end;
        let look = tokio::task::spawn_blocking(move || {
            let more = state.look(late);
            (state, more)
        });
        let Ok((next, true)) = look.await else {
            return;
        };
        state = next;
        // Slower once the app is up: this runs as long as the game does.
        tokio::time::sleep(if late { waits.poll * 2 } else { waits.poll }).await;
    }
}

/// A running app that is down to its crash box is not running: the hub may shut the machine
/// down, and Play starts it anew. Asks sway, so only call it with a running app in `games`.
pub(crate) fn not_running_if_crashed(runner: &dyn Runner, proc: &Path, games: &mut [Game]) {
    let env = crate::stream::graphical_env();
    let ps = procs(proc);
    for g in games.iter_mut().filter(|g| g.running) {
        if let Some(app) = of(&g.id)
            && processes(&ps, proc, app).is_some_and(|p| crashed(runner, &env, app, &p))
        {
            g.running = false;
        }
    }
}

/// One card per installed app.
pub(crate) fn games(flatpak_dirs: &[PathBuf], proc: &Path, data_dir: &Path) -> Vec<Game> {
    let here: Vec<(usize, &App)> = APPS
        .iter()
        .enumerate()
        .filter(|(_, a)| installed(flatpak_dirs, a))
        .collect();
    if here.is_empty() {
        return vec![];
    }
    let ps = procs(proc);
    let played = crate::emu::played(data_dir);
    let pt = crate::playtime::Store::load(data_dir);
    let now = crate::steam::now();
    here.into_iter()
        .map(|(n, app)| {
            let id = id(app);
            let mut g = Game::steam(APPID_BASE + n as u32, app.name);
            g.source = Source::App;
            g.legacy_id = None;
            g.caps = Caps {
                screenshots: true,
                ..Caps::default()
            };
            g.via = Some(app.via.into());
            g.installed = true;
            g.last_played = played
                .get(id.as_str())
                .copied()
                .max(pt.last_end(id.as_str()));
            g.playtime_min = pt.total_minutes(id.as_str());
            g.playtime2wk_min = pt.last_two_weeks_minutes(id.as_str(), now);
            g.running = processes(&ps, proc, app).is_some();
            g.id = id;
            g
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOBER: &str = "org.vinegarhq.Sober";

    fn sober() -> &'static App {
        of(&GameId::app("sober")).unwrap()
    }

    /// One fake process; `cgroup` and `info` are written when given.
    fn process(
        root: &Path,
        pid: u32,
        comm: &str,
        argv: &[&str],
        cgroup: Option<&str>,
        info: Option<&str>,
    ) {
        let p = root.join(pid.to_string());
        std::fs::create_dir_all(p.join("root")).unwrap();
        std::fs::write(p.join("cmdline"), argv.join("\0") + "\0").unwrap();
        std::fs::write(p.join("stat"), format!("{pid} ({comm}) S 1 1 1 0")).unwrap();
        if let Some(c) = cgroup {
            std::fs::write(p.join("cgroup"), c).unwrap();
        }
        if let Some(i) = info {
            std::fs::write(p.join("root/.flatpak-info"), i).unwrap();
        }
    }

    fn scope(app: &str) -> String {
        format!(
            "0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-flatpak-{app}-123.scope\n"
        )
    }

    fn found(root: &Path) -> Option<Vec<u32>> {
        processes(&procs(root), root, sober()).map(|s| {
            let mut v: Vec<u32> = s.into_iter().collect();
            v.sort_unstable();
            v
        })
    }

    #[test]
    fn processes_are_found_by_scope_sandbox_file_or_flatpak_run() {
        let d = tempfile::tempdir().unwrap();
        let (r, s) = (d.path(), scope(SOBER));
        assert_eq!(found(r), None);
        // before the sandbox exists: only `flatpak run`, with no mark yet
        process(
            r,
            10,
            "flatpak",
            &["/usr/bin/flatpak", "run", SOBER],
            None,
            None,
        );
        assert_eq!(found(r), Some(vec![10]));
        // the sandbox: bwrap in the scope, the app marked by the scope or by its root file
        process(r, 10, "bwrap", &["bwrap", "--args", "40"], Some(&s), None);
        process(r, 11, "sober", &["sober"], Some(&s), None);
        let info = format!("[Application]\nname={SOBER}\n");
        process(r, 12, "sober_services", &["x"], None, Some(&info));
        assert_eq!(found(r), Some(vec![10, 11, 12]));
    }

    #[test]
    fn other_apps_and_commands_that_only_name_it_are_not_it() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        let other = scope("org.example.Sober");
        process(r, 20, "x", &["x"], Some(&other), None);
        let info = format!("[Application]\nname={SOBER}Extra\n");
        process(r, 21, "x", &["x"], None, Some(&info));
        process(
            r,
            22,
            "flatpak",
            &["flatpak", "install", "flathub", SOBER],
            None,
            None,
        );
        process(r, 23, "vim", &["vim", SOBER], None, None);
        process(r, 24, "flatpak", &["flatpak", "kill", SOBER], None, None);
        assert_eq!(found(r), None);
    }

    #[test]
    fn a_card_only_while_installed_in_either_folder() {
        let d = tempfile::tempdir().unwrap();
        let (user, system) = (d.path().join("user"), d.path().join("system"));
        let dirs = [user.clone(), system.clone()];
        let none = d.path().join("proc");
        let cards = || games(&dirs, &none, d.path());
        assert!(cards().is_empty());
        for dir in [&user, &system] {
            // left behind after an uninstall: no deploy under it
            let app = dir.join("app").join(SOBER);
            std::fs::create_dir_all(&app).unwrap();
            assert!(cards().is_empty());
            std::fs::create_dir_all(app.join("current/active")).unwrap();
            std::fs::write(app.join("current/active/metadata"), "[Application]\n").unwrap();
            let g = cards();
            assert_eq!(g.len(), 1);
            assert_eq!(
                (g[0].id.as_str(), g[0].name.as_str(), g[0].via.as_deref()),
                ("app:sober", "Roblox", Some("Sober"))
            );
            assert!(g[0].installed && !g[0].running);
            assert_eq!(
                g[0].caps,
                Caps {
                    screenshots: true,
                    ..Caps::default()
                }
            );
            std::fs::remove_dir_all(&app).unwrap();
            assert!(cards().is_empty());
        }
    }

    #[test]
    fn steams_variables_are_taken_out_of_the_start() {
        let run = |vars: &[&str]| command(sober(), vars.iter().map(|v| v.to_string()));
        assert_eq!(
            run(&[
                "HOME",
                "PATH",
                "WAYLAND_DISPLAY",
                "DBUS_SESSION_BUS_ADDRESS"
            ]),
            ("flatpak", vec!["run".into(), SOBER.into()])
        );
        let steam = [
            "LD_PRELOAD",
            "VK_ICD_FILENAMES",
            "VK_IMPLICIT_LAYER_PATH",
            "ENABLE_VK_LAYER_VALVE_steam_overlay_1",
            "PRESSURE_VESSEL_PREFIX",
        ];
        // Run for real, with a `flatpak` that prints what it was given.
        let d = tempfile::tempdir().unwrap();
        let fake = d.path().join("flatpak");
        std::fs::write(&fake, "#!/bin/sh\necho \"$@\"\nexport -p\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let (program, args) = run(&[&steam[..], &["HOME"]].concat());
        assert_eq!(program, "env");
        let path = format!("{}:{}", d.path().display(), std::env::var("PATH").unwrap());
        let out = std::process::Command::new(program)
            .args(&args)
            .envs(steam.map(|v| (v, "")))
            .env("HOME", "/nowhere")
            .env("PATH", path)
            .output()
            .unwrap();
        let out = String::from_utf8(out.stdout).unwrap();
        assert!(out.starts_with(&format!("run {SOBER}\n")), "{out}");
        assert!(out.contains("HOME="), "{out}");
        for v in steam {
            assert!(!out.contains(v), "{v} passed on: {out}");
        }
    }

    #[test]
    fn the_portal_command_is_one_sway_command() {
        // sway splits at these, outside quotes.
        assert!(!PORTAL.contains([';', ',', '"', '\'']), "{PORTAL}");
        assert!(PORTAL.starts_with("exec "));
    }

    #[test]
    fn a_lone_crash_box_is_not_the_game() {
        let w = |id, pid, class: &str| Window {
            id,
            workspace: "1".into(),
            class: class.into(),
            title: String::new(),
            pid: Some(pid),
            fullscreen: false,
        };
        let pids = HashSet::from([7, 8]);
        let tree = |windows| Tree {
            windows,
            ..Tree::default()
        };
        let none = tree(vec![w(1, 99, "steam")]);
        assert!(matches!(shows(&none, sober(), &pids), Shows::Nothing));
        // the box is the app's by its name alone, or by its pid
        let lone = tree(vec![w(2, 8, "sober_services")]);
        assert!(matches!(shows(&lone, sober(), &pids), Shows::Crash));
        let both = tree(vec![w(2, 8, "sober_services"), w(3, 7, SOBER)]);
        let Shows::Game(g) = shows(&both, sober(), &pids) else {
            panic!("the main window is still there")
        };
        assert_eq!(g.iter().map(|w| w.id).collect::<Vec<_>>(), [3]);
    }

    #[test]
    fn every_row_makes_a_valid_id() {
        for a in APPS {
            let id = id(a);
            assert_eq!(GameId::parse(id.as_str()), Some(id.clone()), "{}", a.slug);
            assert_eq!(of(&id).map(|x| x.flatpak), Some(a.flatpak));
        }
    }
}
