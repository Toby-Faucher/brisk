//! What a PS2 game disc says about itself. PCSX2 names a disc by the program `SYSTEM.CNF` boots:
//! `BOOT2 = cdrom0:\SLUS_123.45;1` is serial `SLUS-12345` (PCSX2 2.8.2, `pcsx2/CDVD/CDVD.cpp`).
//! A PS2 disc carries no title, so a game is named after its file.
//!
//! Read here: plain images (`.iso`, and the raw `.bin` of a CD game) and `.chd`. PCSX2 does not
//! open a `.cue`.
//!
//! shortcut: a disc whose boot program is not named like a serial (some homebrew) is not taken.
//! Not checked against a real dump.

use crate::ps3::{DIR_MAX, Extent, extent, lookup};
use chd::map::{CompressionTypeV5, MapEntry};
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::panic::{AssertUnwindSafe, catch_unwind};

const SECTOR: usize = 2048;
/// How much of the boot program RetroAchievements hashes.
const PROGRAM_MAX: u64 = 64 << 20;
/// Bounds a `.chd` header must keep, far above any PS2 disc, so a made-up one cannot make the
/// reader allocate without limit.
const CHD_MAX_BYTES: u64 = 16 << 30;
const CHD_MAX_HUNK: u32 = 1 << 20;

struct Chd {
    file: chd::Chd<BufReader<File>>,
    hunk: Vec<u8>,
    packed: Vec<u8>,
    loaded: Option<u32>,
    /// Bytes one sector takes: 2048 for a DVD, 2448 for a CD.
    unit: u64,
}

enum Source {
    /// A plain image with `stride` bytes to a sector.
    Image {
        file: File,
        stride: u64,
    },
    Chd(Box<Chd>),
}

/// A disc image open for reading 2048-byte sectors.
struct Disc {
    src: Source,
    /// Where the 2048 bytes of data start within a sector.
    data: usize,
}

/// The program a disc boots.
struct Boot {
    /// As `SYSTEM.CNF` writes it, without `cdrom0:`.
    name: String,
    lba: u64,
    len: u64,
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn be64(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

fn read_at(f: &mut File, at: u64, len: usize) -> Option<Vec<u8>> {
    f.seek(SeekFrom::Start(at)).ok()?;
    let mut b = vec![0; len];
    f.read_exact(&mut b).ok()?;
    Some(b)
}

/// The sector size of `f`, if its header is a `.chd` brisk will read: version 5, no parent, sizes
/// within bounds.
fn chd_unit(f: &mut File) -> Option<u64> {
    let len = f.metadata().ok()?.len();
    let h = read_at(f, 0, 124)?;
    let (logical, map) = (be64(&h, 32)?, be64(&h, 40)?);
    let (hunk, unit) = (be32(&h, 56)?, be32(&h, 60)?);
    let ok = h.starts_with(b"MComprHD")
        && be32(&h, 8)? == 124
        && be32(&h, 12)? == 5
        && logical <= CHD_MAX_BYTES
        && matches!(unit, 2048 | 2448)
        && (unit..=CHD_MAX_HUNK).contains(&hunk)
        && hunk.is_multiple_of(unit)
        && h[104..124] == [0; 20]
        && map < len;
    if !ok {
        return None;
    }
    // A compressed map starts with its own length, which must fit in the file.
    if be32(&h, 16)? != 0 && u64::from(be32(&read_at(f, map, 4)?, 0)?) > len {
        return None;
    }
    Some(u64::from(unit))
}

impl Chd {
    fn open(mut f: File) -> Option<Chd> {
        let unit = chd_unit(&mut f)?;
        f.rewind().ok()?;
        let file = chd::Chd::open(BufReader::new(f), None).ok()?;
        Some(Chd {
            hunk: file.get_hunksized_buffer(),
            file,
            packed: vec![],
            loaded: None,
            unit,
        })
    }

    /// True for a hunk stored as "the same as hunk N".
    fn copy_of(&self, n: u64) -> Option<u64> {
        match self.file.map().get_entry(usize::try_from(n).ok()?)? {
            MapEntry::V5Compressed(e)
                if matches!(e.hunk_type(), Ok(CompressionTypeV5::CompressionSelf)) =>
            {
                Some(e.block_offset())
            }
            _ => None,
        }
    }

    fn load(&mut self, n: u32) -> Option<()> {
        if self.loaded == Some(n) {
            return Some(());
        }
        // `chdman` points a copy back at a hunk that is stored. Anything else is damage, and the
        // reader would follow it without end.
        if let Some(to) = self.copy_of(u64::from(n))
            && (to >= u64::from(n) || self.copy_of(to).is_some())
        {
            return None;
        }
        self.loaded = None;
        self.file
            .hunk(n)
            .ok()?
            .read_hunk_in(&mut self.packed, &mut self.hunk)
            .ok()?;
        self.loaded = Some(n);
        Some(())
    }
}

impl Disc {
    /// Opens a plain image or (`chd`) a `.chd`, finding the sector layout by the volume
    /// descriptor at sector 16.
    fn open(file: File, chd: bool) -> Option<Disc> {
        let mut d = Disc {
            src: match chd {
                true => Source::Chd(Box::new(Chd::open(file)?)),
                false => Source::Image { file, stride: 2048 },
            },
            data: 0,
        };
        // (bytes to a sector, where its data starts). A `.chd` says its sector size itself.
        let layouts: &[(u64, usize)] = match &d.src {
            Source::Image { .. } => &[(2048, 0), (2352, 24), (2352, 16)],
            Source::Chd(c) if c.unit == 2448 => &[(2448, 24), (2448, 16), (2448, 0)],
            Source::Chd(_) => &[(2048, 0)],
        };
        for &(bytes, data) in layouts {
            if let Source::Image { stride, .. } = &mut d.src {
                *stride = bytes;
            }
            d.data = data;
            if d.sector(16).is_some_and(|s| s[..6] == *b"\x01CD001") {
                return Some(d);
            }
        }
        None
    }

    fn sector(&mut self, lba: u64) -> Option<[u8; SECTOR]> {
        let mut out = [0; SECTOR];
        match &mut self.src {
            Source::Image { file, stride } => {
                let at = lba.checked_mul(*stride)?.checked_add(self.data as u64)?;
                file.seek(SeekFrom::Start(at)).ok()?;
                file.read_exact(&mut out).ok()?;
            }
            Source::Chd(c) => {
                let at = lba.checked_mul(c.unit)?;
                let size = u64::try_from(c.hunk.len()).ok()?;
                c.load(u32::try_from(at / size).ok()?)?;
                let from = usize::try_from(at % size).ok()? + self.data;
                out.copy_from_slice(c.hunk.get(from..from + SECTOR)?);
            }
        }
        Some(out)
    }

    /// The bytes of a directory.
    fn dir(&mut self, e: Extent) -> Option<Vec<u8>> {
        if e.len > DIR_MAX {
            return None;
        }
        let mut b = vec![];
        for i in 0..e.len.div_ceil(SECTOR as u64) {
            b.extend(self.sector(e.at / SECTOR as u64 + i)?);
        }
        b.truncate(usize::try_from(e.len).ok()?);
        Some(b)
    }

    /// The file at `path`, its parts split by `\`.
    fn find(&mut self, path: &str) -> Option<Extent> {
        let pvd = self.sector(16)?;
        let mut at = extent(&pvd[156..190])?;
        for part in path.split('\\').filter(|p| !p.is_empty()) {
            at = lookup(&self.dir(at)?, part)?;
        }
        Some(at)
    }

    fn boot(&mut self) -> Option<Boot> {
        let cnf = self.find("SYSTEM.CNF")?;
        let text = self.sector(cnf.at / SECTOR as u64)?;
        let len = usize::try_from(cnf.len).ok()?.min(SECTOR - 1);
        let name = boot_name(&text[..len])?.to_string();
        let program = self.find(&name)?;
        Some(Boot {
            name,
            lba: program.at / SECTOR as u64,
            len: program.len,
        })
    }
}

/// The program `SYSTEM.CNF` boots, cut as RetroAchievements cuts it (rcheevos
/// `rc_hash_find_playstation_executable`): after `cdrom0:` and any `\`, up to a space or `;`.
/// A PS1 disc says `BOOT`, not `BOOT2`.
fn boot_name(cnf: &[u8]) -> Option<&str> {
    let text = cnf.split(|&c| c == 0).next()?;
    let value = text.split(|&c| c == b'\n').find_map(|line| {
        let rest = line.strip_prefix(b"BOOT2")?.trim_ascii_start();
        Some(rest.strip_prefix(b"=")?.trim_ascii_start())
    })?;
    let mut value = value.strip_prefix(b"cdrom0:").unwrap_or(value);
    while let Some(rest) = value.strip_prefix(b"\\") {
        value = rest;
    }
    let end = value
        .iter()
        .position(|&c| c.is_ascii_whitespace() || c == b';')
        .unwrap_or(value.len());
    std::str::from_utf8(&value[..end.min(63)])
        .ok()
        .filter(|n| !n.is_empty())
}

/// PCSX2's serial for a boot program: `SLUS_123.45` is `SLUS-12345`. `None` for another shape.
fn serial(program: &str) -> Option<String> {
    let name = program.rsplit(['\\', ':']).next()?;
    let b = name.as_bytes();
    if !(11..=16).contains(&b.len()) || !matches!(b[4], b'_' | b'-') || b[8] != b'.' {
        return None;
    }
    let out: String = name
        .chars()
        .filter(|&c| c != '.')
        .map(|c| {
            if c == '_' {
                '-'
            } else {
                c.to_ascii_uppercase()
            }
        })
        .collect();
    // It becomes part of a game id, so nothing else may be in it.
    out.bytes()
        .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        .then_some(out)
}

/// True for a serial such as `SLUS-12345`, and not for a game's name such as `gran-turismo-4`.
pub(crate) fn is_serial(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 10
        && b[..4].iter().all(u8::is_ascii_alphabetic)
        && b[4] == b'-'
        && b[5..10].iter().all(u8::is_ascii_digit)
        && b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'-')
}

/// A damaged file is refused: should the CHD decoder panic on one, the scan carries on.
fn guarded<T>(read: impl FnOnce() -> Option<T>) -> Option<T> {
    catch_unwind(AssertUnwindSafe(read)).ok().flatten()
}

/// The serial of the disc image `f`, if it is a PS2 disc.
pub(crate) fn disc_serial(f: File, chd: bool) -> Option<String> {
    guarded(|| serial(&Disc::open(f, chd)?.boot()?.name))
}

/// Hands `sink` what RetroAchievements hashes of a PS2 disc: the boot program's name, then the
/// program (its first 64 MiB). `None` when the disc cannot be read through.
pub(crate) fn hashed_bytes(f: File, chd: bool, mut sink: impl FnMut(&[u8])) -> Option<()> {
    guarded(|| {
        let mut d = Disc::open(f, chd)?;
        let boot = d.boot()?;
        serial(&boot.name)?;
        sink(boot.name.as_bytes());
        let (mut lba, mut left) = (boot.lba, usize::try_from(boot.len.min(PROGRAM_MAX)).ok()?);
        while left > 0 {
            let n = left.min(SECTOR);
            sink(&d.sector(lba)?[..n]);
            (lba, left) = (lba + 1, left - n);
        }
        Some(())
    })
}

/// Made-up PS2 discs for tests: no real game data anywhere.
#[cfg(test)]
pub(crate) mod fake {
    use std::path::Path;

    fn record(name: &[u8], lba: u32, len: usize) -> Vec<u8> {
        let size = (33 + name.len()).next_multiple_of(2);
        let mut r = vec![0u8; size];
        r[0] = u8::try_from(size).unwrap();
        r[2..6].copy_from_slice(&lba.to_le_bytes());
        r[10..14].copy_from_slice(&u32::try_from(len).unwrap().to_le_bytes());
        r[32] = u8::try_from(name.len()).unwrap();
        r[33..33 + name.len()].copy_from_slice(name);
        r
    }

    /// The smallest disc brisk reads, as 2048-byte sectors: the volume descriptor, the root,
    /// `SYSTEM.CNF` with `cnf`, and `program` under the name `file`.
    pub fn image(cnf: &str, file: &str, program: &[u8]) -> Vec<u8> {
        let mut b = vec![0u8; 19 * 2048];
        b.extend_from_slice(program);
        b.resize(b.len().next_multiple_of(2048), 0);
        let root = record(b"\0", 17, 2048);
        b[16 * 2048..16 * 2048 + 6].copy_from_slice(b"\x01CD001");
        b[16 * 2048 + 156..16 * 2048 + 156 + root.len()].copy_from_slice(&root);
        let mut at = 17 * 2048;
        for r in [
            root,
            record(b"SYSTEM.CNF;1", 18, cnf.len()),
            record(format!("{file};1").as_bytes(), 19, program.len()),
        ] {
            b[at..at + r.len()].copy_from_slice(&r);
            at += r.len();
        }
        b[18 * 2048..18 * 2048 + cnf.len()].copy_from_slice(cnf.as_bytes());
        b
    }

    /// A PS2 disc booting `file`, such as `TEST_000.01`.
    pub fn disc(file: &str) -> Vec<u8> {
        let cnf = format!("BOOT2 = cdrom0:\\{file};1\r\nVER = 1.00\r\n");
        image(&cnf, file, &[0x7f; 3000])
    }

    pub fn iso(path: &Path, file: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, disc(file)).unwrap();
    }

    /// The same sectors as a CD's raw `.bin`: 2352 bytes each, the data 24 bytes in.
    pub fn raw(image: &[u8]) -> Vec<u8> {
        let sector = |data: &[u8]| {
            let mut s = vec![0u8; 2352];
            s[1..11].fill(0xff);
            s[24..24 + 2048].copy_from_slice(data);
            s
        };
        image.chunks(2048).flat_map(sector).collect()
    }

    /// An uncompressed version 5 `.chd` of `data`, `unit` bytes a sector, eight sectors a hunk.
    pub fn chd(data: &[u8], unit: usize) -> Vec<u8> {
        let hunk = unit * 8;
        let hunks = data.len().div_ceil(hunk);
        // Header, then the map, then the hunks, each at a whole number of hunks into the file.
        let first = (124 + hunks * 4).div_ceil(hunk);
        let mut b = b"MComprHD".to_vec();
        b.extend(124u32.to_be_bytes());
        b.extend(5u32.to_be_bytes());
        b.extend([0; 16]);
        for n in [data.len(), 124, 0] {
            b.extend(u64::try_from(n).unwrap().to_be_bytes());
        }
        b.extend(u32::try_from(hunk).unwrap().to_be_bytes());
        b.extend(u32::try_from(unit).unwrap().to_be_bytes());
        b.resize(124, 0);
        for i in 0..hunks {
            b.extend(u32::try_from(first + i).unwrap().to_be_bytes());
        }
        b.resize(first * hunk, 0);
        b.extend_from_slice(data);
        b.resize((first + hunks) * hunk, 0);
        b
    }

    /// A CD `.chd`: raw sectors of 2352 bytes plus 96 of subcode.
    pub fn cd_chd(image: &[u8]) -> Vec<u8> {
        let framed: Vec<u8> = raw(image)
            .chunks(2352)
            .flat_map(|s| s.iter().copied().chain([0; 96]))
            .collect();
        chd(&framed, 2448)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(bytes: &[u8], chd: bool) -> (Option<String>, Vec<u8>) {
        let mut f = tempfile::tempfile().unwrap();
        std::io::Write::write_all(&mut f, bytes).unwrap();
        let mut hashed = vec![];
        let whole = hashed_bytes(f.try_clone().unwrap(), chd, |b| hashed.extend_from_slice(b));
        if whole.is_none() {
            hashed.clear();
        }
        (disc_serial(f, chd), hashed)
    }

    #[test]
    fn every_layout_gives_the_serial_and_the_same_bytes_to_hash() {
        let image = fake::disc("TEST_000.01");
        let mut want = b"TEST_000.01".to_vec();
        want.extend([0x7f; 3000]);
        for (name, bytes, chd) in [
            ("iso", image.clone(), false),
            ("bin", fake::raw(&image), false),
            ("dvd chd", fake::chd(&image, 2048), true),
            ("cd chd", fake::cd_chd(&image), true),
        ] {
            let (serial, hashed) = read(&bytes, chd);
            assert_eq!(serial.as_deref(), Some("TEST-00001"), "{name}");
            assert_eq!(hashed, want, "{name}");
        }
    }

    #[test]
    fn serials_are_written_as_pcsx2_writes_them() {
        for (program, want) in [
            ("SLUS_123.45", Some("SLUS-12345")),
            ("scps_150.99", Some("SCPS-15099")),
            ("DIR\\SLES-500.00", Some("SLES-50000")),
            ("MAIN.ELF", None),
            ("SLUS_1234.5", None),
            ("../_123.45x", None),
        ] {
            assert_eq!(serial(program).as_deref(), want, "{program}");
        }
        assert!(is_serial("SLUS-12345") && !is_serial("made-up") && !is_serial("BLUS12345"));
        assert!(!is_serial("gran-turismo-4"));
    }

    #[test]
    fn system_cnf_is_read_as_retroachievements_reads_it() {
        for (cnf, want) in [
            ("BOOT2 = cdrom0:\\SLUS_123.45;1\r\n", Some("SLUS_123.45")),
            ("VER = 1.00\nBOOT2=cdrom0:\\\\A\\B.ELF\n", Some("A\\B.ELF")),
            // A PS1 disc.
            ("BOOT = cdrom:\\SLUS_123.45;1\r\n", None),
            ("BOOT2 =\r\n", None),
            ("", None),
        ] {
            assert_eq!(boot_name(cnf.as_bytes()), want, "{cnf:?}");
        }
    }

    #[test]
    fn a_boot_program_in_a_folder_is_found_only_if_it_is_there() {
        let image = fake::image("BOOT2 = cdrom0:\\GONE_000.01;1", "TEST_000.01", b"x");
        assert_eq!(read(&image, false).0, None);
    }

    #[test]
    fn damaged_and_hostile_files_are_refused_without_a_panic() {
        let image = fake::disc("TEST_000.01");
        for (bytes, chd) in [
            (image.clone(), false),
            (fake::chd(&image, 2048), true),
            (fake::cd_chd(&image), true),
        ] {
            for cut in (0..bytes.len()).step_by(997) {
                let _ = read(&bytes[..cut], chd);
            }
        }
        let good = fake::chd(&image, 2048);
        // Sizes a header may not claim: the reader would allocate what it says.
        for (at, value) in [(32, u64::MAX), (40, u64::MAX)] {
            let mut bad = good.clone();
            bad[at..at + 8].copy_from_slice(&value.to_be_bytes());
            assert_eq!(read(&bad, true).0, None, "{at}");
        }
        for (at, value) in [(12, 4u32), (56, u32::MAX), (56, 0), (56, 3000), (60, 1)] {
            let mut bad = good.clone();
            bad[at..at + 4].copy_from_slice(&value.to_be_bytes());
            assert_eq!(read(&bad, true).0, None, "{at}={value}");
        }
        // A compressed map longer than the file.
        let mut bad = good.clone();
        bad[16..20].copy_from_slice(b"zlib");
        bad[124..128].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(read(&bad, true).0, None);
        // Not a `.chd` at all, under that name.
        assert_eq!(read(&image, true).0, None);
    }
}
