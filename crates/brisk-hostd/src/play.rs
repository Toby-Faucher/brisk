//! A stream on the plain desktop, followed from launch to the game's end: is it starting, updating,
//! running, stuck or over. When the game is over the stream is ended too, so the page can go back
//! to the Library. Only for [`Mode::Desktop`]; a Big Picture stream is left as it always was.

use crate::apps::{self, App, Shows};
use crate::desktop::{Desktop, Layout, Mode, Window};
use crate::game::{Game, GameId, Source};
use crate::host::Runner;
use crate::popups::{Needs, Popups};
use crate::source::of;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::Instant;

/// Where a game launched from the page is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Phase {
    /// Asked to start; no window yet.
    Starting,
    /// Steam is updating it first.
    Updating,
    Running,
    /// Nothing started within [`Limits::start`]. Still watched: it may start once Steam's question
    /// (a licence, a cloud conflict) is answered.
    TimedOut,
    /// It could not be started, or closed before it showed a window. Still watched too.
    Failed,
    /// It ran and is gone; the stream ends right after.
    Ended,
}

/// How long the launch watch waits for each step.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// From the launch to the game's process.
    pub start: Duration,
    /// A process this old counts as running even if no window was found.
    pub settle: Duration,
    /// No process for this long after it ran: it is over. Covers a game that restarts itself.
    pub gone: Duration,
    /// No process for this long after one that never had a window: it failed. Longer than `gone`,
    /// since first-time setup may run in a process of its own before the game's.
    pub early: Duration,
    /// How long the page has to read `Ended` before the stream stops.
    pub linger: Duration,
    /// A Steam window that asks for something is reported once it is this old.
    pub alert: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            start: Duration::from_secs(120),
            settle: Duration::from_secs(60),
            gone: Duration::from_secs(5),
            early: Duration::from_secs(15),
            linger: Duration::from_millis(2500),
            alert: Duration::from_secs(3),
        }
    }
}

/// One look at the game.
#[derive(Clone, Copy, Debug, Default)]
struct Seen {
    alive: bool,
    window: bool,
    updating: bool,
    /// Only its crash box is left (a Flatpak app): the game is gone, though its processes are not.
    crashed: bool,
    /// The page's Quit closed it: no need to wait for a restart.
    quit: bool,
}

/// One look at the machine.
struct Look {
    seen: Seen,
    /// Is Steam on screen? Unknown when sway did not answer.
    steam_shown: Option<bool>,
}

/// What the launch watch remembers from one look to the next.
struct Memory {
    /// The game's window was brought to the front, once.
    focused: bool,
    /// Where a Flatpak app's windows were put.
    layout: Layout,
    phase: Option<Phase>,
    popups: Popups,
}

/// Turns looks at the game into a [`Phase`].
struct Launch {
    limits: Limits,
    since: Instant,
    alive_since: Option<Instant>,
    gone_since: Option<Instant>,
    ran: bool,
}

impl Launch {
    fn new(limits: Limits, now: Instant) -> Self {
        Launch {
            limits,
            since: now,
            alive_since: None,
            gone_since: None,
            ran: false,
        }
    }

    fn step(&mut self, now: Instant, seen: Seen) -> Phase {
        if seen.alive {
            self.gone_since = None;
            let since = *self.alive_since.get_or_insert(now);
            self.ran |= seen.window || now - since >= self.limits.settle;
            return if self.ran {
                Phase::Running
            } else {
                Phase::Starting
            };
        }
        if seen.quit && self.alive_since.is_some() {
            return Phase::Ended;
        }
        if self.ran {
            let gone = now - *self.gone_since.get_or_insert(now);
            return if gone >= self.limits.gone {
                Phase::Ended
            } else {
                Phase::Running
            };
        }
        if seen.crashed {
            return Phase::Failed;
        }
        if seen.updating {
            // The clock starts once the update is done.
            self.since = now;
            self.alive_since = None;
            return Phase::Updating;
        }
        if self.alive_since.is_some() {
            let gone = now - *self.gone_since.get_or_insert(now);
            return if gone >= self.limits.early {
                Phase::Failed
            } else {
                Phase::Starting
            };
        }
        if now - self.since >= self.limits.start {
            Phase::TimedOut
        } else {
            Phase::Starting
        }
    }
}

/// The game on the stream, as the page sees it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PlayGame {
    pub id: String,
    pub name: String,
    pub phase: Phase,
    /// Why it failed.
    pub message: Option<String>,
}

/// The answer of `GET /api/stream/play`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayInfo {
    /// The toggle: what the next stream uses.
    pub desktop: bool,
    /// The stream that runs now is on the plain desktop.
    pub live: bool,
    /// The stream shows Steam, not the game.
    pub steam_shown: bool,
    /// A Steam window waits for an answer. Never its title: that can hold names.
    pub steam_needs: Option<Needs>,
    pub game: Option<PlayGame>,
    /// Why the last stream could not run at all.
    pub error: Option<String>,
}

#[derive(Default)]
struct Inner {
    /// Bumped by every new stream (not by a quality change) and when one is over: a watch of an
    /// earlier one then stops.
    turn: u64,
    mode: Mode,
    /// Set until the bridge is connected and the launch watch starts.
    pending: Option<Option<GameId>>,
    quit: bool,
    steam_shown: bool,
    steam_needs: Option<Needs>,
    game: Option<PlayGame>,
    error: Option<String>,
}

/// What the supervisor, the launch watch and the routes share about the stream's game.
pub(crate) struct Play {
    inner: Mutex<Inner>,
    /// The turn whose stream should end, for the bridge's watcher.
    end: watch::Sender<u64>,
}

impl Play {
    pub(crate) fn new() -> Self {
        Play {
            inner: Mutex::default(),
            end: watch::Sender::new(0),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().expect("lock poisoned")
    }

    /// A new stream (a quality change is not one). Returns its turn.
    pub(crate) fn begin(&self, mode: Mode, game: Option<&Game>) -> u64 {
        let mut i = self.lock();
        *i = Inner {
            turn: i.turn + 1,
            mode,
            ..Inner::default()
        };
        if mode == Mode::Desktop {
            i.pending = Some(game.map(|g| g.id.clone()));
            i.game = game.map(|g| PlayGame {
                id: g.id.to_string(),
                name: g.name.clone(),
                phase: Phase::Starting,
                message: None,
            });
        }
        i.turn
    }

    /// The stream is over. An `Ended` or `Failed` game and an error stay, for the page to read.
    pub(crate) fn over(&self, turn: u64) {
        let mut i = self.lock();
        if i.turn != turn {
            return;
        }
        let keep = |g: &PlayGame| matches!(g.phase, Phase::Ended | Phase::Failed);
        *i = Inner {
            turn: i.turn + 1,
            game: i.game.take().filter(keep),
            error: i.error.take(),
            ..Inner::default()
        };
    }

    /// The stream was stopped on purpose: nothing left to tell.
    pub(crate) fn clear(&self) {
        let mut i = self.lock();
        *i = Inner {
            turn: i.turn + 1,
            ..Inner::default()
        };
    }

    pub(crate) fn turn(&self) -> u64 {
        self.lock().turn
    }

    /// The mode of the stream that runs now.
    pub(crate) fn mode(&self) -> Mode {
        self.lock().mode
    }

    /// Takes the launch that waits for the bridge, once.
    pub(crate) fn take_pending(&self, turn: u64) -> Option<Option<GameId>> {
        let mut i = self.lock();
        (i.turn == turn).then(|| i.pending.take()).flatten()
    }

    /// The stream itself cannot run.
    pub(crate) fn fail(&self, turn: u64, why: String) {
        let mut i = self.lock();
        if i.turn == turn {
            i.error = Some(why);
        }
    }

    /// The toggle changed: an old reason says nothing about the next stream.
    pub(crate) fn forget_error(&self) {
        self.lock().error = None;
    }

    /// The page's Quit closed `id`.
    pub(crate) fn game_closed(&self, id: &GameId) {
        let mut i = self.lock();
        i.quit |= i.game.as_ref().is_some_and(|g| g.id == id.as_str());
    }

    pub(crate) fn set_steam_shown(&self, shown: bool) {
        self.lock().steam_shown = shown;
    }

    /// Signals the bridge's watcher that this turn's stream should end.
    fn end(&self, turn: u64) {
        self.end.send_replace(turn);
    }

    /// Resolves once `turn`'s stream should end.
    pub(crate) fn ending(&self, turn: u64) -> impl Future<Output = ()> + use<> {
        let mut rx = self.end.subscribe();
        async move {
            if rx.wait_for(|t| *t == turn).await.is_err() {
                std::future::pending().await
            }
        }
    }

    pub(crate) fn info(&self, toggle: Mode, streaming: bool) -> PlayInfo {
        let i = self.lock();
        PlayInfo {
            desktop: toggle == Mode::Desktop,
            live: streaming && i.mode == Mode::Desktop,
            steam_shown: i.steam_shown,
            steam_needs: i.steam_needs,
            game: i.game.clone(),
            error: i.error.clone(),
        }
    }

    fn quit_seen(&self, turn: u64) -> Option<bool> {
        let i = self.lock();
        (i.turn == turn).then_some(i.quit)
    }

    /// False when the turn is over, and the watch with it.
    fn set(
        &self,
        turn: u64,
        shown: Option<bool>,
        needs: Option<Needs>,
        (phase, message): (Phase, Option<String>),
    ) -> bool {
        let mut i = self.lock();
        if i.turn != turn {
            return false;
        }
        if let Some(s) = shown {
            i.steam_shown = s;
        }
        i.steam_needs = needs;
        if let Some(g) = &mut i.game {
            if g.phase != phase {
                tracing::info!("game {}: {:?} -> {phase:?}", g.id, g.phase);
            }
            g.phase = phase;
            g.message = message;
        }
        true
    }
}

/// What the launch watch needs from the supervisor.
#[derive(Clone)]
pub(crate) struct Host {
    pub(crate) runner: Arc<dyn Runner>,
    pub(crate) desktop: Arc<Desktop>,
    pub(crate) play: Arc<Play>,
    pub(crate) proc: PathBuf,
    pub(crate) data: PathBuf,
    pub(crate) steam: PathBuf,
    pub(crate) poll: Duration,
    pub(crate) limits: Limits,
}

impl Host {
    /// Starts the game unless it runs already. `Err` says why it did not start. Blocking.
    fn launch(&self, id: &GameId) -> Result<(), String> {
        let src = of(id);
        // A Flatpak app's own start looks further: one that is down to its crash box starts anew.
        if id.source() != Source::App
            && src
                .scope(
                    &crate::running::procs(&self.proc),
                    &self.proc,
                    &self.data,
                    id,
                )
                .is_some()
        {
            tracing::info!("game {id} is already running; streaming it without relaunch");
        } else if !src.launch(
            &*self.runner,
            &self.proc,
            &self.data,
            id,
            &crate::stream::graphical_env(),
        ) {
            return Err(src.refused(id));
        }
        src.after_launch(&self.data, id);
        Ok(())
    }

    /// One look: keeps Steam's windows on their workspace, logs the new ones, and fullscreens the
    /// game's window the first time there is one. Blocking.
    fn look(&self, id: Option<&GameId>, memory: &mut Memory) -> Look {
        let sock = crate::running::sway_sock(&crate::stream::graphical_env());
        let tree = self.desktop.tree(&sock);
        let steam_shown = tree.as_ref().map(|t| t.steam_shown());
        if let Some(t) = &tree {
            self.desktop.arrange(&sock, t);
            if self.desktop.mode() == Mode::Desktop {
                let (now, settle) = (Instant::now(), self.limits.alert);
                memory.popups.look(t, memory.phase, now, settle);
            } else {
                memory.popups.stop();
            }
        }
        let look = |seen| Look { seen, steam_shown };
        let Some(id) = id else {
            return look(Seen::default());
        };
        let ps = crate::running::procs(&self.proc);
        let Some(scope) = of(id).scope(&ps, &self.proc, &self.data, id) else {
            let updating = id
                .steam_appid()
                .is_some_and(|n| crate::steam::updating(&self.steam, n));
            return look(Seen {
                updating,
                ..Seen::default()
            });
        };
        if let Some(app) = apps::of(id) {
            let seen = match tree.as_ref().map(|t| apps::shows(t, app, &scope.kids)) {
                Some(Shows::Game(windows)) => {
                    self.desktop
                        .lay_out(&sock, &windows, app.title, &mut memory.layout);
                    Seen {
                        alive: true,
                        window: true,
                        ..Seen::default()
                    }
                }
                Some(Shows::Crash) => Seen {
                    crashed: true,
                    ..Seen::default()
                },
                _ => Seen {
                    alive: true,
                    ..Seen::default()
                },
            };
            return look(seen);
        }
        // A Proton window can carry the pid of a helper outside the reaper's tree; its class still
        // names the game.
        let proton = id.steam_appid().map(|n| format!("steam_app_{n}"));
        let ours = |w: &&Window| {
            scope
                .classes
                .iter()
                .any(|c| c.eq_ignore_ascii_case(&w.class))
                || proton.as_ref().is_some_and(|c| *c == w.class)
                || w.pid.is_some_and(|p| scope.kids.contains(&p))
        };
        let window = tree
            .iter()
            .flat_map(|t| &t.windows)
            .filter(ours)
            .max_by_key(|w| w.id);
        if let Some(w) = window
            && !memory.focused
        {
            memory.focused = self.desktop.focus_game(&sock, w);
        }
        look(Seen {
            alive: true,
            window: window.is_some(),
            ..Seen::default()
        })
    }

    pub(crate) fn waits(&self) -> apps::Waits {
        crate::stream::waits(self.poll, self.limits)
    }

    /// After an app's game: what a crash left running is stopped, and the games' workspace is
    /// shown again. Blocking.
    fn tidy(&self, app: &App) {
        let env = crate::stream::graphical_env();
        let pids = apps::processes(&crate::running::procs(&self.proc), &self.proc, app);
        if pids.is_some_and(|p| apps::crashed(&*self.runner, &env, app, &p)) {
            apps::kill(&*self.runner, app);
        }
        self.desktop
            .leave_app(&crate::running::sway_sock(&env), None);
    }

    /// Launches `id` and follows it until the turn is over, ending the stream when the game ends.
    /// Without a game it only watches Steam's windows and keeps them in place.
    pub(crate) async fn watch(self, turn: u64, id: Option<GameId>) {
        let mut refused = None;
        if let Some(id) = id.clone() {
            let me = self.clone();
            refused = tokio::task::spawn_blocking(move || me.launch(&id).err())
                .await
                .unwrap_or_else(|e| Some(e.to_string()));
        }
        let mut launch = Launch::new(self.limits, Instant::now());
        let me = self.clone();
        let popups = tokio::task::spawn_blocking(move || Popups::load(&me.data));
        let Ok(popups) = popups.await else {
            tracing::error!("reading the alert list failed; the stream goes on without the watch");
            return;
        };
        let mut memory = Memory {
            focused: false,
            layout: Layout::default(),
            phase: id.is_some().then_some(Phase::Starting),
            popups,
        };
        while let Some(quit) = self.play.quit_seen(turn) {
            let (me, look_id) = (self.clone(), id.clone());
            let look = tokio::task::spawn_blocking(move || {
                let look = me.look(look_id.as_ref(), &mut memory);
                (look, memory)
            });
            let Ok((Look { seen, steam_shown }, m)) = look.await else {
                tracing::error!("the launch watch failed; the stream goes on without it");
                return;
            };
            memory = m;
            let phase = launch.step(Instant::now(), Seen { quit, ..seen });
            let shown_phase = match (&refused, phase) {
                (_, Phase::Running | Phase::Ended) => (phase, None),
                // It was refused, and nothing has turned up since.
                (Some(why), _) if !seen.alive => (Phase::Failed, Some(why.clone())),
                (_, Phase::Failed) => {
                    let why = if seen.crashed {
                        "It crashed".to_string()
                    } else {
                        "It closed before its window opened".to_string()
                    };
                    (phase, Some(why))
                }
                _ => (phase, None),
            };
            memory.phase = id.is_some().then_some(shown_phase.0);
            let needs = memory.popups.alert();
            if !self.play.set(turn, steam_shown, needs, shown_phase) {
                return;
            }
            if phase == Phase::Ended && id.is_some() {
                if let Some(app) = id.as_ref().and_then(apps::of) {
                    let me = self.clone();
                    let _ = tokio::task::spawn_blocking(move || me.tidy(app)).await;
                }
                tokio::time::sleep(self.limits.linger).await;
                self.play.end(turn);
                return;
            }
            let calm = id.is_none() || phase == Phase::Running;
            tokio::time::sleep(if calm { self.poll * 2 } else { self.poll }).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALIVE: Seen = Seen {
        alive: true,
        window: false,
        updating: false,
        crashed: false,
        quit: false,
    };
    const WINDOW: Seen = Seen {
        window: true,
        ..ALIVE
    };
    const CRASH_BOX: Seen = Seen {
        crashed: true,
        ..NOTHING
    };
    const NOTHING: Seen = Seen {
        alive: false,
        ..ALIVE
    };

    /// Steps through `(second, look, expected phase)`.
    fn follow(steps: &[(u64, Seen, Phase)]) {
        let t0 = Instant::now();
        let mut l = Launch::new(Limits::default(), t0);
        for (s, seen, want) in steps {
            let got = l.step(t0 + Duration::from_secs(*s), *seen);
            assert_eq!(got, *want, "at {s} s");
        }
    }

    #[test]
    fn a_normal_evening() {
        follow(&[
            (0, NOTHING, Phase::Starting),
            (8, ALIVE, Phase::Starting),
            (20, WINDOW, Phase::Running),
            (4000, ALIVE, Phase::Running),
            (4001, NOTHING, Phase::Running),
            (4006, NOTHING, Phase::Ended),
        ]);
    }

    #[test]
    fn nothing_starts_in_two_minutes_then_it_does_after_all() {
        follow(&[
            (0, NOTHING, Phase::Starting),
            (119, NOTHING, Phase::Starting),
            (120, NOTHING, Phase::TimedOut),
            (300, ALIVE, Phase::Starting),
            (301, WINDOW, Phase::Running),
        ]);
    }

    #[test]
    fn an_update_does_not_use_up_the_two_minutes() {
        let updating = Seen {
            updating: true,
            ..NOTHING
        };
        follow(&[
            (0, NOTHING, Phase::Starting),
            (5, updating, Phase::Updating),
            (900, updating, Phase::Updating),
            (1000, NOTHING, Phase::Starting),
            (1020, NOTHING, Phase::TimedOut),
        ]);
    }

    #[test]
    fn a_game_that_restarts_itself_is_not_over() {
        follow(&[
            (0, WINDOW, Phase::Running),
            (10, NOTHING, Phase::Running),
            (14, WINDOW, Phase::Running),
            (20, NOTHING, Phase::Running),
            (24, NOTHING, Phase::Running),
            (25, NOTHING, Phase::Ended),
        ]);
    }

    #[test]
    fn closing_before_a_window_is_a_failure_unless_it_comes_back() {
        follow(&[
            (0, ALIVE, Phase::Starting),
            (2, NOTHING, Phase::Starting),
            (10, ALIVE, Phase::Starting),
            (12, NOTHING, Phase::Starting),
            (27, NOTHING, Phase::Failed),
            (30, WINDOW, Phase::Running),
        ]);
    }

    #[test]
    fn a_process_without_a_window_counts_as_running_after_a_minute() {
        follow(&[
            (0, ALIVE, Phase::Starting),
            (60, ALIVE, Phase::Running),
            (70, NOTHING, Phase::Running),
            (75, NOTHING, Phase::Ended),
        ]);
    }

    #[test]
    fn a_crash_box_is_a_failure_at_start_and_an_end_later() {
        follow(&[(0, ALIVE, Phase::Starting), (2, CRASH_BOX, Phase::Failed)]);
        follow(&[
            (0, WINDOW, Phase::Running),
            (10, CRASH_BOX, Phase::Running),
            (15, CRASH_BOX, Phase::Ended),
        ]);
    }

    #[test]
    fn quit_from_the_page_ends_it_at_once() {
        let quit = Seen {
            quit: true,
            ..NOTHING
        };
        follow(&[(0, WINDOW, Phase::Running), (1, quit, Phase::Ended)]);
    }
}
