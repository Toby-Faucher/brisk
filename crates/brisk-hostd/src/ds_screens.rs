//! `GET /api/emulators/melonds/screens`: how melonDS lays the two DS screens out in its window, so
//! the Stream page can cut each one out of the picture. Read-only.
//!
//! The settings are in the `[Instance0.Window0]` table of `melonDS.toml` (checked in its 1.1 source:
//! Config.cpp, Window.cpp, ScreenLayout.cpp). melonDS leaves out what was never changed, and every
//! default is 0 or false. It writes the file when it exits, so a change made in its View menu shows
//! up here only after that.
//! shortcut: a line scan, not a TOML parser; fine for the file melonDS writes itself.

use crate::http::{AppState, blocking};
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

/// More than any real `melonDS.toml`; the rest is not read.
const TOML_MAX: u64 = 256 * 1024;

/// melonDS's own numbers, as in its config; the page knows what they mean (`ds.ts`).
#[derive(Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Screens {
    /// Quarter turns clockwise, 0 to 3.
    rotation: u16,
    /// Between the screens, in DS pixels.
    gap: u16,
    /// 0 natural, 1 vertical, 2 horizontal, 3 hybrid.
    layout: u16,
    /// 0 even, 1 and 2 one screen larger, 3 auto, 4 and 5 one screen only.
    sizing: u16,
    /// The bottom screen comes first.
    swap: bool,
    integer_scaling: bool,
    /// 0 is 4:3; the rest are in Screen.h's `aspectRatios`.
    aspect_top: u16,
    aspect_bottom: u16,
}

fn parse(toml: &str) -> Screens {
    let mut s = Screens::default();
    let mut table = "";
    for line in toml.lines().map(str::trim) {
        if let Some(h) = line.strip_prefix('[') {
            table = h.trim_end_matches(']').trim();
            continue;
        }
        let Some((k, v)) = line
            .split_once('=')
            .filter(|_| table == "Instance0.Window0")
        else {
            continue;
        };
        let v = v.trim();
        let (n, on) = (v.parse().unwrap_or_default(), v == "true");
        match k.trim() {
            "ScreenRotation" => s.rotation = n,
            "ScreenGap" => s.gap = n,
            "ScreenLayout" => s.layout = n,
            "ScreenSizing" => s.sizing = n,
            "ScreenSwap" => s.swap = on,
            "IntegerScaling" => s.integer_scaling = on,
            "ScreenAspectTop" => s.aspect_top = n,
            "ScreenAspectBot" => s.aspect_bottom = n,
            _ => {}
        }
    }
    s
}

/// The settings in melonDS's config dir; no file or an unreadable one is melonDS's defaults.
fn read(dir: &Path) -> Screens {
    let mut toml = String::new();
    if let Ok(f) = std::fs::File::open(dir.join("melonDS.toml")) {
        let _ = f.take(TOML_MAX).read_to_string(&mut toml);
    }
    parse(&toml)
}

pub(crate) async fn get(State(s): State<Arc<AppState>>) -> Response {
    match blocking(&s, |s| read(&s.cfg.melonds_dir)).await {
        Ok(v) => axum::Json(v).into_response(),
        Err(r) => r,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_first_windows_table_only() {
        let t = "[Instance0]\nScreenGap = 9\n[Instance0.Window0]\nEnabled = true\nScreenRotation = 1\n\
                 ScreenGap = 8\nScreenLayout = 2\nScreenSizing = 0\nScreenSwap = true\n\
                 IntegerScaling = true\nScreenAspectTop = 4\nScreenAspectBot = 3\n\
                 [Instance0.Window1]\nScreenRotation = 3\n";
        let want = Screens {
            rotation: 1,
            gap: 8,
            layout: 2,
            sizing: 0,
            swap: true,
            integer_scaling: true,
            aspect_top: 4,
            aspect_bottom: 3,
        };
        assert_eq!(parse(t), want);
    }

    #[test]
    fn no_file_and_brisks_starting_config_are_the_defaults() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(read(d.path()), Screens::default());
        let toml = include_str!("../../../deploy/melonds/melonDS.toml");
        std::fs::write(d.path().join("melonDS.toml"), toml).unwrap();
        assert_eq!(read(d.path()), Screens::default());
    }
}
