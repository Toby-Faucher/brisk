//! Library art file names from the Steam client's `appcache/appinfo.vdf`, its local copy of Steam's
//! app records. It is the one source that names the logo. The file is binary and Steam rewrites it
//! while we read, so every read is bounds checked and anything odd is skipped.

use std::collections::{HashMap, HashSet};
use std::path::Path;

/// Far above any real library; a bigger file is not read.
const MAX_FILE: u64 = 256 << 20;
/// Format versions 28 and 29 (29 moved the key names into one table at the end of the file).
const V28: u32 = 0x0756_4428;
const V29: u32 = 0x0756_4429;
/// Bytes of an app entry between its size field and its data: state, time, token, hash, change
/// number, data hash.
const ENTRY_HEAD: usize = 60;
const MAX_DEPTH: usize = 16;

/// One app's English library art files, as `<hash>/<name>` or a plain name. Not checked yet.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Files {
    pub(super) cover: Option<String>,
    pub(super) hero: Option<String>,
    pub(super) logo: Option<String>,
}

/// The art files of the apps in `want`. Empty when the file is missing or not one we understand.
pub(super) fn read(path: &Path, want: &HashSet<u32>) -> HashMap<u32, Files> {
    let fits = std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE);
    let mut found = HashMap::new();
    if fits && let Ok(data) = std::fs::read(path) {
        // None means the file ended early or changed format: keep what was read up to there.
        let _ = parse(&data, want, &mut found);
    }
    found
}

struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, tail) = self.0.split_at_checked(n)?;
        self.0 = tail;
        Some(head)
    }

    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    /// A NUL-terminated string, without the NUL.
    fn cstr(&mut self) -> Option<&'a [u8]> {
        let n = self.0.iter().position(|&b| b == 0)?;
        let s = self.take(n)?;
        self.take(1)?;
        Some(s)
    }
}

/// Where a key's name is: written in place (28), or an index into the table (29).
enum Keys<'a> {
    Inline,
    Table(Vec<&'a [u8]>),
}

fn parse(data: &[u8], want: &HashSet<u32>, found: &mut HashMap<u32, Files>) -> Option<()> {
    let mut c = Cursor(data);
    let version = c.u32()?;
    c.u32()?; // universe
    let keys = match version {
        V28 => Keys::Inline,
        V29 => {
            let at = usize::try_from(c.u64()?).ok()?;
            let mut t = Cursor(data.get(at..)?);
            let count = t.u32()?;
            // Not `with_capacity(count)`: a wrong count must not ask for gigabytes.
            let mut table = Vec::new();
            for _ in 0..count {
                table.push(t.cstr()?);
            }
            Keys::Table(table)
        }
        _ => return None,
    };
    loop {
        let appid = c.u32()?;
        if appid == 0 {
            return Some(());
        }
        let size = usize::try_from(c.u32()?).ok()?;
        let entry = c.take(size)?;
        if !want.contains(&appid) {
            continue;
        }
        let mut files = Files::default();
        if let Some(body) = entry.get(ENTRY_HEAD..)
            && walk(&mut Cursor(body), &keys, &mut Vec::new(), &mut files).is_some()
        {
            found.insert(appid, files);
        }
    }
}

/// Reads one map up to its end marker, noting the art files on the way.
fn walk<'a>(
    c: &mut Cursor<'a>,
    keys: &Keys<'a>,
    path: &mut Vec<&'a [u8]>,
    files: &mut Files,
) -> Option<()> {
    loop {
        let kind = c.u8()?;
        if kind == 8 {
            return Some(());
        }
        let key = match keys {
            Keys::Inline => c.cstr()?,
            Keys::Table(t) => t.get(usize::try_from(c.u32()?).ok()?).copied()?,
        };
        match kind {
            // A nested map.
            0 => {
                if path.len() >= MAX_DEPTH {
                    return None;
                }
                path.push(key);
                walk(c, keys, path, files)?;
                path.pop();
            }
            // Text.
            1 => {
                let value = c.cstr()?;
                if key == b"english"
                    && let [
                        b"appinfo",
                        b"common",
                        b"library_assets_full",
                        asset,
                        b"image",
                    ] = path.as_slice()
                {
                    let slot = match *asset {
                        b"library_capsule" => &mut files.cover,
                        b"library_hero" => &mut files.hero,
                        b"library_logo" => &mut files.logo,
                        _ => continue,
                    };
                    *slot = std::str::from_utf8(value).ok().map(String::from);
                }
            }
            // int32, float, pointer, color.
            2 | 3 | 4 | 6 => {
                c.take(4)?;
            }
            // uint64, int64.
            7 | 10 => {
                c.take(8)?;
            }
            _ => return None,
        }
    }
}

/// A made-up `appinfo.vdf` for tests.
#[cfg(test)]
pub(super) mod fixture {
    use super::{ENTRY_HEAD, V28, V29};

    /// `apps`: (appid, [(asset, english file)]). Each entry also carries the other value types.
    pub(crate) fn appinfo(version: u32, apps: &[(u32, &[(&str, &str)])]) -> Vec<u8> {
        assert!(version == V28 || version == V29);
        let mut table: Vec<String> = vec![];
        let mut key = |out: &mut Vec<u8>, kind: u8, name: &str| {
            out.push(kind);
            if version == V29 {
                let i = table.iter().position(|k| k == name).unwrap_or_else(|| {
                    table.push(name.into());
                    table.len() - 1
                });
                out.extend((i as u32).to_le_bytes());
            } else {
                out.extend(name.as_bytes());
                out.push(0);
            }
        };
        let mut entries = vec![];
        for (appid, assets) in apps {
            let mut b = vec![0u8; ENTRY_HEAD];
            key(&mut b, 0, "appinfo");
            key(&mut b, 2, "appid");
            b.extend(appid.to_le_bytes());
            key(&mut b, 7, "token");
            b.extend(7u64.to_le_bytes());
            key(&mut b, 0, "common");
            key(&mut b, 1, "name");
            b.extend(b"Invented Game\0");
            key(&mut b, 0, "library_assets_full");
            for (asset, file) in *assets {
                key(&mut b, 0, asset);
                for (size, name) in [("image", *file), ("image2x", "big.png")] {
                    key(&mut b, 0, size);
                    key(&mut b, 1, "english");
                    b.extend(name.as_bytes());
                    b.push(0);
                    key(&mut b, 1, "french");
                    b.extend(b"autre.png\0");
                    b.push(8);
                }
                b.push(8);
            }
            b.extend([8, 8, 8, 8]);
            entries.extend(appid.to_le_bytes());
            entries.extend((b.len() as u32).to_le_bytes());
            entries.extend(b);
        }
        entries.extend(0u32.to_le_bytes());

        let mut out = version.to_le_bytes().to_vec();
        out.extend(1u32.to_le_bytes());
        if version == V29 {
            out.extend((16 + entries.len() as u64).to_le_bytes());
        }
        out.extend(entries);
        if version == V29 {
            out.extend((table.len() as u32).to_le_bytes());
            for k in table {
                out.extend(k.as_bytes());
                out.push(0);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::fixture::appinfo;
    use super::*;

    const APPS: &[(u32, &[(&str, &str)])] = &[
        (10, &[("library_capsule", "other.jpg")]),
        (
            20,
            &[
                ("library_capsule", "aa/cover.jpg"),
                ("library_hero", "bb/hero.jpg"),
                ("library_header", "cc/header.jpg"),
                ("library_logo", "dd/logo.png"),
            ],
        ),
    ];

    fn parsed(data: &[u8], want: &[u32]) -> HashMap<u32, Files> {
        let mut found = HashMap::new();
        let _ = parse(data, &want.iter().copied().collect(), &mut found);
        found
    }

    #[test]
    fn reads_the_wanted_apps_in_both_versions() {
        for v in [V28, V29] {
            let found = parsed(&appinfo(v, APPS), &[20, 30]);
            assert_eq!(found.len(), 1, "{v:x}");
            assert_eq!(
                found[&20],
                Files {
                    cover: Some("aa/cover.jpg".into()),
                    hero: Some("bb/hero.jpg".into()),
                    logo: Some("dd/logo.png".into()),
                },
                "{v:x}"
            );
        }
    }

    #[test]
    fn cut_or_damaged_files_never_panic() {
        for v in [V28, V29] {
            let data = appinfo(v, APPS);
            for n in 0..data.len() {
                parsed(&data[..n], &[10, 20]);
            }
            for i in 0..data.len() {
                let mut bad = data.clone();
                bad[i] = 0xff;
                parsed(&bad, &[10, 20]);
            }
        }
    }

    #[test]
    fn unknown_version_and_missing_file_give_nothing() {
        let mut data = appinfo(V29, APPS);
        data[0] = 0x30;
        assert!(parsed(&data, &[20]).is_empty());
        let d = tempfile::tempdir().unwrap();
        assert!(read(&d.path().join("none.vdf"), &[20].into()).is_empty());
        assert!(read(d.path(), &[20].into()).is_empty());
    }

    #[test]
    fn a_map_nested_without_end_is_refused() {
        let mut data = V28.to_le_bytes().to_vec();
        data.extend(1u32.to_le_bytes());
        let mut body = vec![0u8; ENTRY_HEAD];
        for _ in 0..100_000 {
            body.extend([0, b'a', 0]);
        }
        data.extend(20u32.to_le_bytes());
        data.extend((body.len() as u32).to_le_bytes());
        data.extend(body);
        assert!(parsed(&data, &[20]).is_empty());
    }
}
