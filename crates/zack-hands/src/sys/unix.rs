//! Linux, macOS and Android.

use super::{Input, Launch, OpenMode};
use crate::errors::Failure;
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::ffi::{CString, OsStr};
use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::os::unix::process::{CommandExt, ExitStatusExt};
pub use std::process::Child;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

/// libuv's name for an OS error.
pub fn os_error_name(error: &io::Error) -> &'static str {
    let Some(errno) = error.raw_os_error() else {
        return "UNKNOWN";
    };
    match errno {
        libc::EPERM => "EPERM",
        libc::ENOENT => "ENOENT",
        libc::EIO => "EIO",
        libc::EBADF => "EBADF",
        libc::EAGAIN => "EAGAIN",
        libc::ENOMEM => "ENOMEM",
        libc::EACCES => "EACCES",
        libc::EBUSY => "EBUSY",
        libc::EEXIST => "EEXIST",
        libc::EXDEV => "EXDEV",
        libc::ENOTDIR => "ENOTDIR",
        libc::EISDIR => "EISDIR",
        libc::EINVAL => "EINVAL",
        libc::ENFILE => "ENFILE",
        libc::EMFILE => "EMFILE",
        libc::ETXTBSY => "ETXTBSY",
        libc::EFBIG => "EFBIG",
        libc::ENOSPC => "ENOSPC",
        libc::EROFS => "EROFS",
        libc::EMLINK => "EMLINK",
        libc::ENAMETOOLONG => "ENAMETOOLONG",
        libc::ENOTEMPTY => "ENOTEMPTY",
        libc::ELOOP => "ELOOP",
        libc::ENOSYS => "ENOSYS",
        libc::ENOTSUP => "ENOTSUP",
        _ => "UNKNOWN",
    }
}

pub const PATH_SEPARATOR: &str = "/";

pub fn read_at(file: &File, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
    file.read_at(buffer, offset)
}

/// Modification time as seconds and nanoseconds since the epoch.
pub fn mtime(metadata: &Metadata) -> (i64, i64) {
    (metadata.mtime(), metadata.mtime_nsec())
}

/// Device and inode, which identify a file across renames.
pub fn identity(metadata: &Metadata) -> (u64, u64) {
    (metadata.dev(), metadata.ino())
}

/// Node's `os.tmpdir()`; Termux's Node falls back to `$PREFIX/tmp`.
pub fn tmpdir() -> String {
    let configured = ["TMPDIR", "TMP", "TEMP"]
        .iter()
        .find_map(|key| std::env::var(key).ok().filter(|value| !value.is_empty()));
    let mut path = configured.unwrap_or_else(|| {
        if cfg!(target_os = "android") {
            format!(
                "{}/tmp",
                std::env::var("PREFIX")
                    .unwrap_or_else(|_| "/data/data/com.termux/files/usr".into())
            )
        } else {
            "/tmp".into()
        }
    });
    if path.len() > 1 && path.ends_with('/') {
        path.pop();
    }
    path
}

pub fn home() -> String {
    std::env::var("HOME").unwrap_or_default()
}

/// `mkdtemp(3)` of `prefix`, as libuv calls it: six random characters from `[A-Za-z0-9]`.
pub fn mkdtemp(prefix: &str) -> io::Result<String> {
    let mut template = prefix.as_bytes().to_vec();
    template.extend_from_slice(b"XXXXXX");
    let template =
        CString::new(template).map_err(|_| io::Error::from_raw_os_error(libc::EINVAL))?;
    let mut buffer = template.into_bytes_with_nul();
    // SAFETY: `buffer` is a NUL-terminated, writable template that mkdtemp fills in place.
    let created = unsafe { libc::mkdtemp(buffer.as_mut_ptr().cast()) };
    if created.is_null() {
        return Err(io::Error::last_os_error());
    }
    buffer.pop();
    Ok(OsStr::from_bytes(&buffer).to_string_lossy().into_owned())
}

/// Open a regular file for positional reads, without blocking on FIFOs and, with `no_follow`, without following a
/// final symbolic link.
pub fn open_reader(path: &str, no_follow: bool) -> Result<File, Failure> {
    let mut flags = libc::O_NONBLOCK;
    if no_follow {
        flags |= libc::O_NOFOLLOW;
    }
    OpenOptions::new()
        .read(true)
        .custom_flags(flags)
        .open(path)
        .map_err(|error| {
            if no_follow && matches!(error.raw_os_error(), Some(libc::ELOOP) | Some(libc::EMLINK)) {
                Failure::new("SYMLINK", "Refusing to follow a symbolic link").path(path)
            } else {
                Failure::io(&error, "open", path)
            }
        })
}

/// Open a file in one of Node's write modes.
pub fn open(path: &str, mode: OpenMode) -> io::Result<File> {
    let mut options = OpenOptions::new();
    match mode {
        OpenMode::Write => options.write(true).create(true).truncate(true),
        OpenMode::Append => options.append(true).create(true),
        OpenMode::ReadWrite => options.read(true).write(true),
        OpenMode::Change => options.write(true),
    };
    options.open(path)
}

/// A directory opened to flush its names: read-only, as POSIX opens one. `O_DIRECTORY` refuses anything else at the
/// open itself (`ENOTDIR`): without it a FIFO would block the open until a writer came.
pub fn open_directory(path: &str) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY)
        .open(path)
}

/// Every path is one of this machine.
pub fn check_path(_path: &str) -> Result<(), Failure> {
    Ok(())
}

/// Whether another file can take the place of this one without losing something: another name of it, its owner, or
/// attributes beyond the usual rights.
pub fn is_replaceable(file: &File) -> bool {
    // SAFETY: only reads.
    let user = unsafe { libc::geteuid() };
    file.metadata()
        .is_ok_and(|of| of.nlink() == 1 && of.uid() == user)
        && !has_attributes(file)
}

/// Extended attributes, such as an access list, except those the system gives every file.
fn has_attributes(file: &File) -> bool {
    const USUAL: [&[u8]; 2] = [b"security.selinux", b"com.apple.provenance"];
    let mut names = vec![0u8; 64 * 1024];
    let (fd, into) = (file.as_raw_fd(), names.as_mut_ptr().cast());
    // SAFETY: a buffer of the given size for the names to go into.
    let size = unsafe {
        #[cfg(target_vendor = "apple")]
        let size = libc::flistxattr(fd, into, names.len(), 0);
        #[cfg(not(target_vendor = "apple"))]
        let size = libc::flistxattr(fd, into, names.len());
        size
    };
    let Ok(size) = usize::try_from(size) else {
        // A file system without them, or more than anybody has.
        return io::Error::last_os_error().raw_os_error() == Some(libc::ERANGE);
    };
    names[..size]
        .split(|&byte| byte == 0)
        .any(|name| !name.is_empty() && !USUAL.contains(&name))
}

/// Gives `to` the group and the rights of `from`.
pub fn copy_rights(from: &File, to: &File) -> io::Result<()> {
    let (old, new) = (from.metadata()?, to.metadata()?);
    if old.gid() != new.gid() {
        std::os::unix::fs::fchown(to, None, Some(old.gid()))?;
    }
    to.set_permissions(old.permissions())
}

/// Puts the file `draft` in the place of the existing `target`, in one step.
pub fn put_in_place(draft: &str, target: &str) -> io::Result<()> {
    std::fs::rename(draft, target)
}

pub fn realpath(path: &str) -> io::Result<String> {
    std::fs::canonicalize(path).map(|resolved| resolved.to_string_lossy().into_owned())
}

pub fn rename(from: &str, to: &str) -> io::Result<()> {
    std::fs::rename(from, to)
}

pub fn remove_file(path: &str) -> io::Result<()> {
    std::fs::remove_file(path)
}

/// A pipe a reader thread can poll, so that it stops when the command settles.
pub trait Pipe: io::Read + std::os::fd::AsRawFd {}
impl<T: io::Read + std::os::fd::AsRawFd> Pipe for T {}

/// Read `pipe` until it ends, `on_data` returns false, or `stop` is set (looked at every 100 ms, also while no output
/// arrives); the pipe closes when this returns.
pub fn read_pipe(mut pipe: impl Pipe, stop: &AtomicBool, mut on_data: impl FnMut(&[u8]) -> bool) {
    let fd = pipe.as_raw_fd();
    // SAFETY: fcntl on a descriptor this thread owns.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
    }
    let mut buffer = vec![0u8; 64 * 1024];
    while !stop.load(Ordering::SeqCst) {
        let mut poll = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one valid pollfd.
        let ready = unsafe { libc::poll(&mut poll, 1, 100) };
        if ready == 0
            || (ready < 0 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted)
        {
            continue;
        }
        if ready < 0 {
            return;
        }
        match pipe.read(&mut buffer) {
            Ok(0) => return,
            Ok(read) => {
                if !on_data(&buffer[..read]) {
                    return;
                }
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) => {}
            Err(_) => return,
        }
    }
}

/// The daemon's end of a pipe a writer thread writes, made nonblocking once, so a write can stop when the program
/// settles.
pub struct PipeWriter<P>(P);

impl<P: io::Write + std::os::fd::AsRawFd> PipeWriter<P> {
    /// Make `pipe` nonblocking; only this process's end of it, not the program's.
    pub fn new(pipe: P) -> io::Result<PipeWriter<P>> {
        let fd = pipe.as_raw_fd();
        // SAFETY: fcntl on a descriptor `pipe` owns.
        unsafe {
            let flags = libc::fcntl(fd, libc::F_GETFL);
            if flags < 0 || libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) < 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(PipeWriter(pipe))
    }

    /// Write all of `bytes`, waiting while the program does not read; false once the pipe is closed or `stop` is set
    /// (looked at every 100 ms, also while the write waits).
    pub fn write_all(&mut self, mut bytes: &[u8], stop: &AtomicBool) -> bool {
        let fd = self.0.as_raw_fd();
        while !bytes.is_empty() {
            if stop.load(Ordering::SeqCst) {
                return false;
            }
            match self.0.write(bytes) {
                Ok(0) => return false,
                Ok(written) => bytes = &bytes[written..],
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    let mut poll = libc::pollfd {
                        fd,
                        events: libc::POLLOUT,
                        revents: 0,
                    };
                    // SAFETY: one valid pollfd.
                    let ready = unsafe { libc::poll(&mut poll, 1, 100) };
                    if ready < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted
                    {
                        return false;
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => return false,
            }
        }
        true
    }
}

/// The program an argv command runs; `Command` searches `PATH` like `execvp`, as libuv does.
pub fn resolve_program(
    program: &str,
    _cwd: &str,
    _env: &Map<String, Value>,
) -> Result<String, Failure> {
    Ok(program.to_string())
}

/// How a string command runs: `bash`, or `sh` where there is none.
pub fn shell(command: &str) -> (String, Vec<String>) {
    let bash = std::path::Path::new("/bin/bash").exists();
    let program = if bash { "/bin/bash" } else { "/bin/sh" };
    (program.into(), vec!["-c".into(), command.into()])
}

/// Arguments, environment and process setup as libuv applies them.
pub fn configure(
    command: &mut Command,
    args: &[String],
    env: &Map<String, Value>,
    inherit_env: bool,
) {
    command.args(args);
    if !inherit_env {
        command.env_clear();
    }
    for (key, value) in env {
        if let Some(value) = value.as_str() {
            command.env(key, value);
        }
    }
    // SAFETY: only async-signal-safe calls between fork and exec.
    unsafe {
        command.pre_exec(|| {
            // A new session, so a kill reaches every descendant; default signal handling and an empty mask, as libuv sets.
            libc::setsid();
            for signal in 1..32 {
                if signal != libc::SIGKILL && signal != libc::SIGSTOP {
                    libc::signal(signal, libc::SIG_DFL);
                }
            }
            let mut mask: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut mask);
            libc::sigprocmask(libc::SIG_SETMASK, &mask, std::ptr::null_mut());
            Ok(())
        });
    }
}

/// Start `program` with piped stdout and stderr, as libuv starts commands (`configure`), with its group (`Group`): a
/// session of its own. It inherits only its fd 0–2: the standard library opens every other descriptor close-on-exec.
pub fn spawn(
    program: &str,
    args: &[String],
    launch: &Launch,
    stdin: Input,
) -> io::Result<(Child, Group)> {
    let mut command = Command::new(program);
    command
        .current_dir(launch.cwd)
        .stdin(match stdin {
            Input::Null => Stdio::null(),
            Input::Pipe => Stdio::piped(),
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure(&mut command, args, launch.env, launch.inherit_env);
    let child = command.spawn()?;
    let group = group(&child);
    Ok((child, group))
}

/// Run `on_signal` with the signal on its own thread when `SIGTERM`, `SIGINT` or `SIGHUP` arrives, instead of dying
/// at once. Call before starting any other thread: threads inherit the blocked signals, so only this one receives
/// them. Commands reset their signal mask before they run.
pub fn on_exit_signal(on_signal: impl FnOnce(i32) + Send + 'static) {
    // SAFETY: a zeroed sigset_t initialized by sigemptyset, and plain signal mask calls.
    let set = unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            libc::sigaddset(&mut set, signal);
        }
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        set
    };
    std::thread::spawn(move || {
        let mut signal = 0;
        // SAFETY: waits for one of the signals blocked above.
        if unsafe { libc::sigwait(&set, &mut signal) } == 0 {
            on_signal(signal);
        }
    });
}

/// Kill the command's session: its process group (or the process if the group is gone), then every other group in the
/// session. Commands start in a session of their own (`setsid`), and a shell with job control puts each background job
/// in a group of its own, so a terminal's `sleep 9 &` is reached too; only what left the session (`setsid`) is not.
/// Call it only while `pid` is not reaped: until then it names no other process, and no other session has its id.
pub fn kill_tree(pid: u32) {
    let pid = pid as i32;
    // SAFETY: plain signal delivery.
    unsafe {
        if libc::kill(-pid, libc::SIGKILL) != 0 {
            libc::kill(pid, libc::SIGKILL);
        }
    }
    kill_session(pid);
}

/// Kill every process of session `pid`.
fn kill_session(pid: i32) {
    // A member may fork while the others are killed: again until none is found, or only the same ones (killed, not
    // reaped yet).
    let mut last = Vec::new();
    for _ in 0..8 {
        let members = session_members(pid);
        if members.is_empty() || members == last {
            return;
        }
        for member in &members {
            // SAFETY: `getsid` only reads.
            kill_member(*member, |member| unsafe { libc::getsid(member) } == pid);
        }
        last = members;
    }
}

/// Kills `member` if it is `still` the one that was found when the signal goes: its pid may name another process
/// since. On Linux a pidfd (`pidfd_open`, Linux 5.3) holds the process while it is checked; without one (an older
/// kernel, Android, whose seccomp may forbid the call, macOS) the check is made right before the signal, a window of a
/// few instructions.
fn kill_member(member: i32, still: impl Fn(i32) -> bool) {
    #[cfg(target_os = "linux")]
    // SAFETY: plain system calls on a descriptor this function owns and closes.
    unsafe {
        let fd = libc::syscall(libc::SYS_pidfd_open, member, 0) as libc::c_int;
        if fd >= 0 {
            // The descriptor names the process `member` named when it was opened: if that one exited and the pid was
            // reused before the check, the signal goes to the gone process and does nothing.
            if still(member) {
                libc::syscall(
                    libc::SYS_pidfd_send_signal,
                    fd,
                    libc::SIGKILL,
                    std::ptr::null::<libc::siginfo_t>(),
                    0,
                );
            }
            libc::close(fd);
            return;
        }
    }
    // SAFETY: plain process queries and signal delivery.
    unsafe {
        if still(member) {
            libc::kill(member, libc::SIGKILL);
        }
    }
}

/// The processes of session `sid`, by their session id.
fn session_members(sid: i32) -> Vec<i32> {
    // SAFETY: `getsid` only reads; a process gone meanwhile answers -1.
    let mut members: Vec<i32> = all_pids()
        .into_iter()
        .filter(|&pid| pid > 0 && unsafe { libc::getsid(pid) } == sid)
        .collect();
    members.sort_unstable();
    members
}

/// Every process id this user may see: `/proc` on Linux and Android.
#[cfg(not(target_vendor = "apple"))]
fn all_pids() -> Vec<i32> {
    std::fs::read_dir("/proc")
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
                .collect()
        })
        .unwrap_or_default()
}

/// Every process id this user may see: the kernel's list on macOS.
#[cfg(target_vendor = "apple")]
fn all_pids() -> Vec<i32> {
    // SAFETY: a null buffer asks for the count; then a buffer of that many (and room for a few new ones) is filled.
    unsafe {
        let count = libc::proc_listallpids(std::ptr::null_mut(), 0);
        if count <= 0 {
            return Vec::new();
        }
        let mut pids = vec![0i32; count as usize + 64];
        let bytes = (pids.len() * std::mem::size_of::<i32>()) as libc::c_int;
        let filled = libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes);
        pids.truncate(filled.max(0) as usize);
        pids
    }
}

/// Whether the process still runs: one that ended keeps its pid until its parent takes notice.
#[cfg(not(target_vendor = "apple"))]
fn runs(pid: i32) -> bool {
    // The state follows the name, which is in brackets and may hold anything.
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        stat.rsplit(") ")
            .next()
            .is_some_and(|rest| !rest.starts_with('Z'))
    })
}

#[cfg(target_vendor = "apple")]
fn runs(pid: i32) -> bool {
    // SAFETY: a correctly sized struct for the call to fill.
    unsafe {
        let mut info: libc::proc_bsdinfo = std::mem::zeroed();
        let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
        let info_of = (&mut info as *mut libc::proc_bsdinfo).cast();
        let filled = libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, info_of, size);
        if filled == size {
            return info.pbi_status != libc::SZOMB;
        }
        // Another user's process, or none.
        libc::kill(pid, 0) != 0 && io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
}

/// The environment `pid` started with, `None` for other users' processes.
#[cfg(not(target_vendor = "apple"))]
fn environment(pid: i32) -> Option<Vec<u8>> {
    std::fs::read(format!("/proc/{pid}/environ")).ok()
}

/// The environment `pid` started with, `None` for other users' processes.
#[cfg(target_vendor = "apple")]
fn environment(pid: i32) -> Option<Vec<u8>> {
    let mut name = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut size = 0;
    // SAFETY: a null buffer asks for the size; then a buffer of that size is filled.
    unsafe {
        let null = std::ptr::null_mut();
        if libc::sysctl(name.as_mut_ptr(), 3, null, &mut size, null, 0) != 0 {
            return None;
        }
        let mut buffer = vec![0u8; size];
        let into = buffer.as_mut_ptr().cast();
        if libc::sysctl(name.as_mut_ptr(), 3, into, &mut size, null, 0) != 0 {
            return None;
        }
        buffer.truncate(size);
        behind_arguments(&buffer).map(<[u8]>::to_vec)
    }
}

/// The environment in what macOS tells about a process: the number of arguments, the program, zeros, the arguments and
/// then the environment. A mark that somebody only gave as an argument is none.
#[cfg(any(target_vendor = "apple", test))]
fn behind_arguments(told: &[u8]) -> Option<&[u8]> {
    let (count, rest) = told.split_first_chunk::<4>()?;
    let program = rest.iter().position(|&byte| byte == 0)?;
    let zeros = rest[program..].iter().position(|&byte| byte != 0)?;
    let mut rest = &rest[program + zeros..];
    for _ in 0..i32::from_ne_bytes(*count) {
        let end = rest.iter().position(|&byte| byte == 0)?;
        rest = &rest[end + 1..];
    }
    Some(rest)
}

/// The running processes that started with `mark` (`NAME=value`) in their environment, wherever they went since.
fn marked(mark: &str) -> Vec<i32> {
    let mut pids = all_pids();
    pids.retain(|&pid| pid > 0 && is_marked(pid, mark) && runs(pid));
    pids
}

fn is_marked(pid: i32, mark: &str) -> bool {
    environment(pid).is_some_and(|environment| {
        environment
            .split(|&byte| byte == 0)
            .any(|entry| entry == mark.as_bytes())
    })
}

/// Kills what `marked` finds.
pub fn kill_marked(mark: &str) {
    for pid in marked(mark) {
        kill_member(pid, |pid| is_marked(pid, mark));
    }
}

/// The process group (and session) of an `exec` command, a `process` program or a terminal's program.
pub struct Group {
    pid: u32,
    /// The program was reaped. What it left in its session still goes by its id.
    settled: bool,
}

/// The group of a program just started in a session of its own (`configure`, or a terminal's start).
pub fn group(child: &Child) -> Group {
    Group {
        pid: child.id(),
        settled: false,
    }
}

impl Group {
    /// Kill what is left in the group, the program too if it still runs. Before the program is reaped its pid names no
    /// other process. Afterwards the system keeps the number as long as the session has a member, so a process that has
    /// it means that the session is gone.
    pub fn end(&self) {
        if !self.settled {
            kill_tree(self.pid);
        } else if !self.reused() {
            kill_session(self.pid as i32);
        }
    }

    fn reused(&self) -> bool {
        // SAFETY: signal 0 only checks that the process exists.
        self.settled
            && (unsafe { libc::kill(self.pid as i32, 0) } == 0
                || io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH))
    }

    /// The processes left in the group.
    fn left(&self) -> Vec<i32> {
        if self.reused() {
            return Vec::new();
        }
        let mut members = session_members(self.pid as i32);
        members.retain(|&pid| runs(pid));
        members
    }

    /// The program was reaped. Whether it left anything running.
    pub fn settle(&mut self) -> bool {
        self.settled = true;
        !self.left().is_empty()
    }

    #[cfg(test)]
    pub fn settled(&self) -> bool {
        self.settled
    }

    /// Whether the program was reaped and nothing it left runs any more.
    pub fn is_over(&self) -> bool {
        self.settled && self.left().is_empty()
    }
}

/// How many processes are left in the groups or carry `mark`, each counted once.
pub fn left<'a>(groups: impl Iterator<Item = &'a Group>, mark: &str) -> usize {
    let mut pids: HashSet<i32> = groups.flat_map(Group::left).collect();
    pids.extend(marked(mark));
    pids.len()
}

/// Wait until `child` has exited, leaving it unreaped: its pid, which is its group's id, names no other process until it
/// is reaped.
pub fn wait_for_exit(child: &mut Child) -> io::Result<()> {
    loop {
        // SAFETY: a zeroed siginfo_t for waitid to fill; WNOWAIT leaves the program unreaped.
        let waited = unsafe {
            let mut info: libc::siginfo_t = std::mem::zeroed();
            libc::waitid(
                libc::P_PID,
                child.id() as libc::id_t,
                &mut info,
                libc::WEXITED | libc::WNOWAIT,
            )
        };
        if waited == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

/// A process killed by a signal has no exit code; report 128 + the signal, as the shell does.
pub fn exit_code(status: ExitStatus) -> i64 {
    i64::from(
        status
            .code()
            .unwrap_or_else(|| 128 + status.signal().unwrap_or(0)),
    )
}

pub fn read_dir(path: &str) -> io::Result<std::fs::ReadDir> {
    std::fs::read_dir(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::time::{Duration, Instant};

    #[test]
    fn what_is_left_counts_each_process_once_and_no_dead_one() {
        let start = |mark: &str, script: &str| {
            let mut command = Command::new("/bin/sh");
            command.env("ZACK_HANDS_TEST", mark);
            let args = ["-c".to_string(), script.to_string()];
            configure(&mut command, &args, &Map::new(), true);
            command.spawn().unwrap()
        };
        let mark = format!("left-{}", std::process::id());
        let line = format!("ZACK_HANDS_TEST={mark}");
        // It runs, is in a group and carries the mark.
        let mut runs = start(&mark, "exec sleep 60");
        // It ended and nobody took notice yet.
        let mut ended = start(&mark, "exit 0");
        wait_for_exit(&mut ended).unwrap();
        // Only an argument of it looks like the mark.
        let mut other = Command::new("sleep").arg("60").arg0(&line).spawn().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while left([].iter(), &line) != 1 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        let groups = [group(&runs), group(&ended)];
        assert_eq!(left(groups.iter(), &line), 1);
        assert_eq!(marked(&line), [runs.id() as i32]);
        for child in [&mut runs, &mut ended, &mut other] {
            let _ = child.kill();
            child.wait().unwrap();
        }
        assert_eq!(left([].iter(), &line), 0);
    }

    #[test]
    fn the_environment_starts_behind_the_arguments() {
        let mut told = 2i32.to_ne_bytes().to_vec();
        told.extend(b"/bin/x\0\0\0\0x\0MARK=1\0A=b\0MARK=2\0");
        assert_eq!(behind_arguments(&told).unwrap(), b"A=b\0MARK=2\0");
        assert_eq!(behind_arguments(b"\x02\0\0\0/bin/x"), None);
        assert_eq!(behind_arguments(b""), None);
    }

    #[test]
    fn ending_a_group_kills_what_the_program_left_running() {
        // A wrapper that starts a background process in its group, prints its pid and exits, as `npx` can.
        let mut command = Command::new("/bin/sh");
        command.stdout(Stdio::piped());
        let script = "sleep 30 </dev/null >/dev/null 2>&1 & echo $!";
        configure(
            &mut command,
            &["-c".to_string(), script.to_string()],
            &Map::new(),
            true,
        );
        let mut child = command.spawn().unwrap();
        let group = group(&child);
        let mut stdout = String::new();
        child
            .stdout
            .take()
            .unwrap()
            .read_to_string(&mut stdout)
            .unwrap();
        let sleeper: i32 = stdout.trim().parse().unwrap();
        wait_for_exit(&mut child).unwrap();
        group.end();
        assert!(child.wait().unwrap().success());
        // The killed sleeper is an orphan; it is gone once init has reaped it.
        let deadline = Instant::now() + Duration::from_secs(5);
        // SAFETY: signal 0 only checks that the process exists.
        while unsafe { libc::kill(sleeper, 0) } == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        // SAFETY: as above.
        assert_ne!(unsafe { libc::kill(sleeper, 0) }, 0);
    }

    #[test]
    fn killing_a_session_kills_its_jobs_in_groups_of_their_own() {
        // A shell with job control, as a terminal's is: its background job gets a process group of its own (bash: a
        // POSIX `sh` may not do job control without a terminal).
        let mut command = Command::new("bash");
        command.stdout(Stdio::piped());
        let script = "set -m; sleep 30 </dev/null >/dev/null 2>&1 & echo $!; wait";
        configure(
            &mut command,
            &["-c".to_string(), script.to_string()],
            &Map::new(),
            true,
        );
        let mut child = command.spawn().unwrap();
        let mut line = Vec::new();
        let mut stdout = child.stdout.take().unwrap();
        let mut byte = [0u8; 1];
        while stdout.read(&mut byte).unwrap() == 1 && byte[0] != b'\n' {
            line.push(byte[0]);
        }
        let job: i32 = String::from_utf8(line).unwrap().trim().parse().unwrap();
        // SAFETY: plain process queries.
        assert_ne!(
            unsafe { libc::getpgid(job) },
            child.id() as i32,
            "the job has a group of its own"
        );
        kill_tree(child.id());
        let _ = child.wait();
        let deadline = Instant::now() + Duration::from_secs(5);
        // SAFETY: signal 0 only checks that the process exists.
        while unsafe { libc::kill(job, 0) } == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        // SAFETY: as above.
        assert_ne!(
            unsafe { libc::kill(job, 0) },
            0,
            "the job ended with its session"
        );
    }
}
