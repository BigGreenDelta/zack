//! `pty`: a program in a pseudo-terminal, for interactive terminals. Unlike `exec`, output is the terminal's raw
//! bytes, and the program reads input: `ptyWrite`, `ptyResize` and `ptyForeground` address the running `pty` request by
//! its id.
//!
//! The pseudo-terminal itself differs per system (`unix.rs`: `openpty`; `windows.rs`: the pseudo-console of Windows);
//! both offer the same names: `spawn` and `Pty`.

use crate::budget::Share;
use crate::errors::Failure;
use crate::exec::{Control, Ending, Groups, Message, launch, running, start_waiter};
use crate::frame::{EVENT, Frame};
use crate::output::{Gate, Output};
use crate::sys::PipeWriter;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::fs::File;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::*;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

/// After the program exits, output still arriving is collected until this much silence.
pub const EXIT_GRACE: Duration = Duration::from_millis(100);
/// Largest terminal size accepted, in cells.
const MAX_CELLS: u64 = 4096;

/// What `ptyWrite`, `ptyResize` and `ptyForeground` reach: the terminal of one running `pty` request.
pub struct Terminal {
    /// The bytes and their part of what may wait here.
    input: Sender<(Vec<u8>, Share)>,
    pty: Pty,
}

/// Running terminals by the id of their `pty` request.
pub type Terminals = Arc<Mutex<HashMap<u32, Arc<Terminal>>>>;

pub struct PtyRequest {
    argv: Option<Vec<String>>,
    pub cwd: String,
    env: Map<String, Value>,
    inherit_env: bool,
    pub cols: u16,
    pub rows: u16,
}

/// A program just started in a terminal of its own: the terminal, its output and input, and the program. The
/// output ends once no program holds the terminal, where the system tells: Linux reports `EIO` then.
pub struct Started {
    pub pty: Pty,
    pub reader: File,
    pub writer: PipeWriter<File>,
    pub child: crate::sys::Child,
}

/// What is in front of the terminal, as `ptyForeground` reports it. Unix tells the program from a job; Windows can't.
pub enum Foreground {
    /// The program itself: a shell at its prompt.
    #[cfg_attr(windows, allow(dead_code))]
    Program,
    /// A job the program started (a shell's editor or build): its process group and its leader's name if known.
    #[cfg_attr(windows, allow(dead_code))]
    Job { pid: u32, name: Option<String> },
    /// The system cannot tell (Windows has no process groups): a job may be running.
    #[cfg_attr(unix, allow(dead_code))]
    Unknown,
}

/// `ptyForeground`'s answer: `{ kind: "program" }`, `{ kind: "job", pid, name }` or `{ kind: "unknown" }`.
pub fn foreground_json(foreground: Foreground) -> Value {
    match foreground {
        Foreground::Program => json!({ "kind": "program" }),
        Foreground::Job { pid, name } => json!({ "kind": "job", "pid": pid, "name": name }),
        Foreground::Unknown => json!({ "kind": "unknown" }),
    }
}

fn size(json: &Value, key: &str) -> Result<u16, Failure> {
    match json[key].as_u64() {
        Some(value) if (1..=MAX_CELLS).contains(&value) => Ok(value as u16),
        _ => Err(Failure::new(
            "EINVAL",
            format!("{key} must be between 1 and {MAX_CELLS}"),
        )),
    }
}

impl PtyRequest {
    pub fn from_json(json: &Value) -> Result<PtyRequest, Failure> {
        Ok(PtyRequest {
            argv: crate::exec::argv(json)?,
            cwd: json["cwd"]
                .as_str()
                .ok_or_else(|| Failure::new("EINVAL", "pty needs cwd"))?
                .to_string(),
            env: crate::exec::environment(json)?,
            inherit_env: json["inheritEnv"].as_bool().unwrap_or(true),
            cols: size(json, "cols")?,
            rows: size(json, "rows")?,
        })
    }
}

fn find(terminals: &Terminals, json: &Value) -> Result<Arc<Terminal>, Failure> {
    running(terminals, json, "terminal")
}

/// Queue input for the terminal; it is written in the order it arrives, without holding up other requests.
pub fn write(
    terminals: &Terminals,
    json: &Value,
    payload: Vec<u8>,
    share: Share,
) -> Result<Value, Failure> {
    find(terminals, json)?
        .input
        .send((payload, share))
        .map_err(|_| Failure::new("EBADF", "the terminal has ended"))?;
    Ok(json!({}))
}

/// Change the terminal's size.
pub fn resize(terminals: &Terminals, json: &Value) -> Result<Value, Failure> {
    let terminal = find(terminals, json)?;
    let (cols, rows) = (size(json, "cols")?, size(json, "rows")?);
    terminal.pty.resize(cols, rows)?;
    Ok(json!({}))
}

/// What is in the terminal's foreground (`foreground_json`): the program itself (a shell at its prompt), a job it
/// started (an editor), or unknown.
pub fn foreground(terminals: &Terminals, json: &Value) -> Result<Value, Failure> {
    Ok(foreground_json(find(terminals, json)?.pty.foreground()?))
}

/// Run the program in a new terminal, sending a `started` event and then its output, until it exits.
pub fn run(
    id: u32,
    request: PtyRequest,
    output: &Arc<Output>,
    control: &Control,
    groups: &Groups,
    terminals: &Terminals,
) -> Result<Value, Failure> {
    let (sender, receiver) = mpsc::channel();
    control.attach(sender.clone());
    if control.aborted.load(Ordering::SeqCst) {
        return Err(Failure::new("aborted", "aborted"));
    }
    if !std::path::Path::new(&request.cwd).exists() {
        return Err(Failure::new(
            "spawn_error",
            format!("Working directory does not exist: {}", request.cwd),
        ));
    }
    // When the program exits, what is left in its group (a Unix session, a Windows job) is ended before it is reaped,
    // as the jobs of a terminal that closes are: a background job does not outlive it.
    let (started, registered) = launch(groups, || spawn(&request))?;
    let Started {
        pty,
        reader,
        mut writer,
        child,
    } = started;
    let pid = child.id();
    let (input, inputs) = mpsc::channel::<(Vec<u8>, Share)>();
    terminals
        .lock()
        .unwrap()
        .insert(id, Arc::new(Terminal { input, pty }));
    output.control(Frame::new(
        EVENT,
        id,
        json!({ "kind": "started", "pid": pid }),
    ));

    let stop = Arc::new(AtomicBool::new(false));
    // A thread that cannot start (a task limit) fails the terminal; the started program is killed and reaped.
    let abandon = |mut child: crate::sys::Child, error: std::io::Error| {
        stop.store(true, Ordering::SeqCst);
        registered.end(groups);
        let _ = child.wait();
        terminals.lock().unwrap().remove(&id);
        Failure::new("spawn_error", error.to_string())
    };
    // Like a full pipe: a program that writes faster than the link waits.
    let gate = Gate::new(output);
    let started = {
        let sender = sender.clone();
        let stop = stop.clone();
        let gate = gate.clone();
        thread::Builder::new().spawn(move || {
            crate::sys::read_pipe(reader, &stop, |bytes| {
                gate.pass(bytes.len(), &stop, || {
                    sender.send(Message::Data(0, bytes.to_vec())).is_ok()
                })
            });
            let _ = sender.send(Message::Eof(0));
        })
    };
    let reader = match started {
        Ok(reader) => reader,
        Err(error) => return Err(abandon(child, error)),
    };
    let started = {
        let stop = stop.clone();
        thread::Builder::new().spawn(move || {
            for (bytes, _share) in inputs {
                if !writer.write_all(&bytes, &stop) {
                    return;
                }
            }
        })
    };
    if let Err(error) = started {
        return Err(abandon(child, error));
    }
    let ending = Ending {
        groups: groups.clone(),
        registered,
        keeps: false,
    };
    if let Err((child, error)) = start_waiter(child, ending, sender.clone()) {
        return Err(abandon(child, error));
    }
    drop(sender);

    let mut status = None;
    let mut ended = false;
    let mut idle_until: Option<Instant> = None;
    let mut aborted = false;
    let mut killed = false;
    let kill = |killed: &mut bool| {
        if !*killed {
            *killed = true;
            // Only while its registration stands: the waiter forgets it under the lock before reaping it.
            registered.kill(groups);
        }
    };
    if control.killed.load(Ordering::SeqCst) {
        kill(&mut killed);
    }
    loop {
        if status.is_some() && ended {
            break;
        }
        let wait = match idle_until {
            Some(idle) => {
                let now = Instant::now();
                if now < idle {
                    idle - now
                } else if gate.held() {
                    // Silence while the link holds the reader up is not the end of the output.
                    idle_until = Some(now + EXIT_GRACE);
                    EXIT_GRACE
                } else {
                    // A background job may keep the terminal open after the program exited.
                    break;
                }
            }
            None => Duration::from_secs(3600),
        };
        match receiver.recv_timeout(wait) {
            Ok(Message::Data(_, bytes)) => {
                let read = bytes.len();
                output.bulk(Frame::with_payload(
                    EVENT,
                    id,
                    json!({ "kind": "output" }),
                    bytes,
                ));
                gate.queued(read);
                if status.is_some() {
                    idle_until = Some(Instant::now() + EXIT_GRACE);
                }
            }
            Ok(Message::Eof(_)) => ended = true,
            Ok(Message::Exit(exit)) => {
                status = Some(Ok(exit));
                idle_until = Some(Instant::now() + EXIT_GRACE);
            }
            Ok(Message::WaitFailed(error)) => {
                status = Some(Err(error));
                idle_until = Some(Instant::now());
            }
            Ok(Message::Cancel) => {
                aborted = true;
                kill(&mut killed);
            }
            Ok(Message::Kill) => kill(&mut killed),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    stop.store(true, Ordering::SeqCst);
    // Ending the input channel ends the writer thread; dropping the terminal closes it, after the reader stopped and
    // outside the lock: closing a Windows console waits for its host to exit.
    let terminal = terminals.lock().unwrap().remove(&id);
    let _ = reader.join();
    drop(terminal);
    if aborted {
        return Err(Failure::new("aborted", "aborted"));
    }
    match status {
        Some(Ok(status)) => Ok(json!({ "exitCode": crate::sys::exit_code(status) })),
        Some(Err(error)) => Err(Failure::new("spawn_error", error)),
        None => Err(Failure::new(
            "spawn_error",
            "process did not report its exit",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::read_frame;

    /// A terminal of request 1 running on its own thread, its output collected.
    struct Running {
        output: Arc<Output>,
        writer: thread::JoinHandle<Vec<u8>>,
        result: thread::JoinHandle<Result<Value, Failure>>,
        control: Arc<Control>,
        terminals: Terminals,
    }

    fn start(argv: Option<&[&str]>) -> Running {
        let output = Arc::new(Output::default());
        let writer = {
            let output = output.clone();
            thread::spawn(move || {
                let mut bytes = Vec::new();
                output.run(&mut bytes);
                bytes
            })
        };
        let mut json = json!({ "cwd": crate::sys::tmpdir(), "cols": 80, "rows": 24 });
        if let Some(argv) = argv {
            json["argv"] = json!(argv);
        }
        let request = PtyRequest::from_json(&json).unwrap();
        let control = Arc::new(Control::default());
        let terminals: Terminals = Arc::new(Mutex::new(HashMap::new()));
        let result = {
            let (output, control, terminals) = (output.clone(), control.clone(), terminals.clone());
            thread::spawn(move || {
                let groups = Groups::default();
                run(1, request, &output, &control, &groups, &terminals)
            })
        };
        Running {
            output,
            writer,
            result,
            control,
            terminals,
        }
    }

    impl Running {
        /// Wait until the terminal is registered, as a `ptyWrite` or `ptyResize` after `started` finds it.
        fn target(&self) -> Value {
            let deadline = Instant::now() + Duration::from_secs(30);
            while !self.terminals.lock().unwrap().contains_key(&1) {
                assert!(Instant::now() < deadline, "the terminal did not start");
                thread::sleep(Duration::from_millis(10));
            }
            json!({ "target": 1 })
        }

        /// The request's result and the terminal's output.
        fn finish(self) -> (Result<Value, Failure>, Vec<u8>) {
            let result = self.result.join().unwrap();
            self.output.close();
            let bytes = self.writer.join().unwrap();
            let mut frames = bytes.as_slice();
            let mut output = Vec::new();
            while let Some(frame) = read_frame(&mut frames).unwrap() {
                if frame.json["kind"] == "output" {
                    output.extend(frame.payload);
                }
            }
            (result, output)
        }
    }

    fn share() -> Share {
        Arc::new(crate::budget::Budget::default()).share(0).unwrap()
    }

    fn contains(haystack: &[u8], needle: &[u8]) -> bool {
        haystack
            .windows(needle.len())
            .any(|window| window == needle)
    }

    #[test]
    fn a_program_runs_in_a_terminal_and_reports_its_exit_code() {
        let argv: &[&str] = if cfg!(windows) {
            &["cmd.exe", "/c", "echo hello& exit 3"]
        } else {
            &["sh", "-c", "echo hello; exit 3"]
        };
        let (result, output) = start(Some(argv)).finish();
        assert_eq!(result.unwrap()["exitCode"], 3);
        assert!(contains(&output, b"hello"), "{output:?}");
    }

    #[test]
    fn input_reaches_the_program_and_resizing_works() {
        let argv: &[&str] = if cfg!(windows) { &["cmd.exe"] } else { &["sh"] };
        let running = start(Some(argv));
        let target = running.target();
        let resized = json!({ "target": 1, "cols": 120, "rows": 40 });
        resize(&running.terminals, &resized).unwrap();
        let ask = if cfg!(windows) {
            "mode con\r"
        } else {
            "stty size\r"
        };
        write(&running.terminals, &target, ask.into(), share()).unwrap();
        write(&running.terminals, &target, b"exit 7\r".to_vec(), share()).unwrap();
        let (result, output) = running.finish();
        assert_eq!(result.unwrap()["exitCode"], 7);
        let size: &[u8] = if cfg!(windows) { b"120" } else { b"40 120" };
        assert!(
            contains(&output, size),
            "{}",
            String::from_utf8_lossy(&output)
        );
    }

    // The console host of an older Windows draws the output anew from its screen.
    #[cfg(unix)]
    #[test]
    fn output_is_passed_through_as_the_program_wrote_it() {
        // A link (OSC 8) and a line longer than the terminal is wide: Windows' own console host would rewrite the one
        // and break the other.
        let long = "x".repeat(100);
        let script = format!(
            "printf '\\033]8;;https://example.com\\033\\\\link\\033]8;;\\033\\\\\\n{long}\\n'"
        );
        let (result, output) = start(Some(&["sh", "-c", &script])).finish();
        assert_eq!(result.unwrap()["exitCode"], 0);
        let link = b"\x1b]8;;https://example.com\x1b\\link\x1b]8;;\x1b\\\r\n";
        assert!(
            contains(&output, link),
            "{}",
            String::from_utf8_lossy(&output)
        );
        let line = format!("{long}\r\n");
        assert!(
            contains(&output, line.as_bytes()),
            "{}",
            String::from_utf8_lossy(&output)
        );
    }

    #[test]
    fn the_default_shell_runs() {
        let running = start(None);
        let target = running.target();
        write(&running.terminals, &target, b"exit 4\r".to_vec(), share()).unwrap();
        let (result, _) = running.finish();
        assert_eq!(result.unwrap()["exitCode"], 4);
    }

    #[test]
    fn an_abort_ends_the_program() {
        let argv: &[&str] = if cfg!(windows) { &["cmd.exe"] } else { &["sh"] };
        let running = start(Some(argv));
        running.target();
        running.control.cancel(false);
        let (result, _) = running.finish();
        assert_eq!(result.unwrap_err().code, "aborted");
    }

    #[test]
    fn the_foreground_is_the_program_at_its_prompt_and_unknown_on_windows() {
        let argv: &[&str] = if cfg!(windows) { &["cmd.exe"] } else { &["sh"] };
        let running = start(Some(argv));
        let target = running.target();
        let answer = foreground(&running.terminals, &target).unwrap();
        let expected = if cfg!(windows) {
            json!({ "kind": "unknown" })
        } else {
            json!({ "kind": "program" })
        };
        assert_eq!(answer, expected);
        write(&running.terminals, &target, b"exit\r".to_vec(), share()).unwrap();
        running.finish().0.unwrap();
    }
}
