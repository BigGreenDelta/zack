//! The line between the processes of one user: a named pipe that only this user can open.
use crate::error::{Error, Result};
use std::{
    io,
    path::Path,
    pin::Pin,
    task::{Context, Poll},
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf, ReadHalf, WriteHalf},
    net::windows::named_pipe::{NamedPipeClient, NamedPipeServer},
};

pub enum Line {
    Client(NamedPipeClient),
    Server(NamedPipeServer),
}
pub struct Listener {
    _next: NamedPipeServer,
}
impl Line {
    pub fn into_split(self) -> (ReadHalf<Self>, WriteHalf<Self>) {
        tokio::io::split(self)
    }
}
impl AsyncRead for Line {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Client(pipe) => Pin::new(pipe).poll_read(cx, buf),
            Self::Server(pipe) => Pin::new(pipe).poll_read(cx, buf),
        }
    }
}
impl AsyncWrite for Line {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        match self.get_mut() {
            Self::Client(pipe) => Pin::new(pipe).poll_write(cx, buf),
            Self::Server(pipe) => Pin::new(pipe).poll_write(cx, buf),
        }
    }
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Client(pipe) => Pin::new(pipe).poll_flush(cx),
            Self::Server(pipe) => Pin::new(pipe).poll_flush(cx),
        }
    }
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.poll_flush(cx)
    }
}

/// `path` is the full name of a pipe, `\\.\pipe\...`, or a place that `bind` got.
pub async fn connect(_path: &Path) -> io::Result<Line> {
    Err(io::ErrorKind::Unsupported.into())
}
/// Can be dropped at any time without losing a line.
pub async fn accept(_listener: &mut Listener) -> io::Result<Line> {
    Err(io::ErrorKind::Unsupported.into())
}
/// Called with the listener role held.
pub fn bind(_path: &Path) -> Result<Listener> {
    Err(Error::invalid("not yet on Windows"))
}
/// The place goes with its last process.
pub fn unbind(_: &Path) {}
/// Whether the other side is a process of this user.
pub fn same_user(_line: &Line) -> bool {
    false
}
/// Whether somebody listens on this socket file.
pub fn answers(_path: &Path) -> bool {
    false
}
/// The process that listens on the socket file of another program, if one does and as far as the
/// system tells.
pub async fn listener_at(_path: &Path) -> Option<Option<u32>> {
    None
}
