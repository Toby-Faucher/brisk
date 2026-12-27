//! Cover, hero and logo addresses of Steam games.
//!
//! Older games keep their art at fixed names on Steam's CDN. Newer ones keep each file in a folder
//! named after its hash, which has to be looked up, from two places:
//! `IStoreBrowseService/GetItems` (keyless; cover and hero, no logo), asked in the background and
//! kept in `data_dir/steam/art.json`, and the Steam client's `appinfo.vdf` (all three). Whatever
//! neither knows keeps the fixed address.

mod appinfo;

use crate::config::Config;
use crate::http::AppState;
use crate::steam::{api_get, now};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;

/// Where looked-up art lives. Nothing Steam replies can point anywhere else.
const HASHED_BASE: &str = "https://shared.steamstatic.com/store_item_assets/steam/apps";
const FIXED_BASE: &str = "https://cdn.cloudflare.steamstatic.com/steam/apps";
/// Ids per GetItems request.
const BATCH: usize = 50;
/// An answer is kept this long: art moves only when a publisher changes it.
const KEEP_S: u64 = 7 * 86_400;
/// How soon to ask again about a game Steam did not answer for.
const RETRY_S: u64 = 600;

/// The three art addresses of one Steam game.
#[derive(Debug, PartialEq)]
pub(crate) struct SteamArt {
    pub(crate) cover: String,
    pub(crate) hero: String,
    pub(crate) logo: String,
}

/// What GetItems said about one app, and when to ask again.
#[derive(Serialize, Deserialize, Default)]
struct Entry {
    due: u64,
    cover: Option<String>,
    hero: Option<String>,
}

type Saved = BTreeMap<u32, Entry>;

/// Cover and hero addresses from one GetItems reply item.
#[derive(Debug, Default)]
struct Found {
    cover: Option<String>,
    hero: Option<String>,
}

/// `<hash>/<name>.<jpg|png>` or the name alone, in plain characters only.
fn plain_file(file: &str) -> bool {
    let name = match file.split_once('/') {
        Some((hash, name)) => {
            if !(16..=64).contains(&hash.len()) || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                return false;
            }
            name
        }
        None => file,
    };
    name.rsplit_once('.').is_some_and(|(stem, ext)| {
        matches!(ext, "jpg" | "png")
            && (1..=64).contains(&stem.len())
            && stem.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    })
}

/// The one way a looked-up address is built. `stamp` is `""` or `?t=<digits>`.
fn address(appid: u32, file: &str, stamp: &str) -> Option<String> {
    plain_file(file).then(|| format!("{HASHED_BASE}/{appid}/{file}{stamp}"))
}

fn saved_path(cfg: &Config) -> PathBuf {
    cfg.data_dir.join("steam/art.json")
}

fn read_saved(cfg: &Config) -> Saved {
    std::fs::read(saved_path(cfg))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn write_saved(cfg: &Config, saved: &Saved) {
    match serde_json::to_vec(saved) {
        Ok(b) => {
            if let Err(e) = crate::fsutil::write_atomic(&saved_path(cfg), &b) {
                tracing::warn!("steam art: not saved: {e}");
            }
        }
        Err(e) => tracing::warn!("steam art: not saved: {e}"),
    }
}

/// The addresses of each id from what is on disk now; no network. Blocking.
pub(crate) fn known(cfg: &Config, ids: &[u32]) -> HashMap<u32, SteamArt> {
    let mut saved = read_saved(cfg);
    let want: HashSet<u32> = ids.iter().copied().collect();
    let mut local = appinfo::read(&cfg.steam_dir.join("appcache/appinfo.vdf"), &want);
    ids.iter()
        .map(|&id| {
            let looked_up = saved.remove(&id).unwrap_or_default();
            let files = local.remove(&id).unwrap_or_default();
            // A plain name in appinfo is the file the fixed address already serves.
            let hashed = |f: Option<String>| {
                f.filter(|f| f.contains('/'))
                    .and_then(|f| address(id, &f, ""))
            };
            let fixed = |name: &str| format!("{FIXED_BASE}/{id}/{name}");
            let art = SteamArt {
                cover: looked_up
                    .cover
                    .or_else(|| hashed(files.cover))
                    .unwrap_or_else(|| fixed("library_600x900.jpg")),
                hero: looked_up
                    .hero
                    .or_else(|| hashed(files.hero))
                    .unwrap_or_else(|| fixed("library_hero.jpg")),
                logo: hashed(files.logo).unwrap_or_else(|| fixed("logo.png")),
            };
            (id, art)
        })
        .collect()
}

/// Reads a GetItems reply. Items it cannot use are left out or left empty.
fn items(reply: &serde_json::Value) -> Option<HashMap<u32, Found>> {
    let list = reply["response"]["store_items"].as_array()?;
    Some(
        list.iter()
            .filter_map(|item| {
                let id = u32::try_from(item["appid"].as_u64()?).ok()?;
                let assets = &item["assets"];
                let stamp = assets["asset_url_format"].as_str().and_then(|f| {
                    let stamp = f.strip_prefix(&format!("steam/apps/{id}/${{FILENAME}}"))?;
                    let ok = stamp.is_empty()
                        || stamp.strip_prefix("?t=").is_some_and(|t| {
                            (1..=20).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_digit())
                        });
                    ok.then_some(stamp)
                });
                let url = |key: &str| stamp.and_then(|s| address(id, assets[key].as_str()?, s));
                Some((
                    id,
                    Found {
                        cover: url("library_capsule"),
                        hero: url("library_hero"),
                    },
                ))
            })
            .collect(),
    )
}

async fn get_items(cfg: &Config, ids: &[u32]) -> Result<HashMap<u32, Found>, String> {
    let ask = serde_json::json!({
        "ids": ids.iter().map(|id| serde_json::json!({ "appid": id })).collect::<Vec<_>>(),
        "context": { "language": "english", "country_code": "US" },
        "data_request": { "include_assets": true },
    })
    .to_string();
    let q = utf8_percent_encode(&ask, NON_ALPHANUMERIC);
    let reply = api_get(
        cfg,
        &format!("IStoreBrowseService/GetItems/v1/?input_json={q}"),
    )
    .await?;
    items(&reply).ok_or_else(|| "reply has no items".into())
}

/// Asks Steam about the ids that are due, a batch at a time, saving after each. A failed request
/// ends the round; what was saved before stays.
async fn fetch(cfg: &Config, ids: Vec<u32>) {
    let c = cfg.clone();
    let Ok(mut saved) = tokio::task::spawn_blocking(move || read_saved(&c)).await else {
        return;
    };
    let t = now();
    let mut due: Vec<u32> = ids
        .into_iter()
        .filter(|id| saved.get(id).is_none_or(|e| e.due <= t))
        .collect();
    due.sort_unstable();
    due.dedup();
    let mut left = due.as_slice();
    while !left.is_empty() {
        let (batch, rest) = left.split_at(left.len().min(BATCH));
        match get_items(cfg, batch).await {
            Ok(mut found) => {
                for &id in batch {
                    let e = saved.entry(id).or_default();
                    match found.remove(&id) {
                        // A reply without a file never removes one an earlier reply gave.
                        Some(f) => {
                            e.cover = f.cover.or(e.cover.take());
                            e.hero = f.hero.or(e.hero.take());
                            e.due = t + KEEP_S;
                        }
                        None => e.due = t + RETRY_S,
                    }
                }
                left = rest;
            }
            Err(err) => {
                tracing::warn!("steam art lookup failed: {err}");
                for &id in left {
                    saved.entry(id).or_default().due = t + RETRY_S;
                }
                left = &[];
            }
        }
        let c = cfg.clone();
        let Ok(back) = tokio::task::spawn_blocking(move || {
            write_saved(&c, &saved);
            saved
        })
        .await
        else {
            return;
        };
        saved = back;
    }
}

/// Clears the flag on drop, so a panic in the task cannot wedge it.
struct Done(Arc<AppState>);
impl Drop for Done {
    fn drop(&mut self) {
        self.0.looking_up_art.store(false, Ordering::SeqCst);
    }
}

/// Background `fetch`, at most one at a time; returns at once.
pub(crate) fn refresh(state: Arc<AppState>, ids: Vec<u32>) {
    if ids.is_empty() || state.looking_up_art.swap(true, Ordering::SeqCst) {
        return;
    }
    let done = Done(state);
    tokio::spawn(async move { fetch(&done.0.cfg, ids).await });
}

#[cfg(test)]
mod tests;
