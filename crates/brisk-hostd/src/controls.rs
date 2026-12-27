//! The Dolphin controller editor's file side (docs/plans/2026-10-28-emulator-controls-v2.md): reads and
//! rewrites one pad section of Dolphin's config for a Classic Controller on Wii Remote 1
//! (`WiimoteNew.ini`) or a GameCube controller on port 1 (`GCPadNew.ini`), fed by the Xbox-layout pad
//! the stream shows. A GameCube save also makes sure `Dolphin.ini` has `SIDevice0 = 6`. The same code
//! edits melonDS's `[Instance0.Joystick]` table in `melonDS.toml` for the DS (kind `ds`), and the
//! `Player 1 Input` block of brisk's own RPCS3 input file for PS3 (kind `ps3`, YAML; L3 and R3 stay on
//! the stick clicks). Line based, so everything it does not own survives byte for byte. Values come only from the tables below, picked
//! by an already validated pad name or a number in 0 to 50; user text never reaches a file. Written
//! whole to a 0600 temp file and renamed over the old one, with a one-time backup of each original.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::fsutil::write_atomic;

/// The known-good files; used when the machine has no file or no pad section yet.
const CLASSIC_INI: &str = include_str!("../../../deploy/dolphin/WiimoteNew.ini");
const GAMECUBE_INI: &str = include_str!("../../../deploy/dolphin/GCPadNew.ini");
const DS_TOML: &str = include_str!("../../../deploy/melonds/melonDS.toml");
const PS3_YML: &str = include_str!("../../../deploy/rpcs3/brisk.yml");
/// RPCS3's window settings, and the one that would ask "Exit Game?" when brisk closes the game
/// (`gui_settings.h`, `ib_confirm_exit`).
const RPCS3_GUI: &str = "GuiConfigs/CurrentSettings.ini";
const RPCS3_GUI_SECTION: &str = "[main_window]";
const RPCS3_CONFIRM_KEY: &str = "confirmationBoxExitGame";
/// Which pad axes that start at 0 RPCS3 reads as sticks; it takes any other such axis for a trigger.
const RPCS3_AXES: &str = "evdev_positive_axis.yml";
/// The streamed pad reports both sticks as 0 to 65535. `ABS_Z` and `ABS_RZ` are its triggers.
const RPCS3_STICK_AXES: [&str; 4] = ["ABS_X", "ABS_Y", "ABS_RX", "ABS_RY"];
const PS2_PAD: &str = include_str!("../../../deploy/pcsx2/Pad1.ini");
/// PCSX2's one settings file, with port 1's bindings in `[Pad1]`.
const PCSX2_INI: &str = "inis/PCSX2.ini";
const PCSX2_UI: &str = "[UI]";
const MAIN_INI: &str = "Dolphin.ini";
const CORE: &str = "[Core]";
const PORT_KEY: &str = "SIDevice0";
/// `SIDEVICE_GC_CONTROLLER` in Dolphin's `SIDevices` enum (verified from its source order).
const PORT_VALUE: &str = "6";

/// Which controller the editor works on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Classic,
    GameCube,
    Ds,
    Ps3,
    Ps2,
}

impl Kind {
    /// The controller type a URL names (`classic`, `gamecube`).
    pub fn parse(s: &str) -> Option<Kind> {
        match s {
            "classic" => Some(Kind::Classic),
            "gamecube" => Some(Kind::GameCube),
            "ds" => Some(Kind::Ds),
            "ps3" => Some(Kind::Ps3),
            "ps2" => Some(Kind::Ps2),
            _ => None,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Kind::Classic => "classic",
            Kind::GameCube => "gamecube",
            Kind::Ds => "ds",
            Kind::Ps3 => "ps3",
            Kind::Ps2 => "ps2",
        }
    }
    /// The registry id of the emulator whose config this is.
    pub fn emulator(self) -> &'static str {
        match self {
            Kind::Classic | Kind::GameCube => "dolphin",
            Kind::Ds => "melonds",
            Kind::Ps3 => "rpcs3",
            Kind::Ps2 => "pcsx2",
        }
    }
    fn controller(self) -> &'static str {
        match self {
            Kind::Classic => "Wii Remote 1, Classic Controller",
            Kind::GameCube => "GameCube controller, port 1",
            Kind::Ds => "Nintendo DS",
            Kind::Ps3 => "PS3 controller, player 1",
            Kind::Ps2 => "DualShock 2, port 1",
        }
    }
    fn file(self) -> &'static str {
        match self {
            Kind::Classic => "WiimoteNew.ini",
            Kind::GameCube => "GCPadNew.ini",
            Kind::Ds => "melonDS.toml",
            Kind::Ps3 => "input_configs/global/brisk.yml",
            Kind::Ps2 => PCSX2_INI,
        }
    }
    fn section(self) -> &'static str {
        match self {
            Kind::Classic => "[Wiimote1]",
            Kind::GameCube => "[GCPad1]",
            Kind::Ds => "[Instance0.Joystick]",
            // Not an ini header: its `Config:` block is what is edited.
            Kind::Ps3 => "Player 1 Input:",
            Kind::Ps2 => "[Pad1]",
        }
    }
    fn default_ini(self) -> &'static str {
        match self {
            Kind::Classic => CLASSIC_INI,
            Kind::GameCube => GAMECUBE_INI,
            Kind::Ds => DS_TOML,
            Kind::Ps3 => PS3_YML,
            Kind::Ps2 => PS2_PAD,
        }
    }
    /// The button ids of this controller type, in editor order.
    pub fn ids(self) -> &'static [&'static str] {
        match self {
            Kind::Classic => &[
                "a", "b", "x", "y", "l", "r", "zl", "zr", "minus", "plus", "home", "ls", "rs", "dp",
            ],
            Kind::GameCube => &["a", "b", "x", "y", "z", "start", "l", "r", "ms", "cs", "dp"],
            Kind::Ds => &["a", "b", "x", "y", "l", "r", "start", "select", "dp"],
            Kind::Ps3 => &[
                "cross", "circle", "square", "triangle", "l1", "r1", "l2", "r2", "start", "select",
                "ps", "ls", "rs", "dp",
            ],
            Kind::Ps2 => &[
                "cross", "circle", "square", "triangle", "l1", "r1", "l2", "r2", "start", "select",
                "ls", "rs", "dp",
            ],
        }
    }
    /// The stick ids, in the order of the dead zone values (none on a DS; PCSX2 has one dead zone
    /// for both sticks, which is left to its own settings).
    fn sticks(self) -> &'static [&'static str] {
        match self {
            Kind::Classic => &["ls", "rs"],
            Kind::GameCube => &["ms", "cs"],
            Kind::Ds | Kind::Ps2 => &[],
            Kind::Ps3 => &["ls", "rs"],
        }
    }
    /// The dead zone (percent) the emulator uses when its file names none.
    fn unset_dead_zone(self) -> u8 {
        // RPCS3's evdev handler defaults to 30 of 255.
        if self == Kind::Ps3 { 12 } else { 0 }
    }
}

fn backup_name(file: &str) -> String {
    format!("{file}.before-brisk-edit")
}

const BUTTONS: [&str; 11] = [
    "A", "B", "X", "Y", "LB", "RB", "LT", "RT", "View", "Menu", "Guide",
];
const STICKS: [&str; 2] = ["Left stick", "Right stick"];
const DPAD: [&str; 1] = ["D-pad"];

/// Pad names a control takes (the allowlist, also in the web's `ACCEPTS`).
fn accepts(id: &str) -> &'static [&'static str] {
    match id {
        "ls" | "rs" | "ms" | "cs" => &STICKS,
        "dp" => &DPAD,
        _ => &BUTTONS,
    }
}

/// Dolphin's name for a pad button (plain, without backticks).
fn button_expr(pad: &str) -> Option<&'static str> {
    Some(match pad {
        "A" => "SOUTH",
        "B" => "EAST",
        "X" => "WEST",
        "Y" => "NORTH",
        "LB" => "TL",
        "RB" => "TR",
        "LT" => "Full Axis 2+",
        "RT" => "Full Axis 5+",
        "View" => "SELECT",
        "Menu" => "START",
        "Guide" => "MODE",
        _ => return None,
    })
}

/// Up, Down, Left, Right for a stick or the d-pad hat.
fn group_exprs(pad: &str) -> Option<[&'static str; 4]> {
    Some(match pad {
        "Left stick" => ["Axis 1-", "Axis 1+", "Axis 0-", "Axis 0+"],
        "Right stick" => ["Axis 4-", "Axis 4+", "Axis 3-", "Axis 3+"],
        "D-pad" => ["Axis 7-", "Axis 7+", "Axis 6-", "Axis 6+"],
        _ => return None,
    })
}

const D: [&str; 4] = ["Up", "Down", "Left", "Right"];

/// Primary keys (the source of truth when reading) and the basic Wii Remote mirrors (write-only,
/// Classic only), in the order of `button_expr` / `group_exprs` values.
fn keys(kind: Kind, id: &str) -> (Vec<String>, Vec<String>) {
    match kind {
        Kind::Classic => classic_keys(id),
        Kind::GameCube => (gamecube_keys(id), vec![]),
        Kind::Ds => (ds_keys(id), vec![]),
        Kind::Ps3 => (ps3_keys(id), vec![]),
        Kind::Ps2 => (ps2_keys(id), vec![]),
    }
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|k| k.to_string()).collect()
}

fn group(g: &str) -> Vec<String> {
    D.map(|d| format!("{g}/{d}")).to_vec()
}

fn classic_keys(id: &str) -> (Vec<String>, Vec<String>) {
    match id {
        "a" => (s(&["Classic/Buttons/A"]), s(&["Buttons/A"])),
        "b" => (s(&["Classic/Buttons/B"]), s(&["Buttons/B"])),
        "x" => (s(&["Classic/Buttons/X"]), s(&["Buttons/1"])),
        "y" => (s(&["Classic/Buttons/Y"]), s(&["Buttons/2"])),
        "zl" => (s(&["Classic/Buttons/ZL"]), vec![]),
        "zr" => (s(&["Classic/Buttons/ZR"]), vec![]),
        "l" => (
            s(&["Classic/Triggers/L", "Classic/Triggers/L-Analog"]),
            vec![],
        ),
        "r" => (
            s(&["Classic/Triggers/R", "Classic/Triggers/R-Analog"]),
            vec![],
        ),
        "minus" => (s(&["Classic/Buttons/-"]), s(&["Buttons/-"])),
        "plus" => (s(&["Classic/Buttons/+"]), s(&["Buttons/+"])),
        "home" => (s(&["Classic/Buttons/Home"]), s(&["Buttons/Home"])),
        "ls" => (group("Classic/Left Stick"), vec![]),
        "rs" => (group("Classic/Right Stick"), vec![]),
        _ => (group("Classic/D-Pad"), group("D-Pad")),
    }
}

// shortcut: format unverified against a file written by a live Dolphin; check when Toby can save a
// GameCube mapping in Dolphin's own window. Checked against Dolphin's source (GCPadEmu.h/.cpp,
// ControlGroup.cpp): group names `Main Stick` and `C-Stick`, `Dead Zone`, the `Group/Control` key
// scheme. Not seen in source: the control names `Buttons/Start`, `Triggers/L-Analog` and the
// `D-Pad` direction names. This is the only place with GameCube key text (plus `dead_zone`).
fn gamecube_keys(id: &str) -> Vec<String> {
    match id {
        "a" => s(&["Buttons/A"]),
        "b" => s(&["Buttons/B"]),
        "x" => s(&["Buttons/X"]),
        "y" => s(&["Buttons/Y"]),
        "z" => s(&["Buttons/Z"]),
        "start" => s(&["Buttons/Start"]),
        "l" => s(&["Triggers/L", "Triggers/L-Analog"]),
        "r" => s(&["Triggers/R", "Triggers/R-Analog"]),
        "ms" => group("Main Stick"),
        "cs" => group("C-Stick"),
        _ => group("D-Pad"),
    }
}

/// melonDS's names for the DS buttons in `[Instance0.Joystick]` (`EmuInstance::buttonNames`).
fn ds_keys(id: &str) -> Vec<String> {
    match id {
        "a" => s(&["A"]),
        "b" => s(&["B"]),
        "x" => s(&["X"]),
        "y" => s(&["Y"]),
        "l" => s(&["L"]),
        "r" => s(&["R"]),
        "start" => s(&["Start"]),
        "select" => s(&["Select"]),
        _ => s(&D),
    }
}

/// melonDS joystick values, checked in its 1.1 source (`EmuInstance::joystickButtonDown`): -1 is
/// none; low 16 bits a button number, or 0x100 | hat << 4 | direction (1 up, 2 right, 4 down,
/// 8 left); 0xFFFF there means no button. An axis adds 0x10000 | axis << 24 | mode << 20 (0 plus,
/// 1 minus, 2 trigger: pressed past half). Written in decimal, as melonDS's TOML writer does.
///
/// shortcut: the SDL numbers are worked out, not seen on the real pad; check them in melonDS's input
/// dialog with the streamed pad. melonDS reads raw SDL joystick numbers. SDL's Linux evdev backend
/// numbers buttons in key code order from BTN_JOYSTICK, and axes in ABS order without the hat axes
/// (ABS_HAT0X/Y are hat 0). libvirtualhid's Xbox Series pad has BTN_SOUTH to BTN_THUMBR with filler
/// codes in the gaps, so button n is code 0x130 + n: A 0, B 1, Y 3 (NORTH), X 4 (WEST, as Dolphin's
/// live mapping shows), LB 6, RB 7, View 10, Menu 11, Guide 12. Axes: LT 2, RT 5. If SDL's HIDAPI
/// driver gets the pad instead (hidraw access), the numbers differ.
fn ds_button(pad: &str) -> Option<&'static str> {
    Some(match pad {
        "A" => "0",
        "B" => "1",
        "X" => "4",
        "Y" => "3",
        "LB" => "6",
        "RB" => "7",
        "LT" => "35782655", // 0x0221FFFF: axis 2, trigger
        "RT" => "86114303", // 0x0521FFFF: axis 5, trigger
        "View" => "10",
        "Menu" => "11",
        "Guide" => "12",
        _ => return None,
    })
}

/// RPCS3's names in a pad's `Config:` block (`pad_config.h`).
fn ps3_keys(id: &str) -> Vec<String> {
    let stick = |side: &str| D.map(|d| format!("{side} Stick {d}")).to_vec();
    match id {
        "cross" => s(&["Cross"]),
        "circle" => s(&["Circle"]),
        "square" => s(&["Square"]),
        "triangle" => s(&["Triangle"]),
        "l1" => s(&["L1"]),
        "r1" => s(&["R1"]),
        "l2" => s(&["L2"]),
        "r2" => s(&["R2"]),
        "start" => s(&["Start"]),
        "select" => s(&["Select"]),
        "ps" => s(&["PS Button"]),
        "ls" => stick("Left"),
        "rs" => stick("Right"),
        _ => s(&D),
    }
}

/// RPCS3's evdev names (`evdev_joystick_handler.h`). Its `X` and `Y` are the kernel's `BTN_X` and
/// `BTN_Y`, which on this pad are the Y and X buttons.
fn ps3_button(pad: &str) -> Option<&'static str> {
    Some(match pad {
        "A" => "A",
        "B" => "B",
        "X" => "Y",
        "Y" => "X",
        "LB" => "TL",
        "RB" => "TR",
        "LT" => "LZ+",
        "RT" => "RZ+",
        "View" => "Select",
        "Menu" => "Start",
        "Guide" => "Mode",
        _ => return None,
    })
}

/// Up, Down, Left, Right, as RPCS3's evdev handler names them.
fn ps3_group(pad: &str) -> Option<[&'static str; 4]> {
    Some(match pad {
        "Left stick" => ["LY-", "LY+", "LX-", "LX+"],
        "Right stick" => ["RY-", "RY+", "RX-", "RX+"],
        "D-pad" => ["Hat0 Y-", "Hat0 Y+", "Hat0 X-", "Hat0 X+"],
        _ => return None,
    })
}

/// PCSX2's names in `[Pad1]` (`PadDualshock2.cpp`).
fn ps2_keys(id: &str) -> Vec<String> {
    let stick = |side: &str| D.map(|d| format!("{side}{d}")).to_vec();
    match id {
        "cross" => s(&["Cross"]),
        "circle" => s(&["Circle"]),
        "square" => s(&["Square"]),
        "triangle" => s(&["Triangle"]),
        "l1" => s(&["L1"]),
        "r1" => s(&["R1"]),
        "l2" => s(&["L2"]),
        "r2" => s(&["R2"]),
        "start" => s(&["Start"]),
        "select" => s(&["Select"]),
        "ls" => stick("L"),
        "rs" => stick("R"),
        _ => s(&D),
    }
}

/// PCSX2's SDL binding names (`SDLInputSource.cpp`) for player 0.
fn ps2_button(pad: &str) -> Option<&'static str> {
    Some(match pad {
        "A" => "SDL-0/FaceSouth",
        "B" => "SDL-0/FaceEast",
        "X" => "SDL-0/FaceWest",
        "Y" => "SDL-0/FaceNorth",
        "LB" => "SDL-0/LeftShoulder",
        "RB" => "SDL-0/RightShoulder",
        "LT" => "SDL-0/+LeftTrigger",
        "RT" => "SDL-0/+RightTrigger",
        "View" => "SDL-0/Back",
        "Menu" => "SDL-0/Start",
        "Guide" => "SDL-0/Guide",
        _ => return None,
    })
}

/// Up, Down, Left, Right.
fn ps2_group(pad: &str) -> Option<[&'static str; 4]> {
    Some(match pad {
        "Left stick" => [
            "SDL-0/-LeftY",
            "SDL-0/+LeftY",
            "SDL-0/-LeftX",
            "SDL-0/+LeftX",
        ],
        "Right stick" => [
            "SDL-0/-RightY",
            "SDL-0/+RightY",
            "SDL-0/-RightX",
            "SDL-0/+RightX",
        ],
        "D-pad" => [
            "SDL-0/DPadUp",
            "SDL-0/DPadDown",
            "SDL-0/DPadLeft",
            "SDL-0/DPadRight",
        ],
        _ => return None,
    })
}

/// The plain expression for each primary and mirror key of `id` bound to `pad`.
fn exprs(kind: Kind, id: &str, pad: &str) -> Vec<&'static str> {
    if matches!(id, "ls" | "rs" | "ms" | "cs" | "dp") {
        if kind == Kind::Ds {
            // Hat 0 up, down, left, right; the DS has no sticks.
            return if pad == "D-pad" {
                vec!["257", "260", "264", "258"]
            } else {
                vec![]
            };
        }
        let group = match kind {
            Kind::Ps3 => ps3_group(pad),
            Kind::Ps2 => ps2_group(pad),
            _ => group_exprs(pad),
        };
        group.map(|r| r.to_vec()).unwrap_or_default()
    } else {
        let e = match kind {
            Kind::Ds => ds_button(pad),
            Kind::Ps3 => ps3_button(pad),
            Kind::Ps2 => ps2_button(pad),
            Kind::Classic | Kind::GameCube => button_expr(pad),
        };
        vec![e.unwrap_or_default(); keys(kind, id).0.len()]
    }
}

/// Dolphin wants backticks round a name with a space; the other files do not.
fn quote(kind: Kind, e: &str) -> String {
    if matches!(kind, Kind::Classic | Kind::GameCube) && e.contains(' ') {
        format!("`{e}`")
    } else {
        e.into()
    }
}

/// shortcut: the dead zone key names and number format are from memory of Dolphin's own files, not
/// checked against a file Dolphin wrote (format unverified against a file written by a live Dolphin;
/// check when Toby can save a mapping with a dead zone in Dolphin's own window). The setting name
/// `Dead Zone` and the stick group names are confirmed in Dolphin's source; the `12.000000` text is not.
mod dead_zone {
    use super::Kind;
    pub fn key(kind: Kind, id: &str) -> String {
        match (kind, id) {
            (Kind::Ps3, "ls") => "Left Stick Deadzone",
            (Kind::Ps3, _) => "Right Stick Deadzone",
            (Kind::Classic, "ls") => "Classic/Left Stick/Dead Zone",
            (Kind::Classic, _) => "Classic/Right Stick/Dead Zone",
            (_, "ms") => "Main Stick/Dead Zone",
            // A DS has no sticks, so no dead zone key is ever asked for.
            _ => "C-Stick/Dead Zone",
        }
        .into()
    }
    /// RPCS3 counts an evdev stick's dead zone out of 255, Dolphin in percent.
    fn full(kind: Kind) -> f64 {
        if kind == Kind::Ps3 { 255.0 } else { 100.0 }
    }
    /// Whole percent 0 to 50 from `12`, `12.0` or `12.000000`; None for anything else.
    pub fn parse(kind: Kind, v: &str) -> Option<u8> {
        let f: f64 = v.trim().parse().ok()?;
        let p = (f * 100.0 / full(kind)).round();
        (f.is_finite() && (0.0..=50.0).contains(&p)).then_some(p as u8)
    }
    pub fn format(kind: Kind, n: u8) -> String {
        if kind == Kind::Ps3 {
            format!("{}", (f64::from(n) * full(kind) / 100.0).round())
        } else {
            format!("{n}.000000")
        }
    }
}

// ---- reading and rewriting the ini text ----

/// Lines with their own endings (the last may have none).
fn split(text: &str) -> Vec<String> {
    text.split_inclusive('\n').map(String::from).collect()
}

fn body(l: &str) -> &str {
    l.trim_end_matches(['\r', '\n'])
}

/// An ini header is in brackets; anything else names a top-level YAML block.
fn is_yaml(sec: &str) -> bool {
    !sec.starts_with('[')
}

fn indent(l: &str) -> usize {
    l.len() - l.trim_start_matches(' ').len()
}

/// The `Config:` line of the top-level YAML block `sec` and the end of what is nested under it.
fn yaml_section(sec: &str, lines: &[String]) -> Option<(usize, usize)> {
    let top = lines.iter().position(|l| body(l).trim_end() == sec)?;
    // A block ends at the first line indented no further than its own.
    let end_of = |from: usize, depth: usize| {
        lines[from + 1..]
            .iter()
            .position(|l| {
                let t = body(l).trim();
                !t.is_empty() && !t.starts_with('#') && indent(body(l)) <= depth
            })
            .map_or(lines.len(), |p| from + 1 + p)
    };
    let end = end_of(top, 0);
    let h = (top + 1..end).find(|&i| body(&lines[i]).trim() == "Config:")?;
    Some((h, end_of(h, indent(body(&lines[h]))).min(end)))
}

/// (header index, end exclusive) of section `sec`: an ini section ends at the next line that starts
/// one.
fn section(sec: &str, lines: &[String]) -> Option<(usize, usize)> {
    if is_yaml(sec) {
        return yaml_section(sec, lines);
    }
    let h = lines.iter().position(|l| l.trim() == sec)?;
    let e = lines[h + 1..]
        .iter()
        .position(|l| l.trim().starts_with('['))
        .map_or(lines.len(), |p| h + 1 + p);
    Some((h, e))
}

/// The key and value of a line of section `sec`.
fn kv<'a>(sec: &str, line: &'a str) -> Option<(&'a str, &'a str)> {
    let t = line.trim();
    if t.starts_with('#') || t.starts_with(';') {
        return None;
    }
    if is_yaml(sec) {
        let (k, v) = t.split_once(':')?;
        return Some((k.trim(), v.trim().trim_matches('"')));
    }
    let (k, v) = t.split_once('=')?;
    Some((k.trim(), v))
}

/// Strips one pair of backticks, trims, collapses inner spaces. None when a backtick is left.
fn norm(v: &str) -> Option<String> {
    let v = v.trim();
    let v = match v.strip_prefix('`') {
        Some(r) => r.strip_suffix('`')?,
        None => v,
    };
    if v.contains('`') {
        return None;
    }
    Some(v.split_whitespace().collect::<Vec<_>>().join(" "))
}

#[derive(Debug, PartialEq)]
struct Read {
    bindings: Vec<Option<&'static str>>,
    custom: Vec<bool>,
    dz: Vec<u8>,
    found: bool,
}

fn read_text(kind: Kind, text: &str) -> Read {
    let lines = split(text);
    let Some((h, e)) = section(kind.section(), &lines) else {
        return read_text(kind, kind.default_ini()).not_found();
    };
    let ids = kind.ids();
    // Last duplicate wins, as an ini loader would take it.
    let vals: BTreeMap<&str, &str> = lines[h + 1..e]
        .iter()
        .filter_map(|l| kv(kind.section(), l))
        .collect();
    let mut r = Read {
        bindings: vec![None; ids.len()],
        custom: vec![true; ids.len()],
        dz: vec![0; kind.sticks().len()],
        found: true,
    };
    let mut used: Vec<&str> = vec![];
    for (i, id) in ids.iter().enumerate() {
        let got: Option<Vec<String>> = keys(kind, id)
            .0
            .iter()
            .map(|k| vals.get(k.as_str()).and_then(|v| norm(v)))
            .collect();
        let pad = got.and_then(|g| {
            accepts(id).iter().copied().find(|p| {
                let want = exprs(kind, id, p);
                want.len() == g.len() && want.iter().zip(&g).all(|(w, x)| w == x)
            })
        });
        if let Some(p) = pad.filter(|p| !used.contains(p)) {
            used.push(p);
            r.bindings[i] = Some(p);
            r.custom[i] = false;
        }
    }
    for (n, id) in kind.sticks().iter().enumerate() {
        r.dz[n] = vals
            .get(dead_zone::key(kind, id).as_str())
            .and_then(|v| dead_zone::parse(kind, v))
            .unwrap_or(kind.unset_dead_zone());
    }
    r
}

impl Read {
    fn not_found(mut self) -> Read {
        self.found = false;
        self
    }
}

enum Op {
    Set(String, String),
    Remove(String),
}

/// Adds `block` (which starts with the header of `sec`) when `text` has no such section.
fn ensure_section(sec: &str, block: &str, text: &str) -> String {
    let lines = split(text);
    if section(sec, &lines).is_some() {
        return text.into();
    }
    let eol = eol_of(&lines);
    let mut out = text.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push_str(eol);
    }
    out.push_str(&block.replace('\n', eol));
    out
}

fn eol_of(lines: &[String]) -> &'static str {
    if lines.first().is_some_and(|l| l.ends_with("\r\n")) {
        "\r\n"
    } else {
        "\n"
    }
}

/// Applies the ops inside section `sec` (which must exist). Matching lines (duplicates too) keep
/// their key text; a missing key goes after the section's last non-blank line.
fn apply(sec: &str, text: &str, ops: &[Op]) -> String {
    let mut lines = split(text);
    let eol = eol_of(&lines);
    for op in ops {
        let Some((h, e)) = section(sec, &lines) else {
            break;
        };
        let (key, val) = match op {
            Op::Set(k, v) => (k, Some(v)),
            Op::Remove(k) => (k, None),
        };
        let hits: Vec<usize> = (h + 1..e)
            .filter(|&i| kv(sec, &lines[i]).is_some_and(|(k, _)| k == key))
            .collect();
        match val {
            None => {
                for i in hits.into_iter().rev() {
                    lines.remove(i);
                }
            }
            Some(v) if !hits.is_empty() => {
                for i in hits {
                    let end = &lines[i][body(&lines[i]).len()..];
                    lines[i] = if is_yaml(sec) {
                        format!("{}{key}: {v}{end}", " ".repeat(indent(&lines[i])))
                    } else {
                        format!("{key} = {v}{end}")
                    };
                }
            }
            // First in its `Config:` block, so it cannot land inside a nested one.
            Some(v) if is_yaml(sec) => {
                if !lines[h].ends_with('\n') {
                    lines[h].push_str(eol);
                }
                let depth = lines[h + 1..e]
                    .iter()
                    .find(|l| !l.trim().is_empty())
                    .map_or(indent(&lines[h]) + 2, |l| indent(l));
                lines.insert(h + 1, format!("{}{key}: {v}{eol}", " ".repeat(depth)));
            }
            Some(v) => {
                let at = (h + 1..e)
                    .rev()
                    .find(|&i| !lines[i].trim().is_empty())
                    .map_or(h + 1, |i| i + 1);
                if !lines[at - 1].ends_with('\n') {
                    lines[at - 1].push_str(eol);
                }
                lines.insert(at, format!("{key} = {v}{eol}"));
            }
        }
    }
    lines.concat()
}

/// Set ops for one control bound to `pad` (primary keys and mirrors).
fn bind_ops(kind: Kind, id: &str, pad: &str) -> Vec<Op> {
    let (classic, mirror) = keys(kind, id);
    let ex = exprs(kind, id, pad);
    classic
        .into_iter()
        .chain(mirror)
        .enumerate()
        .map(|(i, k)| Op::Set(k, quote(kind, ex[i % ex.len()])))
        .collect()
}

// ---- the API's data ----

/// The controller settings as the API shows them.
#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub emulator: &'static str,
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub controller: &'static str,
    pub source: &'static str,
    pub rev: String,
    pub running: bool,
    pub applies_on: &'static str,
    /// GameCube only: `Dolphin.ini` has port 1 set to a standard controller.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port_ready: Option<bool>,
    pub bindings: BTreeMap<&'static str, Option<&'static str>>,
    pub dead_zone: BTreeMap<&'static str, u8>,
    pub custom: BTreeMap<&'static str, bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Put {
    rev: Option<String>,
    bindings: BTreeMap<String, Option<String>>,
    dead_zone: BTreeMap<String, i64>,
}

/// Why a controller change failed.
#[derive(Debug)]
pub enum CtlError {
    Bad(&'static str),
    /// The file changed since `rev`; carries the current state.
    Changed(Box<View>),
    Io,
}

fn rev_of(bytes: Option<&[u8]>) -> String {
    use std::hash::Hasher;
    // shortcut: DefaultHasher is only compared inside one hostd run; use a real digest if rev must
    // outlive restarts.
    bytes.map_or("none".into(), |b| {
        let mut h = std::hash::DefaultHasher::new();
        h.write(b);
        format!("{:016x}", h.finish())
    })
}

type Checked = (Put, Vec<Option<&'static str>>, Vec<u8>);

/// All checks that need no file. Returns the validated bindings and dead zones.
fn validate(kind: Kind, b: &[u8]) -> Result<Checked, CtlError> {
    let p: Put = serde_json::from_slice(b).map_err(|_| CtlError::Bad("bad request"))?;
    if p.rev.as_ref().is_some_and(|r| r.chars().count() > 32) {
        return Err(CtlError::Bad("rev too long"));
    }
    let ids = kind.ids();
    if p.bindings.len() != ids.len() || ids.iter().any(|i| !p.bindings.contains_key(*i)) {
        return Err(CtlError::Bad("bindings must list every control"));
    }
    let mut pads = vec![];
    for id in ids {
        pads.push(match &p.bindings[*id] {
            None => None,
            Some(v) => Some(
                *accepts(id)
                    .iter()
                    .find(|a| **a == v)
                    .ok_or(CtlError::Bad("that button does not fit that control"))?,
            ),
        });
    }
    let named: Vec<_> = pads.iter().flatten().collect();
    if named
        .iter()
        .enumerate()
        .any(|(i, n)| named[..i].contains(n))
    {
        return Err(CtlError::Bad("a pad button can drive only one control"));
    }
    let sticks = kind.sticks();
    let dz: Option<Vec<u8>> = sticks
        .iter()
        .map(|id| {
            p.dead_zone
                .get(*id)
                .and_then(|n| u8::try_from(*n).ok())
                .filter(|n| *n <= 50)
        })
        .collect();
    match dz {
        Some(dz) if p.dead_zone.len() == sticks.len() => Ok((p, pads, dz)),
        _ => Err(CtlError::Bad("dead zone must be 0 to 50")),
    }
}

/// Does `Dolphin.ini` text put port 1 on a standard controller?
fn port_ready(text: &str) -> bool {
    let lines = split(text);
    let Some((h, e)) = section(CORE, &lines) else {
        return false;
    };
    lines[h + 1..e]
        .iter()
        .filter_map(|l| kv(CORE, l))
        .rfind(|(k, _)| *k == PORT_KEY)
        .is_some_and(|(_, v)| v.trim() == PORT_VALUE)
}

/// The section block of the known-good file (the whole file for Dolphin's one-section files).
fn default_block(kind: Kind) -> String {
    let lines = split(kind.default_ini());
    let (mut h, e) = section(kind.section(), &lines).unwrap_or((0, 0));
    if kind == Kind::Ps3 {
        // The whole player, not only its `Config:`.
        h = lines
            .iter()
            .position(|l| body(l) == kind.section())
            .unwrap_or(h);
    }
    lines[h..e].concat()
}

/// RPCS3 reads a YAML tree, so a PS3 write goes ahead only when the player's block is the only one
/// of its name and has a `Config:` to edit, or is absent and gets added.
fn yaml_safe(text: &str) -> bool {
    let sec = Kind::Ps3.section();
    let lines = split(text);
    let named = lines
        .iter()
        .filter(|l| l.starts_with(sec.trim_end_matches(':')))
        .count();
    !text.contains(['\0', '\t'])
        && (named == 0 || (named == 1 && yaml_section(sec, &lines).is_some()))
}

/// `PCSX2.ini` text with brisk's pad on port 1, or None when port 1 already has a pad binding (the
/// owner's, or brisk's from before). PCSX2's own first layout is the keyboard.
fn ps2_pad(text: &str) -> Option<String> {
    let sec = Kind::Ps2.section();
    let lines = split(text);
    let bound = section(sec, &lines).is_some_and(|(h, e)| {
        lines[h + 1..e]
            .iter()
            .filter_map(|l| kv(sec, l))
            .any(|(_, v)| v.trim().starts_with("SDL-"))
    });
    if bound {
        return None;
    }
    let ops: Vec<Op> = PS2_PAD
        .lines()
        .filter_map(|l| kv(sec, l))
        .map(|(k, v)| Op::Set(k.into(), v.trim().into()))
        .collect();
    let text = ensure_section(sec, &format!("{sec}\n"), text);
    Some(apply(sec, &text, &ops))
}

/// `PCSX2.ini` text with the "shut down the machine?" question off, or None when it is off already.
/// PCSX2 writes the question as on into every new file, so brisk cannot tell a choice from that.
fn ps2_quiet_exit(text: &str) -> Option<String> {
    let new = apply(
        PCSX2_UI,
        &ensure_section(PCSX2_UI, &format!("{PCSX2_UI}\n"), text),
        &[Op::Set("ConfirmShutdown".into(), "false".into())],
    );
    (new != text).then_some(new)
}

/// The value of `key` in an ini section.
pub(crate) fn ini_value<'a>(text: &'a str, sec: &str, key: &str) -> Option<&'a str> {
    text.lines()
        .skip_while(|l| l.trim() != sec)
        .skip(1)
        .take_while(|l| !l.trim_start().starts_with('['))
        .filter_map(|l| kv(sec, l))
        .filter(|(k, _)| *k == key)
        .last()
        .map(|(_, v)| v.trim())
}

/// PCSX2 takes a BIOS dump between these sizes (`pcsx2/ps2/BiosTools.cpp`).
const BIOS_SIZE: std::ops::RangeInclusive<u64> = 4 * 1024 * 1024..=8 * 1024 * 1024;

/// True when `dir` holds a file PCSX2 would take as a BIOS: the right size, with the directory of
/// parts every PS2 ROM starts it with (`RESET`).
fn has_bios(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .take(256)
        .map(|e| e.path())
        .filter(|p| std::fs::metadata(p).is_ok_and(|m| m.is_file() && BIOS_SIZE.contains(&m.len())))
        .any(|p| {
            std::fs::read(p).is_ok_and(|b| {
                b.as_chunks::<16>()
                    .0
                    .iter()
                    .any(|entry| entry.starts_with(b"RESET\0\0\0\0\0"))
            })
        })
}

/// `text` with RPCS3's exit question switched off, or None when the owner's file already says
/// something about it.
fn quiet_exit(text: &str) -> Option<String> {
    let mut lines = split(text);
    let eol = eol_of(&lines);
    let off = format!("{RPCS3_CONFIRM_KEY}=false{eol}");
    match section(RPCS3_GUI_SECTION, &lines) {
        Some((h, e)) => {
            let set = lines[h + 1..e]
                .iter()
                .any(|l| kv(RPCS3_GUI_SECTION, l).is_some_and(|(k, _)| k == RPCS3_CONFIRM_KEY));
            if set {
                return None;
            }
            if !lines[h].ends_with('\n') {
                lines[h].push_str(eol);
            }
            lines.insert(h + 1, off);
            Some(lines.concat())
        }
        None => Some(ensure_section(
            RPCS3_GUI_SECTION,
            &format!("{RPCS3_GUI_SECTION}\n{RPCS3_CONFIRM_KEY}=false\n"),
            text,
        )),
    }
}

/// `text` with RPCS3 told that the four stick axes are sticks, or None when it already says so or
/// is not the flat `AXIS: bool` map RPCS3 writes. No other line changes.
fn centred_sticks(text: &str) -> Option<String> {
    let mut lines = split(text);
    let eol = eol_of(&lines);
    let mut missing = RPCS3_STICK_AXES.to_vec();
    let mut changed = false;
    for l in &mut lines {
        let t = body(l);
        if t.trim().is_empty() || t.starts_with('#') || t.starts_with("---") {
            continue;
        }
        let (key, value) = t.split_once(':').filter(|(k, _)| k.starts_with("ABS_"))?;
        let Some(axis) = RPCS3_STICK_AXES.into_iter().find(|a| *a == key) else {
            continue;
        };
        missing.retain(|a| *a != axis);
        let value = value.split('#').next().unwrap_or_default().trim();
        if !value.eq_ignore_ascii_case("true") {
            let end = l[t.len()..].to_string();
            *l = format!("{axis}: true{end}");
            changed = true;
        }
    }
    let mut new = lines.concat();
    if !missing.is_empty() && !new.is_empty() && !new.ends_with('\n') {
        new.push_str(eol);
    }
    for axis in &missing {
        new.push_str(&format!("{axis}: true{eol}"));
    }
    (changed || !missing.is_empty()).then_some(new)
}

/// melonDS drops a config it cannot parse and later saves its defaults over it. So a DS write goes
/// ahead only when the joystick table is one plain `[Instance0.Joystick]` block of `key = value`
/// lines with bare keys, or is absent and not set up in another form (dotted keys or an inline
/// table, which would make the added header a duplicate).
/// shortcut: not a TOML parser (a `[` line inside a multi-line string or array would confuse it);
/// melonDS writes neither near these tables. Use toml_edit if the file ever gets harder.
fn toml_safe(text: &str) -> bool {
    let sec = Kind::Ds.section();
    let lines = split(text);
    if text.contains('\0') || lines.iter().filter(|l| l.trim() == sec).count() > 1 {
        return false;
    }
    let mut cur = "";
    for l in &lines {
        let t = l.trim();
        if t.starts_with('[') {
            cur = t;
            continue;
        }
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let Some((k, _)) = t.split_once('=') else {
            if cur == sec {
                return false;
            }
            continue;
        };
        let k = k.trim();
        let bare = k.trim_matches(['"', '\'']);
        let bad = match cur {
            "" => bare == "Instance0" || bare.starts_with("Instance0."),
            "[Instance0]" => bare == "Joystick" || bare.starts_with("Joystick."),
            c => c == sec && bare != k,
        };
        if bad {
            return false;
        }
    }
    true
}

/// One machine's Dolphin, melonDS and RPCS3 config directories. One mutex covers every read, edit and
/// write, for every controller type and `Dolphin.ini`.
pub struct Controls {
    dir: PathBuf,
    melonds: PathBuf,
    rpcs3: PathBuf,
    pcsx2: PathBuf,
    lock: Mutex<()>,
}

impl Controls {
    /// The editor for the config files in Dolphin's config dir `dir`, melonDS's `melonds`,
    /// RPCS3's `rpcs3` and PCSX2's `pcsx2`.
    pub fn new(dir: PathBuf, melonds: PathBuf, rpcs3: PathBuf, pcsx2: PathBuf) -> Controls {
        Controls {
            dir,
            melonds,
            rpcs3,
            pcsx2,
            lock: Mutex::new(()),
        }
    }

    /// Why a game of this emulator cannot start yet, in words for the page. Only PCSX2 has such a
    /// case: it stops at its own window until it is set up and has a BIOS.
    pub fn blocked(&self, emulator: &str) -> Option<String> {
        if emulator != Kind::Ps2.emulator() {
            return None;
        }
        let text = std::fs::read_to_string(self.path(PCSX2_INI)).unwrap_or_default();
        let set_up = ini_value(&text, PCSX2_UI, "SettingsVersion").is_some()
            && ini_value(&text, PCSX2_UI, "SetupWizardIncomplete") != Some("true");
        if !set_up {
            return Some(
                "Open PCSX2 on the host once and finish its setup, then close it and press Play again."
                    .into(),
            );
        }
        // Relative folders in PCSX2.ini start at its config dir.
        let bios = ini_value(&text, "[Folders]", "Bios").filter(|v| !v.is_empty());
        let bios = self.pcsx2.join(bios.unwrap_or("bios"));
        (!has_bios(&bios)).then(|| {
            format!(
                "PCSX2 has no PS2 BIOS. Dump it from your own PS2 and put the file in {} on the host. \
                 Brisk does not provide one.",
                bios.display()
            )
        })
    }

    /// The file to read and replace: a symlinked config resolves to its target. `melonDS.toml` is
    /// the only file in melonDS's dir, three names are RPCS3's, `PCSX2.ini` is PCSX2's, and every
    /// other name is Dolphin's.
    fn path(&self, file: &str) -> PathBuf {
        let dir = if file == Kind::Ds.file() {
            &self.melonds
        } else if [Kind::Ps3.file(), RPCS3_GUI, RPCS3_AXES].contains(&file) {
            &self.rpcs3
        } else if file == PCSX2_INI {
            &self.pcsx2
        } else {
            &self.dir
        };
        let p = dir.join(file);
        std::fs::canonicalize(&p).unwrap_or(p)
    }

    /// Gets an emulator ready for its first game. For melonDS and RPCS3 it writes the known-good
    /// pad file when there is none (their own first configs leave the streamed pad unmapped). For
    /// RPCS3 it also switches off the question it asks when its window is closed, so Quit works,
    /// unless its settings already say something about that, and has it read the pad's sticks as
    /// sticks, which is checked before every game. For PCSX2 see `seed_ps2`. Only logs errors.
    pub fn seed(&self, emulator: &str) {
        if emulator == Kind::Ps2.emulator() {
            return self.seed_ps2();
        }
        let Some(kind) = [Kind::Ds, Kind::Ps3]
            .into_iter()
            .find(|k| k.emulator() == emulator)
        else {
            return;
        };
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Ok((None, _)) = self.load(kind.file(), "") {
            let _ = self.write_file(kind.file(), None, kind.default_ini());
        }
        if kind != Kind::Ps3 {
            return;
        }
        if let Ok((orig, text)) = self.load(RPCS3_GUI, "")
            && let Some(new) = quiet_exit(&text)
        {
            let _ = self.write_file(RPCS3_GUI, orig, &new);
        }
        match self.load(RPCS3_AXES, "") {
            Ok((orig, text)) => {
                if let Some(new) = centred_sticks(&text) {
                    let _ = self.write_file(RPCS3_AXES, orig, &new);
                }
            }
            Err(_) => tracing::warn!("cannot read {RPCS3_AXES}: PS3 sticks may rest off centre"),
        }
    }

    /// Puts the streamed pad on port 1 while port 1 has no pad binding, and switches off the
    /// question PCSX2 asks when its window is closed, so Quit works. Never creates `PCSX2.ini`:
    /// PCSX2 offers to reset a file it did not write.
    fn seed_ps2(&self) {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let Ok((Some(orig), text)) = self.load(PCSX2_INI, "") else {
            return;
        };
        let padded = ps2_pad(&text).unwrap_or_else(|| text.clone());
        let new = ps2_quiet_exit(&padded).unwrap_or(padded);
        if new != text {
            let _ = self.write_file(PCSX2_INI, Some(orig), &new);
        }
    }

    /// What the editor works from: the file's bytes and text, and whether the mapping in it is the
    /// owner's or brisk's (`false`: the default is shown, and saving starts from it).
    fn current(&self, kind: Kind) -> Result<(Option<Vec<u8>>, String, bool), CtlError> {
        let (bytes, text) = self.load(kind.file(), kind.default_ini())?;
        if kind == Kind::Ps2
            && bytes.is_some()
            && let Some(padded) = ps2_pad(&text)
        {
            return Ok((bytes, padded, false));
        }
        let found = bytes.is_some();
        Ok((bytes, text, found))
    }

    /// File bytes (None = no file) and text. A non-UTF-8 file is an error: nothing may be written
    /// over it. A missing file reads as `default`.
    fn load(&self, file: &str, default: &str) -> Result<(Option<Vec<u8>>, String), CtlError> {
        match std::fs::read(self.path(file)) {
            Ok(b) => {
                let t = String::from_utf8(b.clone()).map_err(|_| CtlError::Io)?;
                Ok((Some(b), t))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((None, default.into())),
            Err(_) => Err(CtlError::Io),
        }
    }

    fn view(&self, kind: Kind, running: bool) -> Result<View, CtlError> {
        let (bytes, text, found) = self.current(kind)?;
        let r = read_text(kind, &text);
        let ids = kind.ids();
        Ok(View {
            emulator: kind.emulator(),
            kind: kind.name(),
            controller: kind.controller(),
            source: if found && r.found { "file" } else { "default" },
            rev: rev_of(bytes.as_deref()),
            running,
            applies_on: "next-launch",
            port_ready: (kind == Kind::GameCube).then(|| {
                self.load(MAIN_INI, "")
                    .is_ok_and(|(b, t)| b.is_some() && port_ready(&t))
            }),
            bindings: ids.iter().copied().zip(r.bindings).collect(),
            dead_zone: kind.sticks().iter().copied().zip(r.dz).collect(),
            custom: ids.iter().copied().zip(r.custom).collect(),
        })
    }

    /// The current mapping of `kind`.
    pub fn get(&self, kind: Kind, running: bool) -> Result<View, CtlError> {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        self.view(kind, running)
    }

    /// Validates and saves a new mapping; `Changed` when the file moved on since `rev`.
    pub fn put(&self, kind: Kind, body: &[u8], running: bool) -> Result<View, CtlError> {
        let (p, pads, dz) = validate(kind, body)?;
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let (bytes, text, _) = self.current(kind)?;
        if p.rev.is_some_and(|r| r != rev_of(bytes.as_deref())) {
            return Err(CtlError::Changed(Box::new(self.view(kind, running)?)));
        }
        let cur = read_text(kind, &text);
        let ids = kind.ids();
        let mut ops = vec![];
        for (i, pad) in pads.iter().enumerate() {
            match pad {
                Some(pad) => ops.extend(bind_ops(kind, ids[i], pad)),
                None if !cur.custom[i] => {
                    return Err(CtlError::Bad("only a custom control can be left alone"));
                }
                None => {}
            }
        }
        for (n, id) in kind.sticks().iter().enumerate() {
            if dz[n] != cur.dz[n] {
                ops.push(Op::Set(
                    dead_zone::key(kind, id),
                    dead_zone::format(kind, dz[n]),
                ));
            }
        }
        self.save(kind, bytes, &text, &ops)?;
        self.view(kind, running)
    }

    /// Xbox default for every control (custom ones included); the dead zone keys are removed.
    pub fn reset(&self, kind: Kind, running: bool) -> Result<View, CtlError> {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let (bytes, text, _) = self.current(kind)?;
        let def = read_text(kind, kind.default_ini());
        let mut ops: Vec<Op> = kind
            .ids()
            .iter()
            .zip(def.bindings)
            .flat_map(|(id, p)| bind_ops(kind, id, p.unwrap_or_default()))
            .collect();
        ops.extend(
            kind.sticks()
                .iter()
                .map(|id| Op::Remove(dead_zone::key(kind, id))),
        );
        self.save(kind, bytes, &text, &ops)?;
        self.view(kind, running)
    }

    fn save(
        &self,
        kind: Kind,
        orig: Option<Vec<u8>>,
        text: &str,
        ops: &[Op],
    ) -> Result<(), CtlError> {
        if kind == Kind::Ps2 && orig.is_none() {
            return Err(CtlError::Bad(
                "open PCSX2 on the host once and finish its setup, then save again",
            ));
        }
        if kind == Kind::Ds && !toml_safe(text) {
            return Err(CtlError::Bad(
                "melonDS.toml has its joystick table in a form brisk does not edit",
            ));
        }
        if kind == Kind::Ps3 && !yaml_safe(text) {
            return Err(CtlError::Bad(
                "RPCS3's brisk.yml has player 1 in a form brisk does not edit",
            ));
        }
        let new = apply(
            kind.section(),
            &ensure_section(kind.section(), &default_block(kind), text),
            ops,
        );
        self.write_file(kind.file(), orig, &new)?;
        if kind == Kind::GameCube {
            self.ensure_port()?;
        }
        Ok(())
    }

    /// Makes `Dolphin.ini` hold `SIDevice0 = 6`. Skipped when the file is absent (Dolphin builds it on
    /// its first run) or already right. Nothing else in it is touched.
    fn ensure_port(&self) -> Result<(), CtlError> {
        let (Some(orig), text) = self.load(MAIN_INI, "")? else {
            return Ok(());
        };
        if port_ready(&text) {
            return Ok(());
        }
        let new = apply(
            CORE,
            &ensure_section(CORE, &format!("{CORE}\n"), &text),
            &[Op::Set(PORT_KEY.into(), PORT_VALUE.into())],
        );
        self.write_file(MAIN_INI, Some(orig), &new)
    }

    /// Creates the directory (0700), backs the original up once, then writes atomically.
    fn write_file(&self, file: &str, orig: Option<Vec<u8>>, new: &str) -> Result<(), CtlError> {
        let path = self.path(file);
        let io = |e: std::io::Error| {
            tracing::warn!("{}: {e}", path.display());
            CtlError::Io
        };
        let dir = path.parent().unwrap_or(Path::new("."));
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(io)?;
        if let Some(o) = &orig {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or(file);
            backup_once(dir, name, o).map_err(io)?;
        }
        write_atomic(&path, new.as_bytes()).map_err(io)
    }
}

/// Copies the original once; an existing backup holds the first original and is never touched.
fn backup_once(dir: &Path, file: &str, bytes: &[u8]) -> std::io::Result<()> {
    match crate::fsutil::write_new(&dir.join(backup_name(file)), bytes) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    const KINDS: [Kind; 5] = [
        Kind::Classic,
        Kind::GameCube,
        Kind::Ds,
        Kind::Ps3,
        Kind::Ps2,
    ];
    const FIX: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/controls");

    fn fixture(name: &str) -> String {
        std::fs::read_to_string(format!("{FIX}/{name}")).unwrap()
    }

    fn pad_of(kind: Kind, text: &str, id: &str) -> Option<&'static str> {
        let i = kind.ids().iter().position(|i| *i == id).unwrap();
        read_text(kind, text).bindings[i]
    }

    fn set(kind: Kind, text: &str, id: &str, pad: &str) -> String {
        let sec = kind.section();
        apply(
            sec,
            &ensure_section(sec, &default_block(kind), text),
            &bind_ops(kind, id, pad),
        )
    }

    /// The kind's section with nothing in it.
    fn empty(kind: Kind) -> String {
        if kind == Kind::Ps3 {
            format!("{}\n  Config:\n", kind.section())
        } else {
            format!("{}\n", kind.section())
        }
    }

    fn pairs(kind: Kind, text: &str) -> BTreeMap<String, String> {
        text.lines()
            .filter_map(|l| kv(kind.section(), l))
            .map(|(k, v)| (k.into(), v.trim().into()))
            .collect()
    }

    #[test]
    fn round_trip_every_control_and_name() {
        for kind in KINDS {
            for id in kind.ids() {
                for pad in accepts(id) {
                    let t = set(kind, &empty(kind), id, pad);
                    assert_eq!(pad_of(kind, &t, id), Some(*pad), "{kind:?} {id} {pad}");
                    let m = pairs(kind, &t);
                    let (primary, mirror) = keys(kind, id);
                    let ex = exprs(kind, id, pad);
                    for (i, k) in primary.iter().chain(&mirror).enumerate() {
                        assert_eq!(m[k], quote(kind, ex[i % ex.len()]), "{id} {pad} {k}");
                    }
                }
            }
        }
    }

    #[test]
    fn defaults_match_repo_files() {
        let want = |s: &str| -> Vec<String> {
            s.replace("Left stick", "Left_stick")
                .replace("Right stick", "Right_stick")
                .split(' ')
                .map(|s| s.replace('_', " "))
                .collect()
        };
        let expect = [
            (
                Kind::Classic,
                "B A Y X LT RT LB RB View Menu Guide Left stick Right stick D-pad",
                vec!["Source", "Device", "Extension"],
            ),
            (
                Kind::GameCube,
                "A X B Y RB Menu LT RT Left stick Right stick D-pad",
                vec!["Device"],
            ),
            (Kind::Ds, "B A Y X LB RB Menu View D-pad", vec![]),
            (
                Kind::Ps3,
                "A B X Y LB RB LT RT Menu View Guide Left stick Right stick D-pad",
                // The stick clicks are fixed, not part of the editor.
                vec!["Player 1 Input", "Handler", "Device", "Config", "L3", "R3"],
            ),
            (
                Kind::Ps2,
                "A B X Y LB RB LT RT Menu View Left stick Right stick D-pad",
                vec!["Type", "L3", "R3", "LargeMotor", "SmallMotor"],
            ),
        ];
        for (kind, names, skip) in expect {
            let r = read_text(kind, kind.default_ini());
            assert!(r.found && r.custom.iter().all(|c| !c));
            assert_eq!(r.dz, vec![kind.unset_dead_zone(); kind.sticks().len()]);
            assert_eq!(
                r.bindings.iter().map(|b| b.unwrap()).collect::<Vec<_>>(),
                want(names)
            );
            // Applying the default to an empty section gives the repo file's keys (less the device lines).
            let mut ops = vec![];
            for (id, p) in kind.ids().iter().zip(&r.bindings) {
                ops.extend(bind_ops(kind, id, p.unwrap()));
            }
            let mut got = pairs(kind, &apply(kind.section(), &empty(kind), &ops));
            let mut file = pairs(kind, &default_block(kind));
            for k in skip {
                file.remove(k);
                got.remove(k);
            }
            assert_eq!(got.len(), file.len(), "{kind:?}");
            got.retain(|k, v| file.get(k) != Some(v));
            assert!(got.is_empty(), "{kind:?} {got:?}");
        }
    }

    const MESSY: &str = "# top comment\n[Other]\nx = 1\n\n[Wiimote1]\nDevice = evdev/0/Pad\nIR/Auto Hide = False\n; note\nClassic/Buttons/A=EAST\nClassic/Buttons/A = `SOUTH`\nNunchuk/Stick/Up = W\n\n[Wiimote2]\nClassic/Buttons/A = X\n";
    const MESSY_GC: &str = "# top\n[Other]\nx = 1\n\n[GCPad1]\nDevice = evdev/0/Pad\nRumble/Motor = Y\n; note\nButtons/A=EAST\nButtons/A = `SOUTH`\nOptions/Always Connected = True\n\n[GCPad2]\nButtons/A = X\n";

    #[test]
    fn unknown_lines_survive_byte_for_byte() {
        let new = set(Kind::Classic, MESSY, "a", "Y");
        let old_lines: Vec<_> = MESSY
            .lines()
            .filter(|l| !l.contains("Classic/Buttons/A"))
            .collect();
        for l in &old_lines {
            assert!(new.lines().any(|n| n == *l), "lost {l:?}");
        }
        assert!(new.ends_with("[Wiimote2]\nClassic/Buttons/A = X\n"));
        assert!(new.contains("Device = evdev/0/Pad\nIR/Auto Hide = False\n; note\n"));
        assert_eq!(new.matches("Classic/Buttons/A = NORTH").count(), 2);
        assert!(!new.contains("Classic/Buttons/A=EAST"));
        assert!(new.contains("Nunchuk/Stick/Up = W\nButtons/A = NORTH\n\n[Wiimote2]"));

        let new = set(Kind::GameCube, MESSY_GC, "a", "Y");
        for l in MESSY_GC.lines().filter(|l| !l.starts_with("Buttons/A")) {
            assert!(new.lines().any(|n| n == l), "lost {l:?}");
        }
        assert_eq!(new.matches("Buttons/A = NORTH").count(), 2);
        assert!(new.ends_with("[GCPad2]\nButtons/A = X\n"));
        assert!(new.contains("Device = evdev/0/Pad\nRumble/Motor = Y\n; note\n"));
    }

    #[test]
    fn missing_section_is_added_and_crlf_kept() {
        for kind in [Kind::Classic, Kind::GameCube, Kind::Ds] {
            let sec = kind.section();
            let t = set(kind, "[Other]\r\nx = 1", "a", "A");
            assert!(t.starts_with(&format!("[Other]\r\nx = 1\r\n{sec}\r\n")));
            assert!(!t.replace("\r\n", "").contains('\n'));
            assert_eq!(pad_of(kind, &t, "a"), Some("A"));
            let t = set(kind, &format!("{sec}\nSource = 1"), "b", "B");
            assert!(t.starts_with(&format!("{sec}\nSource = 1\n")));
        }
    }

    #[test]
    fn custom_lines_read_as_custom() {
        let base =
            |k: &str, v: &str| apply("[Wiimote1]", CLASSIC_INI, &[Op::Set(k.into(), v.into())]);
        let a = read_text(Kind::Classic, &base("Classic/Buttons/A", "EAST | TL"));
        assert!(a.custom[0] && a.bindings[0].is_none());
        for odd in ["east", "`EAST", "EAST`x", "`EA`ST`", "", "EAST&TL"] {
            assert!(
                read_text(Kind::Classic, &base("Classic/Buttons/A", odd)).custom[0],
                "{odd:?}"
            );
        }
        let s = read_text(Kind::Classic, &base("Classic/Left Stick/Up", "`Axis 4-`"));
        assert!(s.custom[11] && !s.custom[12]);
        let d = apply(
            "[Wiimote1]",
            CLASSIC_INI,
            &bind_ops(Kind::Classic, "dp", "Left stick"),
        );
        assert!(read_text(Kind::Classic, &d).custom[13]);
        let t = base("Classic/Buttons/A", "  `EAST`  ")
            .replace("Classic/Buttons/B = SOUTH", "Classic/Buttons/B=SOUTH");
        assert_eq!(read_text(Kind::Classic, &t).custom[..2], [false, false]);
        let r = read_text(Kind::Classic, &base("Classic/Buttons/B", "EAST"));
        assert!(!r.custom[0] && r.custom[1]);

        // GameCube: odd values, a half-written trigger pair, a stick key on a d-pad.
        let g = |k: &str, v: &str| apply("[GCPad1]", GAMECUBE_INI, &[Op::Set(k.into(), v.into())]);
        assert!(read_text(Kind::GameCube, &g("Buttons/Z", "TR | TL")).custom[4]);
        assert!(read_text(Kind::GameCube, &g("Triggers/L-Analog", "`Full Axis 5+`")).custom[6]);
        assert!(read_text(Kind::GameCube, &g("Main Stick/Left", "`Axis 3-`")).custom[8]);
        let dup = read_text(Kind::GameCube, &g("Buttons/B", "SOUTH"));
        assert!(!dup.custom[0] && dup.custom[1]);
        let d = apply(
            "[GCPad1]",
            GAMECUBE_INI,
            &bind_ops(Kind::GameCube, "dp", "Right stick"),
        );
        assert!(read_text(Kind::GameCube, &d).custom[10]);
    }

    #[test]
    fn dead_zone_format() {
        for kind in [Kind::Classic, Kind::GameCube] {
            let (sec, def) = (kind.section(), kind.default_ini());
            let &[s0, s1] = kind.sticks() else {
                panic!("{kind:?} has two sticks")
            };
            assert_eq!(read_text(kind, def).dz, [0, 0]);
            for (v, n) in [
                ("12", 12),
                ("12.0", 12),
                ("12.000000", 12),
                (" 50.000000", 50),
                ("x", 0),
                ("51", 0),
                ("-1", 0),
                ("NaN", 0),
            ] {
                let t = apply(sec, def, &[Op::Set(dead_zone::key(kind, s0), v.into())]);
                assert_eq!(read_text(kind, &t).dz, [n, 0], "{v}");
            }
            let key = dead_zone::key(kind, s1);
            let t = apply(
                sec,
                def,
                &[Op::Set(key.clone(), dead_zone::format(kind, 12))],
            );
            assert!(t.contains(&format!("{key} = 12.000000\n")));
            assert_eq!(apply(sec, &t, &[Op::Remove(key)]), def);
        }
    }

    #[test]
    fn validate_rejects_injection() {
        for (kind, name) in [
            (Kind::Classic, "v2-classic-put.json"),
            (Kind::GameCube, "v2-gamecube-put.json"),
        ] {
            let ok = fixture(name);
            assert!(validate(kind, ok.as_bytes()).is_ok(), "{name}");
            let v: serde_json::Value = serde_json::from_str(&ok).unwrap();
            let bad = |v: &serde_json::Value| validate(kind, v.to_string().as_bytes()).is_err();
            let with = |id: &str, val: serde_json::Value| {
                let mut v = v.clone();
                v["bindings"][id] = val;
                v
            };
            for b in [
                "A\nDevice = x",
                "A\n[Wiimote2]",
                "A=B",
                "`A`",
                "EAST",
                "a",
                "ａ",
                "Ａ",
                &"A".repeat(100_000),
                "Left stick",
                "D-pad",
            ] {
                assert!(bad(&with("a", b.into())), "{b:?}");
            }
            let s0 = kind.sticks()[0];
            assert!(bad(&with(s0, "A".into())));
            assert!(bad(&with("dp", "Left stick".into())));
            assert!(bad(&with("a", v["bindings"]["b"].clone()))); // duplicate
            let mut w = v.clone();
            w["bindings"]["a\nb"] = "A".into();
            assert!(bad(&w));
            let mut w = v.clone();
            w["bindings"].as_object_mut().unwrap().remove("a");
            w["bindings"]["../x"] = "A".into();
            assert!(bad(&w));
            // The other type's ids are not accepted.
            let other = if kind == Kind::Classic { "z" } else { "zl" };
            let mut w = v.clone();
            w["bindings"].as_object_mut().unwrap().remove("a");
            w["bindings"][other] = "A".into();
            assert!(bad(&w));
            for dz in ["51", "-1", "1.5", "\"3\"", "null"] {
                let mut w = v.clone();
                w["deadZone"][s0] = serde_json::from_str(dz).unwrap();
                assert!(bad(&w), "{dz}");
            }
            let mut w = v.clone();
            w["deadZone"]["x"] = 1.into();
            assert!(bad(&w));
            let mut w = v.clone();
            w["deadZone"] = if kind == Kind::Classic {
                serde_json::json!({"ms": 0, "cs": 0})
            } else {
                serde_json::json!({"ls": 0, "rs": 0})
            };
            assert!(bad(&w));
            let mut w = v.clone();
            w["extra"] = 1.into();
            assert!(bad(&w));
            let mut w = v.clone();
            w["rev"] = "x".repeat(33).into();
            assert!(bad(&w));
            assert!(validate(kind, b"{").is_err());
        }
    }

    #[test]
    fn kind_parse_is_exact() {
        assert_eq!(Kind::parse("classic"), Some(Kind::Classic));
        assert_eq!(Kind::parse("gamecube"), Some(Kind::GameCube));
        for bad in [
            "../x",
            "classic%0a",
            "classic\n",
            "Classic",
            "GameCube",
            "",
            "wii",
        ] {
            assert_eq!(Kind::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn port_line() {
        let run = |text: Option<&str>| {
            let d = tempfile::tempdir().unwrap();
            if let Some(t) = text {
                std::fs::write(d.path().join(MAIN_INI), t).unwrap();
            }
            let c = Controls::new(
                d.path().into(),
                d.path().into(),
                d.path().into(),
                d.path().into(),
            );
            let v = c.reset(Kind::GameCube, false).unwrap();
            let after = std::fs::read_to_string(d.path().join(MAIN_INI)).ok();
            let bk = std::fs::read_to_string(d.path().join(backup_name(MAIN_INI))).ok();
            (v.port_ready, after, bk)
        };
        let (r, after, bk) = run(Some(
            "[Core]\nSIDevice0 = 0\nOther = 1\n[Interface]\nx = 2\n",
        ));
        assert_eq!(r, Some(true));
        assert_eq!(
            after.unwrap(),
            "[Core]\nSIDevice0 = 6\nOther = 1\n[Interface]\nx = 2\n"
        );
        assert_eq!(
            bk.unwrap(),
            "[Core]\nSIDevice0 = 0\nOther = 1\n[Interface]\nx = 2\n"
        );
        let (r, after, _) = run(Some("[Core]\nOther = 1\n\n[Interface]\nx = 2\n"));
        assert_eq!(r, Some(true));
        assert_eq!(
            after.unwrap(),
            "[Core]\nOther = 1\nSIDevice0 = 6\n\n[Interface]\nx = 2\n"
        );
        let (r, after, _) = run(Some("[Interface]\nx = 2\n"));
        assert_eq!(r, Some(true));
        assert_eq!(
            after.unwrap(),
            "[Interface]\nx = 2\n[Core]\nSIDevice0 = 6\n"
        );
        let (r, after, bk) = run(None);
        assert_eq!((r, after, bk), (Some(false), None, None));
        let same = "[Core]\nSIDevice0 = 6\n";
        let (r, after, bk) = run(Some(same));
        assert_eq!((r, after.as_deref(), bk), (Some(true), Some(same), None));
        // Classic never touches Dolphin.ini.
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join(MAIN_INI), "[Core]\nSIDevice0 = 0\n").unwrap();
        let c = Controls::new(
            d.path().into(),
            d.path().into(),
            d.path().into(),
            d.path().into(),
        );
        assert_eq!(c.reset(Kind::Classic, false).unwrap().port_ready, None);
        assert_eq!(
            std::fs::read_to_string(d.path().join(MAIN_INI)).unwrap(),
            "[Core]\nSIDevice0 = 0\n"
        );
    }

    #[test]
    fn atomic_write_failure_leaves_no_temp() {
        let d = tempfile::tempdir().unwrap();
        let target = d.path().join("WiimoteNew.ini");
        std::fs::create_dir(&target).unwrap(); // rename over a directory fails
        assert!(write_atomic(&target, b"x").is_err());
        let left: Vec<_> = std::fs::read_dir(d.path()).unwrap().collect();
        assert_eq!(left.len(), 1);
        let c = Controls::new(
            d.path().into(),
            d.path().into(),
            d.path().into(),
            d.path().into(),
        );
        assert!(c.reset(Kind::Classic, false).is_err());
    }

    #[test]
    fn writes_0600_and_backs_up_once() {
        // Not PCSX2: brisk never creates its file (`ps2_editor_shows_the_default_...`).
        for kind in KINDS.into_iter().filter(|k| *k != Kind::Ps2) {
            let d = tempfile::tempdir().unwrap();
            let dir = d.path().join("dolphin-emu");
            let c = Controls::new(dir.clone(), dir.clone(), dir.clone(), dir.clone());
            c.reset(kind, false).unwrap(); // no file: created, no backup
            let file = dir.join(kind.file());
            let bk = file.with_file_name(backup_name(file.file_name().unwrap().to_str().unwrap()));
            assert!(!bk.exists());
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&file), 0o600);
            assert_eq!(mode(&dir), 0o700);
            let mine = if kind == Kind::Ps3 {
                format!("{}Device = mine\n", empty(kind))
            } else {
                format!("{}\nDevice = mine\n", kind.section())
            };
            std::fs::write(&file, &mine).unwrap();
            c.reset(kind, false).unwrap();
            c.reset(kind, false).unwrap();
            assert_eq!(std::fs::read_to_string(&bk).unwrap(), mine);
            assert!(
                std::fs::read_to_string(&file)
                    .unwrap()
                    .contains("Device = mine")
            );
        }
    }

    /// The shape melonDS 1.1 writes (toml11: top-level keys, then `[a.b]` tables, decimal ints).
    const MELON: &str = "LastROMFolder = \"/games/nds\"\nRecentROM = [\"/games/nds/a.nds\"]\n\n[Instance0]\nJoystickID = 0\n\n[Instance0.Keyboard]\nA = 88\nB = 90\nHK_Lid = -1\n\n[Instance0.Joystick]\nA = 1\nB = 0\nSelect = 10\nStart = 11\nRight = 258\nLeft = 264\nUp = 257\nDown = 260\nR = 7\nL = 6\nX = 3\nY = 4\nHK_Lid = -1\nHK_Mic = 12\n\n[Instance0.Window0]\nWidth = 256\n";

    fn ds_dir(text: Option<&[u8]>) -> (tempfile::TempDir, Controls) {
        let d = tempfile::tempdir().unwrap();
        if let Some(t) = text {
            std::fs::write(d.path().join("melonDS.toml"), t).unwrap();
        }
        let c = Controls::new(
            d.path().join("nodolphin"),
            d.path().into(),
            d.path().join("norpcs3"),
            d.path().join("nopcsx2"),
        );
        (d, c)
    }

    #[test]
    fn ds_edit_touches_only_its_lines() {
        let r = read_text(Kind::Ds, MELON);
        assert_eq!(
            r.bindings,
            ["B", "A", "Y", "X", "LB", "RB", "Menu", "View", "D-pad"].map(Some)
        );
        let t = set(Kind::Ds, MELON, "a", "LT");
        assert_eq!(
            t,
            MELON.replace(
                "[Instance0.Joystick]\nA = 1\n",
                "[Instance0.Joystick]\nA = 35782655\n"
            )
        );
        // The keyboard's own `A` and the hotkeys stay as they were.
        assert!(t.contains("[Instance0.Keyboard]\nA = 88\n") && t.contains("HK_Mic = 12\n"));
        assert_eq!(pad_of(Kind::Ds, &t, "a"), Some("LT"));
        // Unset (-1), a hat on the wrong direction, or a stick axis read as custom.
        for (k, v) in [("A", "-1"), ("Up", "258"), ("B", "0x0"), ("Up", "17104895")] {
            let t = apply(Kind::Ds.section(), MELON, &[Op::Set(k.into(), v.into())]);
            let r = read_text(Kind::Ds, &t);
            let i = if k == "A" {
                0
            } else if k == "B" {
                1
            } else {
                8
            };
            assert!(r.custom[i] && r.bindings[i].is_none(), "{k} = {v}");
        }
    }

    #[test]
    fn ds_missing_table_is_added_once() {
        let no_joy = "[Instance0]\nJoystickID = 0\n\n[Instance0.Keyboard]\nA = 88\n";
        let (d, c) = ds_dir(Some(no_joy.as_bytes()));
        let v = c.reset(Kind::Ds, false).unwrap();
        assert_eq!(v.emulator, "melonds");
        assert!(v.dead_zone.is_empty());
        let t = std::fs::read_to_string(d.path().join("melonDS.toml")).unwrap();
        assert!(t.starts_with(no_joy));
        assert_eq!(t.matches("[Instance0.Keyboard]").count(), 1);
        assert_eq!(t.matches("[Instance0.Joystick]").count(), 1);
        assert!(toml_safe(&t));
        assert_eq!(read_text(Kind::Ds, &t), read_text(Kind::Ds, DS_TOML));
    }

    #[test]
    fn ds_damaged_file_is_never_written() {
        let bad: [&[u8]; 6] = [
            b"[Instance0.Joystick]\nA = 1\n[Instance0.Joystick]\nB = 0\n",
            b"[Instance0]\nJoystick = { A = 1 }\n",
            b"[Instance0]\nJoystick.A = 1\n",
            b"Instance0.Joystick.A = 1\n",
            b"[Instance0.Joystick]\n\"A\" = 1\n",
            b"[Instance0.Joystick]\nA = [\n1,\n]\n",
        ];
        for b in bad
            .iter()
            .copied()
            .chain([&b"[Instance0.Joystick]\nA = \xff\n"[..]])
        {
            let (d, c) = ds_dir(Some(b));
            assert!(
                c.reset(Kind::Ds, false).is_err(),
                "{:?}",
                String::from_utf8_lossy(b)
            );
            let body = br#"{"bindings":{"a":"B","b":"A","x":"Y","y":"X","l":"LB","r":"RB","start":"Menu","select":"View","dp":"D-pad"},"deadZone":{}}"#;
            assert!(c.put(Kind::Ds, body, false).is_err());
            assert_eq!(std::fs::read(d.path().join("melonDS.toml")).unwrap(), b);
            assert!(!d.path().join(backup_name("melonDS.toml")).exists());
        }
        assert!(toml_safe(MELON) && toml_safe(DS_TOML) && toml_safe(""));
    }

    #[test]
    fn ds_put_validates_and_seed_writes_only_a_missing_file() {
        let (d, c) = ds_dir(None);
        let file = d.path().join("melonDS.toml");
        let body = |dz: &str| {
            format!(
                r#"{{"bindings":{{"a":"A","b":"B","x":"X","y":"Y","l":"LT","r":"RT","start":"Menu","select":"View","dp":"D-pad"}},"deadZone":{dz}}}"#
            )
        };
        assert!(
            c.put(Kind::Ds, body(r#"{"ls":0}"#).as_bytes(), false)
                .is_err()
        );
        let v = c.put(Kind::Ds, body("{}").as_bytes(), false).unwrap();
        assert_eq!((v.source, v.bindings["l"]), ("file", Some("LT")));
        // The first write kept the shipped keyboard keys.
        assert!(
            std::fs::read_to_string(&file)
                .unwrap()
                .contains("Start = 16777220\n")
        );
        std::fs::remove_file(&file).unwrap();
        c.seed("dolphin");
        assert!(!file.exists());
        c.seed("melonds");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), DS_TOML);
        std::fs::write(&file, MELON).unwrap();
        c.seed("melonds");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), MELON);
    }

    /// Hand-edited the way RPCS3 lays it out: nested blocks, a line after `Config:`, a second
    /// player with the same key names.
    const YML: &str = "Player 1 Input:\n  Handler: Evdev\n  Device: Mine\n  Config:\n    Cross: A\n    Circle: B\n    Left: Hat0 X-\n    Motion Sensor X:\n      Axis: X\n    L3: Thumb L\n  Buddy Device: \"\"\nPlayer 2 Input:\n  Handler: \"Null\"\n  Config:\n    Cross: C\n";

    fn ps3_dir(yml: Option<&str>) -> (tempfile::TempDir, Controls, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join(Kind::Ps3.file());
        if let Some(t) = yml {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, t).unwrap();
        }
        let c = Controls::new(
            d.path().join("nodolphin"),
            d.path().join("nomelon"),
            d.path().into(),
            d.path().join("nopcsx2"),
        );
        (d, c, file)
    }

    #[test]
    fn ps3_edit_stays_inside_player_ones_config() {
        let t = apply(
            Kind::Ps3.section(),
            YML,
            &[
                Op::Set("Cross".into(), "Y".into()),
                Op::Set("Triangle".into(), "X".into()),
            ],
        );
        assert_eq!(
            t,
            YML.replacen(
                "  Config:\n    Cross: A\n",
                "  Config:\n    Triangle: X\n    Cross: Y\n",
                1
            )
        );
        let r = read_text(Kind::Ps3, YML);
        assert_eq!(r.bindings[..2], [Some("A"), Some("B")]);
        assert_eq!(r.dz, [12, 12]);
        // A key that is only there for player 2 is not player 1's.
        assert!(r.custom[2]);
    }

    #[test]
    fn ps3_dead_zone_is_percent_of_255_and_reset_goes_back_to_rpcs3s_own() {
        for n in 0..=50 {
            let raw = dead_zone::format(Kind::Ps3, n);
            assert_eq!(dead_zone::parse(Kind::Ps3, &raw), Some(n), "{raw}");
        }
        let (_d, c, file) = ps3_dir(None);
        let v = c.get(Kind::Ps3, false).unwrap();
        assert_eq!((v.source, v.dead_zone["ls"]), ("default", 12));
        let mut body = serde_json::json!({
            "rev": v.rev,
            "bindings": v.bindings,
            "deadZone": v.dead_zone,
        });
        body["deadZone"]["ls"] = 20.into();
        let v = c
            .put(Kind::Ps3, body.to_string().as_bytes(), false)
            .unwrap();
        assert_eq!((v.dead_zone["ls"], v.dead_zone["rs"]), (20, 12));
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("    Left Stick Deadzone: 51\n"), "{text}");
        assert!(!text.contains("Right Stick Deadzone"));
        assert!(v.custom.values().all(|c| !c), "{text}");
        let v = c.reset(Kind::Ps3, false).unwrap();
        assert_eq!(v.dead_zone["ls"], 12);
        assert!(!std::fs::read_to_string(&file).unwrap().contains("Deadzone"));
    }

    #[test]
    fn ps3_refuses_a_player_block_it_cannot_edit() {
        for odd in [
            "Player 1 Input:\n  Handler: Evdev\n",
            "Player 1 Input: {Handler: Evdev}\n",
            "Player 1 Input:\n  Config:\nPlayer 1 Input:\n  Config:\n",
            "Player 1 Input:\n\tConfig:\n",
        ] {
            let (_d, c, file) = ps3_dir(Some(odd));
            assert!(c.reset(Kind::Ps3, false).is_err(), "{odd:?}");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), odd);
        }
        // Only another player: player 1 is added whole.
        let (_d, c, file) = ps3_dir(Some("Player 2 Input:\n  Config:\n"));
        let v = c.reset(Kind::Ps3, false).unwrap();
        assert!(v.custom.values().all(|c| !c));
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(
            text.starts_with("Player 2 Input:\n  Config:\nPlayer 1 Input:\n  Handler: Evdev\n")
        );
    }

    #[test]
    fn ps3_seed_has_rpcs3_read_the_sticks_as_sticks_and_leaves_the_triggers() {
        const RIGHT: &str = "ABS_X: true\nABS_Y: true\nABS_RX: true\nABS_RY: true\n";
        let (d, c, _) = ps3_dir(None);
        let axes = d.path().join(RPCS3_AXES);
        let seeded = |text: &str| {
            std::fs::write(&axes, text).unwrap();
            c.seed("rpcs3");
            std::fs::read_to_string(&axes).unwrap()
        };
        // No file yet.
        c.seed("rpcs3");
        assert_eq!(std::fs::read_to_string(&axes).unwrap(), RIGHT);
        // RPCS3's own first file, every axis false.
        let all_false = "ABS_X: false\nABS_Y: false\nABS_Z: false\nABS_RX: false\nABS_RY: false\n\
                         ABS_RZ: false\nABS_HAT0X: false";
        assert_eq!(
            seeded(all_false),
            "ABS_X: true\nABS_Y: true\nABS_Z: false\nABS_RX: true\nABS_RY: true\n\
             ABS_RZ: false\nABS_HAT0X: false"
        );
        // Already right: not one byte moves, not even the odd spelling.
        let right = "# mine\r\nABS_X: True\r\nABS_Y: true # ok\r\nABS_RX: true\r\nABS_RY: true\r\n\
                     ABS_Z: true\r\n";
        assert_eq!(centred_sticks(right), None);
        assert_eq!(seeded(right), right);
        // A stick that is not listed is added, without joining the last line.
        assert_eq!(
            seeded("ABS_Z: false\nABS_X: true"),
            "ABS_Z: false\nABS_X: true\nABS_Y: true\nABS_RX: true\nABS_RY: true\n"
        );
        // Not the flat map RPCS3 writes: left alone.
        for odd in ["{ABS_X: false}\n", "ABS_X:\n  nested: 1\n"] {
            assert_eq!(seeded(odd), odd);
        }
        // Unreadable: not text, or not a file. Nothing is written over it.
        std::fs::write(&axes, [0xff, 0xfe]).unwrap();
        c.seed("rpcs3");
        assert_eq!(std::fs::read(&axes).unwrap(), [0xff, 0xfe]);
        std::fs::remove_file(&axes).unwrap();
        std::fs::create_dir(&axes).unwrap();
        c.seed("rpcs3");
        assert!(axes.is_dir());
    }

    #[test]
    fn ps3_seed_writes_the_pad_and_switches_off_the_exit_question() {
        let (d, c, file) = ps3_dir(None);
        c.seed("rpcs3");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), PS3_YML);
        let gui = d.path().join(RPCS3_GUI);
        assert_eq!(
            std::fs::read_to_string(&gui).unwrap(),
            "[main_window]\nconfirmationBoxExitGame=false\n"
        );
        // What is there stays: a pad file, and an answer already given about the question.
        std::fs::write(&file, "mine").unwrap();
        let kept = "[main_window]\nconfirmationBoxExitGame=true\n";
        std::fs::write(&gui, kept).unwrap();
        c.seed("rpcs3");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "mine");
        assert_eq!(std::fs::read_to_string(&gui).unwrap(), kept);
        // Settings that say nothing about it get the one line.
        std::fs::write(&gui, "[Logger]\nlevel=4\n\n[main_window]\ngeometry=x\n").unwrap();
        c.seed("rpcs3");
        assert_eq!(
            std::fs::read_to_string(&gui).unwrap(),
            "[Logger]\nlevel=4\n\n[main_window]\nconfirmationBoxExitGame=false\ngeometry=x\n"
        );
        // Another emulator's launch touches nothing of RPCS3's.
        let (d, c, _) = ps3_dir(None);
        c.seed("dolphin");
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
    }

    /// `PCSX2.ini` as PCSX2 writes a new one, cut down: keyboard bindings on port 1.
    const PCSX2_FRESH: &str = "[UI]\nSettingsVersion = 1\nConfirmShutdown = true\n\n[Folders]\nBios = bios\n\n[Pad1]\nType = DualShock2\nDeadzone = 0\nUp = Keyboard/Up\nCross = Keyboard/K\nLargeMotor =\n\n[Pad2]\nType = None\n";

    fn pcsx2(ini: Option<&str>) -> (tempfile::TempDir, Controls, std::path::PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("inis/PCSX2.ini");
        if let Some(t) = ini {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, t).unwrap();
        }
        let none = d.path().join("none");
        let c = Controls::new(none.clone(), none.clone(), none, d.path().into());
        (d, c, file)
    }

    #[test]
    fn ps2_seed_puts_the_pad_on_port_1_and_stops_the_shutdown_question() {
        let (_d, c, file) = pcsx2(Some(PCSX2_FRESH));
        c.seed("pcsx2");
        let new = std::fs::read_to_string(&file).unwrap();
        for line in [
            "ConfirmShutdown = false\n",
            "Cross = SDL-0/FaceSouth\n",
            "Up = SDL-0/DPadUp\n",
            "R2 = SDL-0/+RightTrigger\n",
            "L3 = SDL-0/LeftStick\n",
            "Deadzone = 0\n",
            "[Pad2]\nType = None\n",
        ] {
            assert!(new.contains(line), "{line:?} in {new}");
        }
        assert!(!new.contains("Keyboard/"), "{new}");
        let backup = file.with_file_name("PCSX2.ini.before-brisk-edit");
        assert_eq!(std::fs::read_to_string(backup).unwrap(), PCSX2_FRESH);
        c.seed("pcsx2");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), new);
    }

    #[test]
    fn ps2_seed_keeps_the_owners_pad_and_never_creates_the_file() {
        let own = "[UI]\nSettingsVersion = 1\nConfirmShutdown = false\n\n[Pad1]\nType = DualShock2\nCross = SDL-0/FaceEast\n";
        let (_d, c, file) = pcsx2(Some(own));
        c.seed("pcsx2");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), own);
        let (_d, c, file) = pcsx2(None);
        c.seed("pcsx2");
        assert!(
            !file.exists(),
            "PCSX2 offers to reset a file it did not write"
        );
    }

    #[test]
    fn ps2_editor_shows_the_default_over_the_keyboard_and_saves_only_into_pcsx2s_file() {
        let body = |v: &View| {
            serde_json::to_vec(&serde_json::json!({
                "rev": v.rev, "bindings": v.bindings, "deadZone": v.dead_zone,
            }))
            .unwrap()
        };
        let (_d, c, file) = pcsx2(Some(PCSX2_FRESH));
        let v = c.get(Kind::Ps2, false).unwrap();
        assert_eq!((v.source, v.bindings["cross"]), ("default", Some("A")));
        assert!(v.custom.values().all(|c| !c) && v.dead_zone.is_empty());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), PCSX2_FRESH);
        let v = c.put(Kind::Ps2, &body(&v), false).unwrap();
        assert_eq!(v.source, "file");
        assert!(
            std::fs::read_to_string(&file)
                .unwrap()
                .contains("Cross = SDL-0/FaceSouth\n")
        );

        let (_d, c, file) = pcsx2(None);
        let v = c.get(Kind::Ps2, false).unwrap();
        assert!(matches!(
            c.put(Kind::Ps2, &body(&v), false),
            Err(CtlError::Bad(_))
        ));
        assert!(matches!(c.reset(Kind::Ps2, false), Err(CtlError::Bad(_))));
        assert!(!file.exists());
    }

    #[test]
    fn ps2_games_wait_for_setup_and_a_bios() {
        let blocked = |c: &Controls| c.blocked("pcsx2").unwrap_or_default();
        let (_d, c, _) = pcsx2(None);
        assert!(blocked(&c).contains("finish its setup"));
        let wizard = "[UI]\nSettingsVersion = 1\nSetupWizardIncomplete = true\n";
        let (_d, c, _) = pcsx2(Some(wizard));
        assert!(blocked(&c).contains("finish its setup"));

        let (d, c, file) = pcsx2(Some(PCSX2_FRESH));
        let why = blocked(&c);
        assert!(why.contains("from your own PS2"), "{why}");
        assert!(
            why.contains(d.path().join("bios").to_str().unwrap()),
            "{why}"
        );
        // Made up: the size of a BIOS dump with only the name of its first part.
        let mut bios = vec![0u8; 4 * 1024 * 1024];
        let dir = d.path().join("bios");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("zeros.bin"), &bios).unwrap();
        assert!(c.blocked("pcsx2").is_some(), "a file of zeros is no BIOS");
        bios[0x2700..0x2705].copy_from_slice(b"RESET");
        std::fs::write(dir.join("made-up.bin"), &bios).unwrap();
        assert_eq!(c.blocked("pcsx2"), None);
        // A moved BIOS folder is followed.
        std::fs::write(&file, PCSX2_FRESH.replace("Bios = bios", "Bios = other")).unwrap();
        assert!(c.blocked("pcsx2").is_some());
        assert_eq!(c.blocked("dolphin"), None);
    }
}
