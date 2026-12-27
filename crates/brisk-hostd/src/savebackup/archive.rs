//! One backup file: a gzipped tar with `brisk-backup.json` (the manifest) first and the saves under
//! `files/`. Plain `tar -xzf` unpacks it.

use super::store::Fail;
use crate::saves::{Kind, SaveItem};
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{File, Metadata};
use std::io::{BufReader, BufWriter, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

const MANIFEST: &str = "brisk-backup.json";
const FILES: &str = "files";
/// More than any real save has. Past it the backup is refused, never cut short.
const MAX_ENTRIES: usize = 20_000;
const MAX_DEPTH: usize = 32;
const MANIFEST_MAX: u64 = 16 << 20;

/// What tells that a file was written to: any write changes at least one of these.
#[derive(Clone, Debug, PartialEq)]
struct Stamp {
    ino: u64,
    size: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl Stamp {
    fn of(m: &Metadata) -> Stamp {
        Stamp {
            ino: m.ino(),
            size: m.len(),
            modified: (m.mtime(), m.mtime_nsec()),
            changed: (m.ctime(), m.ctime_nsec()),
        }
    }
}

/// One file or folder to back up, as it was when `scan` saw it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Entry {
    /// Path inside the backup's `files/`.
    path: String,
    at: PathBuf,
    is_dir: bool,
    stamp: Stamp,
}

/// Everything under the saves in `items`, sorted by path. Two equal scans mean nothing was written
/// in between. Symlinks are skipped with a warning. An unreadable folder is an error: a backup that
/// misses files must not pass for a whole one.
pub(super) fn scan(items: &[SaveItem]) -> Result<Vec<Entry>, Fail> {
    let mut out = vec![];
    let mut todo: Vec<(String, PathBuf, usize)> = items
        .iter()
        .map(|i| (i.path.clone(), i.at.clone(), 0))
        .collect();
    while let Some((path, at, depth)) = todo.pop() {
        let m = std::fs::symlink_metadata(&at)?;
        if !m.is_file() && !m.is_dir() {
            tracing::warn!("save backup: {path} is not a regular file; left out");
            continue;
        }
        if out.len() >= MAX_ENTRIES || depth > MAX_DEPTH {
            return Err(Fail::TooManyFiles);
        }
        if m.is_dir() {
            for e in std::fs::read_dir(&at)? {
                let e = e?;
                let name = e.file_name().into_string().map_err(|n| {
                    std::io::Error::other(format!("{path}: name {n:?} is not UTF-8"))
                })?;
                todo.push((format!("{path}/{name}"), e.path(), depth + 1));
            }
        }
        out.push(Entry {
            path,
            at,
            is_dir: m.is_dir(),
            stamp: Stamp::of(&m),
        });
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

/// Bytes of all files in `entries`, uncompressed.
pub(super) fn total_size(entries: &[Entry]) -> u64 {
    let files = entries.iter().filter(|e| !e.is_dir);
    files.map(|e| e.stamp.size).sum()
}

/// True when there is a file among `entries`. Folders alone are nothing worth a backup.
pub(super) fn any_file(entries: &[Entry]) -> bool {
    entries.iter().any(|e| !e.is_dir)
}

/// A file in a backup.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Saved {
    path: String,
    size: u64,
    sha256: String,
}

/// Where one save came from, so it can be put back.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Origin {
    path: String,
    from: PathBuf,
}

/// The game a backup belongs to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Label {
    pub(super) game: String,
    pub(super) name: String,
    pub(super) emulator: String,
}

/// `brisk-backup.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Manifest {
    v: u32,
    #[serde(flatten)]
    label: Label,
    /// Unix seconds.
    created: u64,
    /// Holds a memory card, so other games' saves too.
    pub(super) shared: bool,
    saves: Vec<Origin>,
    files: Vec<Saved>,
}

impl Manifest {
    /// Reads every file once to hash it.
    pub(super) fn of(
        label: Label,
        created: u64,
        items: &[SaveItem],
        entries: &[Entry],
    ) -> Result<Manifest, Fail> {
        let mut files = vec![];
        for e in entries.iter().filter(|e| !e.is_dir) {
            let mut r = Hashing::new(open(e)?.0);
            std::io::copy(&mut r, &mut std::io::sink())?;
            files.push(r.saved(&e.path));
        }
        Ok(Manifest {
            v: 1,
            label,
            created,
            shared: items.iter().any(|i| i.kind == Kind::MemoryCard),
            saves: items
                .iter()
                .map(|i| Origin {
                    path: i.path.clone(),
                    from: i.at.clone(),
                })
                .collect(),
            files,
        })
    }

    /// Holds folders only. Brisk made such backups once.
    pub(super) fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// The same files with the same contents.
    pub(super) fn same_files(&self, other: &Manifest) -> bool {
        self.files == other.files
    }

    /// The manifest of the backup at `path`, without unpacking the rest.
    pub(super) fn read(path: &Path) -> Option<Manifest> {
        let f = BufReader::new(open_nofollow(path).ok()?.0);
        let mut tar = tar::Archive::new(GzDecoder::new(f));
        let first = tar.entries().ok()?.next()?.ok()?;
        (first.path().ok()?.as_ref() == Path::new(MANIFEST)).then_some(())?;
        serde_json::from_reader(first.take(MANIFEST_MAX)).ok()
    }
}

/// Read-only, and never through a symlink or into a FIFO.
fn open_nofollow(p: &Path) -> std::io::Result<(File, Metadata)> {
    let f = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(p)?;
    let m = f.metadata()?;
    if !m.is_file() {
        return Err(std::io::Error::other("not a regular file"));
    }
    Ok((f, m))
}

/// `e` opened for reading; `Changed` when it is no longer the file that was scanned.
fn open(e: &Entry) -> Result<(File, Metadata), Fail> {
    let (f, m) = open_nofollow(&e.at)?;
    if Stamp::of(&m) != e.stamp {
        return Err(Fail::Changed);
    }
    Ok((f, m))
}

/// Hashes and counts what is read through it.
struct Hashing<R> {
    inner: R,
    hash: Sha256,
    size: u64,
}

impl<R: Read> Hashing<R> {
    fn new(inner: R) -> Self {
        Hashing {
            inner,
            hash: Sha256::new(),
            size: 0,
        }
    }

    fn saved(self, path: &str) -> Saved {
        let sum = self.hash.finalize();
        Saved {
            path: path.to_string(),
            size: self.size,
            sha256: sum.iter().map(|b| format!("{b:02x}")).collect(),
        }
    }
}

impl<R: Read> Read for Hashing<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.hash.update(&buf[..n]);
        self.size += n as u64;
        Ok(n)
    }
}

/// Writes the backup to `out`. `Changed` when a file no longer matches the manifest.
pub(super) fn write(out: impl Write, m: &Manifest, entries: &[Entry]) -> Result<(), Fail> {
    let gz = GzEncoder::new(BufWriter::new(out), Compression::default());
    let mut tar = tar::Builder::new(gz);
    let json = serde_json::to_vec_pretty(m).map_err(std::io::Error::other)?;
    let mut h = tar::Header::new_gnu();
    h.set_size(json.len() as u64);
    h.set_mode(0o600);
    h.set_mtime(m.created);
    tar.append_data(&mut h, MANIFEST, json.as_slice())?;
    let mut files = m.files.iter();
    for e in entries {
        let to = format!("{FILES}/{}", e.path);
        let mut h = tar::Header::new_gnu();
        if e.is_dir {
            h.set_metadata(&std::fs::symlink_metadata(&e.at)?);
            tar.append_data(&mut h, to, std::io::empty())?;
            continue;
        }
        let (f, meta) = open(e)?;
        h.set_metadata(&meta);
        // `take`: a file that grows meanwhile must not run past the size in its header.
        let mut r = Hashing::new(f.take(e.stamp.size));
        tar.append_data(&mut h, to, &mut r)?;
        if files.next() != Some(&r.saved(&e.path)) {
            return Err(Fail::Changed);
        }
    }
    tar.into_inner()?.finish()?.flush()?;
    Ok(())
}

/// Reads a whole backup back and compares every file in it with the manifest `want`.
pub(super) fn verify(backup: impl Read, want: &Manifest) -> Result<(), Fail> {
    let bad = |why: &str| Fail::Io(std::io::Error::other(format!("reads back wrong: {why}")));
    let mut tar = tar::Archive::new(GzDecoder::new(BufReader::new(backup)));
    let mut entries = tar.entries()?;
    let first = entries.next().ok_or_else(|| bad("empty"))??;
    let got: Manifest =
        serde_json::from_reader(first).map_err(|e| bad(&format!("manifest: {e}")))?;
    if got != *want {
        return Err(bad("another manifest"));
    }
    let mut files = want.files.iter();
    for e in entries {
        let mut e = e?;
        if e.header().entry_type().is_dir() {
            continue;
        }
        let path = e.path()?.to_string_lossy().into_owned();
        let mut r = Hashing::new(&mut e);
        std::io::copy(&mut r, &mut std::io::sink())?;
        let name = path.strip_prefix("files/").unwrap_or(&path);
        if files.next() != Some(&r.saved(name)) {
            return Err(bad(&path));
        }
    }
    if files.next().is_some() {
        return Err(bad("files are missing"));
    }
    // To the end, so gzip's own checksum is checked too.
    std::io::copy(&mut tar.into_inner(), &mut std::io::sink())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(dir: &Path, name: &str, body: &[u8]) -> SaveItem {
        let at = dir.join(name);
        std::fs::write(&at, body).unwrap();
        SaveItem {
            kind: Kind::GameSave,
            name: name.into(),
            path: name.into(),
            at,
            size: body.len() as u64,
            modified: None,
            files: None,
            note: None,
        }
    }

    fn label() -> Label {
        Label {
            game: "emu:melonds:x".into(),
            name: "X".into(),
            emulator: "melonds".into(),
        }
    }

    fn packed(dir: &Path) -> (Manifest, Vec<Entry>, Vec<u8>) {
        let items = [file(dir, "a.sav", &[7; 5000]), file(dir, "b.ml1", b"state")];
        let entries = scan(&items).unwrap();
        let m = Manifest::of(label(), 1000, &items, &entries).unwrap();
        let mut out = vec![];
        write(&mut out, &m, &entries).unwrap();
        (m, entries, out)
    }

    #[test]
    fn a_damaged_or_cut_backup_does_not_verify() {
        let t = tempfile::tempdir().unwrap();
        let (m, _, good) = packed(t.path());
        verify(good.as_slice(), &m).unwrap();
        for cut in [0, 10, good.len() / 2, good.len() - 1] {
            assert!(verify(&good[..cut], &m).is_err(), "cut at {cut}");
        }
        for i in (10..good.len()).step_by(7) {
            let mut b = good.clone();
            b[i] ^= 0xff; // every bit: deflate leaves some of its last byte unused
            assert!(verify(b.as_slice(), &m).is_err(), "flipped byte {i}");
        }
        let mut other = m.clone();
        other.files.pop();
        assert!(verify(good.as_slice(), &other).is_err());
    }

    /// Takes `left` bytes, then the disk is full.
    struct FullDisk {
        left: usize,
    }
    impl Write for FullDisk {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            if self.left == 0 {
                return Err(std::io::Error::from_raw_os_error(libc::ENOSPC));
            }
            let n = b.len().min(self.left);
            self.left -= n;
            Ok(n)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_disk_that_fills_up_is_an_error_wherever_it_happens() {
        let t = tempfile::tempdir().unwrap();
        let (m, entries, good) = packed(t.path());
        for left in 0..good.len() {
            let r = write(FullDisk { left }, &m, &entries);
            assert!(matches!(r, Err(Fail::LowDisk)), "{left}: {r:?}");
        }
        write(FullDisk { left: good.len() }, &m, &entries).unwrap();
    }

    #[test]
    fn a_file_written_after_the_scan_is_noticed() {
        let t = tempfile::tempdir().unwrap();
        let (m, entries, _) = packed(t.path());
        std::fs::write(t.path().join("a.sav"), [8; 5000]).unwrap();
        let r = write(std::io::sink(), &m, &entries);
        assert!(matches!(r, Err(Fail::Changed)), "{r:?}");
    }

    #[test]
    fn links_are_left_out_and_too_many_files_is_refused() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("save");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(t.path().join("secret"), b"s").unwrap();
        std::os::unix::fs::symlink(t.path().join("secret"), dir.join("link")).unwrap();
        std::fs::write(dir.join("real"), b"r").unwrap();
        let item = SaveItem {
            at: dir.clone(),
            path: "save".into(),
            ..file(t.path(), "x", b"")
        };
        let got = scan(std::slice::from_ref(&item)).unwrap();
        let paths: Vec<_> = got.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(paths, ["save", "save/real"]);
        for i in 0..=MAX_ENTRIES {
            std::fs::write(dir.join(format!("f{i}")), b"").unwrap();
        }
        assert!(matches!(scan(&[item]), Err(Fail::TooManyFiles)));
    }
}
