//! The pseudo-terminal on Windows: a pseudo-console of the system (Windows 10 1809 or later), the program started
//! attached to it in a job of its own (`sys::spawn_in_console`), and its input and output as overlapped pipes.

use super::{Foreground, PtyRequest, Started};
use crate::errors::Failure;
use crate::sys::{self, Flow, Group, Launch, PipeWriter};
use serde_json::{Map, Value};
use std::io;
use std::os::windows::io::AsRawHandle;
use std::path::PathBuf;
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Console::{
    COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole,
};
use windows_sys::core::HRESULT;

/// The pseudo-console, closed when dropped.
pub struct Pty {
    console: HPCON,
}

/// Start the request's program attached to a new pseudo-console of its size.
pub fn spawn(request: &PtyRequest) -> Result<(Started, Group), Failure> {
    let (program, args) = program(request)?;
    let failed = |error: io::Error| Failure::new("spawn_error", error.to_string());
    let (input, console_input) = sys::pipe(Flow::ToChild).map_err(failed)?;
    let input = PipeWriter::new(input).map_err(failed)?;
    let (output, console_output) = sys::pipe(Flow::FromChild).map_err(failed)?;
    let mut console: HPCON = 0;
    // SAFETY: valid pipe handles; the call writes the console's handle.
    result(unsafe {
        CreatePseudoConsole(
            coord(request.cols, request.rows),
            console_input.as_raw_handle() as HANDLE,
            console_output.as_raw_handle() as HANDLE,
            0,
            &mut console,
        )
    })
    .map_err(failed)?;
    // The console has its own copies; ours would keep the output open after it ended.
    drop((console_input, console_output));
    let pty = Pty { console };
    let launch = Launch {
        cwd: &request.cwd,
        env: &request.env,
        inherit_env: request.inherit_env,
    };
    let (child, group) =
        sys::spawn_in_console(&program, &args, &launch, console).map_err(failed)?;
    let started = Started {
        pty,
        reader: output,
        writer: input,
        child,
    };
    Ok((started, group))
}

fn coord(cols: u16, rows: u16) -> COORD {
    // Sizes are at most 4096 cells (`pty`), well within i16.
    COORD {
        X: cols as i16,
        Y: rows as i16,
    }
}

/// A failed HRESULT as the Win32 error it wraps (`HRESULT_FROM_WIN32`), so it gets its libuv name.
fn result(hresult: HRESULT) -> io::Result<()> {
    if hresult >= 0 {
        return Ok(());
    }
    const FACILITY_WIN32: u32 = 7;
    let code = if (hresult as u32 >> 16) & 0x1fff == FACILITY_WIN32 {
        hresult & 0xffff
    } else {
        hresult
    };
    Err(io::Error::from_raw_os_error(code))
}

impl Pty {
    /// Change the console's size; the program sees a buffer size event, or `SIGWINCH` under a POSIX layer.
    pub fn resize(&self, cols: u16, rows: u16) -> Result<(), Failure> {
        // SAFETY: a console `spawn` made and nobody closed yet.
        result(unsafe { ResizePseudoConsole(self.console, coord(cols, rows)) })
            .map_err(|error| Failure::io(&error, "resize", "pty"))
    }

    /// Always unknown: Windows has no process groups, so nothing tells whether a job is in front of the shell.
    pub fn foreground(&self) -> Result<Foreground, Failure> {
        Ok(Foreground::Unknown)
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        // SAFETY: as above; called once.
        unsafe { ClosePseudoConsole(self.console) }
    }
}

/// The program and its arguments: `argv`, found as an `exec` argv command is, or the default shell.
fn program(request: &PtyRequest) -> Result<(String, Vec<String>), Failure> {
    match &request.argv {
        Some(argv) => Ok((
            sys::resolve_program(&argv[0], &request.cwd, &request.env)?,
            argv[1..].to_vec(),
        )),
        None => Ok((default_shell(&request.env), Vec::new())),
    }
}

/// The shell a terminal runs without `argv`, without arguments (Windows has no login shells): PowerShell 7 on `PATH`,
/// else Windows PowerShell. `PATH` alone is searched, not the working directory, which may hold anything.
fn default_shell(env: &Map<String, Value>) -> String {
    let root = sys::variable(env, "SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    sys::path_directories(env)
        .into_iter()
        .map(|directory| directory.join("pwsh.exe"))
        .find(|path| path.is_file())
        .unwrap_or_else(|| {
            PathBuf::from(root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
        })
        .to_string_lossy()
        .into_owned()
}
