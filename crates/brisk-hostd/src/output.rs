//! Match my display on the host: while a stream runs, the sway output that Sunshine captures
//! (KMS) is switched to the stream's size, so a 2560x1440 stream carries a real 2560x1440 picture
//! instead of a scaled 1920x1080 one. The mode it had is written to a file before the switch and
//! put back when the stream ends, fails or the bridge dies; a hostd that died mid-stream puts it
//! back on its next start. Blocking (swaymsg); callers use `spawn_blocking`.
//!
//! Only modes the output lists are used unless `BRISK_OUTPUT_MODE=custom` (a mode the screen does
//! not list may leave it black). `BRISK_OUTPUT_MODE=off` never touches the output.

use crate::host::Runner;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;

/// One output mode; `refresh` is in mHz, as sway reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    pub refresh: u32,
}

impl Mode {
    /// sway's `output <name> mode` argument, e.g. `2560x1440@59.951Hz`.
    pub fn arg(&self) -> String {
        format!(
            "{}x{}@{}.{:03}Hz",
            self.width,
            self.height,
            self.refresh / 1000,
            self.refresh % 1000
        )
    }
}

/// One sway output, from `swaymsg -t get_outputs`.
#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    pub name: String,
    pub active: bool,
    pub current: Option<Mode>,
    pub modes: Vec<Mode>,
}

fn mode(v: &Value) -> Option<Mode> {
    let n = |k: &str| v.get(k)?.as_u64().and_then(|x| u32::try_from(x).ok());
    Some(Mode {
        width: n("width")?,
        height: n("height")?,
        refresh: n("refresh")?,
    })
}

/// The outputs in `swaymsg -t get_outputs -r` JSON; anything unreadable is left out.
pub fn parse_outputs(json: &str) -> Vec<Output> {
    let Ok(Value::Array(a)) = serde_json::from_str::<Value>(json) else {
        return vec![];
    };
    a.iter()
        .filter_map(|o| {
            Some(Output {
                name: o.get("name")?.as_str()?.to_string(),
                active: o.get("active").and_then(Value::as_bool).unwrap_or(false),
                current: o.get("current_mode").and_then(mode),
                modes: o
                    .get("modes")
                    .and_then(Value::as_array)
                    .map(|m| m.iter().filter_map(mode).collect())
                    .unwrap_or_default(),
            })
        })
        .collect()
}

/// swaymsg joins its arguments into one sway command, so a name goes in only if it is plain.
pub fn plain_name(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 64
        && n.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

/// `BRISK_OUTPUT_MODE`: whether and how the output follows the stream.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Policy {
    /// Never touch the output.
    Off,
    /// Only modes the output lists (the default).
    #[default]
    Listed,
    /// A listed mode, else a custom mode (`mode --custom`).
    Custom,
}

impl Policy {
    /// `off`, `custom`, anything else (or unset) = listed.
    pub fn parse(v: Option<&str>) -> Policy {
        match v.map(str::trim) {
            Some("off") | Some("0") => Policy::Off,
            Some("custom") => Policy::Custom,
            _ => Policy::Listed,
        }
    }
}

/// What to do with the output for one stream.
#[derive(Clone, Debug, PartialEq)]
pub enum Plan {
    /// It already runs at the stream's size (and the best listed rate for it).
    Keep(Mode),
    /// Switch `output` from `from` to `to`; `custom` = `to` is not a listed mode.
    Set {
        output: String,
        from: Mode,
        from_custom: bool,
        to: Mode,
        custom: bool,
    },
    /// Leave it alone, and why.
    Skip(String),
}

/// The output Sunshine captures: `BRISK_OUTPUT` when set, else the only active one.
pub fn pick_output<'a>(outs: &'a [Output], name: Option<&str>) -> Result<&'a Output, String> {
    if let Some(n) = name {
        return outs
            .iter()
            .find(|o| o.name == n)
            .ok_or_else(|| format!("output {n} (BRISK_OUTPUT) not found"));
    }
    let mut active = outs.iter().filter(|o| o.active);
    match (active.next(), active.next()) {
        (Some(o), None) => Ok(o),
        (None, _) => Err("no active output".into()),
        (Some(_), Some(_)) => {
            Err("several active outputs; set BRISK_OUTPUT to the one Sunshine captures".into())
        }
    }
}

/// Plans the output for a `w`x`h` stream at `fps`. A listed mode of exactly that size wins, at the
/// rate closest to `fps` (the higher one on a tie); with none, `Custom` asks for `w`x`h`@`fps`.
pub fn plan(outs: &[Output], name: Option<&str>, policy: Policy, w: u32, h: u32, fps: u32) -> Plan {
    if policy == Policy::Off {
        return Plan::Skip("BRISK_OUTPUT_MODE=off".into());
    }
    let o = match pick_output(outs, name) {
        Ok(o) => o,
        Err(e) => return Plan::Skip(e),
    };
    if !plain_name(&o.name) {
        return Plan::Skip(format!("output name {:?} is not plain", o.name));
    }
    let Some(cur) = o.current else {
        return Plan::Skip(format!("{} has no current mode", o.name));
    };
    let want = i64::from(fps) * 1000;
    let best = o
        .modes
        .iter()
        .filter(|m| m.width == w && m.height == h)
        .min_by_key(|m| ((i64::from(m.refresh) - want).abs(), -i64::from(m.refresh)))
        .copied();
    let set = |to: Mode, custom: bool| Plan::Set {
        output: o.name.clone(),
        from: cur,
        from_custom: !o.modes.contains(&cur),
        to,
        custom,
    };
    match best {
        Some(m) if m == cur => Plan::Keep(cur),
        Some(m) => set(m, false),
        None if cur.width == w && cur.height == h => Plan::Keep(cur),
        None if policy == Policy::Custom => set(
            Mode {
                width: w,
                height: h,
                refresh: fps * 1000,
            },
            true,
        ),
        None => Plan::Skip(format!(
            "{} lists no {w}x{h} mode (BRISK_OUTPUT_MODE=custom tries a custom one)",
            o.name
        )),
    }
}

/// What the restore file holds: the mode to put back.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub output: String,
    pub mode: Mode,
    pub custom: bool,
}

/// The `swaymsg` arguments that set `output` to `m`.
pub fn set_args(sock: &[String], output: &str, m: Mode, custom: bool) -> Vec<String> {
    let mut a = sock.to_vec();
    a.extend(["output".into(), output.into(), "mode".into()]);
    if custom {
        a.push("--custom".into());
    }
    a.push(m.arg());
    a
}

/// Switches the captured output for a stream and puts it back afterwards.
pub struct OutputCtl {
    runner: Arc<dyn Runner>,
    /// `<data_dir>/output-restore.json`.
    file: PathBuf,
    name: Option<String>,
    policy: Policy,
}

impl OutputCtl {
    pub fn new(
        runner: Arc<dyn Runner>,
        file: PathBuf,
        name: Option<String>,
        policy: Policy,
    ) -> Self {
        OutputCtl {
            runner,
            file,
            name,
            policy,
        }
    }

    fn outputs(&self, sock: &[String]) -> Option<Vec<Output>> {
        let mut a: Vec<&str> = sock.iter().map(String::as_str).collect();
        a.extend(["-t", "get_outputs", "-r"]);
        self.runner.run("swaymsg", &a).map(|j| parse_outputs(&j))
    }

    fn swaymsg(&self, args: &[String]) -> bool {
        let a: Vec<&str> = args.iter().map(String::as_str).collect();
        self.runner.run("swaymsg", &a).is_some()
    }

    fn saved(&self) -> Option<Saved> {
        serde_json::from_slice(&std::fs::read(&self.file).ok()?).ok()
    }

    /// Sets the output for a `w`x`h` stream at `fps`. Returns the size the output runs at
    /// afterwards (None when sway could not be asked). Never fails the stream: a skip or a
    /// refused mode is only logged, and Sunshine then scales.
    pub fn apply(&self, sock: &[String], w: u32, h: u32, fps: u32) -> Option<[u32; 2]> {
        if self.policy == Policy::Off {
            return None;
        }
        let Some(outs) = self.outputs(sock) else {
            tracing::warn!("output: swaymsg get_outputs failed; the stream is scaled");
            return None;
        };
        let size = |m: Mode| Some([m.width, m.height]);
        match plan(&outs, self.name.as_deref(), self.policy, w, h, fps) {
            Plan::Keep(m) => size(m),
            Plan::Skip(why) => {
                tracing::info!("output: left alone for {w}x{h}: {why}");
                pick_output(&outs, self.name.as_deref())
                    .ok()
                    .and_then(|o| o.current)
                    .and_then(size)
            }
            Plan::Set {
                output,
                from,
                from_custom,
                to,
                custom,
            } => {
                // The first switch of a stream records the mode to go back to; a quality change
                // keeps that one, not the mode in between.
                let wrote = self.saved().is_none();
                if wrote {
                    let s = Saved {
                        output: output.clone(),
                        mode: from,
                        custom: from_custom,
                    };
                    let body = serde_json::to_vec(&s).expect("plain struct");
                    if let Err(e) = crate::fsutil::write_atomic(&self.file, &body) {
                        tracing::warn!("output: cannot save the mode to restore ({e}); left alone");
                        return size(from);
                    }
                }
                if self.swaymsg(&set_args(sock, &output, to, custom)) {
                    tracing::info!("output: {output} {} -> {}", from.arg(), to.arg());
                    size(to)
                } else {
                    tracing::warn!(
                        "output: sway refused {output} {}; the stream is scaled",
                        to.arg()
                    );
                    if wrote {
                        let _ = std::fs::remove_file(&self.file);
                    }
                    size(from)
                }
            }
        }
    }

    /// Puts back the mode saved by `apply`, if any. The file goes once sway took the mode back,
    /// or once the output is gone; otherwise it stays for the next try (next stream end or hostd
    /// start). True when nothing is left to restore.
    pub fn restore(&self, sock: &[String]) -> bool {
        let Some(s) = self.saved() else {
            return true;
        };
        if !plain_name(&s.output) {
            let _ = std::fs::remove_file(&self.file);
            return true;
        }
        if self.swaymsg(&set_args(sock, &s.output, s.mode, s.custom)) {
            tracing::info!("output: {} back to {}", s.output, s.mode.arg());
            let _ = std::fs::remove_file(&self.file);
            return true;
        }
        let gone = self
            .outputs(sock)
            .is_some_and(|o| !o.iter().any(|o| o.name == s.output));
        if gone {
            tracing::warn!("output: {} is gone; nothing to restore", s.output);
            let _ = std::fs::remove_file(&self.file);
            return true;
        }
        tracing::warn!(
            "output: could not put {} back to {}; retried later",
            s.output,
            s.mode.arg()
        );
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    const M1080: Mode = Mode {
        width: 1920,
        height: 1080,
        refresh: 60000,
    };
    const M1440: Mode = Mode {
        width: 2560,
        height: 1440,
        refresh: 59951,
    };
    const M1440_144: Mode = Mode {
        width: 2560,
        height: 1440,
        refresh: 143998,
    };

    fn out(name: &str, active: bool, cur: Mode, modes: &[Mode]) -> Output {
        Output {
            name: name.into(),
            active,
            current: Some(cur),
            modes: modes.to_vec(),
        }
    }

    #[test]
    fn parses_get_outputs() {
        let j = r#"[{"name":"HDMI-A-3","active":true,
            "current_mode":{"width":1920,"height":1080,"refresh":60000},
            "modes":[{"width":1920,"height":1080,"refresh":60000},{"width":2560,"height":1440,"refresh":59951},{"bad":1}]},
            {"name":"DP-1","active":false,"modes":[]},{"active":true}]"#;
        assert_eq!(
            parse_outputs(j),
            vec![
                out("HDMI-A-3", true, M1080, &[M1080, M1440]),
                Output {
                    name: "DP-1".into(),
                    active: false,
                    current: None,
                    modes: vec![]
                }
            ]
        );
        assert!(parse_outputs("not json").is_empty());
    }

    #[test]
    fn mode_arg_and_names() {
        assert_eq!(M1440.arg(), "2560x1440@59.951Hz");
        assert_eq!(M1080.arg(), "1920x1080@60.000Hz");
        assert!(plain_name("HDMI-A-3") && plain_name("HEADLESS-1"));
        assert!(!plain_name("HDMI-A-3, exec rm") && !plain_name("") && !plain_name("a b"));
        assert_eq!(Policy::parse(None), Policy::Listed);
        assert_eq!(Policy::parse(Some("off")), Policy::Off);
        assert_eq!(Policy::parse(Some("custom")), Policy::Custom);
    }

    #[test]
    fn picks_the_only_active_output_or_the_named_one() {
        let outs = [
            out("HDMI-A-3", true, M1080, &[M1080]),
            out("DP-1", false, M1080, &[M1080]),
        ];
        assert_eq!(pick_output(&outs, None).unwrap().name, "HDMI-A-3");
        assert_eq!(pick_output(&outs, Some("DP-1")).unwrap().name, "DP-1");
        assert!(pick_output(&outs, Some("DP-9")).is_err());
        let two = [
            out("A", true, M1080, &[M1080]),
            out("B", true, M1080, &[M1080]),
        ];
        assert!(
            pick_output(&two, None)
                .unwrap_err()
                .contains("BRISK_OUTPUT")
        );
        assert!(pick_output(&[], None).is_err());
    }

    #[test]
    fn size_to_mode() {
        let outs = [out("HDMI-A-3", true, M1080, &[M1080, M1440, M1440_144])];
        let p = |w, h, fps, pol| plan(&outs, None, pol, w, h, fps);
        // the listed mode of that size, at the rate closest to the stream's
        assert_eq!(
            p(2560, 1440, 60, Policy::Listed),
            Plan::Set {
                output: "HDMI-A-3".into(),
                from: M1080,
                from_custom: false,
                to: M1440,
                custom: false
            }
        );
        assert!(
            matches!(p(2560, 1440, 120, Policy::Listed), Plan::Set { to, .. } if to == M1440_144)
        );
        // already there
        assert_eq!(p(1920, 1080, 60, Policy::Listed), Plan::Keep(M1080));
        // not listed: skip, or a custom mode when allowed
        assert!(
            matches!(p(3440, 1440, 60, Policy::Listed), Plan::Skip(w) if w.contains("3440x1440"))
        );
        assert_eq!(
            p(3440, 1440, 60, Policy::Custom),
            Plan::Set {
                output: "HDMI-A-3".into(),
                from: M1080,
                from_custom: false,
                to: Mode {
                    width: 3440,
                    height: 1440,
                    refresh: 60000
                },
                custom: true
            }
        );
        assert!(matches!(p(2560, 1440, 60, Policy::Off), Plan::Skip(_)));
        // a name sway would read as more than one word is never used
        let odd = [out("A B", true, M1080, &[M1080, M1440])];
        assert!(matches!(
            plan(&odd, None, Policy::Listed, 2560, 1440, 60),
            Plan::Skip(_)
        ));
    }

    /// A sway with one output: answers get_outputs from its state and applies `output ... mode`.
    struct Sway {
        out: Mutex<Output>,
        refuse: Mutex<bool>,
        calls: Mutex<Vec<String>>,
    }
    impl Runner for Sway {
        fn run(&self, prog: &str, args: &[&str]) -> Option<String> {
            assert_eq!(prog, "swaymsg");
            self.calls.lock().unwrap().push(args.join(" "));
            let mut o = self.out.lock().unwrap();
            if args.ends_with(&["-t", "get_outputs", "-r"]) {
                let m = |m: &Mode| serde_json::json!({"width": m.width, "height": m.height, "refresh": m.refresh});
                let j = serde_json::json!([{"name": o.name, "active": o.active,
                    "current_mode": o.current.as_ref().map(m),
                    "modes": o.modes.iter().map(m).collect::<Vec<_>>()}]);
                return Some(j.to_string());
            }
            if *self.refuse.lock().unwrap() {
                return None;
            }
            let i = args.iter().position(|a| *a == "mode")?;
            assert_eq!(args[i - 1], o.name);
            let s = args.last()?.trim_end_matches("Hz");
            let (wh, r) = s.split_once('@')?;
            let (w, h) = wh.split_once('x')?;
            let (a, b) = r.split_once('.')?;
            o.current = Some(Mode {
                width: w.parse().ok()?,
                height: h.parse().ok()?,
                refresh: a.parse::<u32>().ok()? * 1000 + b.parse::<u32>().ok()?,
            });
            Some(String::new())
        }
    }

    fn rig(pol: Policy) -> (Arc<Sway>, OutputCtl, tempfile::TempDir) {
        let sway = Arc::new(Sway {
            out: Mutex::new(out("HDMI-A-3", true, M1080, &[M1080, M1440])),
            refuse: Mutex::new(false),
            calls: Mutex::new(vec![]),
        });
        let d = tempfile::tempdir().unwrap();
        let ctl = OutputCtl::new(
            sway.clone(),
            d.path().join("output-restore.json"),
            None,
            pol,
        );
        (sway, ctl, d)
    }
    fn cur(s: &Sway) -> Mode {
        s.out.lock().unwrap().current.unwrap()
    }
    const SOCK: &[String] = &[];

    #[test]
    fn switches_for_the_stream_and_restores_after() {
        let (sway, ctl, d) = rig(Policy::Listed);
        assert_eq!(ctl.apply(SOCK, 2560, 1440, 60), Some([2560, 1440]));
        assert_eq!(cur(&sway), M1440);
        assert!(d.path().join("output-restore.json").exists());
        assert!(
            sway.calls
                .lock()
                .unwrap()
                .contains(&"output HDMI-A-3 mode 2560x1440@59.951Hz".to_string())
        );
        assert!(ctl.restore(SOCK));
        assert_eq!(cur(&sway), M1080);
        assert!(!d.path().join("output-restore.json").exists());
        assert!(ctl.restore(SOCK), "nothing saved: nothing to do");
    }

    #[test]
    fn a_quality_change_keeps_the_first_mode_to_restore() {
        let (sway, ctl, _d) = rig(Policy::Custom);
        ctl.apply(SOCK, 2560, 1440, 60);
        assert_eq!(ctl.apply(SOCK, 1280, 720, 60), Some([1280, 720])); // custom
        assert!(
            sway.calls
                .lock()
                .unwrap()
                .iter()
                .any(|c| c == "output HDMI-A-3 mode --custom 1280x720@60.000Hz")
        );
        assert!(ctl.restore(SOCK));
        assert_eq!(cur(&sway), M1080);
    }

    #[test]
    fn a_hostd_that_died_mid_stream_restores_from_the_file() {
        let (sway, ctl, d) = rig(Policy::Listed);
        ctl.apply(SOCK, 2560, 1440, 60);
        drop(ctl);
        let fresh = OutputCtl::new(
            sway.clone(),
            d.path().join("output-restore.json"),
            None,
            Policy::Listed,
        );
        assert!(fresh.restore(SOCK));
        assert_eq!(cur(&sway), M1080);
    }

    #[test]
    fn a_refused_restore_is_kept_for_later_and_a_gone_output_drops_it() {
        let (sway, ctl, d) = rig(Policy::Listed);
        ctl.apply(SOCK, 2560, 1440, 60);
        *sway.refuse.lock().unwrap() = true;
        assert!(!ctl.restore(SOCK));
        assert!(d.path().join("output-restore.json").exists());
        sway.out.lock().unwrap().name = "HDMI-A-1".into(); // unplugged, another one came
        assert!(ctl.restore(SOCK));
        assert!(!d.path().join("output-restore.json").exists());
    }

    #[test]
    fn a_refused_switch_or_no_sway_leaves_nothing_behind() {
        let (sway, ctl, d) = rig(Policy::Listed);
        *sway.refuse.lock().unwrap() = true;
        assert_eq!(ctl.apply(SOCK, 2560, 1440, 60), Some([1920, 1080]));
        assert!(!d.path().join("output-restore.json").exists());
        // not listed: left alone, reports the size it runs at
        *sway.refuse.lock().unwrap() = false;
        assert_eq!(ctl.apply(SOCK, 3440, 1440, 60), Some([1920, 1080]));
        assert_eq!(cur(&sway), M1080);
        // off: sway is never asked
        let (sway, ctl, _d) = rig(Policy::Off);
        assert_eq!(ctl.apply(SOCK, 2560, 1440, 60), None);
        assert!(sway.calls.lock().unwrap().is_empty());
    }
}
