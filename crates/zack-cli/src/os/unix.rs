//! Linux and macOS.
use crate::error::{Context, Result};
use std::{
    ffi::OsString,
    fs::{self, FileType, Metadata},
    io,
    os::{
        fd::AsFd,
        unix::{
            fs::{FileTypeExt, MetadataExt, PermissionsExt},
            process::ExitStatusExt,
        },
    },
    path::{Path, PathBuf},
    process::ExitStatus,
};
use tokio::{
    io::{AsyncWrite, Interest, unix::AsyncFd},
    signal::unix::{Signal, SignalKind, signal},
};

mod channel;
mod clients;
mod process;
pub mod service;
mod terminal;
mod visit;
pub use channel::{
    Line, Listener, accept, answers, bind, bind_in, caller, connect, finish, line_in, listener_at,
    same_user, unbind, unbind_in,
};
pub use clients::{SHOWS_CHANGES, WRAPPERS, lived, machine_id, program_in};
pub use process::{
    GATE, Paused, Tied, born, end, end_all, group, hold, is_bound, is_left, own_group, parent,
    parent_id, process, started, tie,
};
pub use terminal::{Terminal, has_terminal, person};
pub use visit::{
    Held, end_one, end_session, hold_pid, own_session, session_of, shell, shell_line, usual_umask,
};

use super::Stop;

// ---- The person's folders and variables ----

pub fn home() -> Option<OsString> {
    std::env::var_os("HOME").filter(|v| !v.is_empty())
}
/// What stands for `home` in a message.
pub const HOME: &str = "HOME";
/// Zack's folder if no variable of its own names one.
pub fn zack_folder() -> Option<PathBuf> {
    home().map(|home| Path::new(&home).join(".config/zack"))
}
/// What a program that Zack starts gets to know on this system, besides what it gets on all.
pub const HANDED_ON: &[&str] = &[];
/// Names that change how a process loads or runs code on this system, besides those of all.
pub const DANGEROUS: &[&str] = &[];
/// Whether two variables are the same one.
pub fn same_name(one: &str, other: &str) -> bool {
    one == other
}
/// Whether the name of a variable begins like this.
pub fn name_begins(name: &str, start: &str) -> bool {
    name.starts_with(start)
}

// ---- Files ----

pub fn is_socket(kind: FileType) -> bool {
    kind.is_socket()
}
/// The bits that say who may do what.
pub fn mode(meta: &Metadata) -> u32 {
    meta.permissions().mode()
}
/// Whether this user owns it.
pub fn is_mine(meta: &Metadata) -> bool {
    meta.uid() == crate::dir::effective_uid()
}
/// The disk and the file on it. Another file has another one, also under the same name.
pub fn identity(file: &fs::File) -> io::Result<(u64, u64)> {
    let meta = file.metadata()?;
    Ok((meta.dev(), meta.ino()))
}
/// Whether this is a folder, and what changes with every change of it, also with one that nobody wants seen: the file on
/// the disk, its size and its times. Nobody can choose the last one.
pub fn stamp(path: &Path) -> io::Result<(bool, String)> {
    let m = fs::symlink_metadata(path)?;
    let times = (m.mtime(), m.mtime_nsec(), m.ctime(), m.ctime_nsec());
    let stamp = format!("{:?}", (m.dev(), m.ino(), m.size(), times));
    Ok((m.is_dir(), stamp))
}
/// Whoever works here does it as the administrator.
pub fn is_root() -> bool {
    crate::dir::effective_uid() == 0
}
/// Keeps everybody else out of a folder.
pub fn only_mine(folder: &Path) -> Result<()> {
    let mine = fs::Permissions::from_mode(0o700);
    fs::set_permissions(folder, mine).at(folder.display())
}
/// Where a path leads behind all links.
pub fn canonicalize(path: &Path) -> io::Result<PathBuf> {
    fs::canonicalize(path)
}
/// Only Windows keeps others from a file that somebody reads.
pub fn patiently<T>(mut act: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    act()
}
pub fn runnable(file: &Path) -> bool {
    fs::metadata(file).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}
pub fn symlink(target: &Path, link: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

// ---- What a process hears and says ----

/// Where the replies of a server go.
pub trait Out: AsyncWrite + AsFd + Unpin + Send + 'static {}
impl<T: AsyncWrite + AsFd + Unpin + Send + 'static> Out for T {}
/// Waits until something can be written. Whatever is never full, for example a file, has room.
pub async fn room(output: &mut impl Out) {
    let output = output.as_fd();
    // SAFETY: it is borrowed, so it stays open and the same for as long as this looks at it.
    let output = unsafe { AsyncFd::register_with_interest(output, Interest::WRITABLE) };
    if let Ok(output) = output {
        let _ = output.writable().await;
    }
}

/// Hears when this process has to end. From then on the system does not end it by itself.
pub struct Stops {
    interrupt: Signal,
    terminate: Signal,
    hangup: Option<Signal>,
}
impl Stops {
    /// `hangup`: also when the terminal goes away.
    pub fn new(hangup: bool) -> Result<Self> {
        let hear = |kind| signal(kind).at("signal");
        Ok(Self {
            interrupt: hear(SignalKind::interrupt())?,
            terminate: hear(SignalKind::terminate())?,
            hangup: hangup.then(|| hear(SignalKind::hangup())).transpose()?,
        })
    }
    pub async fn next(&mut self) -> Stop {
        let hangup = async {
            match &mut self.hangup {
                Some(hangup) => hangup.recv().await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            _ = self.interrupt.recv() => Stop::Interrupt,
            _ = self.terminate.recv() => Stop::Terminate,
            _ = hangup => Stop::Hangup,
        }
    }
}
/// Tells a child what this process heard.
pub async fn pass_on(stop: Stop, child: u32) {
    let name = match stop {
        Stop::Interrupt => "-INT",
        Stop::Terminate => "-TERM",
        Stop::Hangup => "-HUP",
    };
    let _ = tokio::process::Command::new("kill")
        .args([name, &child.to_string()])
        .status()
        .await;
}
/// The status with which a shell would report the end of a child.
pub fn exit_code(status: ExitStatus) -> u8 {
    match status.code() {
        Some(code) => code as u8,
        None => 128 + status.signal().unwrap_or(0) as u8,
    }
}
/// What unpacks an archive.
pub fn unpacker() -> PathBuf {
    "tar".into()
}
/// The program that a person or a file calls by this name. The system finds it itself.
pub fn program(name: &str) -> PathBuf {
    name.into()
}
