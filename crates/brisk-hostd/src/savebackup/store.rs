//! The backup folder: names, limits, clean-up, and making one backup.
//!
//! Only files named like a backup, in real sub-folders of a real `save-backups`, are ever counted
//! or deleted. A renamed backup is no longer ours and stays for good.

use super::archive::{self, Entry, Label, Manifest};
use crate::emu::Record;
use crate::saves::SaveItem;
use serde::Serialize;
use std::collections::HashMap;
use std::fs::File;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Backups kept for each game.
const KEEP_PER_GAME: usize = 10;
/// All backups together.
const MAX_TOTAL: u64 = 5 << 30;
/// Free space a backup must leave on the disk.
const LEAVE_FREE: u64 = 2 << 30;
const EXT: &str = ".tar.gz";
const TMP: &str = ".partial-";

/// Why no backup was made. `Display` is for the log, `message` for the page.
#[derive(Debug)]
pub(super) enum Fail {
    /// The saves were written to, or the emulator started, while they were copied: try again.
    Changed,
    LowDisk,
    /// Over the total limit even after deleting everything that may go.
    Full,
    TooManyFiles,
    /// The game's code could not be read, so its saves were not found.
    NoCode,
    Io(std::io::Error),
}

impl From<std::io::Error> for Fail {
    fn from(e: std::io::Error) -> Self {
        match e.raw_os_error() {
            Some(libc::ENOSPC | libc::EDQUOT) => Fail::LowDisk,
            _ => Fail::Io(e),
        }
    }
}

impl std::fmt::Display for Fail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Fail::Changed => f.write_str("the saves are in use"),
            Fail::LowDisk => f.write_str("the disk is almost full"),
            Fail::Full => f.write_str("the backup folder is at its size limit"),
            Fail::TooManyFiles => f.write_str("too many files or folders inside folders"),
            Fail::NoCode => f.write_str("the game's code could not be read from its file"),
            Fail::Io(e) => e.fmt(f),
        }
    }
}

impl Fail {
    /// What the game's page says; `None` when it is simply tried again, or when the list of saves
    /// says it already (`NoCode`).
    fn message(&self) -> Option<&'static str> {
        match self {
            Fail::Changed | Fail::NoCode => None,
            Fail::LowDisk => Some("A new backup was skipped: the disk is almost full."),
            Fail::Full => Some("A new backup was skipped: the backup folder is at its size limit."),
            Fail::TooManyFiles => {
                Some("A new backup was skipped: these saves have too many files.")
            }
            Fail::Io(_) => Some("A new backup failed. The hostd log says why."),
        }
    }
}

/// How `Backups::make` ended when nothing went wrong.
#[derive(Debug, PartialEq)]
pub(super) enum Made {
    New,
    /// The newest backup already holds exactly these saves.
    Unchanged,
}

/// What a game's page shows about its backups. Ones without a file in them are not counted.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub count: usize,
    /// All of them together, compressed.
    pub bytes: u64,
    /// When the newest was made, unix seconds.
    pub last: Option<u64>,
    /// The newest holds a memory card, which has other games' saves on it too.
    pub shared: bool,
    pub problem: Option<&'static str>,
}

/// One backup file. `folder` is the game's, `made` comes from the name.
#[derive(Clone, Debug, PartialEq)]
struct Backup {
    folder: String,
    made: u64,
    size: u64,
    /// No file in it. One that cannot be read counts as a real backup.
    empty: bool,
}

impl Backup {
    fn path(&self, root: &Path) -> PathBuf {
        root.join(&self.folder).join(file_name(self.made))
    }
}

struct Limits {
    keep: usize,
    total: u64,
}

/// The backups of every game, and what went wrong last.
pub struct Backups {
    root: PathBuf,
    limits: Limits,
    /// `files::disk_free`; tests fake a full disk.
    free: fn(&Path) -> Option<u64>,
    /// By game id, since hostd started.
    problems: Mutex<HashMap<String, &'static str>>,
}

/// `2026-12-27_21-04-05.tar.gz`, in UTC.
fn file_name(unix: u64) -> String {
    let (days, s) = ((unix / 86400) as i64, unix % 86400);
    // Days to a civil date (Howard Hinnant's algorithm); years start in March.
    let z = days + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, (mp + 2) % 12 + 1);
    let y = yoe + era * 400 + i64::from(m <= 2);
    let (h, mi, s) = (s / 3600, s / 60 % 60, s % 60);
    format!("{y:04}-{m:02}-{d:02}_{h:02}-{mi:02}-{s:02}{EXT}")
}

/// The time in a name `file_name` made; `None` for any other name.
fn made_at(name: &str) -> Option<u64> {
    let t = crate::ra_game::unix(name.strip_suffix(EXT)?)?;
    (file_name(t) == name).then_some(t)
}

fn folder_of(id: &str) -> String {
    id.replace(':', "_")
}

/// A real folder, not a symlink to one.
fn real_dir(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())
}

/// Creates `p` (0700) unless it is there. A symlink in its place is refused.
fn make_dir(p: &Path) -> std::io::Result<()> {
    match std::fs::DirBuilder::new().mode(0o700).create(p) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => Err(e),
        _ if real_dir(p) => Ok(()),
        _ => Err(std::io::Error::other(format!(
            "{} is not a real folder",
            p.display()
        ))),
    }
}

/// The backups to delete so that `all` fits `limits`: past `keep` in one game, then the oldest of
/// all. A game's newest with files in it is never among them (its newest, when none has any), so it
/// can be impossible (`Full`).
fn surplus(mut all: Vec<Backup>, limits: &Limits) -> Result<Vec<Backup>, Fail> {
    all.sort_by_key(|b| std::cmp::Reverse(b.made));
    let mut stays: HashMap<String, u64> = HashMap::new();
    // Real ones first; the sort keeps each half newest first.
    let (none, real): (Vec<_>, Vec<_>) = all.iter().partition(|b| b.empty);
    for b in real.into_iter().chain(none) {
        stays.entry(b.folder.clone()).or_insert(b.made);
    }
    let mut per_game: HashMap<String, usize> = HashMap::new();
    let mut total = 0u64;
    let (mut gone, mut spare) = (vec![], vec![]);
    for b in all {
        let n = per_game.entry(b.folder.clone()).or_default();
        *n += 1;
        let stays = stays.get(&b.folder) == Some(&b.made);
        if *n > limits.keep && !stays {
            gone.push(b);
            continue;
        }
        total = total.saturating_add(b.size);
        if !stays {
            spare.push(b);
        }
    }
    while total > limits.total {
        let oldest = spare.pop().ok_or(Fail::Full)?;
        total -= oldest.size;
        gone.push(oldest);
    }
    Ok(gone)
}

impl Backups {
    /// Backups under `data_dir/save-backups`, which is created with the first one.
    pub fn new(data_dir: &Path) -> Backups {
        Backups {
            root: data_dir.join("save-backups"),
            limits: Limits {
                keep: KEEP_PER_GAME,
                total: MAX_TOTAL,
            },
            free: crate::files::disk_free,
            problems: Mutex::default(),
        }
    }

    /// The names in `folder` (a game's, under the root), when both are real folders.
    fn names(&self, folder: &str) -> Vec<String> {
        let dir = self.root.join(folder);
        if !real_dir(&self.root) || !real_dir(&dir) {
            return vec![];
        }
        let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
        entries
            .filter_map(|e| e.file_name().into_string().ok())
            .collect()
    }

    /// A game's backups, newest first.
    fn of_folder(&self, folder: &str) -> Vec<Backup> {
        let dir = self.root.join(folder);
        let mut v: Vec<Backup> = self
            .names(folder)
            .iter()
            .filter_map(|n| {
                let made = made_at(n)?;
                let at = dir.join(n);
                let m = std::fs::symlink_metadata(&at).ok()?;
                m.is_file().then(|| Backup {
                    empty: Manifest::read(&at).is_some_and(|m| m.is_empty()),
                    folder: folder.to_string(),
                    made,
                    size: m.len(),
                })
            })
            .collect();
        v.sort_by_key(|b| std::cmp::Reverse(b.made));
        v
    }

    fn folders(&self) -> Vec<String> {
        if !real_dir(&self.root) {
            return vec![];
        }
        let entries = std::fs::read_dir(&self.root)
            .into_iter()
            .flatten()
            .flatten();
        entries
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n.starts_with("emu_"))
            .collect()
    }

    /// What the page of game `id` shows. Blocking.
    pub fn status(&self, id: &str) -> Status {
        let mut all = self.of_folder(&folder_of(id));
        all.retain(|b| !b.empty);
        let newest = all.first();
        Status {
            count: all.len(),
            bytes: all.iter().map(|b| b.size).sum(),
            last: newest.map(|b| b.made),
            shared: newest
                .and_then(|b| Manifest::read(&b.path(&self.root)))
                .is_some_and(|m| m.shared),
            problem: self
                .problems
                .lock()
                .expect("lock poisoned")
                .get(id)
                .copied(),
        }
    }

    /// Remembers how the last try for `id` went, for `status`.
    pub(super) fn note(&self, id: &str, r: &Result<Made, Fail>) {
        let mut p = self.problems.lock().expect("lock poisoned");
        match r {
            Ok(_) => drop(p.remove(id)),
            Err(e) => {
                if let Some(m) = e.message() {
                    p.insert(id.to_string(), m);
                }
            }
        }
    }

    /// Removes temp files a hostd that died left behind. Run before the first `make`.
    pub(super) fn clean_partials(&self) {
        for folder in self.folders() {
            for n in self.names(&folder).iter().filter(|n| n.starts_with(TMP)) {
                let p = self.root.join(&folder).join(n);
                if std::fs::symlink_metadata(&p).is_ok_and(|m| m.is_file()) {
                    let _ = std::fs::remove_file(p);
                }
            }
        }
    }

    /// Backs up `entries` (a scan of `items`), unless the newest backup already has the same
    /// contents. `idle` says whether the emulator is still closed; it is asked again, and the files
    /// looked at again, before the backup gets its name. Then what is over the limits goes. Blocking.
    pub(super) fn make(
        &self,
        r: &Record,
        items: &[SaveItem],
        entries: &[Entry],
        now: u64,
        idle: &dyn Fn() -> bool,
    ) -> Result<Made, Fail> {
        let folder = folder_of(r.id.as_str());
        let mine = self.of_folder(&folder);
        // Later than every other one, whatever the clock did: the clean-up goes by this time.
        let made = mine.first().map_or(now, |b| now.max(b.made + 1));
        let label = Label {
            game: r.id.to_string(),
            name: r.name.clone(),
            emulator: r.emulator.clone(),
        };
        let m = Manifest::of(label, made, items, entries)?;
        let last = mine
            .iter()
            .find(|b| !b.empty)
            .and_then(|b| Manifest::read(&b.path(&self.root)));
        if last.is_some_and(|l| l.same_files(&m)) {
            return Ok(Made::Unchanged);
        }
        let dir = self.root.join(&folder);
        if let Some(data) = self.root.parent() {
            std::fs::create_dir_all(data)?;
        }
        make_dir(&self.root)?;
        make_dir(&dir)?;
        // As if nothing compressed.
        let need = archive::total_size(entries).saturating_add(LEAVE_FREE);
        if (self.free)(&dir).is_some_and(|f| need > f) {
            return Err(Fail::LowDisk);
        }
        // Mode 0600, and gone again on every way out but the last.
        let mut tmp = tempfile::Builder::new().prefix(TMP).tempfile_in(&dir)?;
        archive::write(tmp.as_file_mut(), &m, entries)?;
        tmp.as_file().sync_all()?;
        archive::verify(File::open(tmp.path())?, &m)?;
        if !idle() || archive::scan(items)? != entries {
            return Err(Fail::Changed);
        }
        let new = Backup {
            folder,
            made,
            size: tmp.as_file().metadata()?.len(),
            empty: m.is_empty(),
        };
        let others = self.folders().into_iter().flat_map(|f| self.of_folder(&f));
        let gone = surplus(others.chain([new.clone()]).collect(), &self.limits)?;
        tmp.persist_noclobber(new.path(&self.root))
            .map_err(|e| e.error)?;
        // The new name is on disk before any old backup goes.
        File::open(&dir)?.sync_all()?;
        for b in &gone {
            if let Err(e) = std::fs::remove_file(b.path(&self.root)) {
                tracing::warn!("old save backup of {}: {e}", b.folder);
            }
        }
        Ok(Made::New)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 86_400;

    fn b(folder: &str, made: u64, size: u64) -> Backup {
        Backup {
            folder: folder.into(),
            made,
            size,
            empty: false,
        }
    }

    #[test]
    fn names_round_trip_and_nothing_else_is_ours() {
        assert_eq!(file_name(0), "1970-01-01_00-00-00.tar.gz");
        assert_eq!(file_name(1_773_337_649), "2026-03-12_17-47-29.tar.gz");
        assert_eq!(file_name(1_709_164_800), "2024-02-29_00-00-00.tar.gz");
        for d in 0..40_000 {
            let t = d * DAY + d % DAY;
            assert_eq!(made_at(&file_name(t)), Some(t), "day {d}");
        }
        for no in [
            "keep 2026-03-12_17-47-29.tar.gz",
            "2026-03-12_17-47-29.tar.gz.bak",
            "2026-03-12_17-47-29.zip",
            "2026-3-12_17-47-29.tar.gz",
            "2026-02-31_00-00-00.tar.gz",
            "../2026-03-12_17-47-29.tar.gz",
            ".partial-abc",
            "",
        ] {
            assert_eq!(made_at(no), None, "{no}");
        }
    }

    #[test]
    fn surplus_goes_by_count_then_by_age_and_spares_each_games_newest() {
        let l = |keep, total| Limits { keep, total };
        let all = vec![
            b("a", 1, 10),
            b("a", 5, 10),
            b("a", 6, 10),
            b("b", 2, 10),
            b("c", 3, 10),
            b("c", 4, 10),
        ];
        let made = |r: Result<Vec<Backup>, Fail>| {
            let mut v: Vec<_> = r.unwrap().iter().map(|b| b.made).collect();
            v.sort_unstable();
            v
        };
        assert!(made(surplus(all.clone(), &l(10, 60))).is_empty());
        assert_eq!(made(surplus(all.clone(), &l(2, 60))), [1]);
        assert_eq!(made(surplus(all.clone(), &l(10, 40))), [1, 3]);
        // Only the newest of a, b and c are left, and b's is the oldest of all.
        assert_eq!(made(surplus(all.clone(), &l(10, 30))), [1, 3, 5]);
        assert!(matches!(surplus(all.clone(), &l(10, 29)), Err(Fail::Full)));
        assert_eq!(made(surplus(all, &l(0, 60))), [1, 3, 5]);
    }

    #[test]
    fn surplus_spares_the_newest_real_backup_behind_empty_ones() {
        let none = |made| Backup {
            empty: true,
            ..b("a", made, 1)
        };
        let all = vec![b("a", 1, 10), b("a", 2, 10), none(3), none(4), none(5)];
        let made = |keep, total| {
            let gone = surplus(all.clone(), &Limits { keep, total }).unwrap();
            let mut v: Vec<_> = gone.iter().map(|b| b.made).collect();
            v.sort_unstable();
            v
        };
        assert_eq!(made(10, 100), [0; 0]);
        assert_eq!(made(2, 100), [1, 3]);
        assert_eq!(made(10, 10), [1, 3, 4, 5]);
        // A game with nothing but empty ones keeps its newest.
        let gone = surplus(vec![none(3), none(4)], &Limits { keep: 1, total: 9 }).unwrap();
        assert_eq!(gone, [none(3)]);
    }

    struct Bed {
        t: tempfile::TempDir,
        b: Backups,
    }

    impl Bed {
        fn new() -> Bed {
            let t = tempfile::tempdir().unwrap();
            std::fs::create_dir(t.path().join("nds")).unwrap();
            let mut b = Backups::new(&t.path().join("data"));
            b.free = |_| None;
            Bed { t, b }
        }

        fn rec(&self, name: &str) -> Record {
            Record {
                id: crate::game::GameId::emu("melonds", name).unwrap(),
                emulator: "melonds".into(),
                system: Some("nds".into()),
                file: self.t.path().join(format!("nds/{name}.nds")),
                name: name.into(),
                added_at: None,
                source: "manual".into(),
                legacy_id: None,
                aliases: vec![],
            }
        }

        fn save(&self, name: &str, body: &[u8]) {
            std::fs::write(self.t.path().join(format!("nds/{name}.sav")), body).unwrap();
        }

        fn make_if(&self, name: &str, now: u64, idle: &dyn Fn() -> bool) -> Result<Made, Fail> {
            let r = self.rec(name);
            let items = crate::saves::list_melonds(&r.file, Path::new("/nonexistent")).unwrap();
            let entries = archive::scan(&items).unwrap();
            self.b.make(&r, &items, &entries, now, idle)
        }

        fn make(&self, name: &str, now: u64) -> Result<Made, Fail> {
            self.make_if(name, now, &|| true)
        }

        fn dir(&self, name: &str) -> PathBuf {
            self.b.root.join(format!("emu_melonds_{name}"))
        }

        fn times(&self, name: &str) -> Vec<u64> {
            let v = self.b.of_folder(&format!("emu_melonds_{name}"));
            v.iter().map(|b| b.made).collect()
        }

        /// Names and contents of everything in a game's backup folder.
        fn files(&self, name: &str) -> Vec<(String, Vec<u8>)> {
            let mut v: Vec<_> = std::fs::read_dir(self.dir(name))
                .unwrap()
                .map(|e| e.unwrap())
                .map(|e| {
                    let body = std::fs::read(e.path()).unwrap();
                    (e.file_name().into_string().unwrap(), body)
                })
                .collect();
            v.sort();
            v
        }
    }

    #[test]
    fn only_changed_contents_make_a_new_backup() {
        let bed = Bed::new();
        bed.save("x", b"one");
        assert_eq!(bed.make("x", 1000).unwrap(), Made::New);
        assert_eq!(bed.make("x", 2000).unwrap(), Made::Unchanged);
        bed.save("x", b"one"); // written again, the same bytes
        assert_eq!(bed.make("x", 3000).unwrap(), Made::Unchanged);
        bed.save("x", b"two");
        assert_eq!(bed.make("x", 4000).unwrap(), Made::New);
        assert_eq!(bed.times("x"), [4000, 1000]);
        let s = bed.b.status("emu:melonds:x");
        assert_eq!((s.count, s.last, s.shared), (2, Some(4000), false));
        assert!(s.bytes > 0);
    }

    #[test]
    fn backups_of_an_empty_folder_are_neither_shown_nor_compared_with() {
        let bed = Bed::new();
        let id = "emu:melonds:x";
        let empty = |made| {
            // as an older brisk made them
            let at = bed.t.path().join("empty");
            std::fs::create_dir_all(&at).unwrap();
            let item = SaveItem {
                kind: crate::saves::Kind::NandSave,
                name: "data".into(),
                path: "data".into(),
                at,
                size: 0,
                modified: None,
                files: Some(0),
                note: None,
            };
            let items = [item];
            let entries = archive::scan(&items).unwrap();
            bed.b
                .make(&bed.rec("x"), &items, &entries, made, &|| true)
                .unwrap()
        };
        empty(1000);
        assert_eq!(bed.b.status(id), Status::default());
        bed.save("x", b"one");
        assert_eq!(bed.make("x", 2000).unwrap(), Made::New);
        empty(3000);
        let s = bed.b.status(id);
        assert_eq!((s.count, s.last), (1, Some(2000)));
        assert_eq!(bed.make("x", 4000).unwrap(), Made::Unchanged);
        assert_eq!(bed.times("x"), [3000, 2000, 1000], "all still there");
    }

    #[test]
    fn a_clock_that_went_back_still_makes_the_new_one_the_newest() {
        let bed = Bed::new();
        bed.save("x", b"one");
        bed.make("x", 5000).unwrap();
        bed.save("x", b"two");
        bed.make("x", 100).unwrap();
        assert_eq!(bed.times("x"), [5001, 5000]);
    }

    #[test]
    fn a_failed_backup_leaves_the_older_ones_and_no_partial_file() {
        let mut bed = Bed::new();
        bed.save("x", b"one");
        bed.make("x", 1000).unwrap();
        let before = bed.files("x");
        bed.save("x", b"two");
        // the emulator came back
        let r = bed.make_if("x", 2000, &|| false);
        assert!(matches!(r, Err(Fail::Changed)), "{r:?}");
        assert_eq!(bed.files("x"), before);
        // the save was written to while it was copied
        let r = bed.make_if("x", 2000, &|| {
            bed.save("x", b"two and a half");
            true
        });
        assert!(matches!(r, Err(Fail::Changed)), "{r:?}");
        assert_eq!(bed.files("x"), before);
        bed.save("x", b"three");
        // little space
        bed.b.free = |_| Some(LEAVE_FREE + 4);
        let r = bed.make("x", 3000);
        assert!(matches!(r, Err(Fail::LowDisk)), "{r:?}");
        assert_eq!(bed.files("x"), before);
        // over the total limit with nothing left to delete but newest ones
        bed.b.free = |_| None;
        bed.b.limits.total = 10;
        let r = bed.make("x", 3000);
        assert!(matches!(r, Err(Fail::Full)), "{r:?}");
        assert_eq!(bed.files("x"), before);
    }

    #[test]
    fn problems_show_until_a_backup_works() {
        let bed = Bed::new();
        let id = "emu:melonds:x";
        bed.b.note(id, &Err(Fail::LowDisk));
        bed.b.note(id, &Err(Fail::Changed));
        assert!(bed.b.status(id).problem.unwrap().contains("disk"));
        bed.b.note(id, &Ok(Made::Unchanged));
        assert_eq!(bed.b.status(id), Status::default());
    }

    #[test]
    fn partial_files_of_a_crash_go_and_backups_stay() {
        let bed = Bed::new();
        bed.save("x", b"one");
        bed.make("x", 1000).unwrap();
        let before = bed.files("x");
        std::fs::write(bed.dir("x").join(format!("{TMP}abc")), b"half").unwrap();
        bed.b.clean_partials();
        assert_eq!(bed.files("x"), before);
    }

    #[test]
    fn clean_up_keeps_the_limit_the_newest_and_everything_that_is_not_ours() {
        let mut bed = Bed::new();
        bed.b.limits.keep = 2;
        bed.save("old", b"played once, long ago");
        bed.make("old", 10).unwrap();
        bed.save("x", b"0");
        bed.make("x", 1000).unwrap();
        std::fs::write(bed.dir("x").join("notes.txt"), b"mine").unwrap();
        let kept = bed.dir("x").join("before the boss.tar.gz");
        std::fs::rename(bed.dir("x").join(file_name(1000)), &kept).unwrap();
        for i in 1..=5u64 {
            bed.save("x", &[i as u8; 9]);
            bed.make("x", 1000 + i).unwrap();
        }
        assert_eq!(bed.times("x"), [1005, 1004]);
        assert_eq!(bed.times("old"), [10]);
        assert!(kept.exists() && bed.dir("x").join("notes.txt").exists());
    }

    #[test]
    fn clean_up_never_leaves_the_backup_folder() {
        let mut bed = Bed::new();
        bed.b.limits.keep = 1;
        // A whole game folder and a single backup that are links to somewhere else.
        let out = bed.t.path().join("elsewhere");
        std::fs::create_dir(&out).unwrap();
        for t in [1, 2, 3] {
            std::fs::write(out.join(file_name(t)), b"not ours").unwrap();
        }
        std::fs::write(out.join(format!("{TMP}x")), b"not ours").unwrap();
        bed.save("x", b"one");
        bed.make("x", 1000).unwrap();
        std::os::unix::fs::symlink(&out, bed.b.root.join("emu_melonds_linked")).unwrap();
        let link = bed.dir("x").join(file_name(500));
        std::os::unix::fs::symlink(out.join(file_name(1)), &link).unwrap();
        bed.b.clean_partials();
        bed.save("x", b"two");
        bed.make("x", 2000).unwrap();
        assert_eq!(bed.times("x"), [2000]);
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 4);
        assert!(std::fs::symlink_metadata(&link).is_ok());
        // A game whose folder is a link gets no backup there.
        bed.save("linked", b"one");
        assert!(matches!(bed.make("linked", 3000), Err(Fail::Io(_))));
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 4);
        // Nor does anything when the root itself is a link.
        let moved = bed.t.path().join("moved");
        std::fs::rename(&bed.b.root, &moved).unwrap();
        std::os::unix::fs::symlink(&moved, &bed.b.root).unwrap();
        bed.save("x", b"three");
        assert!(matches!(bed.make("x", 4000), Err(Fail::Io(_))));
        assert!(moved.join("emu_melonds_x").join(file_name(2000)).exists());
    }
}
