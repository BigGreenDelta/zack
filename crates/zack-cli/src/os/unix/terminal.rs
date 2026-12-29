//! A terminal that does not show what is typed.
use crate::error::{Context, Error, Result};
use std::io::Read;

/// The terminal of whoever started this, also where the input is a script. What was typed before this
/// moment answers no question that comes after it.
pub fn person() -> Option<std::fs::File> {
    use std::{ffi::c_int, os::fd::AsRawFd};
    unsafe extern "C" {
        fn tcflush(fd: c_int, queue: c_int) -> c_int;
    }
    let typed = if cfg!(target_os = "macos") { 1 } else { 0 };
    let tty = std::fs::File::open("/dev/tty").ok()?;
    // SAFETY: the descriptor is open for as long as this runs.
    (unsafe { tcflush(tty.as_raw_fd(), typed) } == 0).then_some(tty)
}

/// Whether a process has a terminal, where a person could sit. `None`: this system does not tell.
pub fn has_terminal(pid: u32) -> Option<bool> {
    if cfg!(target_os = "macos") {
        let mut ps = std::process::Command::new("/bin/ps");
        let ps = ps.args(["-o", "tty=", "-p", &pid.to_string()]).output();
        let name = String::from_utf8_lossy(&ps.ok()?.stdout).trim().to_owned();
        return Some(!name.is_empty() && !name.starts_with('?'));
    }
    Some(super::process::stat(pid)?.get(4)? != "0")
}

/// Shows it again when it is dropped.
pub struct Terminal {
    tty: std::fs::File,
    saved: String,
}
impl Terminal {
    fn stty(tty: &std::fs::File, args: &[&str]) -> Result<String> {
        let output = std::process::Command::new("stty")
            .args(args)
            .stdin(tty.try_clone().at("terminal")?)
            .output()
            .at("stty")?;
        if !output.status.success() {
            return Err(Error::invalid(
                "Cannot hide terminal input. Pipe the value in instead.",
            ));
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().into())
    }
    /// Character mode, because line mode cuts pasted input at 4,095 bytes.
    pub fn hide() -> Result<Self> {
        let tty = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/tty")
            .at("terminal")?;
        let saved = Self::stty(&tty, &["-g"])?;
        let hidden = Self { tty, saved };
        Self::stty(&hidden.tty, &["-echo", "-icanon", "min", "1", "time", "0"])?;
        Ok(hidden)
    }
    /// The bytes that are typed, without waiting for the end of a line.
    pub fn typed(&self) -> Result<impl Read + Send + use<>> {
        self.tty.try_clone().at("terminal")
    }
}
impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = Self::stty(&self.tty, &[&self.saved]);
        eprintln!();
    }
}
