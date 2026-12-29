//! What somebody who visits this computer gets: PowerShell, which every Windows has.
use super::process::{Job, born, end_single, end_tree, own_group};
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
/// Everything that a visit started, also what lost its parent. It ends when this is dropped.
pub struct Held(Job);
impl Held {
    pub fn end(&self) {
        self.0.end();
    }
}
pub fn hold_pid(pid: u32) -> std::io::Result<Held> {
    let job = Job::new(true)?;
    job.take_pid(pid)?;
    Ok(Held(job))
}
/// Which process it is, for `end_session` later.
pub fn session_of(pid: u32) -> Option<String> {
    born(pid)
}
/// Ends this process at once. What it holds in jobs ends with it.
pub fn end_one(pid: u32, born: Option<&str>) {
    if pid > 0 && self::born(pid).as_deref() == born {
        end_single(pid);
    }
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
    fn nothing_of_a_visit_outlives_it() {
        use std::{
            process::Stdio,
            time::{Duration, Instant},
        };
        // The one in the middle ends at once, so nobody can find the last one by its parents.
        let line = "$p = Start-Process -PassThru -WindowStyle Hidden powershell '-NoProfile','-Command','(Start-Process -PassThru -WindowStyle Hidden ping ''-n 60 127.0.0.1'').Id | Out-File -Encoding ascii $env:ZACK_LEFT; exit'; $p.WaitForExit(); Start-Sleep 60";
        let note = std::env::temp_dir().join(format!("zack-left-{}", std::process::id()));
        let mut shell = Command::new(shell());
        shell.args(shell_line(line)).env("ZACK_LEFT", &note);
        let mut shell = shell.stdin(Stdio::null()).spawn().unwrap();
        let held = hold_pid(shell.id()).unwrap();
        let until = Instant::now() + Duration::from_secs(60);
        let last = loop {
            let text = std::fs::read_to_string(&note).unwrap_or_default();
            if let Ok(pid) = text.trim().parse::<u32>() {
                break pid;
            }
            assert!(Instant::now() < until, "it does not start");
            std::thread::sleep(Duration::from_millis(100));
        };
        assert!(born(last).is_some());
        held.end();
        shell.wait().unwrap();
        while born(last).is_some() {
            assert!(Instant::now() < until, "it goes on");
            std::thread::sleep(Duration::from_millis(100));
        }
    }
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
