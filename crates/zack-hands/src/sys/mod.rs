//! What differs between operating systems: error names, positional reads, temporary directories, opening readers,
//! and starting and killing commands (`spawn`, `Child`, `Group`). Each implementation follows what Node (libuv) does on that system.

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::*;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

/// Where and with which environment a program starts.
pub struct Launch<'a> {
    pub cwd: &'a str,
    pub env: &'a serde_json::Map<String, serde_json::Value>,
    pub inherit_env: bool,
}

/// A started program's stdin: empty, or a pipe this process writes.
pub enum Input {
    Null,
    Pipe,
}

/// How Node opens files: `writeFile` (`w`), `appendFile` (`a`), and `r+` for truncate and fsync. `Change` is Zack's: an
/// existing file is opened for writing and stays as it is.
#[derive(Clone, Copy)]
pub enum OpenMode {
    Write,
    Append,
    ReadWrite,
    Change,
}

/// An error code libuv reports where the system call itself reported another one, such as `ENOTDIR` from a recursive
/// `mkdir` through a file, or `EISDIR` when Windows creates a file where a directory exists.
#[derive(Debug)]
pub struct Synthetic(pub &'static str);

impl std::fmt::Display for Synthetic {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.0)
    }
}

impl std::error::Error for Synthetic {}

pub fn synthetic(code: &'static str) -> std::io::Error {
    std::io::Error::other(Synthetic(code))
}

/// The libuv name of an error: a synthetic code, or the system's code translated per platform.
pub fn error_name(error: &std::io::Error) -> &'static str {
    if let Some(Synthetic(code)) = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<Synthetic>())
    {
        return code;
    }
    os_error_name(error)
}

/// Thirty-two random hex digits, for names (not for secrets).
pub fn random_name() -> String {
    use std::hash::{BuildHasher, RandomState};
    (0..2)
        .map(|half| {
            format!(
                "{:016x}",
                RandomState::new().hash_one((half, std::process::id()))
            )
        })
        .collect()
}
