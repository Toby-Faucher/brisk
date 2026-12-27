//! The emulators brisk can run: a static table, one row each. A second emulator is a new row
//! (and a header reader when its files carry an id). Where Dolphin and melonDS keep their config is
//! `Config::dolphin_dir` and `Config::melonds_dir`, which the controller editor takes from there.
//! shortcut: one window class per emulator and no pid match for the window; add `match_by` to a
//! row if two emulators ever share a class.

/// A system an emulator plays; `folder` is the games-folder subfolder (used by library ingest later).
pub struct System {
    pub id: &'static str,
    pub folder: &'static str,
}

/// A supported emulator: how to find it and start games with it.
pub struct Emulator {
    pub id: &'static str,
    pub name: &'static str,
    /// The command, which is also its process name.
    pub cmd: &'static str,
    /// Other names its process runs under (an AppImage's inner binary).
    pub also_comm: &'static [&'static str],
    /// Only one copy can run: a second one stops at an error box.
    pub single: bool,
    /// An input device it looks for only while a game starts, so brisk waits for it first.
    pub pad_at_boot: Option<&'static str>,
    /// Arguments before the game file, which follows as its own argv entry.
    pub args: &'static [&'static str],
    /// The X11 class of its window (sway shows Xwayland windows by class, not app_id).
    pub window_class: &'static str,
    /// Controller editor types it supports; empty = no editor.
    pub controller: &'static [&'static str],
    /// Has its own RetroAchievements client, so playing can unlock achievements. Without one,
    /// brisk still shows the RA list, as view only.
    pub ra_client: bool,
    pub systems: &'static [System],
    pub extensions: &'static [&'static str],
}

/// Every emulator brisk knows.
pub(crate) static EMULATORS: &[Emulator] = &[
    Emulator {
        id: "dolphin",
        name: "Dolphin",
        cmd: "dolphin-emu",
        also_comm: &[],
        single: false,
        pad_at_boot: None,
        // -b: no UI shell, -e: boot this file.
        args: &["-b", "-e"],
        window_class: "dolphin-emu",
        controller: &["classic", "gamecube"],
        ra_client: true,
        systems: &[
            System {
                id: "gamecube",
                folder: "GameCube",
            },
            System {
                id: "wii",
                folder: "Wii",
            },
        ],
        extensions: &[
            "iso", "rvz", "wbfs", "gcm", "ciso", "gcz", "wia", "wad", "tgc",
        ],
    },
    Emulator {
        id: "melonds",
        name: "melonDS",
        cmd: "melonDS",
        also_comm: &[],
        single: false,
        pad_at_boot: None,
        // melonDS boots a ROM given as its only argument.
        args: &[],
        // shortcut: class not checked on the real machine (Qt usually sets it from the binary name); confirm with swaymsg -t get_tree.
        window_class: "melonDS",
        controller: &["ds"],
        // Upstream melonDS 1.1 has no RetroAchievements client.
        ra_client: false,
        systems: &[System {
            id: "nds",
            folder: "NDS",
        }],
        extensions: &["nds"],
    },
    Emulator {
        id: "pcsx2",
        name: "PCSX2",
        cmd: "pcsx2-qt",
        // The official AppImage's process is its `AppRun` link to `pcsx2-qt`.
        also_comm: &["AppRun"],
        // Every game shares the two memory card files.
        single: true,
        // SDL takes a pad that appears while a game runs.
        pad_at_boot: None,
        // No window but the game's, filling the screen; PCSX2 exits when the game is closed.
        args: &["-nogui", "-fullscreen"],
        // Its Wayland app id, seen under sway.
        window_class: "pcsx2-qt",
        controller: &["ps2"],
        ra_client: true,
        systems: &[System {
            id: "ps2",
            folder: "PS2",
        }],
        extensions: &["iso", "chd", "bin"],
    },
    Emulator {
        id: "rpcs3",
        name: "RPCS3",
        cmd: "rpcs3",
        // The official AppImage runs the emulator as `AppRun.wrapped` under its launcher.
        // shortcut: from how the AppImage is built, not seen on a machine.
        also_comm: &["AppRun.wrapped"],
        single: true,
        // Its evdev driver binds pads when a game boots and never looks again for a missing one.
        // This is the streamed pad's name, the same one Dolphin's config uses.
        pad_at_boot: Some("Sunshine (libvirtualhid) X-Box Series Controller"),
        // No window but the game's; the last two are only valid with `--no-gui`. The input config
        // is `input_configs/global/brisk.yml` (`controls.rs`).
        args: &["--no-gui", "--fullscreen", "--input-config", "brisk"],
        // shortcut: from RPCS3's Qt application name; confirm with swaymsg -t get_tree.
        window_class: "rpcs3",
        controller: &["ps3"],
        ra_client: false,
        systems: &[System {
            id: "ps3",
            folder: "PS3",
        }],
        // Also a whole game folder, which has no extension (`ps3.rs`).
        extensions: &["iso"],
    },
];

/// The emulator with this id.
pub fn get(id: &str) -> Option<&'static Emulator> {
    EMULATORS.iter().find(|e| e.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dolphin_row_matches_what_launch_used_before() {
        let d = get("dolphin").unwrap();
        assert_eq!(
            (d.cmd, d.args, d.window_class),
            ("dolphin-emu", &["-b", "-e"][..], "dolphin-emu")
        );
        let m = get("melonds").unwrap();
        assert_eq!(
            (m.cmd, m.args, m.controller),
            ("melonDS", &[][..], &["ds"][..])
        );
        assert!(get("mystery").is_none());
        // a system's id is its ingest folder, and the display folder is the same name
        for e in EMULATORS {
            for s in e.systems {
                assert_eq!(s.folder.to_ascii_lowercase(), s.id);
            }
        }
        let ids: Vec<_> = EMULATORS.iter().map(|e| e.id).collect();
        assert!(ids.iter().all(|i| {
            !i.is_empty()
                && i.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        }));
    }
}
