//! When to back up. Playtime already records when each game was last seen running
//! (`playtime.json`); a game whose time there is newer than its last look here is due. That also
//! catches games that ended while hostd was down or shutting down, at the next start.
//! shortcut: a game opened from the emulator's own window is not in playtime, so it is backed up
//! only after the next time brisk sees it running.

use super::archive::{self, Entry};
use super::store::{Backups, Fail, Made};
use crate::config::Config;
use crate::emu::{self, Record};
use crate::playtime;
use crate::saves;
use std::collections::HashMap;
use std::sync::Arc;

/// Wait after a failed backup before the next try, seconds.
const RETRY_S: u64 = 600;

struct Watcher {
    cfg: Config,
    backups: Arc<Backups>,
    /// By game id: the session end that is dealt with.
    done: HashMap<String, u64>,
    /// By game id: the saves at the last look, while the emulator was closed.
    seen: HashMap<String, Vec<Entry>>,
    /// By game id: when the last failure was.
    failed: HashMap<String, u64>,
}

/// Starts the watcher on its own thread at the lowest priority, so copying never takes time from a
/// game or the stream. A failure to start is a warning: hostd works without backups.
pub fn spawn(cfg: Config, backups: Arc<Backups>) {
    let run = move || {
        // On Linux this is the calling thread only.
        if let Err(e) = rustix::process::nice(19) {
            tracing::warn!("save backups run at normal priority: {e}");
        }
        backups.clean_partials();
        let every = cfg.playtime_poll;
        let mut w = Watcher::new(cfg, backups);
        loop {
            std::thread::sleep(every);
            w.step(crate::steam::now());
        }
    };
    let t = std::thread::Builder::new().name("save-backups".into());
    if let Err(e) = t.spawn(run) {
        tracing::warn!("no save backups: {e}");
    }
}

impl Watcher {
    fn new(cfg: Config, backups: Arc<Backups>) -> Watcher {
        Watcher {
            cfg,
            backups,
            done: HashMap::new(),
            seen: HashMap::new(),
            failed: HashMap::new(),
        }
    }

    /// One look at every game that ended since the last backup.
    fn step(&mut self, now: u64) {
        let played = playtime::Store::load(&self.cfg.data_dir);
        for r in emu::load(&self.cfg.data_dir) {
            let id = r.id.as_str();
            let Some(end) = played.last_end(id).filter(|_| saves::supported(&r)) else {
                continue;
            };
            let waiting = self.failed.get(id);
            if self.done.get(id) == Some(&end)
                || waiting.is_some_and(|t| now.abs_diff(*t) < RETRY_S)
            {
                continue;
            }
            let Some(result) = self.try_one(&r, now) else {
                continue;
            };
            self.backups.note(id, &result);
            match result {
                Ok(made) => {
                    if made == Made::New {
                        tracing::info!("backed up the saves of {id}");
                    }
                    self.done.insert(id.to_string(), end);
                    self.failed.remove(id);
                }
                Err(Fail::Changed) => {}
                Err(e) => {
                    let again = self.failed.insert(id.to_string(), now).is_some();
                    // It rarely changes, so not a line every ten minutes.
                    if !(again && matches!(e, Fail::NoCode)) {
                        tracing::warn!("no save backup for {id}: {e}");
                    }
                }
            }
        }
    }

    /// `None`: not yet. The emulator has to be closed, and the saves the same on two looks in a row.
    fn try_one(&mut self, r: &Record, now: u64) -> Option<Result<Made, Fail>> {
        let id = r.id.as_str();
        // Any game of the emulator counts: they can share a memory card or NAND.
        let idle = || !emu::emulator_running(&self.cfg.proc_dir, r);
        if !idle() {
            self.seen.remove(id);
            return None;
        }
        let found = saves::find(&self.cfg, r);
        let items = found.items.unwrap_or_default();
        if items.is_empty() && found.code_missing {
            return Some(Err(Fail::NoCode)); // the disk with the games may be back later
        }
        let entries = match archive::scan(&items) {
            Ok(e) => e,
            Err(e) => return Some(Err(e)),
        };
        if !archive::any_file(&entries) {
            return Some(Ok(Made::Unchanged)); // nothing saved, nothing to lose
        }
        if self.seen.get(id) != Some(&entries) {
            self.seen.insert(id.to_string(), entries);
            return None;
        }
        self.seen.remove(id);
        Some(self.backups.make(r, &items, &entries, now, &idle))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::GameId;
    use std::collections::BTreeMap;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::time::SystemTime;

    /// A made-up home with every emulator's folders in it, and a fake `/proc`.
    struct Bed {
        t: tempfile::TempDir,
        cfg: Config,
        recs: Vec<Record>,
    }

    impl Bed {
        fn new() -> Bed {
            let t = tempfile::tempdir().unwrap();
            let home = t.path().join("home");
            std::fs::create_dir(&home).unwrap();
            let mut cfg = Config::from_vars("dist".into(), |n| {
                (n == "HOME").then(|| home.clone().into_os_string())
            });
            cfg.proc_dir = t.path().join("proc");
            std::fs::create_dir(&cfg.proc_dir).unwrap();
            Bed {
                t,
                cfg,
                recs: vec![],
            }
        }

        fn watcher(&self) -> Watcher {
            let b = Arc::new(Backups::new(&self.cfg.data_dir));
            Watcher::new(self.cfg.clone(), b)
        }

        /// Adds a library game; its file is `~/Games/<file>`.
        fn game(&mut self, emulator: &str, system: &str, tail: &str, file: &str) -> String {
            let id = GameId::emu(emulator, tail).unwrap();
            let file = self.t.path().join("home/Games").join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, b"rom").unwrap();
            self.recs.push(Record {
                id: id.clone(),
                emulator: emulator.into(),
                system: Some(system.into()),
                file,
                name: format!("The game {tail}"),
                added_at: None,
                source: "manual".into(),
                legacy_id: None,
                aliases: vec![],
            });
            std::fs::create_dir_all(&self.cfg.data_dir).unwrap();
            std::fs::write(
                self.cfg.data_dir.join(emu::LIBRARY_FILE),
                emu::library_json(&self.recs).unwrap(),
            )
            .unwrap();
            id.to_string()
        }

        /// Records a session that was last seen running at `end`.
        fn played(&self, id: &str, end: u64) {
            let mut s = playtime::Store::load(&self.cfg.data_dir);
            s.add(id, end, end);
            s.save(&self.cfg.data_dir);
        }

        fn put(&self, rel: &str, body: &[u8]) -> PathBuf {
            let p = self.t.path().join("home").join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, body).unwrap();
            p
        }

        /// Shows process `pid` running, as `comm` with these arguments.
        fn run(&self, pid: u32, comm: &str, argv: &[&str]) -> PathBuf {
            let p = self.cfg.proc_dir.join(pid.to_string());
            std::fs::create_dir(&p).unwrap();
            std::fs::write(p.join("stat"), format!("{pid} ({comm}) S 1 1 1 0")).unwrap();
            std::fs::write(p.join("cmdline"), argv.join("\0")).unwrap();
            p
        }

        fn backups(&self, id: &str) -> Vec<PathBuf> {
            let dir = self.cfg.data_dir.join("save-backups");
            let mut v: Vec<_> = std::fs::read_dir(dir.join(id.replace(':', "_")))
                .into_iter()
                .flatten()
                .map(|e| e.unwrap().path())
                .collect();
            v.sort();
            v
        }
    }

    /// Every path under `dir`: contents (`None` for a folder) and modified time.
    fn tree(dir: &Path) -> BTreeMap<PathBuf, (Option<Vec<u8>>, SystemTime)> {
        let mut out = BTreeMap::new();
        let mut todo = vec![dir.to_path_buf()];
        while let Some(d) = todo.pop() {
            for e in std::fs::read_dir(&d).unwrap() {
                let p = e.unwrap().path();
                let m = std::fs::metadata(&p).unwrap();
                if m.is_dir() {
                    todo.push(p.clone());
                }
                let body = m.is_file().then(|| std::fs::read(&p).unwrap());
                let rel = p.strip_prefix(dir).unwrap().to_path_buf();
                out.insert(rel, (body, m.modified().unwrap()));
            }
        }
        out
    }

    fn set_writable(dir: &Path, yes: bool) {
        let (d, f) = if yes { (0o700, 0o600) } else { (0o500, 0o400) };
        let all = tree(dir);
        for (p, (body, _)) in &all {
            let mode = if body.is_some() { f } else { d };
            std::fs::set_permissions(dir.join(p), PermissionsExt::from_mode(mode)).unwrap();
        }
    }

    /// Unpacks a backup with the command from the runbook.
    fn unpack(backup: &Path) -> tempfile::TempDir {
        let t = tempfile::tempdir().unwrap();
        let ok = std::process::Command::new("tar")
            .arg("-xzf")
            .arg(backup)
            .arg("-C")
            .arg(t.path())
            .status()
            .unwrap();
        assert!(ok.success());
        t
    }

    /// Bytes that differ per file and do not compress to nothing.
    fn body(seed: u32, len: u32) -> Vec<u8> {
        (0..len)
            .map(|i| ((i.wrapping_mul(2_654_435_761) ^ seed) >> 13) as u8)
            .collect()
    }

    /// Backs up one game that ended, then checks that the emulator's folder is as it was (it is
    /// read-only meanwhile) and that unpacking gives back exactly `mine`: `(path in the backup, path under home)`.
    fn round_trip(bed: &Bed, id: &str, folder: &str, mine: &[(&str, &str)], shared: bool) {
        bed.played(id, 1000);
        let folder = bed.t.path().join("home").join(folder);
        set_writable(&folder, false);
        let before = tree(&folder);
        let mut w = bed.watcher();
        w.step(2000);
        w.step(2015);
        let status = w.backups.status(id);
        assert_eq!(tree(&folder), before, "{id}: the emulator's folder changed");
        set_writable(&folder, true);
        assert_eq!((status.count, status.problem), (1, None), "{id}");
        assert_eq!(status.shared, shared, "{id}");
        let out = unpack(&bed.backups(id)[0]);
        let got = tree(&out.path().join("files"));
        let files = got.values().filter(|(b, _)| b.is_some()).count();
        assert_eq!(files, mine.len(), "{id}: {:?}", got.keys());
        for (inside, at) in mine {
            let src = bed.t.path().join("home").join(at);
            let (body, modified) = &got[Path::new(inside)];
            assert_eq!(body.as_ref(), Some(&std::fs::read(&src).unwrap()), "{at}");
            let secs = |t: SystemTime| t.duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs();
            let src_time = std::fs::metadata(&src).unwrap().modified().unwrap();
            assert_eq!(secs(*modified), secs(src_time), "{at}");
        }
        // The manifest says where each save goes back to.
        let m = std::fs::read_to_string(out.path().join("brisk-backup.json")).unwrap();
        let m: serde_json::Value = serde_json::from_str(&m).unwrap();
        for s in m["saves"].as_array().unwrap() {
            assert!(Path::new(s["from"].as_str().unwrap()).exists(), "{s}");
        }
    }

    #[test]
    fn dolphin_wii_round_trip() {
        let mut bed = Bed::new();
        let id = bed.game("dolphin", "wii", "RMCE01", "wii/a.iso");
        let d = ".local/share/dolphin-emu";
        let nand = "Wii/title/00010000/524d4345/data";
        let mine = [
            "StateSaves/RMCE01.s01".to_string(),
            format!("{nand}/rksys.dat"),
            format!("{nand}/sub/empty"),
        ];
        for (i, p) in mine.iter().enumerate() {
            let len = [70_000, 300_000, 0][i];
            bed.put(&format!("{d}/{p}"), &body(i as u32, len));
        }
        bed.put(&format!("{d}/StateSaves/OTHER1.s01"), b"no");
        bed.put(&format!("{d}/Wii/title/00010000/11111111/data/x"), b"no");
        let at: Vec<String> = mine.iter().map(|p| format!("{d}/{p}")).collect();
        let pairs: Vec<_> = mine.iter().zip(&at).map(|(a, b)| (&**a, &**b)).collect();
        round_trip(&bed, &id, d, &pairs, false);
    }

    #[test]
    fn dolphin_gamecube_round_trip_with_gci_files_and_a_shared_card() {
        let mut bed = Bed::new();
        let id = bed.game("dolphin", "gamecube", "GALE01", "gamecube/a.iso");
        let d = ".local/share/dolphin-emu";
        let gci = "GC/USA/Card A/01-GALE-Save.gci";
        let gci_at = format!("{d}/{gci}");
        bed.put(&gci_at, b"GALE01 save");
        bed.put(&format!("{d}/GC/USA/Card A/01-GZLE-Other.gci"), b"GZLE01");
        bed.put(&format!("{d}/GC/MemoryCardA.EUR.raw"), b"other region");
        round_trip(&bed, &id, d, &[(gci, &gci_at)], false);
        // with a card file it covers more than this game
        let mut bed = Bed::new();
        let id = bed.game("dolphin", "gamecube", "GALE01", "gamecube/a.iso");
        let card_at = format!("{d}/GC/MemoryCardB.USA.raw");
        bed.put(&card_at, &body(3, 90_000));
        round_trip(&bed, &id, d, &[("GC/MemoryCardB.USA.raw", &card_at)], true);
    }

    #[test]
    fn melonds_round_trip() {
        let mut bed = Bed::new();
        let id = bed.game("melonds", "nds", "kart", "nds/Kart.nds");
        bed.put("Games/nds/Kart.sav", &body(1, 512 * 1024));
        bed.put("Games/nds/Kart.ml2", &body(2, 9000));
        bed.put("Games/nds/Other.sav", b"no");
        let mine = [
            ("Kart.sav", "Games/nds/Kart.sav"),
            ("Kart.ml2", "Games/nds/Kart.ml2"),
        ];
        round_trip(&bed, &id, "Games/nds", &mine, false);
    }

    #[test]
    fn rpcs3_round_trip() {
        let mut bed = Bed::new();
        let id = bed.game("rpcs3", "ps3", "TEST00001", "ps3/a.iso");
        let base = "dev_hdd0/home/00000001/savedata";
        let mine = [
            format!("{base}/TEST00001-AUTO/PARAM.SFO"),
            format!("{base}/TEST00001-SLOT1/DATA.BIN"),
        ];
        let at: Vec<String> = mine.iter().map(|p| format!(".config/rpcs3/{p}")).collect();
        for p in &at {
            bed.put(p, &body(p.len() as u32, 40_000));
        }
        bed.put(
            &format!(".config/rpcs3/{base}/TEST00002-AUTO/DATA.BIN"),
            b"no",
        );
        let pairs: Vec<_> = mine.iter().zip(&at).map(|(a, b)| (&**a, &**b)).collect();
        round_trip(&bed, &id, ".config/rpcs3", &pairs, false);
    }

    #[test]
    fn pcsx2_round_trip_with_both_kinds_of_card() {
        let mut bed = Bed::new();
        let id = bed.game("pcsx2", "ps2", "TEST-00001", "ps2/a.iso");
        let mine = [
            "sstates/TEST-00001 (4E594478).00.p2s",
            "memcards/Mcd001.ps2",
            "memcards/Folder.ps2/_pcsx2_superblock",
            "memcards/Folder.ps2/BATEST-00001/icon.sys",
        ];
        let at: Vec<String> = mine.iter().map(|p| format!(".config/PCSX2/{p}")).collect();
        for p in &at {
            bed.put(p, &body(p.len() as u32, 60_000));
        }
        bed.put(".config/PCSX2/sstates/TEST-00002 (4E594478).00.p2s", b"no");
        let pairs: Vec<_> = mine.iter().zip(&at).map(|(a, b)| (*a, &**b)).collect();
        round_trip(&bed, &id, ".config/PCSX2", &pairs, true);
    }

    /// Ids made from a game's name: the code is only in the game file.
    #[test]
    fn games_with_a_name_for_an_id_are_backed_up() {
        let mut bed = Bed::new();
        let games = bed.t.path().join("home/Games");
        let (dolphin, pcsx2) = (".local/share/dolphin-emu", ".config/PCSX2");
        let ps3 = "dev_hdd0/home/00000001/savedata/TEST00001-AUTO/DATA.BIN";
        for (emulator, system, file, folder, save) in [
            (
                "dolphin",
                "wii",
                "a.iso",
                dolphin,
                "Wii/title/00010000/52545354/data/save.bin", // RTST
            ),
            (
                "dolphin",
                "gamecube",
                "b.iso",
                dolphin,
                "GC/USA/Card A/01-GTSE.gci",
            ),
            (
                "pcsx2",
                "ps2",
                "c.iso",
                pcsx2,
                "sstates/TEST-00001 (4E594478).00.p2s",
            ),
            ("rpcs3", "ps3", "d.iso", ".config/rpcs3", ps3),
        ] {
            let id = bed.game(emulator, system, &format!("my-{system}-game"), file);
            let at = games.join(file);
            match system {
                "wii" => crate::discid::fake::iso(&at, b"RTST01", true),
                "gamecube" => crate::discid::fake::iso(&at, b"GTSE01", false),
                "ps2" => crate::ps2::fake::iso(&at, "TEST_000.01"),
                _ => crate::ps3::fake::iso(&at, "TEST00001", "Made up"),
            }
            let src = format!("{folder}/{save}");
            bed.put(&src, b"GTSE01 and the rest of a save");
            round_trip(&bed, &id, folder, &[(save, &src)], false);
        }
    }

    #[test]
    fn a_save_folder_without_a_file_is_not_backed_up() {
        let mut bed = Bed::new();
        let id = bed.game("dolphin", "wii", "RMCE01", "wii/a.iso");
        let data = ".local/share/dolphin-emu/Wii/title/00010000/524d4345/data";
        let dir = bed.t.path().join("home").join(data);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::os::unix::fs::symlink("/etc/hostname", dir.join("link")).unwrap();
        bed.played(&id, 1000);
        let mut w = bed.watcher();
        for i in 0..3 {
            w.step(1015 + i * 15);
        }
        assert!(bed.backups(&id).is_empty());
        assert_eq!(w.backups.status(&id), Default::default());
        // the next session leaves one
        bed.put(&format!("{data}/sub/save.bin"), b"1");
        bed.played(&id, 2000);
        w.step(2015);
        w.step(2030);
        assert_eq!(bed.backups(&id).len(), 1);
    }

    #[test]
    fn a_game_whose_code_cannot_be_read_is_tried_again() {
        let mut bed = Bed::new();
        let id = bed.game("dolphin", "wii", "my-game", "wii/a.iso"); // not a disc
        bed.put(
            ".local/share/dolphin-emu/StateSaves/RTST01.s01",
            b"a save state",
        );
        bed.played(&id, 1000);
        let mut w = bed.watcher();
        w.step(1015);
        w.step(1030);
        assert!(bed.backups(&id).is_empty());
        let file = bed.t.path().join("home/Games/wii/a.iso");
        crate::discid::fake::iso(&file, b"RTST01", true);
        w.step(1015 + RETRY_S);
        w.step(1030 + RETRY_S);
        assert_eq!(bed.backups(&id).len(), 1);
    }

    #[test]
    fn nothing_is_copied_until_the_emulator_is_gone_and_its_files_are_still() {
        let mut bed = Bed::new();
        let id = bed.game("dolphin", "wii", "RMCE01", "wii/a.iso");
        let state = ".local/share/dolphin-emu/StateSaves/RMCE01.s01";
        bed.put(state, b"1");
        let mut w = bed.watcher();
        // never played: nothing to do
        w.step(100);
        w.step(115);
        assert!(bed.backups(&id).is_empty());
        bed.played(&id, 1000);
        // the same emulator with another game still counts
        let p = bed.run(7, "dolphin-emu", &["dolphin-emu", "-b", "-e", "/other.iso"]);
        for i in 0..4 {
            w.step(1000 + i * 15);
        }
        assert!(bed.backups(&id).is_empty());
        std::fs::remove_dir_all(p).unwrap();
        // closed, but every look finds the file written again
        for i in 0..4 {
            // another size each time: two writes in one clock tick can share a modified time
            bed.put(state, &vec![b'x'; 10 + i]);
            w.step(1100 + i as u64 * 15);
        }
        assert!(bed.backups(&id).is_empty());
        w.step(1200);
        assert_eq!(bed.backups(&id).len(), 1);
        // no new session: not even looked at
        bed.put(state, b"touched by hand");
        w.step(1215);
        w.step(1230);
        assert_eq!(bed.backups(&id).len(), 1);
        // a new session with the change in it
        bed.played(&id, 5000);
        w.step(5015);
        w.step(5030);
        assert_eq!(bed.backups(&id).len(), 2);
    }

    #[test]
    fn an_appimage_opened_by_hand_counts_as_running() {
        let mut bed = Bed::new();
        let id = bed.game("pcsx2", "ps2", "TEST-00001", "ps2/a.iso");
        bed.put(".config/PCSX2/memcards/Mcd001.ps2", b"card");
        bed.played(&id, 1000);
        let mut w = bed.watcher();
        let p = bed.run(7, "AppRun", &["/tmp/.mount_x/AppRun"]);
        std::os::unix::fs::symlink("/tmp/.mount_x/usr/bin/pcsx2-qt", p.join("exe")).unwrap();
        w.step(1015);
        w.step(1030);
        assert!(bed.backups(&id).is_empty());
        // another AppImage does not
        std::fs::remove_file(p.join("exe")).unwrap();
        std::os::unix::fs::symlink("/tmp/.mount_x/usr/bin/krita", p.join("exe")).unwrap();
        w.step(1045);
        w.step(1060);
        assert_eq!(bed.backups(&id).len(), 1);
    }

    #[test]
    fn a_restarted_hostd_catches_up_and_does_not_copy_twice() {
        let mut bed = Bed::new();
        let id = bed.game("melonds", "nds", "kart", "nds/Kart.nds");
        bed.put("Games/nds/Kart.sav", b"one");
        bed.played(&id, 1000); // it ended while hostd was down
        for start in [2000, 3000, 4000] {
            let mut w = bed.watcher();
            w.step(start);
            w.step(start + 15);
        }
        assert_eq!(bed.backups(&id).len(), 1);
    }

    #[test]
    fn a_failure_shows_and_is_tried_again_later() {
        let mut bed = Bed::new();
        let id = bed.game("melonds", "nds", "kart", "nds/Kart.nds");
        bed.put("Games/nds/Kart.sav", b"one");
        bed.played(&id, 1000);
        let root = bed.cfg.data_dir.join("save-backups");
        std::fs::write(&root, b"a file in the way").unwrap();
        let mut w = bed.watcher();
        w.step(1015);
        w.step(1030);
        assert!(w.backups.status(&id).problem.is_some());
        std::fs::remove_file(&root).unwrap();
        w.step(1045);
        w.step(1060);
        assert!(bed.backups(&id).is_empty(), "too soon");
        w.step(1030 + RETRY_S);
        w.step(1045 + RETRY_S);
        assert_eq!(w.backups.status(&id).count, 1);
        assert_eq!(w.backups.status(&id).problem, None);
    }
}
