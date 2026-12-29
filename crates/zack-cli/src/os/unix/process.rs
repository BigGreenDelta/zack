//! Processes of this user, as far as the system tells about them.
use super::super::{Env, MARK, Started};
use std::{
    fs, io,
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use tokio::{
    io::AsyncWriteExt,
    process::{Child, ChildStdin},
};

pub fn parent_id() -> u32 {
    std::os::unix::process::parent_id()
}
/// Only Windows ends a process because its starter ends.
pub fn is_bound() -> bool {
    false
}
/// Whoever ends the starter does not end this one, and it can be ended with all that it starts.
pub fn own_group(command: &mut Command) -> &mut Command {
    std::os::unix::process::CommandExt::process_group(command, 0)
}
/// Nothing here. `pass_on` tells a child what this process hears before it ends.
pub struct Tied(());
pub fn tie(_child: &Child) -> Tied {
    Tied(())
}
/// A line of shell that `Paused` needs before the program, if this system has no other way.
pub const GATE: Option<&str> = Some("read -r go && exec \"$@\" </dev/null");
/// A program that was started and does nothing yet. It ends when this process dies before `go`.
pub struct Paused(Option<ChildStdin>);
impl Paused {
    /// The command begins with `GATE`. It gets no input and has its `own_group`.
    pub fn start(command: &mut tokio::process::Command) -> io::Result<(Child, Self)> {
        command.stdin(Stdio::piped());
        own_group(command.as_std_mut());
        let mut child = command.spawn()?;
        let gate = child.stdin.take();
        Ok((child, Self(gate)))
    }
    /// An error means that nobody knows whether it began.
    pub async fn go(&mut self) -> io::Result<()> {
        match &mut self.0 {
            Some(gate) => gate.write_all(b"go\n").await,
            None => Ok(()),
        }
    }
}
/// Ends a process that has its `own_group`, with everything it started there. `hard`: without a
/// chance to tidy up.
pub async fn end(pid: u32, hard: bool) {
    let signal = if hard { "KILL" } else { "TERM" };
    let mut kill = tokio::process::Command::new("/bin/sh");
    let kill = kill.args([
        "-c",
        &format!("kill -s {signal} -- -{pid}; kill -s CONT -- -{pid}"),
    ]);
    let _ = kill.stderr(Stdio::null()).status().await;
}
/// Every other process and its group. One that has ended and still waits for its starter does not
/// count, and neither does this one: an agent can be the one that stops everything here.
fn everybody() -> io::Result<Vec<(u32, u32)>> {
    if cfg!(target_os = "linux") {
        let files = fs::read_dir("/proc")?.flatten();
        let pids = files.filter_map(|file| file.file_name().to_str()?.parse().ok());
        let pids = pids.filter(|pid| *pid != std::process::id());
        let all = pids.filter_map(|pid| {
            let stat = stat(pid).filter(|s| s[0] != "Z")?;
            Some((pid, stat.get(2)?.parse().ok()?))
        });
        return Ok(all.collect());
    }
    let look = Command::new("ps")
        .args(["-A", "-o", "pid=", "-o", "pgid=", "-o", "stat="])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()?;
    // It sees itself, in the same group as this process.
    let own = [std::process::id(), look.id()];
    let out = look.wait_with_output()?;
    if !out.status.success() {
        return Err(io::Error::other("ps"));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let all = text.lines().filter_map(|line| {
        let mut parts = line.split_whitespace();
        let (pid, group) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
        let runs = !parts.next()?.starts_with('Z') && !own.contains(&pid);
        runs.then_some((pid, group))
    });
    Ok(all.collect())
}
/// macOS does not tell what its own programs carry.
fn carries(pid: u32, mark: &str) -> bool {
    let env = process(pid).map(|(_, env)| env).unwrap_or_default();
    env.iter()
        .any(|(name, value)| name == MARK && value == mark)
}
/// The group of a client from `born`, if it is still there. Without the client itself only the mark
/// says so: the number may belong to somebody else by now, who is gone as well.
fn group_of(client: &str, mark: &str, all: &[(u32, u32)]) -> Option<u32> {
    let id = client.split(' ').next()?.parse().ok()?;
    let ours = match born(id) {
        Some(now) => now == client,
        None => all.iter().any(|(pid, of)| *of == id && carries(*pid, mark)),
    };
    (ours && id > 1).then_some(id)
}
/// Whether something of this client is left in its group. Who cannot tell says yes.
pub fn is_left(client: &str, mark: &str) -> bool {
    everybody().map_or(true, |all| group_of(client, mark, &all).is_some())
}
/// Ends these clients and all they started, politely first, also when a client itself is gone.
/// `false`: something still runs, or nobody can tell.
pub async fn end_all(clients: &[String], mark: &str) -> bool {
    let Ok(all) = everybody() else {
        return false;
    };
    let groups = clients.iter().filter_map(|c| group_of(c, mark, &all));
    let groups: Vec<u32> = groups.collect();
    let begun = Instant::now();
    let mut signal = Some("TERM");
    while begun.elapsed() < Duration::from_secs(20) {
        let Ok(all) = everybody() else {
            return false;
        };
        let left = all
            .into_iter()
            .filter(|(pid, of)| groups.contains(of) || carries(*pid, mark));
        let left: Vec<String> = left.map(|(pid, _)| pid.to_string()).collect();
        if left.is_empty() {
            return true;
        }
        if begun.elapsed() >= Duration::from_secs(10) {
            signal = Some("KILL");
        }
        if let Some(signal) = signal.take() {
            send(signal, &left).await;
            // One that is held hears it only after this.
            send("CONT", &left).await;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    false
}
async fn send(signal: &str, to: &[String]) {
    let mut kill = tokio::process::Command::new("/bin/sh");
    let kill = kill.args(["-c", "kill -s \"$0\" -- \"$@\"", signal]);
    let _ = kill.args(to).stderr(Stdio::null()).status().await;
}
/// Holds this client and all it started where they are, or lets them go on. Whoever started
/// something at that moment is held by the next call.
pub async fn hold(client: &str, mark: &str, held: bool) {
    let all = everybody().unwrap_or_default();
    let group = group_of(client, mark, &all);
    let ours = |(pid, of): &(u32, u32)| Some(*of) == group || carries(*pid, mark);
    let ours: Vec<String> = all
        .iter()
        .filter(|one| ours(one))
        .map(|one| one.0.to_string())
        .collect();
    if !ours.is_empty() {
        send(if held { "STOP" } else { "CONT" }, &ours).await;
    }
}
pub(super) fn stat(pid: u32) -> Option<Vec<String>> {
    let text = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The name before the last bracket can hold anything.
    let fields = text.rsplit_once(')')?.1.split_whitespace();
    Some(fields.map(str::to_owned).collect())
}
pub fn started(pid: u32) -> Started {
    if cfg!(target_os = "linux") {
        return match stat(pid).and_then(|f| f.get(19).cloned()) {
            Some(at) => Started::At(at),
            None => Started::No,
        };
    }
    match ps(pid, "pid=") {
        Some(_) => Started::Unknown,
        None => Started::No,
    }
}
pub(super) fn ps(pid: u32, what: &str) -> Option<String> {
    let args = ["-o", what, "-p", &pid.to_string()];
    // The times that it names are compared, and not every process has the same place and language.
    let out = Command::new("ps")
        .args(args)
        .env("TZ", "UTC")
        .env("LC_ALL", "C")
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (out.status.success() && !text.is_empty()).then_some(text)
}
pub fn parent(pid: u32) -> Option<u32> {
    let id = match cfg!(target_os = "linux") {
        true => stat(pid)?.get(1)?.parse().ok()?,
        false => ps(pid, "ppid=")?.parse().ok()?,
    };
    (id > 1).then_some(id)
}
pub fn group(pid: u32) -> Option<u32> {
    match cfg!(target_os = "linux") {
        true => stat(pid)?.get(2)?.parse().ok(),
        false => ps(pid, "pgid=")?.parse().ok(),
    }
}
/// A process and when it began, because numbers are used again. `None` once it has ended.
pub fn born(pid: u32) -> Option<String> {
    let began = match cfg!(target_os = "linux") {
        true => stat(pid).filter(|s| s[0] != "Z")?.get(19)?.clone(),
        false => ps(pid, "lstart=")?,
    };
    Some(format!("{pid} {began}"))
}
/// The arguments and the environment with which a process of this user was started. It may have
/// changed neither, because no system tells that.
pub fn process(pid: u32) -> Option<(Vec<String>, Env)> {
    let (args, env) = raw(pid)?;
    let text = |part: &[u8]| String::from_utf8_lossy(part).into_owned();
    let pair = |part: &[u8]| {
        let part = text(part);
        let (name, value) = part.split_once('=')?;
        Some((name.to_owned(), value.to_owned()))
    };
    Some((
        args.iter().map(|a| text(a)).collect(),
        env.iter().filter_map(|e| pair(e)).collect(),
    ))
}
type Parts = Vec<Vec<u8>>;
#[cfg(not(target_os = "macos"))]
fn raw(pid: u32) -> Option<(Parts, Parts)> {
    let parts = |name: &str| -> Option<Parts> {
        let bytes = std::fs::read(format!("/proc/{pid}/{name}")).ok()?;
        let bytes = bytes.strip_suffix(b"\0").unwrap_or(&bytes);
        let parts = bytes.split(|b| *b == 0).map(<[u8]>::to_vec);
        Some(if bytes.is_empty() {
            vec![]
        } else {
            parts.collect()
        })
    };
    Some((parts("cmdline")?, parts("environ").unwrap_or_default()))
}
#[cfg(target_os = "macos")]
fn raw(pid: u32) -> Option<(Parts, Parts)> {
    use std::ffi::{c_int, c_void};
    unsafe extern "C" {
        fn sysctl(
            name: *mut c_int,
            count: u32,
            old: *mut c_void,
            old_len: *mut usize,
            new: *mut c_void,
            new_len: usize,
        ) -> c_int;
    }
    const CTL_KERN: c_int = 1;
    const KERN_PROCARGS2: c_int = 49;
    let mut name = [CTL_KERN, KERN_PROCARGS2, c_int::try_from(pid).ok()?];
    // The most that the system lets a process start with.
    let mut bytes = vec![0_u8; 1024 * 1024];
    let mut len = bytes.len();
    // SAFETY: `name` has three parts, and `len` is the size of `bytes`.
    let failed = unsafe {
        sysctl(
            name.as_mut_ptr(),
            3,
            bytes.as_mut_ptr().cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if failed != 0 {
        return None;
    }
    bytes.truncate(len);
    // How many arguments, the path of the program, zeros, the arguments, the environment.
    let (count, rest) = bytes.split_first_chunk::<4>()?;
    let count = usize::try_from(i32::from_ne_bytes(*count)).ok()?;
    let path = rest.iter().position(|b| *b == 0)?;
    let rest = &rest[path..];
    let rest = &rest[rest.iter().position(|b| *b != 0)?..];
    let mut parts = rest.split(|b| *b == 0).map(<[u8]>::to_vec);
    let args: Parts = parts.by_ref().take(count).collect();
    let env = parts.take_while(|part| !part.is_empty()).collect();
    (args.len() == count).then_some((args, env))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::process::Command;

    fn shell(script: &str, mark: &str) -> Child {
        let mut shell = Command::new("/bin/sh");
        own_group(shell.as_std_mut());
        let shell = shell.args(["-c", script]).env(MARK, mark);
        shell.stdin(Stdio::null()).spawn().unwrap()
    }
    /// A client that has ended. What it started goes on in its group.
    async fn ended(script: &str, mark: &str) -> u32 {
        let mut client = shell(script, mark);
        let id = client.id().unwrap();
        client.wait().await.unwrap();
        assert!(born(id).is_none());
        id
    }
    fn there(group: u32) -> bool {
        everybody().unwrap().iter().any(|(_, of)| *of == group)
    }

    #[tokio::test]
    async fn what_a_client_left_behind_ends_with_it() {
        let mark = format!("left-{}", std::process::id());
        // One takes the mark off, and one does not listen.
        let script = "env -u ZACK_RUN sleep 60 & (trap '' TERM; while :; do sleep 0.1; done) &";
        let group = ended(script, &mark).await;
        let client = format!("{group} earlier");
        assert!(is_left(&client, &mark) && there(group));
        assert!(end_all(std::slice::from_ref(&client), &mark).await);
        assert!(!is_left(&client, &mark) && !there(group));
    }
    #[tokio::test]
    async fn whoever_is_held_does_nothing_and_still_ends() {
        let mark = format!("held-{}", std::process::id());
        let file = std::env::temp_dir().join(&mark);
        // One of them took the mark off.
        let script = format!(
            "env -u ZACK_RUN sh -c 'while :; do echo x >>{0}; sleep 0.02; done' & while :; do echo y >>{0}; sleep 0.02; done",
            file.display()
        );
        let mut client = shell(&script, &mark);
        let born = born(client.id().unwrap()).unwrap();
        let size = || fs::metadata(&file).map_or(0, |m| m.len());
        let moves = async || {
            tokio::time::sleep(Duration::from_millis(400)).await;
            let before = size();
            tokio::time::sleep(Duration::from_millis(400)).await;
            size() > before
        };
        assert!(moves().await);
        hold(&born, &mark, true).await;
        assert!(!moves().await);
        hold(&born, &mark, false).await;
        assert!(moves().await);
        hold(&born, &mark, true).await;
        let begun = Instant::now();
        assert!(end_all(&[born], &mark).await);
        assert!(
            begun.elapsed() < Duration::from_secs(9),
            "it was not asked politely"
        );
        let _ = client.wait().await;
        fs::remove_file(file).unwrap();
    }
    /// An agent can stop everything from inside.
    #[test]
    fn whoever_looks_does_not_see_itself() {
        let me = std::process::id();
        assert!(everybody().unwrap().iter().all(|(pid, _)| *pid != me));
    }
    #[tokio::test]
    async fn a_number_that_somebody_else_has_now_is_left_alone() {
        let mark = format!("mine-{}", std::process::id());
        // Whoever has it is there, or is gone too and left something in its group.
        let mut here = shell("sleep 60; :", "theirs");
        let gone = ended("sleep 60 &", "theirs").await;
        let both = [here.id().unwrap(), gone];
        let mut clients = both.map(|id| format!("{id} earlier")).to_vec();
        clients.extend(["", "0 0", "1 1", "-1 1"].map(String::from));
        assert!(clients.iter().all(|client| !is_left(client, &mark)));
        assert!(end_all(&clients, &mark).await);
        assert!(both.iter().all(|group| there(*group)));
        for group in both {
            end(group, true).await;
        }
        here.wait().await.unwrap();
    }
}
