//! Steam's own windows during a stream without Big Picture: a log of every new one, and an alert
//! for the few that hold up a launch (a sign-in, a cloud conflict). Reads sway's tree only; it
//! never moves a window or the focus.
//!
//! Titles can hold account, friend and game names. They go to `<data_dir>/steam-windows.jsonl`
//! (0600, bounded) and nowhere else: the page and the journal only get a [`Needs`].

use crate::desktop::{self, Tree};
use crate::fsutil;
use crate::play::Phase;
use crate::sessions::now_ms;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::time::Instant;

/// The alert list, in the same format as the file that replaces it, `<data_dir>/steam-alerts.json`.
const BUILT_IN: &str = include_str!("steam-alerts.json");
/// Past this size the older half of the log goes.
const LOG_MAX: usize = 256 * 1024;
/// A window that keeps changing its title (a progress count) is logged this often at most.
const TITLES_PER_WINDOW: usize = 10;
const TITLE_CHARS: usize = 200;

/// What Steam waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum Needs {
    SignIn,
    SteamGuard,
    CloudConflict,
    /// A licence to accept.
    Agreement,
    /// A choice of how to start the game.
    LaunchOptions,
    /// For titles added on the machine that are none of the above.
    Other,
}

/// When a title counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum When {
    /// Only while a game is on its way.
    #[default]
    Launch,
    /// During play too.
    Always,
}

/// One line of the alert list.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    /// Whole words that follow each other anywhere in the window's title; case does not matter.
    title: String,
    needs: Needs,
    #[serde(default)]
    when: When,
}

impl Rule {
    fn matches(&self, title: &str) -> bool {
        let (want, have) = (words(&self.title), words(title));
        !want.is_empty() && have.windows(want.len()).any(|w| w == want)
    }
}

fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// The list in `file`, or the built-in one when there is none or it cannot be used.
fn rules(file: &Path) -> Vec<Rule> {
    let built_in = || serde_json::from_str(BUILT_IN).expect("a test parses the built-in list");
    match std::fs::read(file) {
        Ok(b) => serde_json::from_slice(&b).unwrap_or_else(|e| {
            tracing::warn!("{}: {e}; using the built-in list", file.display());
            built_in()
        }),
        Err(e) => {
            if e.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!("{}: {e}; using the built-in list", file.display());
            }
            built_in()
        }
    }
}

/// One line of the log.
#[derive(Serialize)]
struct Entry<'a> {
    /// Unix milliseconds.
    time: u64,
    class: &'a str,
    title: String,
    /// A window that is not Steam's is fullscreen.
    game_fullscreen: bool,
    phase: Option<Phase>,
    /// What the alert list makes of the title.
    needs: Option<Needs>,
}

/// What is known about one window.
#[derive(Default)]
struct Known {
    titles: Vec<String>,
    /// The rule its title matches, and since when.
    asks: Option<(usize, Instant)>,
}

/// Follows Steam's windows for one stream.
pub(crate) struct Popups {
    rules: Vec<Rule>,
    log: PathBuf,
    log_failed: bool,
    windows: HashMap<u64, Known>,
    alert: Option<Needs>,
}

impl Popups {
    /// Reads the alert list, so a changed one counts from the next stream on. Blocking.
    pub(crate) fn load(data_dir: &Path) -> Self {
        Popups {
            rules: rules(&data_dir.join("steam-alerts.json")),
            log: data_dir.join("steam-windows.jsonl"),
            log_failed: false,
            windows: HashMap::new(),
            alert: None,
        }
    }

    /// The alert after the last look.
    pub(crate) fn alert(&self) -> Option<Needs> {
        self.alert
    }

    /// The toggle went off during the stream: no log and no alert from here on.
    pub(crate) fn stop(&mut self) {
        self.windows.clear();
        self.alert = None;
    }

    /// One look at sway's windows. A window has to match for `settle` before it is an alert: Steam
    /// shows its sign-in window for a moment at every start. Blocking (the log).
    pub(crate) fn look(
        &mut self,
        tree: &Tree,
        phase: Option<Phase>,
        now: Instant,
        settle: Duration,
    ) {
        self.windows
            .retain(|id, _| tree.windows.iter().any(|w| w.id == *id));
        let game_fullscreen = tree
            .windows
            .iter()
            .any(|w| w.fullscreen && !desktop::is_steam_like(&w.class));
        let mut lines = Vec::new();
        for w in tree
            .windows
            .iter()
            .filter(|w| desktop::is_steam_like(&w.class))
        {
            let rule = self.rules.iter().position(|r| r.matches(&w.title));
            let known = self.windows.entry(w.id).or_default();
            known.asks = rule.map(|r| match known.asks {
                Some((old, since)) if old == r => (r, since),
                _ => (r, now),
            });
            let title: String = w.title.chars().take(TITLE_CHARS).collect();
            if known.titles.len() < TITLES_PER_WINDOW && !known.titles.contains(&title) {
                known.titles.push(title.clone());
                let entry = Entry {
                    time: now_ms(),
                    class: &w.class,
                    title,
                    game_fullscreen,
                    phase,
                    needs: rule.map(|r| self.rules[r].needs),
                };
                lines.extend(serde_json::to_vec(&entry).expect("plain data"));
                lines.push(b'\n');
            }
        }
        if !lines.is_empty() {
            self.write(&lines);
        }

        let launching = phase.is_some_and(|p| !matches!(p, Phase::Running | Phase::Ended));
        let alert = self
            .windows
            .values()
            .filter_map(|k| k.asks)
            .filter(|(r, since)| {
                now - *since >= settle && (launching || self.rules[*r].when == When::Always)
            })
            .map(|(r, _)| r)
            .min()
            .map(|r| self.rules[r].needs);
        if alert != self.alert {
            tracing::info!("Steam needs: {:?} -> {alert:?}", self.alert);
        }
        self.alert = alert;
    }

    fn write(&mut self, lines: &[u8]) {
        if let Err(e) = append(&self.log, lines)
            && !std::mem::replace(&mut self.log_failed, true)
        {
            tracing::warn!("{}: {e}", self.log.display());
        }
    }
}

/// Adds `lines` to `file` (0600). A file that would pass [`LOG_MAX`] keeps its newer half.
fn append(file: &Path, lines: &[u8]) -> std::io::Result<()> {
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(file)?;
    if f.metadata()?.len() + lines.len() as u64 <= LOG_MAX as u64 {
        return f.write_all(lines);
    }
    let mut all = std::fs::read(file)?;
    all.extend_from_slice(lines);
    let from = all.len().saturating_sub(LOG_MAX / 2);
    let start = all[from..].iter().position(|b| *b == b'\n');
    fsutil::write_atomic(file, &all[start.map_or(from, |n| from + n + 1)..])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::Window;
    use serde_json::Value;

    const SETTLE: Duration = Duration::from_secs(3);

    fn window(id: u64, class: &str, title: &str) -> Window {
        Window {
            id,
            workspace: "1".into(),
            class: class.into(),
            title: title.into(),
            pid: None,
            fullscreen: false,
        }
    }

    fn tree(windows: &[Window]) -> Tree {
        Tree {
            windows: windows.to_vec(),
            ..Tree::default()
        }
    }

    fn log(dir: &Path) -> Vec<Value> {
        let text = std::fs::read_to_string(dir.join("steam-windows.jsonl")).unwrap_or_default();
        text.lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    /// The alert for a window with `title` that has been open for a while.
    fn alert(title: &str, phase: Option<Phase>) -> Option<Needs> {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Popups::load(dir.path());
        let (t, t0) = (tree(&[window(1, "steam", title)]), Instant::now());
        p.look(&t, phase, t0, SETTLE);
        assert_eq!(p.alert(), None, "too early: {title}");
        p.look(&t, phase, t0 + SETTLE, SETTLE);
        p.alert()
    }

    #[test]
    fn the_built_in_list_covers_each_kind() {
        let launch = Some(Phase::Starting);
        for (title, needs) in [
            ("Sign in to Steam", Needs::SignIn),
            ("Steam Guard - Computer Authorization", Needs::SteamGuard),
            ("Steam - Cloud Sync Conflict", Needs::CloudConflict),
            ("Half-Life EULA", Needs::Agreement),
            ("Half-Life - Launch Options", Needs::LaunchOptions),
        ] {
            assert_eq!(alert(title, launch), Some(needs), "{title}");
        }
    }

    #[test]
    fn everyday_windows_are_no_alert() {
        for title in [
            "Steam",
            "",
            "Friends List",
            "Special Offers",
            "notificationtoasts_3_desktop",
            "Eulalia",
            "Launching...",
        ] {
            assert_eq!(alert(title, Some(Phase::TimedOut)), None, "{title}");
        }
    }

    #[test]
    fn during_play_only_a_sign_in_counts() {
        for phase in [Some(Phase::Running), None] {
            assert_eq!(alert("Sign in to Steam", phase), Some(Needs::SignIn));
            assert_eq!(alert("Steam Guard", phase), Some(Needs::SteamGuard));
            assert_eq!(alert("Cloud Sync Conflict", phase), None);
        }
    }

    #[test]
    fn an_alert_goes_with_its_window() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Popups::load(dir.path());
        let (t0, launch) = (Instant::now(), Some(Phase::Starting));
        let asks = tree(&[window(1, "steam", "Steam"), window(2, "steam", "Game EULA")]);
        p.look(&asks, launch, t0, SETTLE);
        p.look(&asks, launch, t0 + SETTLE, SETTLE);
        assert_eq!(p.alert(), Some(Needs::Agreement));
        let answered = tree(&[window(1, "steam", "Steam")]);
        p.look(&answered, launch, t0 + SETTLE * 2, SETTLE);
        assert_eq!(p.alert(), None);
    }

    #[test]
    fn a_games_own_window_is_neither_logged_nor_an_alert() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Popups::load(dir.path());
        let t = tree(&[
            window(1, "steam_app_10", "Steam Guard"),
            window(2, "firefox", "Sign in to Steam"),
        ]);
        p.look(&t, None, Instant::now(), Duration::ZERO);
        assert_eq!((p.alert(), log(dir.path()).len()), (None, 0));
    }

    #[test]
    fn logs_each_window_once_and_again_when_its_title_changes() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let mut p = Popups::load(dir.path());
        let mut game = window(9, "steam_app_10", "Half-Life");
        game.fullscreen = true;
        let now = Instant::now();
        for title in ["", "", "Game EULA", "Game EULA"] {
            let t = tree(&[game.clone(), window(1, "steam", title)]);
            p.look(&t, Some(Phase::Starting), now, SETTLE);
        }
        let l = log(dir.path());
        assert_eq!(l.len(), 2, "{l:?}");
        assert_eq!((&l[0]["title"], &l[0]["needs"]), (&"".into(), &Value::Null));
        assert_eq!(l[1]["title"], "Game EULA");
        assert_eq!(l[1]["class"], "steam");
        assert_eq!(l[1]["game_fullscreen"], true);
        assert_eq!(
            (&l[1]["phase"], &l[1]["needs"]),
            (&"starting".into(), &"agreement".into())
        );
        for n in 0..50 {
            let t = tree(&[window(1, "steam", &format!("{n} %"))]);
            p.look(&t, None, now, SETTLE);
        }
        assert_eq!(log(dir.path()).len(), TITLES_PER_WINDOW);
        let meta = std::fs::metadata(dir.path().join("steam-windows.jsonl")).unwrap();
        assert_eq!(meta.permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn the_log_stays_bounded_and_keeps_the_newest_whole_lines() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("log");
        let line = |n: usize| format!("{n:06} {}\n", "x".repeat(1000));
        for n in 0..600 {
            append(&file, line(n).as_bytes()).unwrap();
            assert!(std::fs::metadata(&file).unwrap().len() <= LOG_MAX as u64);
        }
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.ends_with(&line(599)));
        assert!(text.lines().all(|l| l.len() == 1007));
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn a_list_on_the_machine_replaces_the_built_in_one() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("steam-alerts.json");
        std::fs::write(
            &file,
            r#"[{"title": "Shader", "needs": "other", "when": "always"}]"#,
        )
        .unwrap();
        let own = rules(&file);
        assert_eq!(own.len(), 1);
        assert!(own[0].matches("Processing shader cache") && !own[0].matches("shaders"));
        std::fs::write(&file, "[]").unwrap();
        assert!(
            rules(&file).is_empty(),
            "an empty list turns the alerts off"
        );
        for bad in ["{", r#"[{"title": "x", "needs": "money"}]"#] {
            std::fs::write(&file, bad).unwrap();
            assert!(rules(&file).len() > 5, "{bad}");
        }
    }
}
