//! What a PS3 game on disk says about itself. RPCS3 boots three shapes, and all carry a
//! `PARAM.SFO` with the title and serial (checked against RPCS3's source, Loader/PSF.cpp,
//! Emu/System.cpp and Loader/ISO.cpp):
//!
//! - a disc folder: `PS3_GAME/PARAM.SFO` and `PS3_GAME/USRDIR/EBOOT.BIN`;
//! - an installed (PKG) title, as in `dev_hdd0/game/<id>`: `PARAM.SFO` and `USRDIR/EBOOT.BIN`;
//! - a disc image: an ISO9660 volume with the disc folder's layout inside.
//!
//! shortcut: an encrypted disc image is only recognised while its `PARAM.SFO` is in the clear.
//! Not checked against a real dump.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

const SECTOR: u64 = 2048;
/// Far above any real `PARAM.SFO` (a few KB) or disc root directory.
const SFO_MAX: u64 = 64 * 1024;
pub(crate) const DIR_MAX: u64 = 1024 * 1024;
const NAME_MAX: usize = 200;

/// The fields brisk reads from a `PARAM.SFO`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Title {
    /// The serial, such as `BLUS12345`.
    pub id: String,
    pub name: String,
    /// `DG` disc game, `HG` installed game, `GD` patch or install data, and so on.
    pub category: String,
}

impl Title {
    /// True for a category that is a game by itself; patches and save data are not.
    pub fn playable(&self) -> bool {
        matches!(self.category.as_str(), "DG" | "HG" | "MN")
    }
}

/// The NUL-terminated text at the start of `b`.
fn c_text(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).into_owned()
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<usize> {
    let v = u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?);
    usize::try_from(v).ok()
}

/// Titles carry trademark signs and line breaks that only get in the way of a name.
fn tidy(name: &str) -> String {
    name.replace(['\u{2122}', '\u{ae}', '\u{a9}'], "")
        .replace(char::is_control, " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(NAME_MAX)
        .collect()
}

/// Reads `TITLE`, `TITLE_ID` and `CATEGORY`. `None` for anything that is not a `PARAM.SFO` or has
/// no usable serial.
pub(crate) fn parse_sfo(b: &[u8]) -> Option<Title> {
    if !b.starts_with(b"\0PSF") {
        return None;
    }
    let (keys, data, n) = (u32_at(b, 8)?, u32_at(b, 12)?, u32_at(b, 16)?);
    let mut t = Title {
        id: String::new(),
        name: String::new(),
        category: String::new(),
    };
    for i in 0..n.min(256) {
        let e = 20 + i * 16;
        let key = c_text(b.get(keys.checked_add(usize::from(u16_at(b, e)?))?..)?);
        let (len, off) = (u32_at(b, e + 4)?, u32_at(b, e + 12)?);
        let start = data.checked_add(off)?;
        let value = || Some(c_text(b.get(start..start.checked_add(len)?)?));
        match key.as_str() {
            "TITLE" => t.name = tidy(&value()?),
            "TITLE_ID" => t.id = value()?,
            "CATEGORY" => t.category = value()?,
            _ => {}
        }
    }
    let ok = (1..=16).contains(&t.id.len()) && t.id.bytes().all(|b| b.is_ascii_alphanumeric());
    ok.then_some(t)
}

/// The file RPCS3 starts in a game folder, if `dir` is one.
pub(crate) fn boot_file(dir: &Path) -> Option<PathBuf> {
    ["PS3_GAME/USRDIR/EBOOT.BIN", "USRDIR/EBOOT.BIN"]
        .iter()
        .map(|p| dir.join(p))
        .find(|p| p.is_file())
}

fn sfo_file(dir: &Path) -> Option<PathBuf> {
    ["PS3_GAME/PARAM.SFO", "PARAM.SFO"]
        .iter()
        .map(|p| dir.join(p))
        .find(|p| p.is_file())
}

/// A folder that is one whole game, so a scan must not look for more games inside it.
pub(crate) fn is_game_dir(dir: &Path) -> bool {
    boot_file(dir).is_some() && sfo_file(dir).is_some()
}

/// The title of the game folder `dir`.
pub(crate) fn dir_title(dir: &Path) -> Option<Title> {
    boot_file(dir)?;
    let f = crate::discid::open_regular(&sfo_file(dir)?).ok()?;
    let mut b = vec![];
    f.take(SFO_MAX).read_to_end(&mut b).ok()?;
    parse_sfo(&b)
}

fn read_at(f: &mut File, at: u64, len: u64) -> Option<Vec<u8>> {
    f.seek(SeekFrom::Start(at)).ok()?;
    let mut b = vec![];
    f.take(len).read_to_end(&mut b).ok()?;
    (u64::try_from(b.len()).ok()? == len).then_some(b)
}

/// Where a file or directory of the image starts (bytes) and how long it is.
#[derive(Clone, Copy)]
pub(crate) struct Extent {
    pub at: u64,
    pub len: u64,
}

/// The extent a directory record points to.
pub(crate) fn extent(rec: &[u8]) -> Option<Extent> {
    Some(Extent {
        at: u64::try_from(u32_at(rec, 2)?).ok()?.checked_mul(SECTOR)?,
        len: u64::try_from(u32_at(rec, 10)?).ok()?,
    })
}

fn entry(f: &mut File, dir: Extent, name: &str) -> Option<Extent> {
    if dir.len > DIR_MAX {
        return None;
    }
    lookup(&read_at(f, dir.at, dir.len)?, name)
}

/// The entry `name` in the ISO9660 directory `b`. Records never cross a sector; a zero length byte
/// means the rest of the sector is empty.
pub(crate) fn lookup(b: &[u8], name: &str) -> Option<Extent> {
    let sector = usize::try_from(SECTOR).ok()?;
    let mut at = 0;
    while at < b.len() {
        let len = usize::from(b[at]);
        if len == 0 {
            at = (at / sector + 1) * sector;
            continue;
        }
        let rec = b.get(at..at + len).filter(|r| r.len() > 33)?;
        let found = rec.get(33..33 + usize::from(rec[32]))?;
        // A file name ends with a version, `;1`.
        let found = found.split(|&c| c == b';').next().unwrap_or(found);
        if found.eq_ignore_ascii_case(name.as_bytes()) {
            return extent(rec);
        }
        at += len;
    }
    None
}

/// The title of the disc image `f`, if it is a PS3 disc.
pub(crate) fn iso_title(f: &mut File) -> Option<Title> {
    // The primary volume descriptor is sector 16; its root directory record is at byte 156.
    let pvd = read_at(f, 16 * SECTOR, SECTOR)?;
    if pvd[0] != 1 || &pvd[1..6] != b"CD001" {
        return None;
    }
    let root = extent(&pvd[156..190])?;
    let game = entry(f, root, "PS3_GAME")?;
    let sfo = entry(f, game, "PARAM.SFO").filter(|s| s.len <= SFO_MAX)?;
    parse_sfo(&read_at(f, sfo.at, sfo.len)?)
}

/// Made-up PS3 games for tests: no real game data anywhere.
#[cfg(test)]
pub(crate) mod fake {
    use std::path::Path;

    /// A `PARAM.SFO` with these string entries.
    pub fn sfo(entries: &[(&str, &str)]) -> Vec<u8> {
        let (mut keys, mut data, mut index) = (vec![], vec![], vec![]);
        for (k, v) in entries {
            index.extend(u16::try_from(keys.len()).unwrap().to_le_bytes());
            index.extend(0x0204u16.to_le_bytes());
            let len = u32::try_from(v.len() + 1).unwrap();
            index.extend(len.to_le_bytes());
            index.extend(len.to_le_bytes());
            index.extend(u32::try_from(data.len()).unwrap().to_le_bytes());
            keys.extend(k.bytes().chain([0]));
            data.extend(v.bytes().chain([0]));
        }
        let key_table = 20 + index.len();
        let mut out = b"\0PSF".to_vec();
        for n in [0x101, key_table, key_table + keys.len(), entries.len()] {
            out.extend(u32::try_from(n).unwrap().to_le_bytes());
        }
        out.extend(index);
        out.extend(keys);
        out.extend(data);
        out
    }

    pub fn game_sfo(id: &str, title: &str, category: &str) -> Vec<u8> {
        sfo(&[("CATEGORY", category), ("TITLE", title), ("TITLE_ID", id)])
    }

    fn put(path: &Path, bytes: &[u8]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    /// A disc folder at `dir`.
    pub fn disc_dir(dir: &Path, id: &str, title: &str) {
        put(&dir.join("PS3_DISC.SFB"), b".SFB");
        put(&dir.join("PS3_GAME/PARAM.SFO"), &game_sfo(id, title, "DG"));
        put(&dir.join("PS3_GAME/USRDIR/EBOOT.BIN"), b"not a program");
    }

    /// An installed title at `dir`.
    pub fn installed_dir(dir: &Path, id: &str, title: &str, category: &str) {
        put(&dir.join("PARAM.SFO"), &game_sfo(id, title, category));
        put(&dir.join("USRDIR/EBOOT.BIN"), b"not a program");
    }

    fn record(name: &[u8], lba: u32, len: u32) -> Vec<u8> {
        let size = (33 + name.len()).next_multiple_of(2);
        let mut r = vec![0u8; size];
        r[0] = u8::try_from(size).unwrap();
        r[2..6].copy_from_slice(&lba.to_le_bytes());
        r[10..14].copy_from_slice(&len.to_le_bytes());
        r[32] = u8::try_from(name.len()).unwrap();
        r[33..33 + name.len()].copy_from_slice(name);
        r
    }

    /// The smallest disc image brisk reads: the descriptor, a root with `PS3_GAME` and that
    /// folder's `PARAM.SFO`.
    pub fn iso(path: &Path, id: &str, title: &str) {
        let sfo = game_sfo(id, title, "DG");
        let mut b = vec![0u8; 20 * 2048];
        let pvd = &mut b[16 * 2048..];
        pvd[0] = 1;
        pvd[1..6].copy_from_slice(b"CD001");
        let root = record(b"\0", 17, 2048);
        pvd[156..156 + root.len()].copy_from_slice(&root);
        let mut at = 17 * 2048;
        for r in [root.clone(), record(b"PS3_GAME", 18, 2048)] {
            b[at..at + r.len()].copy_from_slice(&r);
            at += r.len();
        }
        let len = u32::try_from(sfo.len()).unwrap();
        let r = record(b"PARAM.SFO;1", 19, len);
        b[18 * 2048..18 * 2048 + r.len()].copy_from_slice(&r);
        b[19 * 2048..19 * 2048 + sfo.len()].copy_from_slice(&sfo);
        put(path, &b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sfo_gives_serial_title_and_category() {
        let b = fake::game_sfo("TEST00001", "Made\u{2122} Up\nGame\u{ae}", "DG");
        let t = parse_sfo(&b).unwrap();
        assert_eq!(
            (t.id.as_str(), t.name.as_str()),
            ("TEST00001", "Made Up Game")
        );
        assert!(t.playable());
        assert!(
            !parse_sfo(&fake::game_sfo("TEST00001", "Patch", "GD"))
                .unwrap()
                .playable()
        );
    }

    #[test]
    fn a_damaged_sfo_is_refused_not_fatal() {
        let good = fake::game_sfo("TEST00001", "Made Up", "DG");
        for cut in 0..good.len() {
            // Never a panic; a cut file may still hold every field.
            let _ = parse_sfo(&good[..cut]);
        }
        assert_eq!(parse_sfo(&good[..30]), None);
        assert_eq!(parse_sfo(b"not an sfo at all"), None);
        assert_eq!(parse_sfo(&fake::game_sfo("../x", "Bad", "DG")), None);
        let mut huge = good.clone();
        huge[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        let _ = parse_sfo(&huge);
    }

    #[test]
    fn both_folder_layouts_are_games_and_an_incomplete_one_is_not() {
        let d = tempfile::tempdir().unwrap();
        let disc = d.path().join("disc");
        fake::disc_dir(&disc, "TEST00001", "Disc");
        let inst = d.path().join("inst");
        fake::installed_dir(&inst, "TEST00002", "Installed", "HG");
        for (dir, id) in [(&disc, "TEST00001"), (&inst, "TEST00002")] {
            assert!(is_game_dir(dir));
            assert_eq!(dir_title(dir).unwrap().id, id);
        }
        std::fs::remove_file(disc.join("PS3_GAME/USRDIR/EBOOT.BIN")).unwrap();
        assert!(!is_game_dir(&disc));
        assert_eq!(dir_title(&disc), None);
        assert!(!is_game_dir(d.path()));
    }

    #[test]
    fn a_disc_image_gives_its_title_and_other_files_give_none() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("g.iso");
        fake::iso(&p, "TEST00003", "Imaged");
        let t = iso_title(&mut File::open(&p).unwrap()).unwrap();
        assert_eq!((t.id.as_str(), t.name.as_str()), ("TEST00003", "Imaged"));
        // Cut anywhere: no title, no panic.
        let b = std::fs::read(&p).unwrap();
        for cut in [
            0,
            100,
            16 * 2048,
            17 * 2048,
            18 * 2048,
            19 * 2048,
            19 * 2048 + 10,
        ] {
            std::fs::write(&p, &b[..cut]).unwrap();
            assert_eq!(iso_title(&mut File::open(&p).unwrap()), None, "{cut}");
        }
        // A directory that claims to be enormous is not read.
        let mut big = b.clone();
        big[16 * 2048 + 156 + 10..16 * 2048 + 156 + 14].copy_from_slice(&u32::MAX.to_le_bytes());
        std::fs::write(&p, &big).unwrap();
        assert_eq!(iso_title(&mut File::open(&p).unwrap()), None);
    }
}
