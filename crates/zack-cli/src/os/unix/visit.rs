//! What somebody who visits this computer gets: the shell of its user, in a session of its own.
use super::{born, process::stat};
use std::{
    ffi::{OsString, c_int},
    fs,
    os::unix::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
};

#[cfg(target_os = "macos")]
type Mode = u16;
#[cfg(not(target_os = "macos"))]
type Mode = u32;
unsafe extern "C" {
    fn setsid() -> c_int;
    fn umask(mode: Mode) -> Mode;
    fn kill(pid: c_int, signal: c_int) -> c_int;
}

/// The shell of this user, by its variable or by the list of accounts.
pub fn shell() -> OsString {
    let shell = portable_pty::CommandBuilder::new_default_prog().get_shell();
    shell.into()
}
pub fn shell_line(line: &str) -> Vec<OsString> {
    vec!["-c".into(), line.into()]
}
/// What a new sign-in gets on this system. The listener itself lets nobody else read its files, and
/// that is nothing for the work of a person.
pub fn usual_umask() -> u32 {
    let settings = fs::read_to_string("/etc/login.defs").unwrap_or_default();
    let line = settings
        .lines()
        .find_map(|line| line.trim().strip_prefix("UMASK"));
    let mask = line.and_then(|mask| u32::from_str_radix(mask.trim(), 8).ok());
    mask.filter(|mask| mask & 0o700 == 0).unwrap_or(0o022)
}
/// It leads a session, so all that it starts can be found again, and it has the usual umask.
pub fn own_session(command: &mut Command) -> &mut Command {
    let mask = usual_umask() as Mode;
    // SAFETY: both calls are allowed between fork and exec, and neither touches memory.
    unsafe {
        command.pre_exec(move || {
            setsid();
            umask(mask);
            Ok(())
        })
    }
}
/// Nothing here, because the session finds all of it.
pub struct Held;
impl Held {
    pub fn end(&self) {}
}
pub fn hold_pid(_: u32) -> std::io::Result<Held> {
    Ok(Held)
}
/// Which process it is, for `end_session` later.
pub fn session_of(pid: u32) -> Option<String> {
    born(pid)
}
/// Ends this process at once and nothing with it.
pub fn end_one(pid: u32, born: Option<&str>) {
    if let Some(id) = c_int::try_from(pid).ok().filter(|id| *id > 1)
        && super::born(pid).as_deref() == born
    {
        // SAFETY: it only sends a signal.
        unsafe { kill(id, 9) };
    }
}
/// Tells everything in the session of a process to end. Whatever left the session on purpose goes on.
pub fn end_session(pid: u32, born: Option<&str>, terminal: Option<&Path>, hard: bool) {
    let signal = if hard { 9 } else { 1 };
    let Some(id) = c_int::try_from(pid).ok().filter(|id| *id > 1) else {
        return;
    };
    // Somebody else has the number by now.
    if super::born(pid).is_some_and(|now| Some(&*now) != born) {
        return;
    }
    let in_session = |entry: fs::DirEntry| {
        let one: u32 = entry.file_name().to_str()?.parse().ok()?;
        (stat(one)?.get(3)? == &pid.to_string()).then_some(one as c_int)
    };
    let all = fs::read_dir("/proc").into_iter().flatten().flatten();
    let all: Vec<c_int> = all.filter_map(in_session).collect();
    // SAFETY: it only sends a signal. A process that is gone is an error that says nothing.
    unsafe {
        kill(-id, signal);
        for one in all {
            kill(one, signal);
        }
    }
    // A Mac tells no session, but each part of a shell with a terminal has that terminal.
    if cfg!(target_os = "macos")
        && let Some(name) = terminal.and_then(|t| t.file_name())
    {
        let _ = Command::new("pkill")
            .args([format!("-{signal}").as_ref(), "-t".as_ref(), name])
            .stderr(Stdio::null())
            .status();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn a_session_ends_with_all_its_jobs() {
        // A shell with job control puts each job into a group of its own.
        let mut command = Command::new("/bin/sh");
        command
            .args(["-mc", "sleep 98 & sleep 99"])
            .stdin(Stdio::null());
        let mut shell = own_session(&mut command).spawn().unwrap();
        let born = session_of(shell.id());
        let session = shell.id().to_string();
        let jobs = || {
            let all = fs::read_dir("/proc").into_iter().flatten().flatten();
            let ids = all.filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok());
            ids.filter(|id| stat(*id).is_some_and(|s| s[3] == session && s[0] != "Z"))
                .count()
        };
        if cfg!(target_os = "linux") {
            let until = Instant::now() + Duration::from_secs(10);
            while jobs() < 3 && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(jobs(), 3);
        }
        end_session(shell.id(), Some("1 1"), None, true);
        assert!(shell.try_wait().unwrap().is_none(), "another process");
        end_session(shell.id(), born.as_deref(), None, true);
        assert!(!shell.wait().unwrap().success());
        if cfg!(target_os = "linux") {
            assert_eq!(jobs(), 0);
        }
    }
}
