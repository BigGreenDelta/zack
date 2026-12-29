//! What somebody who visits this computer gets: PowerShell, which every Windows has.
use super::process::{born, end_tree, own_group};
use std::{ffi::OsString, path::Path, process::Command};

pub fn shell() -> OsString {
    super::program("powershell").into()
}
pub fn shell_line(line: &str) -> Vec<OsString> {
    // A command of PowerShell that fails has no number. The number of a program stays what it is.
    let line = format!(
        "{line}\nif ($?) {{ exit 0 }} elseif ($LASTEXITCODE) {{ exit $LASTEXITCODE }} else {{ exit 1 }}"
    );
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_command_that_fails_says_so() {
        let system = std::env::var("SYSTEMROOT").unwrap();
        for (line, code) in [
            ("Get-Item ./no-such-file".to_owned(), 1),
            (format!("Get-Item '{system}'"), 0),
            ("cmd /c exit 7".into(), 7),
            ("cmd /c exit 7; Get-Date".into(), 0),
            ("exit 5".into(), 5),
        ] {
            let run = Command::new(shell()).args(shell_line(&line)).output();
            assert_eq!(run.unwrap().status.code(), Some(code), "{line}");
        }
    }
}
