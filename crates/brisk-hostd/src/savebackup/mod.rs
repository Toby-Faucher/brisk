//! Backups of emulator saves: after a game ends, a compressed copy of its saves is kept in
//! `data_dir/save-backups/<game id with ':' as '_'>/<UTC time>.tar.gz`.
//!
//! The emulators' folders are only ever read. A backup is written to a temp file, read back in
//! full, and only then renamed into place, so a crash or a full disk costs the new backup and
//! nothing else. Restoring by hand: docs/hosting-runbook.md, "Save backups".
//!
//! - `archive`: what goes into one backup, writing it and checking it.
//! - `store`: the backup folder, its names, its limits and the clean-up.
//! - `watch`: when to make one.

mod archive;
mod store;
mod watch;

pub use store::{Backups, Status};
pub use watch::spawn;
