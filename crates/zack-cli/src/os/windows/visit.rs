//! What somebody who visits this computer gets: PowerShell, which every Windows has.
use super::process::{born, end_tree, own_group};
use std::{ffi::OsString, path::Path, process::Command};

pub fn shell() -> OsString {
    super::program("powershell").into()
}
pub fn shell_line(line: &str) -> Vec<OsString> {
    let line = format!("{line}\nexit $LASTEXITCODE");
    let args = ["-NoLogo", "-NoProfile", "-Command", &line];
    args.map(OsString::from).into()
}
pub fn own_session(command: &mut Command) -> &mut Command {
    own_group(command)
}
/// Which process it is, for `end_session` later.
pub fn session_of(pid: u32) -> Option<String> {
    born(pid)
}
/// Ends a process with all it started. Windows has no word that asks for this politely.
pub fn end_session(pid: u32, born: Option<&str>, _terminal: Option<&Path>, _hard: bool) {
    if pid > 0 && self::born(pid).as_deref() == born {
        end_tree(pid);
    }
}
