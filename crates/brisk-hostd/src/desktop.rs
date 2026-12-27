//! Playing on the plain desktop instead of Steam Big Picture: the toggle and what it does to sway.
//! While it is on, Steam's own windows live on a workspace of their own, so a game keeps its
//! workspace to itself and stays fullscreen while Steam is shown (sway hides a window that opens
//! under a fullscreen one, and focusing it would end the fullscreen).
//!
//! Every window is moved by its con id, never by a sway rule: `assign` and `for_window` cannot be
//! taken back without reloading sway's config. What was changed is kept in `desktop.json`, so
//! turning the toggle off puts it back even after a hostd restart. Blocking (swaymsg); callers use
//! `spawn_blocking`.

use crate::host::Runner;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

/// The workspace Steam's windows are kept on.
pub const STEAM_WORKSPACE: &str = "brisk-steam";
/// The workspace a Flatpak app's windows are kept on: its main window fills it, unfullscreened.
pub const APP_WORKSPACE: &str = "brisk-app";
const BIG_PICTURE_TITLE: &str = "Steam Big Picture Mode";

/// What was done with an app's windows so far.
#[derive(Debug, Default)]
pub(crate) struct Layout {
    main: Option<u64>,
    seen: std::collections::HashSet<u64>,
    focused: Option<u64>,
}

/// How a stream is set up on the host.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// The Sunshine app of `BRISK_APP`, nothing else touched.
    #[default]
    BigPicture,
    /// Sunshine's Desktop app, with Steam on its own workspace.
    Desktop,
}

/// Which workspace the stream shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum View {
    Steam,
    Game,
}

/// `desktop.json`: the toggle, and what has to be put back when it goes off.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    on: bool,
    /// Steam's windows were moved and are not back yet.
    active: bool,
    /// The workspace games run on.
    home: Option<String>,
    /// Where each moved window (con id) came from.
    from: BTreeMap<u64, String>,
    closed_big_picture: bool,
}

/// One window in sway's tree.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Window {
    pub id: u64,
    pub workspace: String,
    pub class: String,
    pub title: String,
    pub pid: Option<u32>,
    pub fullscreen: bool,
}

/// Sway's windows and the workspace that has the focus.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Tree {
    pub windows: Vec<Window>,
    /// Every workspace but the scratchpad, in tree order.
    pub workspaces: Vec<String>,
    pub focused: Option<String>,
}

impl Tree {
    /// Sway's tree now; `None` when it does not answer.
    pub(crate) fn read(runner: &dyn Runner, sock: &[String]) -> Option<Tree> {
        let args: Vec<&str> = sock
            .iter()
            .map(String::as_str)
            .chain(["-t", "get_tree"])
            .collect();
        Tree::parse(&runner.run("swaymsg", &args)?)
    }

    /// Reads `swaymsg -t get_tree` output.
    fn parse(json: &str) -> Option<Tree> {
        let mut t = Tree::default();
        t.walk(&serde_json::from_str(json).ok()?, None);
        Some(t)
    }

    fn walk(&mut self, node: &Value, workspace: Option<&str>) {
        let kind = node["type"].as_str().unwrap_or_default();
        let workspace = if kind == "workspace" {
            let name = node["name"].as_str().filter(|n| *n != "__i3_scratch");
            self.workspaces.extend(name.map(String::from));
            name
        } else {
            workspace
        };
        if node["focused"] == true {
            self.focused = workspace.map(String::from);
        }
        if matches!(kind, "con" | "floating_con")
            && let (Some(id), Some(ws)) = (node["id"].as_u64(), workspace)
        {
            let props = &node["window_properties"];
            let pid = node["pid"].as_u64().and_then(|p| u32::try_from(p).ok());
            // A split container has neither: only real windows are kept.
            if pid.is_some() || props.is_object() {
                self.windows.push(Window {
                    id,
                    workspace: ws.into(),
                    class: crate::running::window_class(node)
                        .unwrap_or_default()
                        .into(),
                    title: node["name"].as_str().unwrap_or_default().into(),
                    pid,
                    fullscreen: node["fullscreen_mode"].as_u64().is_some_and(|m| m > 0),
                });
            }
        }
        for key in ["nodes", "floating_nodes"] {
            for n in node[key].as_array().into_iter().flatten() {
                self.walk(n, workspace);
            }
        }
    }

    /// Steam's workspace is the one on screen.
    pub(crate) fn steam_shown(&self) -> bool {
        self.focused.as_deref() == Some(STEAM_WORKSPACE)
    }
}

/// Is this the X11 class of Steam's own windows? The whole class is compared: a Proton game's is
/// `steam_app_<appid>`, which an unanchored sway criterion such as `[class="steam"]` also matches.
fn is_steam(class: &str) -> bool {
    matches!(class, "steam" | "Steam")
}

/// Like [`is_steam`], but any class that looks like the client's: the window log also has to show a
/// client whose class is not what Brisk expects.
pub(crate) fn is_steam_like(class: &str) -> bool {
    let class = class.to_lowercase();
    class.starts_with("steam") && !class.starts_with("steam_app_")
}

/// A workspace name as one sway argument; a name that could break out of the quotes becomes `1`.
fn quoted(name: &str) -> String {
    let plain = !name.is_empty() && !name.chars().any(|c| c.is_control() || "\"\\$".contains(c));
    format!("\"{}\"", if plain { name } else { "1" })
}

/// The toggle and the sway side of it.
pub struct Desktop {
    runner: Arc<dyn Runner>,
    /// `<data_dir>/desktop.json`.
    file: PathBuf,
    saved: Mutex<Saved>,
    /// Held while Steam's windows are moved, by the launch watch or back by `leave`.
    moving: Mutex<()>,
    /// Which caller of `apps::follow` is the newest.
    follower: std::sync::atomic::AtomicU64,
    /// A Flatpak app's window was brought forward after any game's.
    app_front: std::sync::atomic::AtomicBool,
    /// The workspace to return to from an app's.
    app_back: Mutex<Option<String>>,
}

impl Desktop {
    /// Reads `file`; missing or unreadable is off with nothing to put back.
    pub fn load(runner: Arc<dyn Runner>, file: PathBuf) -> Self {
        let saved = Mutex::new(crate::fsutil::read_json_or_default(&file));
        Desktop {
            runner,
            file,
            saved,
            moving: Mutex::default(),
            follower: 0.into(),
            app_front: false.into(),
            app_back: Mutex::default(),
        }
    }

    /// What the next stream uses.
    pub fn mode(&self) -> Mode {
        if self.saved.lock().expect("lock poisoned").on {
            Mode::Desktop
        } else {
            Mode::BigPicture
        }
    }

    /// Stores the toggle. It counts from the next stream on; sway is left alone here.
    pub fn set_mode(&self, mode: Mode) -> std::io::Result<()> {
        let mut s = self.saved.lock().expect("lock poisoned");
        let next = Saved {
            on: mode == Mode::Desktop,
            ..s.clone()
        };
        self.write(&next)?;
        *s = next;
        Ok(())
    }

    fn write(&self, s: &Saved) -> std::io::Result<()> {
        crate::fsutil::write_atomic(&self.file, &serde_json::to_vec(s)?)
    }

    /// Changes the saved state and writes it if it differs. A failed write only costs the undo
    /// after a hostd restart, so it is a warning.
    fn update(&self, f: impl FnOnce(&mut Saved)) {
        let mut s = self.saved.lock().expect("lock poisoned");
        let before = s.clone();
        f(&mut s);
        if *s != before
            && let Err(e) = self.write(&s)
        {
            tracing::warn!("{}: {e}", self.file.display());
        }
    }

    fn swaymsg(&self, sock: &[String], args: &[&str]) -> Option<String> {
        let all: Vec<&str> = sock
            .iter()
            .map(String::as_str)
            .chain(args.iter().copied())
            .collect();
        self.runner.run("swaymsg", &all)
    }

    pub(crate) fn tree(&self, sock: &[String]) -> Option<Tree> {
        Tree::read(&*self.runner, sock)
    }

    fn move_window(&self, sock: &[String], id: u64, workspace: &str) -> bool {
        let cmd = format!(
            "[con_id={id}] move --no-auto-back-and-forth container to workspace {}",
            quoted(workspace)
        );
        self.swaymsg(sock, &[&cmd]).is_some()
    }

    fn home(&self) -> String {
        let s = self.saved.lock().expect("lock poisoned");
        s.home.clone().unwrap_or_else(|| "1".into())
    }

    /// Sets sway up for a stream on the desktop: leaves Big Picture if Steam is in it, puts
    /// Steam's windows on their workspace and shows `view`.
    pub(crate) fn enter(&self, sock: &[String], env: &[(String, String)], view: View) {
        let Some(tree) = self.tree(sock) else {
            tracing::warn!("desktop: swaymsg get_tree failed; Steam's windows stay where they are");
            return;
        };
        let big = tree
            .windows
            .iter()
            .any(|w| is_steam(&w.class) && w.title == BIG_PICTURE_TITLE);
        self.update(|s| {
            if !s.active || s.home.is_none() {
                let usable = |w: &&String| *w != STEAM_WORKSPACE && *w != APP_WORKSPACE;
                s.home = tree
                    .focused
                    .iter()
                    .chain(&tree.workspaces)
                    .find(usable)
                    .cloned();
            }
            s.active = true;
            s.closed_big_picture |= big;
        });
        if big {
            tracing::info!("desktop: leaving Big Picture");
            self.runner
                .spawn("steam", &["steam://close/bigpicture"], env);
        }
        self.arrange(sock, &tree);
        self.show(sock, env, view);
    }

    /// Moves Steam's windows that are not on Steam's workspace there. Never changes the focus.
    pub(crate) fn arrange(&self, sock: &[String], tree: &Tree) {
        let stray: Vec<&Window> = tree
            .windows
            .iter()
            .filter(|w| is_steam(&w.class) && w.workspace != STEAM_WORKSPACE)
            .collect();
        self.update(|s| {
            s.from
                .retain(|id, _| tree.windows.iter().any(|w| w.id == *id));
            for w in &stray {
                s.from.insert(w.id, w.workspace.clone());
            }
        });
        for w in stray {
            self.move_window(sock, w.id, STEAM_WORKSPACE);
        }
    }

    /// [`arrange`](Self::arrange) for the launch watch, which runs beside the stop that ends its
    /// turn: nothing once `current` says the turn is over, so a late look cannot undo `leave`.
    pub(crate) fn arrange_while(&self, sock: &[String], tree: &Tree, current: impl Fn() -> bool) {
        let _moving = self.moving.lock().expect("lock poisoned");
        if current() {
            self.arrange(sock, tree);
        }
    }

    /// Switches the stream to Steam or back to the game. Steam is asked to open its library when
    /// it has no window. False when sway did not take the command.
    pub(crate) fn show(&self, sock: &[String], env: &[(String, String)], view: View) -> bool {
        let name = match view {
            View::Steam => STEAM_WORKSPACE.to_string(),
            // An app's windows are on their own workspace: that is the game if it was in front
            // last, or if there is nothing at home.
            View::Game => {
                let home = self.home();
                let front = self.app_front.load(Ordering::Relaxed);
                let app = self.tree(sock).is_some_and(|t| {
                    let on = |ws: &str| t.windows.iter().any(|w| w.workspace == ws);
                    on(APP_WORKSPACE) && (front || !on(&home))
                });
                if app { APP_WORKSPACE.into() } else { home }
            }
        };
        let cmd = format!("workspace --no-auto-back-and-forth {}", quoted(&name));
        let done = self.swaymsg(sock, &[&cmd]).is_some();
        if view == View::Steam
            && self
                .tree(sock)
                .is_some_and(|t| !t.windows.iter().any(|w| is_steam(&w.class)))
        {
            self.runner.spawn("steam", &["steam://open/games"], env);
        }
        done
    }

    /// Brings a game's window to the games' workspace, focused and fullscreen.
    pub(crate) fn focus_game(&self, sock: &[String], w: &Window) -> bool {
        self.app_front.store(false, Ordering::Relaxed);
        let home = self.home();
        if w.workspace != home {
            self.move_window(sock, w.id, &home);
        }
        let cmd = format!("[con_id={}] focus, fullscreen enable", w.id);
        self.swaymsg(sock, &[&cmd]).is_some()
    }

    /// Puts an app's windows where they are played: the main one (titled `title`, else the
    /// oldest) alone on the app's workspace, where it fills the screen without being fullscreen,
    /// and the others floating on top, centred. A new window gets the focus; when the focused one
    /// closes, the focus goes back, if the app's workspace is `on_screen`. Called on every look,
    /// so it acts only on changes.
    pub(crate) fn lay_out(
        &self,
        sock: &[String],
        windows: &[&Window],
        title: &str,
        on_screen: bool,
        layout: &mut Layout,
    ) {
        let mut windows = windows.to_vec();
        windows.sort_unstable_by_key(|w| w.id);
        let was = |w: &&&Window| Some(w.id) == layout.main;
        let titled = |w: &&&Window| w.title == title;
        let Some(main) = windows
            .iter()
            .find(|w| was(w) && titled(w))
            .or_else(|| windows.iter().find(titled))
            .or_else(|| windows.iter().find(was))
            .or_else(|| windows.first())
            .copied()
        else {
            return;
        };
        let place = |w: &Window, how: &str| {
            (w.workspace == APP_WORKSPACE || self.move_window(sock, w.id, APP_WORKSPACE))
                && self
                    .swaymsg(sock, &[&format!("[con_id={}] {how}", w.id)])
                    .is_some()
        };
        let old = layout.main;
        if (old != Some(main.id) || main.workspace != APP_WORKSPACE)
            && !place(main, "floating disable, border none, fullscreen disable")
        {
            return;
        }
        layout.main = Some(main.id);
        let others: Vec<&Window> = windows
            .iter()
            .filter(|w| w.id != main.id)
            .copied()
            .collect();
        for w in &others {
            if !layout.seen.contains(&w.id) || old == Some(w.id) || w.workspace != APP_WORKSPACE {
                place(w, "floating enable, move position center");
            }
        }
        // A fullscreen main window would hide them.
        if !others.is_empty() && main.fullscreen {
            self.swaymsg(sock, &[&format!("[con_id={}] fullscreen disable", main.id)]);
        }
        let new = windows.iter().any(|w| !layout.seen.contains(&w.id));
        let lost = layout
            .focused
            .is_none_or(|f| !windows.iter().any(|w| w.id == f));
        // Someone looking at another workspace is not pulled away by a window that closed.
        if new || (lost && on_screen) {
            let to = others.last().map_or(main.id, |w| w.id);
            if self
                .swaymsg(sock, &[&format!("[con_id={to}] focus")])
                .is_some()
            {
                layout.focused = Some(to);
                self.app_front.store(true, Ordering::Relaxed);
            }
        }
        layout.seen = windows.iter().map(|w| w.id).collect();
    }

    pub(crate) fn set_app_back(&self, workspace: &str) {
        *self.app_back.lock().unwrap() = Some(workspace.into());
    }

    /// Leaves the app's workspace, if it is on screen, for the one the app was started from.
    pub(crate) fn leave_app(&self, sock: &[String]) {
        let Some(tree) = self.tree(sock) else {
            return;
        };
        if tree.focused.as_deref() != Some(APP_WORKSPACE) {
            return;
        }
        let back = self.app_back.lock().unwrap().clone();
        let to = back.unwrap_or_else(|| self.home());
        let cmd = format!("workspace --no-auto-back-and-forth {}", quoted(&to));
        self.swaymsg(sock, &[&cmd]);
    }

    pub(crate) fn new_follower(&self) -> u64 {
        self.follower.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub(crate) fn follower_is(&self, turn: u64) -> bool {
        self.follower.load(Ordering::Relaxed) == turn
    }

    /// Puts back what `enter` and `arrange` changed, unless the toggle is on: Steam's windows go to
    /// the workspaces they came from, and Steam to Big Picture if it was in it. Kept for the next
    /// try when sway does not answer.
    pub(crate) fn leave(&self, sock: &[String], env: &[(String, String)]) {
        let _moving = self.moving.lock().expect("lock poisoned");
        let s = self.saved.lock().expect("lock poisoned").clone();
        if s.on || !s.active {
            return;
        }
        let Some(tree) = self.tree(sock) else {
            tracing::warn!("desktop: swaymsg get_tree failed; Steam's windows go back later");
            return;
        };
        let home = self.home();
        let steam: Vec<&Window> = tree.windows.iter().filter(|w| is_steam(&w.class)).collect();
        for w in steam.iter().filter(|w| w.workspace == STEAM_WORKSPACE) {
            self.move_window(sock, w.id, s.from.get(&w.id).unwrap_or(&home));
        }
        if tree.steam_shown() {
            self.show(sock, env, View::Game);
        }
        // Only a Steam that is still open: the command would start one that was closed.
        if s.closed_big_picture && !steam.is_empty() {
            self.runner
                .spawn("steam", &["steam://open/bigpicture"], env);
        }
        tracing::info!("desktop: off, Steam's windows are back");
        self.update(|s| {
            *s = Saved {
                on: s.on,
                ..Saved::default()
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steams_own_windows_only_never_a_proton_game() {
        assert!(is_steam("steam") && is_steam("Steam"));
        for class in [
            "steam_app_1174180",
            "steam_app_0",
            "steamwebhelper",
            "xsteam",
            "steam ",
            "",
        ] {
            assert!(!is_steam(class), "{class:?}");
        }
        assert!(is_steam_like("Steam") && is_steam_like("steamwebhelper"));
        assert!(!is_steam_like("steam_app_10") && !is_steam_like("xsteam"));
    }

    #[test]
    fn reads_windows_workspaces_and_focus() {
        let t = Tree::parse(include_str!("../tests/fixtures/sway-tree.json")).unwrap();
        assert_eq!(t.workspaces, ["1"]);
        assert_eq!(t.focused.as_deref(), Some("1"));
        assert!(!t.steam_shown());
        let ids: Vec<u64> = t.windows.iter().map(|w| w.id).collect();
        assert_eq!(ids, [6, 7, 9, 26, 15, 16]);
        assert_eq!(t.windows[5].class, "steam_app_10");
        assert_eq!(t.windows[5].pid, Some(502));
        assert!(Tree::parse("nope").is_none());
    }

    /// An empty workspace that is on screen has the focus itself.
    #[test]
    fn an_empty_workspace_can_have_the_focus() {
        let t = Tree::parse(
            r#"{"type":"root","nodes":[{"type":"output","nodes":[{"type":"workspace","name":"brisk-steam","focused":true}]}]}"#,
        )
        .unwrap();
        assert!(t.steam_shown() && t.windows.is_empty());
    }

    #[test]
    fn workspace_names_cannot_carry_a_command() {
        assert_eq!(quoted("2: web"), "\"2: web\"");
        for bad in ["", "1\"; exec x", "a\\", "$x", "a\nb"] {
            assert_eq!(quoted(bad), "\"1\"", "{bad:?}");
        }
    }
}
