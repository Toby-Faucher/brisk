//! Where a game comes from. Handlers and the Quitter ask a [`GameSource`] instead of looking at
//! an id range: Steam runs a game through its client and finds it by its launcher reaper, an
//! emulator is its own process with a window class, a Flatpak app is a sandbox of processes.
//! Listing stays with each source's own loader (`steam::load_games_with`, `emu::games`,
//! `apps::games`) because Steam's needs the network.

use crate::apps;
use crate::emu;
use crate::game::{GameId, Source};
use crate::host::Runner;
use crate::running::{self, Proc};
use std::collections::HashSet;
use std::path::Path;

/// What a quit acts on: the top processes, the ones under them, and the window classes (or app
/// ids) that name the game's windows besides their pids.
#[derive(Debug, PartialEq)]
pub(crate) struct Scope {
    pub reapers: HashSet<u32>,
    pub kids: HashSet<u32>,
    pub classes: &'static [&'static str],
}

pub(crate) trait GameSource: Sync {
    /// Starts the game, detached; an emulator or app already running it is left alone and counts
    /// as started. Blocking.
    fn launch(
        &self,
        runner: &dyn Runner,
        proc: &Path,
        data_dir: &Path,
        id: &GameId,
        env: &[(String, String)],
    ) -> bool;
    /// `None`: this source has nothing to install.
    fn install(&self, runner: &dyn Runner, id: &GameId) -> Option<bool>;
    /// Runs after a successful launch: the last-played stamp the source keeps itself.
    fn after_launch(&self, data_dir: &Path, id: &GameId);
    /// The running game's processes; `None` when it is not running. `ps` was read from `proc`.
    fn scope(&self, ps: &[Proc], proc: &Path, data_dir: &Path, id: &GameId) -> Option<Scope>;
    /// The window class to focus after a launch; `None` = find the window through `scope`.
    fn focus_class(&self, data_dir: &Path, id: &GameId) -> Option<&'static str>;
    /// Stops the game the source's own way, after the windows were asked to close; false when it
    /// has none, and its processes are signalled instead.
    fn kill(&self, _: &dyn Runner, _: &GameId) -> bool {
        false
    }
    /// Why a launch failed, for the page.
    fn refused(&self, id: &GameId) -> String;
}

pub(crate) struct SteamSource;
pub(crate) struct EmuSource;
pub(crate) struct AppSource;

pub(crate) fn of(id: &GameId) -> &'static dyn GameSource {
    match id.source() {
        Source::Steam => &SteamSource,
        Source::Emu => &EmuSource,
        Source::App => &AppSource,
    }
}

impl GameSource for SteamSource {
    fn launch(
        &self,
        runner: &dyn Runner,
        _: &Path,
        _: &Path,
        id: &GameId,
        _: &[(String, String)],
    ) -> bool {
        id.steam_appid()
            .is_some_and(|n| crate::stream::steam(runner, "rungameid", n))
    }
    fn install(&self, runner: &dyn Runner, id: &GameId) -> Option<bool> {
        Some(
            id.steam_appid()
                .is_some_and(|n| crate::stream::steam(runner, "install", n)),
        )
    }
    fn after_launch(&self, _: &Path, _: &GameId) {}
    fn scope(&self, ps: &[Proc], _: &Path, _: &Path, id: &GameId) -> Option<Scope> {
        running::tree(ps, id.steam_appid()?).map(|(reapers, kids)| Scope {
            reapers,
            kids,
            classes: &[],
        })
    }
    fn focus_class(&self, _: &Path, _: &GameId) -> Option<&'static str> {
        None
    }
    fn refused(&self, _: &GameId) -> String {
        "Steam didn't take the command".into()
    }
}

impl GameSource for EmuSource {
    fn launch(
        &self,
        runner: &dyn Runner,
        proc: &Path,
        data_dir: &Path,
        id: &GameId,
        env: &[(String, String)],
    ) -> bool {
        emu::launch_with(
            runner,
            proc,
            &emu::load(data_dir),
            id,
            env,
            Some(&data_dir.join("launch.json")),
        )
    }
    fn install(&self, _: &dyn Runner, _: &GameId) -> Option<bool> {
        None
    }
    fn after_launch(&self, data_dir: &Path, id: &GameId) {
        emu::mark_played(data_dir, id);
    }
    /// The emulator's own processes, no descendants, and its window class.
    fn scope(&self, ps: &[Proc], _: &Path, data_dir: &Path, id: &GameId) -> Option<Scope> {
        let recs = emu::load(data_dir);
        let r = emu::find(&recs, id)?;
        let pids = emu::pids(ps, r);
        let class = &crate::registry::get(&r.emulator)?.window_class;
        (!pids.is_empty()).then_some(Scope {
            reapers: pids,
            kids: HashSet::new(),
            classes: std::slice::from_ref(class),
        })
    }
    fn focus_class(&self, data_dir: &Path, id: &GameId) -> Option<&'static str> {
        let recs = emu::load(data_dir);
        crate::registry::get(&emu::find(&recs, id)?.emulator).map(|e| e.window_class)
    }
    fn refused(&self, id: &GameId) -> String {
        match id.emu_parts() {
            Some(("rpcs3", _)) => {
                "RPCS3 didn't start (close any other PS3 game, and check this one is still there)"
                    .into()
            }
            Some(("pcsx2", _)) => {
                "PCSX2 didn't start (close any other PS2 game, and check this one is still there)"
                    .into()
            }
            _ => "The emulator didn't start (is the game file there?)".into(),
        }
    }
}

impl GameSource for AppSource {
    fn launch(
        &self,
        runner: &dyn Runner,
        proc: &Path,
        _: &Path,
        id: &GameId,
        env: &[(String, String)],
    ) -> bool {
        apps::of(id).is_some_and(|a| apps::launch(runner, proc, a, env))
    }
    fn install(&self, _: &dyn Runner, _: &GameId) -> Option<bool> {
        None
    }
    fn after_launch(&self, data_dir: &Path, id: &GameId) {
        emu::mark_played(data_dir, id);
    }
    /// Every process of the sandbox (see `apps::processes`). None is signalled: see `kill`.
    fn scope(&self, ps: &[Proc], proc: &Path, _: &Path, id: &GameId) -> Option<Scope> {
        let app = apps::of(id)?;
        apps::processes(ps, proc, app).map(|kids| Scope {
            reapers: HashSet::new(),
            kids,
            classes: app.windows,
        })
    }
    /// An app's windows are laid out by `apps::follow`, never made fullscreen.
    fn focus_class(&self, _: &Path, _: &GameId) -> Option<&'static str> {
        None
    }
    fn kill(&self, runner: &dyn Runner, id: &GameId) -> bool {
        apps::of(id).is_some_and(|a| {
            apps::kill(runner, a);
            true
        })
    }
    fn refused(&self, id: &GameId) -> String {
        let name = apps::of(id).map_or("The app", |a| a.name);
        format!("{name} didn't start (is it still installed?)")
    }
}
