//! Read-only list of an emulator game's saves, from Dolphin's user directory, a melonDS game's
//! folders, RPCS3's `dev_hdd0` or PCSX2's config dir. Only names, sizes and times are read, and the
//! game code at the start of a `.gci` file; paths are relative to the user dir. `savebackup` copies
//! exactly what `find` returns.
//!
//! All but melonDS name saves after the disc's code or serial. It is read from the game file, since
//! a library id can be made from the game's name. That is a small read, but done only for a game's
//! page and after a session, never for the games list.
//!
//! Layout, checked against Dolphin's source (CommonPaths.h, State.cpp, UICommon.cpp, NandPaths.cpp,
//! MainSettings.cpp, Formats.h):
//! - save states: `StateSaves/<GameID>.sNN` (`{}.s{:02d}`, NN from 01), `<GameID>` is the 6-char disc id.
//! - Wii saves: `Wii/title/<hi:08x>/<lo:08x>/data`, lo = the first 4 chars of the disc id as hex,
//!   hi = 00010000 (Game) or 00010004 (GameWithChannel).
//! - GameCube cards: `GC/MemoryCard{A,B}.<REGION>[.<blocks>].raw`, one file for every game of the region.
//! - GameCube saves in a GCI folder (what slot A is unless changed, MainSettings.cpp `MAIN_SLOT_A`):
//!   `GC/<REGION>/Card {A,B}/*.gci`, one file per save, which starts with the disc id's first 4 chars.
//!
//! shortcut: the 10-slot count (NUM_STATES) and the region strings (USA, EUR, JPN/JAP) were not seen in
//! the source text; they are from memory. Re-check against a real user dir.
//! shortcut: `lastState.sav` (the undo state, shared by all games) is not listed.
//! shortcut: cards and GCI folders moved in `Dolphin.ini` (`MemcardAPath`, `GCIFolderAPath`) are not followed.
//! shortcut: symlinks anywhere under the user dir are skipped, even ones that point inside it.
//!
//! melonDS (checked against its 1.1 source, EmuInstance.cpp `getAssetPath`, `getSavestateName`,
//! `loadROM`; Window.cpp; Config.cpp): the game save is `<rom stem>.sav` and the state slots 1 to 8
//! are `<rom stem>.ml1` to `.ml8`, all next to the ROM. `[Instance0] SaveFilePath` and `SavestatePath`
//! in `melonDS.toml` move them to another folder. Paths are then the bare file names.
//! shortcut: states saved with "File..." (any name, `.mln` by default), the `.sav` that
//! `Savestate.RelocSRAM` writes next to a state, and the `.2`+ suffixed files of a second instance are
//! not listed.
//!
//! RPCS3 (checked against its source, cellSaveData.cpp): each save is a folder
//! `dev_hdd0/home/00000001/savedata/<name>`, and a game names its folders after its serial.
//! shortcut: saves of the first RPCS3 user only; a game that names its saves after another
//! release's serial, or keeps them outside `savedata`, is not matched; save states are not listed.
//!
//! PCSX2 (checked against 2.8.2, VMManager.cpp): save states are `sstates/<serial> (<crc>).NN.p2s`
//! and the memory cards are whole files in `memcards/`, both movable in `[Folders]`.
//! A folder memory card is a folder in `memcards/` with the same kind of name.
//! shortcut: the games inside a card are not read.

use crate::config::Config;
use crate::discid::System;
use crate::emu::Record;
use serde::Serialize;
use std::fs::Metadata;
use std::io::Read;
use std::path::{Path, PathBuf};

const MAX_WALK: usize = 2000;
const MAX_DEPTH: usize = 4;
const STATE_SLOTS: u32 = 10;
const MELON_SLOTS: u32 = 8;
/// More than any real `melonDS.toml`; the rest is not read.
const MELON_TOML_MAX: u64 = 256 * 1024;
/// The same for `PCSX2.ini`.
const PCSX2_INI_MAX: u64 = 256 * 1024;

/// The kind of save data.
#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    State,
    MemoryCard,
    NandSave,
    /// A cartridge save (melonDS `.sav`).
    GameSave,
}

/// One save file or folder an emulator holds.
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SaveItem {
    pub kind: Kind,
    pub name: String,
    /// Relative to the emulator user dir, no `..`. For PCSX2 it starts with the default folder name
    /// even when `PCSX2.ini` moved that folder.
    pub path: String,
    /// Where it is on disk. Never sent to the page.
    #[serde(skip)]
    pub at: PathBuf,
    pub size: u64,
    /// Unix seconds.
    pub modified: Option<u64>,
    /// Files inside, when it is a folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// The 6-char disc id inside an emulator game id (`emu:dolphin:RMCE01`, any case), if it has one.
pub(crate) fn disc_id(id: &crate::game::GameId) -> Option<String> {
    let (_, tail) = id.emu_parts()?;
    (tail.len() == 6 && tail.bytes().all(|b| b.is_ascii_alphanumeric()))
        .then(|| tail.to_ascii_uppercase())
}

fn secs(m: &Metadata) -> Option<u64> {
    m.modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs())
}

/// The metadata of `p` if it is a real (not symlinked) entry.
fn plain(p: &Path) -> Option<Metadata> {
    std::fs::symlink_metadata(p)
        .ok()
        .filter(|m| !m.is_symlink())
}

/// `base/parts...` if every step is a real directory.
fn dir_under(base: &Path, parts: &[&str]) -> Option<PathBuf> {
    let mut p = base.to_path_buf();
    for part in parts {
        p.push(part);
        if !plain(&p)?.is_dir() {
            return None;
        }
    }
    Some(p)
}

fn rel(parts: &[&str]) -> String {
    parts.join("/")
}

fn file_item(base: &Path, parts: &[&str], kind: Kind, note: Option<&str>) -> Option<SaveItem> {
    let at = base.join(parts.join("/"));
    let m = plain(&at)?;
    m.is_file().then(|| SaveItem {
        kind,
        name: parts[parts.len() - 1].to_string(),
        path: rel(parts),
        at,
        size: m.len(),
        modified: secs(&m),
        files: None,
        note: note.map(Into::into),
    })
}

/// A save that is a whole folder, `None` unless every step to it is a real directory.
fn dir_item(base: &Path, parts: &[&str], kind: Kind, note: Option<&str>) -> Option<SaveItem> {
    let at = dir_under(base, parts)?;
    let Tally {
        files,
        size,
        newest: modified,
    } = walk(&at);
    Some(SaveItem {
        kind,
        name: parts[parts.len() - 1].to_string(),
        path: rel(parts),
        at,
        size,
        modified,
        files: Some(files),
        note: note.map(Into::into),
    })
}

/// The UTF-8 names in `dir`, unsorted. Missing or unreadable is empty.
fn names_in(dir: &Path) -> impl Iterator<Item = String> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .take(MAX_WALK)
        .filter_map(|e| e.file_name().into_string().ok())
}

/// True when the `.gci` file at `p` belongs to the game with this code (its first 4 bytes).
fn gci_is(p: &Path, code: &[u8]) -> bool {
    let mut head = [0u8; 4];
    plain(p).is_some_and(|m| m.is_file())
        && crate::discid::open_regular(p).is_ok_and(|mut f| f.read_exact(&mut head).is_ok())
        && head.eq_ignore_ascii_case(code)
}

/// What `walk` found under a folder.
struct Tally {
    files: u32,
    size: u64,
    newest: Option<u64>,
}

/// Regular files under `dir`: count, total size, newest mtime. Bounded by entries and depth.
fn walk(dir: &Path) -> Tally {
    let (mut n, mut size, mut newest) = (0u32, 0u64, None);
    let mut seen = 0;
    let mut todo = vec![(dir.to_path_buf(), 0)];
    while let Some((d, depth)) = todo.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            seen += 1;
            if seen > MAX_WALK {
                return Tally {
                    files: n,
                    size,
                    newest,
                };
            }
            let Some(m) = plain(&e.path()) else { continue };
            if m.is_file() {
                n += 1;
                size += m.len();
                newest = newest.max(secs(&m));
            } else if m.is_dir() && depth < MAX_DEPTH {
                todo.push((e.path(), depth + 1));
            }
        }
    }
    Tally {
        files: n,
        size,
        newest,
    }
}

/// Cards whose name says they belong to the game's region (all cards when the region is unknown).
fn region_tags(disc: &str) -> &'static [&'static str] {
    match disc.as_bytes().get(3) {
        Some(b'E') => &["USA"],
        Some(b'J') => &["JPN", "JAP"],
        Some(b'P') => &["EUR"],
        _ => &[],
    }
}

/// The saves of one game; `None` when the user dir does not exist. Newest first.
pub fn list(user: &Path, disc: &str, system: &str) -> Option<Vec<SaveItem>> {
    plain(user).or_else(|| std::fs::metadata(user).ok())?;
    let mut out = vec![];
    if disc.len() != 6 || !disc.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Some(out);
    }
    if dir_under(user, &["StateSaves"]).is_some() {
        for n in 1..=STATE_SLOTS {
            let name = format!("{disc}.s{n:02}");
            out.extend(file_item(user, &["StateSaves", &name], Kind::State, None));
        }
    }
    if system == "wii" {
        let lo: String = disc.bytes().take(4).map(|b| format!("{b:02x}")).collect();
        for hi in ["00010000", "00010004"] {
            let parts = ["Wii", "title", hi, &lo, "data"];
            out.extend(
                dir_item(user, &parts, Kind::NandSave, None).map(|i| SaveItem {
                    name: "Wii save data".into(),
                    ..i
                }),
            );
        }
    } else if let Some(gc) = dir_under(user, &["GC"]) {
        let tags = region_tags(disc);
        let mut names: Vec<String> = names_in(&gc)
            .filter(|n| {
                n.ends_with(".raw")
                    && (n.starts_with("MemoryCardA.") || n.starts_with("MemoryCardB."))
                    && (tags.is_empty() || tags.iter().any(|t| n.split('.').nth(1) == Some(t)))
            })
            .collect();
        names.sort();
        for n in names {
            out.extend(file_item(
                user,
                &["GC", &n],
                Kind::MemoryCard,
                Some("A memory card is shared by every game of its region"),
            ));
        }
        for (region, card) in names_in(&gc).flat_map(|r| [(r.clone(), "Card A"), (r, "Card B")]) {
            let Some(dir) = dir_under(&gc, &[&region, card]) else {
                continue;
            };
            for n in names_in(&dir)
                .filter(|n| n.ends_with(".gci") && gci_is(&dir.join(n), &disc.as_bytes()[..4]))
            {
                let parts = ["GC", &region, card, &n];
                out.extend(file_item(user, &parts, Kind::GameSave, None));
            }
        }
    }
    Some(newest_first(out))
}

fn newest_first(mut v: Vec<SaveItem>) -> Vec<SaveItem> {
    v.sort_by(|a, b| b.modified.cmp(&a.modified).then(a.path.cmp(&b.path)));
    v
}

/// The most items the page is sent.
pub const MAX_ITEMS: usize = 100;

/// True for the emulators and systems whose save layout is known. Cheap: no I/O. A hand-written
/// library entry can have no system; these emulators play no other ones.
pub(crate) fn supported(r: &Record) -> bool {
    matches!(
        (r.emulator.as_str(), r.system.as_deref()),
        ("dolphin", Some("wii" | "gamecube") | None)
            | ("melonds", Some("nds") | None)
            | ("rpcs3", Some("ps3") | None)
            | ("pcsx2", Some("ps2") | None)
    )
}

/// The code and system on the disc of `r`, read from the game file. `None` when it cannot be read
/// or is not a game for this emulator.
fn code_in_file(r: &Record) -> Option<(String, System)> {
    let mut file = r.file.as_path();
    if r.emulator == "rpcs3" && file.ends_with("USRDIR/EBOOT.BIN") {
        file = file.parent()?.parent()?; // the program inside a game folder
    }
    let disc = crate::discid::identify_game_disc(file).ok()?;
    let id = disc.game_id?;
    let ok = match r.emulator.as_str() {
        "dolphin" => matches!(disc.system, System::Wii | System::GameCube),
        // Save folders are matched by how their name starts, so a short serial would match others.
        "rpcs3" => disc.system == System::PS3 && id.len() == 9,
        "pcsx2" => disc.system == System::PS2,
        _ => false,
    };
    ok.then_some((id, disc.system))
}

/// The same from the library entry, for a game file that cannot be read: a code in its id, or in
/// the alias a scan added. An id made from the game's name can look like a code and is not one.
fn code_in_ids(r: &Record) -> Option<(String, System)> {
    let system = match (r.emulator.as_str(), r.system.as_deref()) {
        ("dolphin", Some("wii")) => System::Wii,
        ("dolphin", Some("gamecube")) => System::GameCube,
        ("rpcs3", _) => System::PS3,
        ("pcsx2", _) => System::PS2,
        _ => return None,
    };
    let from_name = crate::migrate::slug(&r.name);
    let code = |id: &crate::game::GameId| {
        let (_, tail) = id.emu_parts()?;
        let b = tail.as_bytes();
        match system {
            System::PS3 => (b.len() == 9
                && b[..4].iter().all(u8::is_ascii_alphabetic)
                && b[4..].iter().all(u8::is_ascii_digit))
            .then(|| tail.to_string()),
            System::PS2 => crate::ps2::is_serial(tail).then(|| tail.to_string()),
            _ => disc_id(id).filter(|_| tail != from_name),
        }
    };
    let id = std::iter::once(&r.id).chain(&r.aliases).find_map(code)?;
    Some((id, system))
}

/// What `find` found.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Found {
    /// Newest first and not cut off; `None` when the emulator's folder does not exist.
    pub(crate) items: Option<Vec<SaveItem>>,
    /// The game's code could not be read, so saves named after it are not in `items`.
    pub(crate) code_missing: bool,
}

/// Every save of a library game. Blocking: reads the header of the game file.
pub(crate) fn find(cfg: &Config, r: &Record) -> Found {
    if r.emulator == "melonds" {
        return Found {
            items: list_melonds(&r.file, &cfg.melonds_dir),
            code_missing: false,
        };
    }
    let code = code_in_file(r).or_else(|| code_in_ids(r));
    let id = code.as_ref().map_or("", |(id, _)| id);
    let items = match r.emulator.as_str() {
        "rpcs3" => list_ps3(&cfg.rpcs3_dir, id),
        "pcsx2" => list_ps2(&cfg.pcsx2_dir, id),
        _ => {
            let wii = code.as_ref().is_some_and(|(_, s)| *s == System::Wii);
            let system = if wii { "wii" } else { "gamecube" };
            list(&cfg.dolphin_user_dir, id, system)
        }
    };
    Found {
        items,
        code_missing: code.is_none(),
    }
}

/// What the page calls the folder `find` looks in.
pub(crate) fn folder_name(emulator: &str) -> &'static str {
    match emulator {
        "melonds" => "melonDS save folder",
        "rpcs3" => "RPCS3 config folder",
        "pcsx2" => "PCSX2 config folder",
        _ => "Dolphin user folder",
    }
}

/// An absolute folder set as `key` in the `[Instance0]` table of `melonDS.toml`.
/// shortcut: a line scan, not a TOML parser. Values with escapes, relative paths, dotted keys and
/// inline tables are ignored (the ROM folder is used); fine for the file melonDS writes itself.
fn melon_dir(toml: &str, key: &str) -> Option<PathBuf> {
    let mut table = "";
    for line in toml.lines().map(str::trim) {
        if let Some(h) = line.strip_prefix('[') {
            table = h.trim_end_matches(']').trim();
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        if table != "Instance0" || k.trim() != key {
            continue;
        }
        let v = v.trim();
        let s = (v.strip_prefix('"').and_then(|v| v.strip_suffix('"')))
            .or_else(|| v.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))?;
        let p = PathBuf::from(s);
        return (!s.contains('\\') && p.is_absolute()).then_some(p);
    }
    None
}

/// The game save and save states of a melonDS game, found from its ROM path; `None` when the ROM's
/// folder does not exist. `cfg` is melonDS's config dir. Newest first.
pub fn list_melonds(rom: &Path, cfg: &Path) -> Option<Vec<SaveItem>> {
    let home = rom.parent().filter(|d| d.is_dir())?;
    // melonDS cuts the name at its last dot, as file_stem does.
    let Some(stem) = rom.file_stem().and_then(|s| s.to_str()) else {
        return Some(vec![]);
    };
    let mut toml = String::new();
    let f = cfg.join("melonDS.toml");
    if plain(&f).is_some_and(|m| m.is_file())
        && let Ok(f) = std::fs::File::open(&f)
    {
        // Not UTF-8 or unreadable: no redirects.
        let _ = f.take(MELON_TOML_MAX).read_to_string(&mut toml);
    }
    let dir = |key| melon_dir(&toml, key).unwrap_or_else(|| home.to_path_buf());
    let (saves, states) = (dir("SaveFilePath"), dir("SavestatePath"));
    let mut out: Vec<SaveItem> = file_item(&saves, &[&format!("{stem}.sav")], Kind::GameSave, None)
        .into_iter()
        .collect();
    for n in 1..=MELON_SLOTS {
        out.extend(file_item(
            &states,
            &[&format!("{stem}.ml{n}")],
            Kind::State,
            None,
        ));
    }
    Some(newest_first(out))
}

/// The save states of the PS2 game with this serial, and PCSX2's memory cards, which every PS2
/// game shares. `None` when PCSX2's config dir does not exist. Newest first.
pub fn list_ps2(cfg: &Path, serial: &str) -> Option<Vec<SaveItem>> {
    plain(cfg).or_else(|| std::fs::metadata(cfg).ok())?;
    let mut ini = String::new();
    if let Ok(f) = crate::discid::open_regular(&cfg.join("inis/PCSX2.ini")) {
        let _ = f.take(PCSX2_INI_MAX).read_to_string(&mut ini);
    }
    // A relative folder starts at the config dir.
    let folder = |key, default| {
        let set = crate::controls::ini_value(&ini, "[Folders]", key).filter(|v| !v.is_empty());
        cfg.join(set.unwrap_or(default))
    };
    // `<serial> (<crc>).<slot>.p2s`; `.p2s.backup` is the state before the last save.
    let states = folder("Savestates", "sstates");
    let mine = format!("{serial} (");
    let under = |dir: &str, i: SaveItem| SaveItem {
        path: format!("{dir}/{}", i.path),
        ..i
    };
    let mut out: Vec<SaveItem> = names_in(&states)
        .filter(|n| !serial.is_empty() && n.starts_with(&mine) && n.ends_with(".p2s"))
        .filter_map(|n| file_item(&states, &[&n], Kind::State, None))
        .map(|i| under("sstates", i))
        .collect();
    let cards = folder("MemoryCards", "memcards");
    let note = Some("Memory card, shared by every PS2 game");
    out.extend(
        names_in(&cards)
            .filter(|n| n.ends_with(".ps2"))
            .filter_map(|n| {
                file_item(&cards, &[&n], Kind::MemoryCard, note)
                    .or_else(|| dir_item(&cards, &[&n], Kind::MemoryCard, note))
            })
            .map(|i| under("memcards", i)),
    );
    Some(newest_first(out))
}

/// The save folders of the PS3 game with this serial, under RPCS3's config dir; `None` when that
/// dir does not exist. Newest first.
pub fn list_ps3(cfg: &Path, serial: &str) -> Option<Vec<SaveItem>> {
    plain(cfg).or_else(|| std::fs::metadata(cfg).ok())?;
    let parts = ["dev_hdd0", "home", "00000001", "savedata"];
    let Some(base) = dir_under(cfg, &parts) else {
        return Some(vec![]);
    };
    let out = names_in(&base)
        .filter(|n| !serial.is_empty() && n.starts_with(serial))
        .filter_map(|n| {
            let parts = [parts[0], parts[1], parts[2], parts[3], &n];
            dir_item(cfg, &parts, Kind::GameSave, None)
        })
        .collect();
    Some(newest_first(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn put(root: &Path, rel: &str, len: usize) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, vec![0u8; len]).unwrap();
    }

    #[test]
    fn ps3_saves_are_the_folders_named_after_the_serial() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        put(
            r,
            "dev_hdd0/home/00000001/savedata/TEST00001-AUTO/a.bin",
            10,
        );
        put(r, "dev_hdd0/home/00000001/savedata/TEST00001-AUTO/b.bin", 5);
        put(r, "dev_hdd0/home/00000001/savedata/TEST00002-AUTO/a.bin", 1);
        put(r, "dev_hdd0/home/00000001/savedata/TEST00001.txt", 1);
        let got = list_ps3(r, "TEST00001").unwrap();
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!((got[0].size, got[0].files), (15, Some(2)));
        assert_eq!(
            got[0].path,
            "dev_hdd0/home/00000001/savedata/TEST00001-AUTO"
        );
        assert!(list_ps3(r, "").unwrap().is_empty());
        assert_eq!(list_ps3(&r.join("nope"), "TEST00001"), None);
        let empty = tempfile::tempdir().unwrap();
        assert!(list_ps3(empty.path(), "TEST00001").unwrap().is_empty());
    }

    #[test]
    fn ps2_saves_are_the_states_named_after_the_serial_and_the_shared_cards() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        put(r, "sstates/TEST-00001 (4E594478).00.p2s", 10);
        put(r, "sstates/TEST-00001 (4E594478).resume.p2s", 11);
        put(r, "sstates/TEST-00001 (4E594478).00.p2s.backup", 1);
        put(r, "sstates/TEST-00002 (4E594478).00.p2s", 1);
        put(r, "memcards/Mcd001.ps2", 8);
        put(r, "memcards/Folder.ps2/_pcsx2_superblock", 1);
        put(r, "memcards/card.mcr", 1);
        let got = list_ps2(r, "TEST-00001").unwrap();
        let mut names: Vec<_> = got.iter().map(|i| (i.name.as_str(), i.kind)).collect();
        names.sort_by_key(|n| n.0);
        assert_eq!(
            names,
            [
                ("Folder.ps2", Kind::MemoryCard),
                ("Mcd001.ps2", Kind::MemoryCard),
                ("TEST-00001 (4E594478).00.p2s", Kind::State),
                ("TEST-00001 (4E594478).resume.p2s", Kind::State),
            ]
        );
        assert!(got.iter().any(|i| i.path == "memcards/Mcd001.ps2"));
        // No serial: the cards only.
        assert_eq!(list_ps2(r, "").unwrap().len(), 2);
        // A moved folder is followed.
        put(r, "elsewhere/TEST-00001 (4E594478).01.p2s", 2);
        put(r, "inis/PCSX2.ini", 0);
        fs::write(
            r.join("inis/PCSX2.ini"),
            "[Folders]\nSavestates = elsewhere\n",
        )
        .unwrap();
        let got = list_ps2(r, "TEST-00001").unwrap();
        let moved = got.iter().find(|i| i.name.ends_with(".01.p2s")).unwrap();
        assert!(moved.path.starts_with("sstates/"), "{moved:?}");
        assert!(moved.at.starts_with(r.join("elsewhere")), "{moved:?}");
        assert_eq!(got.len(), 3);
        assert_eq!(list_ps2(&r.join("nope"), "TEST-00001"), None);
    }

    fn rec(id: &str, system: Option<&str>, file: PathBuf, name: &str) -> Record {
        let id = crate::game::GameId::parse(id).unwrap();
        Record {
            emulator: id.emu_parts().unwrap().0.into(),
            id,
            system: system.map(Into::into),
            file,
            name: name.into(),
            added_at: None,
            source: "manual".into(),
            legacy_id: None,
            aliases: vec![],
        }
    }

    #[test]
    fn the_code_comes_from_the_game_file_of_every_emulator() {
        let t = tempfile::tempdir().unwrap();
        let p = |n: &str| t.path().join(n);
        crate::discid::fake::iso(&p("wii.iso"), b"RTST01", true);
        crate::discid::fake::iso(&p("gc.iso"), b"GTST01", false);
        crate::ps2::fake::iso(&p("ps2.iso"), "TEST_000.01");
        crate::ps3::fake::iso(&p("ps3.iso"), "TEST00001", "Made up");
        crate::ps3::fake::disc_dir(&p("disc"), "TEST00002", "Made up");
        crate::ps3::fake::installed_dir(&p("pkg"), "TEST00003", "Made up", "HG");
        for (emulator, file, want, system) in [
            ("dolphin", "wii.iso", "RTST01", System::Wii),
            ("dolphin", "gc.iso", "GTST01", System::GameCube),
            ("pcsx2", "ps2.iso", "TEST-00001", System::PS2),
            ("rpcs3", "ps3.iso", "TEST00001", System::PS3),
            ("rpcs3", "disc", "TEST00002", System::PS3),
            (
                "rpcs3",
                "disc/PS3_GAME/USRDIR/EBOOT.BIN",
                "TEST00002",
                System::PS3,
            ),
            ("rpcs3", "pkg", "TEST00003", System::PS3),
            ("rpcs3", "pkg/USRDIR/EBOOT.BIN", "TEST00003", System::PS3),
        ] {
            let r = rec(&format!("emu:{emulator}:my-game"), None, p(file), "My Game");
            assert!(supported(&r));
            assert_eq!(code_in_file(&r), Some((want.into(), system)), "{file}");
        }
        // another emulator's game, and no game at all
        std::fs::write(p("junk.iso"), b"junk").unwrap();
        for (emulator, file) in [
            ("dolphin", "ps2.iso"),
            ("pcsx2", "wii.iso"),
            ("rpcs3", "junk.iso"),
            ("dolphin", "gone.iso"),
        ] {
            let r = rec(&format!("emu:{emulator}:my-game"), None, p(file), "My Game");
            assert_eq!(code_in_file(&r), None, "{emulator} {file}");
        }
    }

    #[test]
    fn a_name_that_looks_like_a_code_is_not_one() {
        let got = |id: &str, system: &str, name: &str| {
            code_in_ids(&rec(id, Some(system), "/gone".into(), name)).map(|c| c.0)
        };
        assert_eq!(got("emu:dolphin:tetris", "wii", "Tetris"), None);
        assert_eq!(got("emu:pcsx2:gran-turismo-4", "ps2", "Any"), None);
        assert_eq!(got("emu:rpcs3:uncharted", "ps3", "Any"), None);
        let id = |s: &str| Some(s.to_string());
        assert_eq!(got("emu:dolphin:rtst01", "wii", "A game"), id("RTST01"));
        assert_eq!(got("emu:pcsx2:TEST-00001", "ps2", "Any"), id("TEST-00001"));
        assert_eq!(got("emu:rpcs3:TEST00001", "ps3", "Any"), id("TEST00001"));
    }

    fn tree() -> tempfile::TempDir {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        put(r, "StateSaves/RMCE01.s01", 10);
        put(r, "StateSaves/RMCE01.s10", 20);
        put(r, "StateSaves/RMCE01.s11", 5);
        put(r, "StateSaves/RMCE01.s01.dtm", 5);
        put(r, "StateSaves/OTHER1.s01", 5);
        // RMCE -> 52 4d 43 45
        put(r, "Wii/title/00010000/524d4345/data/a.bin", 100);
        put(r, "Wii/title/00010000/524d4345/data/sub/b.bin", 50);
        put(r, "GC/MemoryCardA.USA.raw", 1000);
        put(r, "GC/MemoryCardA.EUR.raw", 1000);
        put(r, "GC/MemoryCardB.USA.raw", 1000);
        t
    }

    #[test]
    fn disc_id_from_game_id() {
        let g = |s: &str| crate::game::GameId::parse(s).unwrap();
        assert_eq!(disc_id(&g("emu:dolphin:rmce01")).as_deref(), Some("RMCE01"));
        assert_eq!(disc_id(&g("emu:dolphin:mario-kart-wii")), None);
        assert_eq!(disc_id(&g("emu:dolphin:rmce0")), None);
    }

    #[test]
    fn lists_states_and_wii_nand_save() {
        let t = tree();
        let v = list(t.path(), "RMCE01", "wii").unwrap();
        let paths: Vec<_> = v.iter().map(|i| i.path.as_str()).collect();
        assert!(paths.contains(&"StateSaves/RMCE01.s01"));
        assert!(paths.contains(&"StateSaves/RMCE01.s10"));
        assert_eq!(v.iter().filter(|i| i.kind == Kind::State).count(), 2);
        let n = v.iter().find(|i| i.kind == Kind::NandSave).unwrap();
        assert_eq!(n.path, "Wii/title/00010000/524d4345/data");
        assert_eq!((n.files, n.size), (Some(2), 150));
        assert!(v.iter().all(|i| i.kind != Kind::MemoryCard));
        assert!(
            v.iter()
                .all(|i| !i.path.starts_with('/') && !i.path.contains(".."))
        );
    }

    #[test]
    fn gamecube_lists_the_regions_cards_with_a_note() {
        let t = tree();
        let v = list(t.path(), "GALE01", "gamecube").unwrap();
        let cards: Vec<_> = v.iter().filter(|i| i.kind == Kind::MemoryCard).collect();
        assert_eq!(cards.len(), 2);
        assert!(
            cards
                .iter()
                .all(|c| c.path.contains(".USA.") && c.note.is_some())
        );
        assert!(v.iter().all(|i| i.kind != Kind::NandSave));
    }

    #[test]
    fn gamecube_lists_this_games_files_in_the_gci_folders() {
        let t = tempfile::tempdir().unwrap();
        let gci = |rel: &str, head: &[u8]| {
            put(t.path(), rel, 0);
            fs::write(t.path().join(rel), head).unwrap();
        };
        gci("GC/USA/Card A/01-GALE-Save.gci", b"GALE01rest");
        gci("GC/USA/Card B/renamed by hand.gci", b"GALE01rest");
        gci("GC/USA/Card A/01-GZLE-Other.gci", b"GZLE01rest");
        gci("GC/USA/Card A/01-GALE-short.gci", b"GA");
        gci("GC/USA/Card A/notes.txt", b"GALE01rest");
        let v = list(t.path(), "GALE01", "gamecube").unwrap();
        let mut got: Vec<_> = v.iter().map(|i| (i.path.as_str(), i.kind)).collect();
        got.sort_by_key(|g| g.0);
        assert_eq!(
            got,
            [
                ("GC/USA/Card A/01-GALE-Save.gci", Kind::GameSave),
                ("GC/USA/Card B/renamed by hand.gci", Kind::GameSave),
            ]
        );
    }

    #[test]
    fn no_user_dir_is_none_and_no_saves_is_empty() {
        let t = tempfile::tempdir().unwrap();
        assert!(list(&t.path().join("missing"), "RMCE01", "wii").is_none());
        assert_eq!(list(t.path(), "RMCE01", "wii").unwrap(), vec![]);
    }

    #[test]
    fn newest_first() {
        let t = tree();
        let f = fs::File::options()
            .write(true)
            .open(t.path().join("StateSaves/RMCE01.s10"))
            .unwrap();
        f.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(5))
            .unwrap();
        let v = list(t.path(), "RMCE01", "wii").unwrap();
        let m: Vec<_> = v.iter().map(|i| i.modified).collect();
        assert!(m.windows(2).all(|w| w[0] >= w[1]));
        assert_eq!(v.last().unwrap().path, "StateSaves/RMCE01.s10");
    }

    #[test]
    fn hostile_entries_are_skipped() {
        let t = tree();
        let out = tempfile::tempdir().unwrap();
        put(out.path(), "secret.bin", 1);
        let r = t.path();
        // a state slot, a card and the NAND dir symlinked out; a folder in place of a state file
        fs::remove_file(r.join("StateSaves/RMCE01.s01")).unwrap();
        std::os::unix::fs::symlink(
            out.path().join("secret.bin"),
            r.join("StateSaves/RMCE01.s01"),
        )
        .unwrap();
        fs::create_dir(r.join("StateSaves/RMCE01.s02")).unwrap();
        fs::remove_dir_all(r.join("Wii/title/00010000/524d4345/data")).unwrap();
        std::os::unix::fs::symlink(out.path(), r.join("Wii/title/00010000/524d4345/data")).unwrap();
        let v = list(r, "RMCE01", "wii").unwrap();
        assert_eq!(v.len(), 1, "{v:?}");
        assert_eq!(v[0].path, "StateSaves/RMCE01.s10");
        // a symlinked StateSaves dir is not followed either
        fs::remove_dir_all(r.join("StateSaves")).unwrap();
        std::os::unix::fs::symlink(out.path(), r.join("StateSaves")).unwrap();
        assert!(list(r, "RMCE01", "wii").unwrap().is_empty());
        // a hostile disc id cannot climb out
        assert!(list(r, "../..", "wii").unwrap().is_empty());
    }

    #[test]
    fn a_huge_save_dir_is_capped() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("Wii/title/00010000/524d4345/data");
        fs::create_dir_all(&d).unwrap();
        for i in 0..(MAX_WALK + 50) {
            fs::write(d.join(format!("f{i}")), b"x").unwrap();
        }
        let v = list(t.path(), "RMCE01", "wii").unwrap();
        assert!(v[0].files.unwrap() as usize <= MAX_WALK);
    }

    /// A ROM folder holding `Game.v1.nds`, plus an empty melonDS config dir.
    fn melon() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let t = tempfile::tempdir().unwrap();
        let (rom, cfg) = (t.path().join("nds/Game.v1.nds"), t.path().join("cfg"));
        put(t.path(), "nds/Game.v1.nds", 1);
        fs::create_dir(&cfg).unwrap();
        (t, rom, cfg)
    }

    #[test]
    fn melonds_lists_the_save_and_state_slots_next_to_the_rom() {
        let (t, rom, cfg) = melon();
        for (f, len) in [
            ("Game.v1.sav", 512),
            ("Game.v1.ml1", 10),
            ("Game.v1.ml8", 20),
            ("Game.v1.ml9", 1),
            ("Game.v1.mln", 1),
            ("Game.v1.ml1.sav", 1),
            ("Other.sav", 1),
        ] {
            put(t.path(), &format!("nds/{f}"), len);
        }
        let v = list_melonds(&rom, &cfg).unwrap();
        let mut got: Vec<_> = v
            .iter()
            .map(|i| (i.kind, i.path.as_str(), i.size))
            .collect();
        got.sort_by_key(|g| g.1);
        assert_eq!(
            got,
            [
                (Kind::State, "Game.v1.ml1", 10),
                (Kind::State, "Game.v1.ml8", 20),
                (Kind::GameSave, "Game.v1.sav", 512),
            ]
        );
        assert!(v.iter().all(|i| i.name == i.path && i.modified.is_some()));
    }

    #[test]
    fn melonds_nothing_yet_is_empty_and_no_rom_folder_is_none() {
        let (t, rom, cfg) = melon();
        assert_eq!(list_melonds(&rom, &cfg).unwrap(), vec![]);
        assert!(list_melonds(&t.path().join("gone/Game.nds"), &cfg).is_none());
    }

    #[test]
    fn melonds_honors_the_save_and_state_folders_from_its_config() {
        let (t, rom, cfg) = melon();
        let (sd, st) = (t.path().join("saves"), t.path().join("states"));
        put(t.path(), "nds/Game.v1.sav", 1);
        put(t.path(), "nds/Game.v1.ml2", 1);
        put(t.path(), "saves/Game.v1.sav", 7);
        put(t.path(), "states/Game.v1.ml3", 9);
        let toml = format!(
            "[Instance1]\nSaveFilePath = \"/elsewhere\"\n\n[Instance0]\nEnableCheats = false\n\
             SaveFilePath = \"{}/\"\nSavestatePath = '{}'\n\n[Instance0.Keyboard]\nA = 1\n",
            sd.display(),
            st.display()
        );
        fs::write(cfg.join("melonDS.toml"), toml).unwrap();
        let v = list_melonds(&rom, &cfg).unwrap();
        let mut got: Vec<_> = v.iter().map(|i| (i.path.as_str(), i.size)).collect();
        got.sort();
        assert_eq!(got, [("Game.v1.ml3", 9), ("Game.v1.sav", 7)]);
    }

    #[test]
    fn melonds_config_scan_ignores_what_it_cannot_trust() {
        let d = |t: &str| melon_dir(t, "SaveFilePath");
        assert_eq!(d("[Instance0]\nSaveFilePath = \"/s\""), Some("/s".into()));
        assert_eq!(d("[Instance0]\nSaveFilePath = \"\""), None);
        assert_eq!(d("[Instance0]\nSaveFilePath = \"rel/dir\""), None);
        assert_eq!(d("[Instance0]\nSaveFilePath = \"/a\\\"b\""), None);
        assert_eq!(d("SaveFilePath = \"/root-level\""), None);
        assert_eq!(d("[Instance0.X]\nSaveFilePath = \"/s\""), None);
    }

    #[test]
    fn melonds_skips_symlinks_and_folders() {
        let (t, rom, cfg) = melon();
        let out = tempfile::tempdir().unwrap();
        put(out.path(), "secret.bin", 3);
        let r = t.path().join("nds");
        std::os::unix::fs::symlink(out.path().join("secret.bin"), r.join("Game.v1.sav")).unwrap();
        fs::create_dir(r.join("Game.v1.ml1")).unwrap();
        put(t.path(), "nds/Game.v1.ml2", 4);
        let v = list_melonds(&rom, &cfg).unwrap();
        assert_eq!(v.len(), 1, "{v:?}");
        assert_eq!(v[0].path, "Game.v1.ml2");
    }
}
