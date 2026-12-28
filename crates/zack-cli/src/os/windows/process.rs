//! Processes of this user, as far as the system tells about them.
use super::super::{Env, Started};
use std::{io, os::windows::process::CommandExt, process::Command};
use tokio::process::Child;

const CREATE_NEW_PROCESS_GROUP: u32 = 0x200;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn parent_id() -> u32 {
    parent(std::process::id()).unwrap_or_default()
}
/// Only one that began before its child. Numbers are used again, and nobody tells the child.
pub fn parent(_pid: u32) -> Option<u32> {
    None
}
/// This system has no such thing.
pub fn group(_pid: u32) -> Option<u32> {
    None
}
pub fn started(_pid: u32) -> Started {
    Started::Unknown
}
/// A process and when it began, because numbers are used again. `None` once it has ended.
pub fn born(_pid: u32) -> Option<String> {
    None
}
/// The arguments and the environment with which a process of this user was started. It may have
/// changed neither, because no system tells that.
pub fn process(_pid: u32) -> Option<(Vec<String>, Env)> {
    None
}
/// No window, and what happens in the console of the starter does not reach it. It can be ended
/// with all that it starts.
pub fn own_group(command: &mut Command) -> &mut Command {
    command.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP)
}
/// A line of shell that `Paused` needs before the program, if this system has no other way.
pub const GATE: Option<&str> = None;
/// A program that was started and does nothing yet. It ends when this process dies before `go`.
pub struct Paused(());
impl Paused {
    /// The command begins with `GATE`. It gets no input and has its `own_group`.
    pub fn start(_command: &mut tokio::process::Command) -> io::Result<(Child, Self)> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// An error means that nobody knows whether it began.
    pub async fn go(&mut self) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}
/// Ends a process with everything that it started, and what that started. `hard`: without a chance
/// to tidy up.
pub async fn end(_pid: u32, _hard: bool) {}
