//! `exec`: one command, its output streamed as `output` events; and what the commands of `exec`, `pty` and `process`
//! share: cancellation, starting, reading pipes and reaping, and the end of all of them with the session.

use crate::decode::StreamDecoder;
use crate::errors::Failure;
use crate::frame::{EVENT, Frame};
use crate::output::{Gate, Output};
use crate::sys::{self, Child, Input, Launch};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::process::ExitStatus;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const EXIT_STDIO_GRACE: Duration = Duration::from_millis(100);

/// The groups of the commands this session started: those that run, and what finished ones left in the background.
/// All of them end with the session.
#[derive(Default)]
pub struct Started {
    groups: HashMap<u64, sys::Group>,
    next: u64,
    /// The session is over: nothing starts any more.
    ended: bool,
}
pub type Groups = Arc<Mutex<Started>>;

/// One command's registration in `Groups`, its key there: a later command, even one with the same pid once this one is
/// reaped, gets an entry of its own.
#[derive(Clone, Copy)]
pub struct Registered {
    token: u64,
}

/// Starts a command and registers its group in one step, so the end of the session finds it or it never starts.
pub fn launch<T>(
    groups: &Groups,
    start: impl FnOnce() -> Result<(T, sys::Group), Failure>,
) -> Result<(T, Registered), Failure> {
    let mut started = groups.lock().unwrap();
    if started.ended {
        return Err(Failure::new("ended", "the session is over"));
    }
    let (child, group) = start()?;
    started.next += 1;
    let token = started.next;
    started.groups.insert(token, group);
    Ok((child, Registered { token }))
}

impl Registered {
    /// Ends the command's group while it is registered: whoever reaps the command forgets it first, so on Unix its pid
    /// names no other process here.
    pub fn kill(&self, groups: &Groups) {
        if let Some(group) = groups.lock().unwrap().groups.get(&self.token) {
            group.end();
        }
    }

    /// Reaps the command, which has exited. What it left in the background (`server &`) runs on, as in any shell, but
    /// only until the session ends. All under the registry's lock: once the command is reaped its pid may name another
    /// process, and nobody who looks in `groups` sees it as the command's any more.
    fn settle(&self, groups: &Groups, child: &mut Child) -> std::io::Result<ExitStatus> {
        let mut started = groups.lock().unwrap();
        let status = child.wait();
        if let Some(group) = started.groups.get_mut(&self.token)
            && !group.settle()
        {
            started.groups.remove(&self.token);
        }
        status
    }

    /// Forgets the command if by now nothing of it is left.
    fn tidy(&self, groups: &Groups) {
        let mut started = groups.lock().unwrap();
        if started.groups.get(&self.token).is_some_and(|g| g.is_over()) {
            started.groups.remove(&self.token);
        }
    }

    /// Ends the command's group and forgets this registration, before the command is reaped, so that no kill looking in
    /// `groups` reaches a reused pid. Under the registry's lock: an `end_all` meanwhile waits for it, so a program that
    /// exits right after does not cut it short.
    pub fn end(&self, groups: &Groups) {
        let mut started = groups.lock().unwrap();
        if let Some(group) = started.groups.remove(&self.token) {
            group.end();
        }
    }
}

/// Ends every command and whatever is left of the finished ones. Nothing starts after it.
pub fn end_all(groups: &Groups) {
    let mut started = groups.lock().unwrap();
    started.ended = true;
    for group in started.groups.values() {
        group.end();
    }
}

/// How many processes the commands of this session still have, with those that only carry its `mark`.
pub fn left(groups: &Groups, mark: &str) -> usize {
    sys::left(groups.lock().unwrap().groups.values(), mark)
}

pub enum Message {
    Data(usize, Vec<u8>),
    Eof(usize),
    Exit(ExitStatus),
    WaitFailed(String),
    /// Abort: the command settles as `aborted`.
    Cancel,
    /// Kill without aborting, as `cleanup()` does: the command settles with the killed process's status.
    Kill,
}

/// Cancellation of one request, registered before the request runs so a cancel that arrives first is not lost.
#[derive(Default)]
pub struct Control {
    pub aborted: AtomicBool,
    pub killed: AtomicBool,
    sender: Mutex<Option<Sender<Message>>>,
}

impl Control {
    pub fn cancel(&self, kill: bool) {
        let sender = self.sender.lock().unwrap();
        if kill {
            self.killed.store(true, Ordering::SeqCst);
        } else {
            self.aborted.store(true, Ordering::SeqCst);
        }
        if let Some(sender) = sender.as_ref() {
            let _ = sender.send(if kill { Message::Kill } else { Message::Cancel });
        }
    }

    pub fn attach(&self, sender: Sender<Message>) {
        *self.sender.lock().unwrap() = Some(sender);
    }
}

pub struct ExecRequest {
    pub command: Option<String>,
    pub argv: Option<Vec<String>>,
    pub cwd: String,
    pub env: Map<String, Value>,
    pub inherit_env: bool,
    pub timeout: Option<Duration>,
}

impl ExecRequest {
    pub fn from_json(json: &Value) -> Result<ExecRequest, Failure> {
        Ok(ExecRequest {
            command: json["command"].as_str().map(str::to_string),
            argv: argv(json)?,
            cwd: json["cwd"]
                .as_str()
                .ok_or_else(|| Failure::new("EINVAL", "exec needs cwd"))?
                .to_string(),
            env: environment(json)?,
            inherit_env: json["inheritEnv"].as_bool().unwrap_or(true),
            timeout: json["timeoutMs"].as_u64().map(Duration::from_millis),
        })
    }
}

/// The registration of a program, and what becomes of its group once it exits.
pub struct Ending {
    pub groups: Groups,
    pub registered: Registered,
    /// What it left in the background goes on until the session ends (`exec`), or is ended with it.
    pub keeps: bool,
}

/// Reap `child` on a thread of its own, which sends its exit to `sender`. What the child started is settled as `ending`
/// says before the child is reaped, and before the exit is sent. A thread that cannot start hands the child back with
/// the error, so the caller kills and reaps it.
pub fn start_waiter(
    child: Child,
    ending: Ending,
    sender: Sender<Message>,
) -> Result<(), (Child, std::io::Error)> {
    // The waiter receives the child once it runs, so a waiter that cannot start leaves the child here to reap.
    let (give, take) = mpsc::channel::<Child>();
    let started = thread::Builder::new().spawn(move || {
        let Ok(mut child) = take.recv() else {
            return;
        };
        let status = match sys::wait_for_exit(&mut child) {
            Ok(()) if ending.keeps => ending.registered.settle(&ending.groups, &mut child),
            exited => {
                // After a failed wait, ending the group kills the program, so the reap below still returns.
                ending.registered.end(&ending.groups);
                exited.and(child.wait())
            }
        };
        let _ = sender.send(match status {
            Ok(status) => Message::Exit(status),
            Err(error) => Message::WaitFailed(error.to_string()),
        });
    });
    match started {
        Ok(_) => {
            let _ = give.send(child);
            Ok(())
        }
        Err(error) => Err((child, error)),
    }
}

/// The `env` of a request: absent, or an object.
pub fn environment(json: &Value) -> Result<Map<String, Value>, Failure> {
    match &json["env"] {
        Value::Null => Ok(Map::new()),
        Value::Object(env) => Ok(env.clone()),
        _ => Err(Failure::new("EINVAL", "env must be an object")),
    }
}

/// The `argv` of a request: `None` when absent, else a non-empty array of strings.
pub fn argv(json: &Value) -> Result<Option<Vec<String>>, Failure> {
    match &json["argv"] {
        Value::Null => Ok(None),
        value => value
            .as_array()
            .and_then(|items| {
                items
                    .iter()
                    .map(|item| item.as_str().map(str::to_string))
                    .collect::<Option<Vec<String>>>()
            })
            .filter(|argv| !argv.is_empty())
            .map(Some)
            .ok_or_else(|| Failure::new("EINVAL", "argv must be a non-empty array of strings")),
    }
}

/// The running request a follow-up request names in `target` (`ptyWrite`, `processWrite`, ...); `what` names its kind
/// in the error.
pub fn running<T>(
    requests: &Mutex<HashMap<u32, Arc<T>>>,
    json: &Value,
    what: &str,
) -> Result<Arc<T>, Failure> {
    let target = json["target"]
        .as_u64()
        .ok_or_else(|| Failure::new("EINVAL", "missing field target"))?;
    requests
        .lock()
        .unwrap()
        .get(&(target as u32))
        .cloned()
        .ok_or_else(|| Failure::new("EBADF", format!("no running {what} with this id")))
}

/// Read one pipe on its own thread until it ends or `stop` is set. With `gate`, reading waits while too much output is
/// unsent.
pub fn spawn_reader(
    stream: usize,
    pipe: impl sys::Pipe + Send + 'static,
    sender: Sender<Message>,
    stop: Arc<AtomicBool>,
    gate: Option<Gate>,
) -> std::io::Result<JoinHandle<()>> {
    thread::Builder::new().spawn(move || {
        sys::read_pipe(pipe, &stop, |bytes| {
            let deliver = || sender.send(Message::Data(stream, bytes.to_vec())).is_ok();
            match &gate {
                Some(gate) => gate.pass(bytes.len(), &stop, deliver),
                None => deliver(),
            }
        });
        let _ = sender.send(Message::Eof(stream));
    })
}

fn output_frame(id: u32, stream: &str, text: String) -> Frame {
    let json = json!({ "kind": "output", "stream": stream });
    Frame::with_payload(EVENT, id, json, text.into_bytes())
}

/// Run one command, sending output events for request `id`, until it settles.
pub fn run(
    id: u32,
    request: ExecRequest,
    output: &Arc<Output>,
    control: &Control,
    groups: &Groups,
) -> Result<Value, Failure> {
    run_with(id, request, output, control, groups, EXIT_STDIO_GRACE)
}

/// `grace`: how long the output must be silent after the process exited until nobody waits for more of it.
fn run_with(
    id: u32,
    request: ExecRequest,
    output: &Arc<Output>,
    control: &Control,
    groups: &Groups,
    grace: Duration,
) -> Result<Value, Failure> {
    let (sender, receiver) = mpsc::channel();
    control.attach(sender.clone());
    if control.aborted.load(Ordering::SeqCst) {
        return Err(Failure::new("aborted", "aborted"));
    }
    // A string runs through the shell; argv runs directly.
    let (program, args) = match (&request.command, &request.argv) {
        (Some(command), _) => sys::shell(command),
        (None, Some(argv)) => (
            sys::resolve_program(&argv[0], &request.cwd, &request.env)?,
            argv[1..].to_vec(),
        ),
        (None, None) => return Err(Failure::new("EINVAL", "exec needs command or argv")),
    };
    if !Path::new(&request.cwd).exists() {
        return Err(Failure::new(
            "spawn_error",
            format!("Working directory does not exist: {}", request.cwd),
        ));
    }
    let launch = Launch {
        cwd: &request.cwd,
        env: &request.env,
        inherit_env: request.inherit_env,
    };
    let (mut child, registered) = self::launch(groups, || {
        sys::spawn(&program, &args, &launch, Input::Null)
            .map_err(|error| Failure::new("spawn_error", error.to_string()))
    })?;
    // The process runs once the spawn returns: its run time and the deadline count from here.
    let started = Instant::now();
    let deadline = request.timeout.map(|timeout| started + timeout);
    let stop = Arc::new(AtomicBool::new(false));
    // Like a full pipe: a command that writes faster than the link waits.
    let gate = Gate::new(output);
    // A thread that cannot start (a task limit) fails the command; the started child is killed and reaped. Readers
    // already running see `stop` within 100 ms.
    let abandon = |mut child: Child, error: std::io::Error| {
        stop.store(true, Ordering::SeqCst);
        registered.end(groups);
        let _ = child.wait();
        Failure::new("spawn_error", error.to_string())
    };
    let stdout = child.stdout.take().unwrap();
    if let Err(error) = spawn_reader(0, stdout, sender.clone(), stop.clone(), Some(gate.clone())) {
        return Err(abandon(child, error));
    }
    let stderr = child.stderr.take().unwrap();
    if let Err(error) = spawn_reader(1, stderr, sender.clone(), stop.clone(), Some(gate.clone())) {
        return Err(abandon(child, error));
    }
    let ending = Ending {
        groups: groups.clone(),
        registered,
        keeps: true,
    };
    if let Err((child, error)) = start_waiter(child, ending, sender.clone()) {
        return Err(abandon(child, error));
    }
    drop(sender);

    let mut decoders = [StreamDecoder::new(), StreamDecoder::new()];
    let names = ["stdout", "stderr"];
    let emit = |stream: usize, text: String| {
        if !text.is_empty() {
            output.bulk(output_frame(id, names[stream], text));
        }
    };
    let mut ended = [false, false];
    let mut status: Option<Result<ExitStatus, String>> = None;
    // When the process exited, if before a timeout or abort: then only what it left running held the pipes.
    let mut exited_before_interruption: Option<Duration> = None;
    let mut idle_until: Option<Instant> = None;
    let mut timed_out = false;
    let mut aborted = false;
    let mut killed = false;
    let kill = |killed: &mut bool| {
        if !*killed {
            *killed = true;
            registered.kill(groups);
        }
    };
    if control.killed.load(Ordering::SeqCst) {
        kill(&mut killed);
    }
    loop {
        let now = Instant::now();
        // Node's timer stays armed until the command settles, including the grace period after exit.
        if !timed_out && deadline.is_some_and(|deadline| now >= deadline) {
            timed_out = true;
            kill(&mut killed);
        }
        if status.is_some() && ended[0] && ended[1] {
            break;
        }
        if idle_until.is_some_and(|idle| now >= idle) {
            // Silence while the link holds a reader up is not the end of the output: the pipe may hold more.
            if gate.held() {
                idle_until = Some(now + grace);
            } else {
                // A descendant may hold the pipes open after the process exited; stop waiting for it.
                break;
            }
        }
        let mut wait = Duration::from_secs(3600);
        if let Some(deadline) = deadline.filter(|_| !timed_out) {
            wait = wait.min(deadline.saturating_duration_since(now));
        }
        if let Some(idle) = idle_until {
            wait = wait.min(idle.saturating_duration_since(now));
        }
        match receiver.recv_timeout(wait) {
            Ok(Message::Data(stream, bytes)) => {
                emit(stream, decoders[stream].decode(&bytes, false));
                gate.queued(bytes.len());
                if status.is_some() {
                    idle_until = Some(Instant::now() + grace);
                }
            }
            Ok(Message::Eof(stream)) => ended[stream] = true,
            Ok(Message::Exit(exit)) => {
                if !timed_out && !aborted {
                    exited_before_interruption = Some(started.elapsed());
                }
                status = Some(Ok(exit));
                idle_until = Some(Instant::now() + grace);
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
    // Like Node destroying its streams: readers stop within 100 ms, so the pipes close even if a descendant still holds
    // them.
    stop.store(true, Ordering::SeqCst);
    registered.tidy(groups);
    emit(0, decoders[0].decode(&[], true));
    emit(1, decoders[1].decode(&[], true));
    // A timeout or abort carries, when the process had exited before it, its exit code and run time.
    let interrupted = |code: &str| {
        let mut extra = json!({});
        if let (Some(after), Some(Ok(status))) = (exited_before_interruption, &status) {
            extra["exitCode"] = json!(sys::exit_code(*status));
            extra["exitedAfterMs"] = json!(after.as_millis() as u64);
        }
        Failure::new(code, code).extra(extra)
    };
    if timed_out {
        return Err(interrupted("timeout"));
    }
    if aborted {
        return Err(interrupted("aborted"));
    }
    let status = match status {
        Some(Ok(status)) => status,
        Some(Err(error)) => return Err(Failure::new("spawn_error", error)),
        None => {
            return Err(Failure::new(
                "spawn_error",
                "process did not report its exit",
            ));
        }
    };
    Ok(json!({ "exitCode": sys::exit_code(status) }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::read_frame;

    /// Run `argv` in `cwd` as `exec` request 1 until it settles: its result and its stdout.
    fn exec(
        argv: &[&str],
        cwd: &str,
        timeout: Option<Duration>,
        control: &Control,
    ) -> (Result<Value, Failure>, String) {
        exec_in(&Groups::default(), argv, cwd, timeout, control)
    }

    fn exec_in(
        groups: &Groups,
        argv: &[&str],
        cwd: &str,
        timeout: Option<Duration>,
        control: &Control,
    ) -> (Result<Value, Failure>, String) {
        exec_with(groups, argv, cwd, timeout, control, EXIT_STDIO_GRACE)
    }

    fn exec_with(
        groups: &Groups,
        argv: &[&str],
        cwd: &str,
        timeout: Option<Duration>,
        control: &Control,
        grace: Duration,
    ) -> (Result<Value, Failure>, String) {
        let output = Arc::new(Output::default());
        let writer = {
            let output = output.clone();
            thread::spawn(move || {
                let mut bytes = Vec::new();
                output.run(&mut bytes);
                bytes
            })
        };
        let request = ExecRequest {
            command: None,
            argv: Some(argv.iter().map(|arg| arg.to_string()).collect()),
            cwd: cwd.into(),
            env: Map::new(),
            inherit_env: true,
            timeout,
        };
        let result = run_with(1, request, &output, control, groups, grace);
        output.close();
        let bytes = writer.join().unwrap();
        let mut frames = bytes.as_slice();
        let mut stdout = String::new();
        while let Some(frame) = read_frame(&mut frames).unwrap() {
            if frame.json["stream"] == "stdout" {
                stdout.push_str(&String::from_utf8(frame.payload).unwrap());
            }
        }
        (result, stdout)
    }

    #[test]
    fn a_command_reports_its_exit_code_and_output() {
        let argv: &[&str] = if cfg!(windows) {
            &["cmd.exe", "/c", "echo out& exit 3"]
        } else {
            &["sh", "-c", "echo out; exit 3"]
        };
        let (result, stdout) = exec(argv, &sys::tmpdir(), None, &Control::default());
        assert_eq!(result.unwrap()["exitCode"], 3);
        assert_eq!(stdout.trim(), "out");
    }

    // pi #11613: a timeout after the process exited, while what it left running kept writing, keeps its exit code.
    #[cfg(unix)]
    #[test]
    fn a_timeout_after_the_process_exited_reports_its_exit_code_and_run_time() {
        let script = "(while :; do echo tick; sleep 0.02; done) & sleep 0.2; exit 3";
        let timeout = Some(Duration::from_secs(3));
        // Never silent: a busy machine can keep the writer waiting for longer than the real grace.
        let (result, _) = exec_with(
            &Groups::default(),
            &["sh", "-c", script],
            &sys::tmpdir(),
            timeout,
            &Control::default(),
            Duration::from_secs(3600),
        );
        let failure = result.unwrap_err().to_json();
        assert_eq!(failure["code"], "timeout");
        assert_eq!(failure["exitCode"], 3);
        let after = failure["exitedAfterMs"].as_u64().unwrap();
        // From 100: the shell already runs while `spawn` returns, and the clock starts after that.
        assert!((100..3000).contains(&after), "exited after {after} ms");
    }

    #[cfg(unix)]
    #[test]
    fn a_timeout_while_the_process_runs_reports_no_exit() {
        let timeout = Some(Duration::from_millis(200));
        let (result, _) = exec(
            &["sleep", "5"],
            &sys::tmpdir(),
            timeout,
            &Control::default(),
        );
        let failure = result.unwrap_err().to_json();
        assert_eq!(failure["code"], "timeout");
        assert!(failure.get("exitCode").is_none());
    }

    /// Starts a program that runs for half a minute.
    fn long_running(groups: &Groups) -> Result<(Child, Registered), Failure> {
        let tmpdir = sys::tmpdir();
        let start = Launch {
            cwd: &tmpdir,
            env: &Map::new(),
            inherit_env: true,
        };
        let (program, args) = if cfg!(windows) {
            ("cmd.exe", ["/c", "ping -n 30 127.0.0.1 >nul"].as_slice())
        } else {
            ("sleep", ["30"].as_slice())
        };
        let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        launch(groups, || {
            Ok(sys::spawn(program, &args, &start, Input::Null).unwrap())
        })
    }

    #[test]
    fn a_registration_ends_and_forgets_only_its_own_group() {
        let groups = Groups::default();
        let (mut first_child, first) = long_running(&groups).unwrap();
        let (mut second_child, _) = long_running(&groups).unwrap();
        first.end(&groups);
        first_child.wait().unwrap();
        // Forgotten, the first registration reaches nothing, also once its pid names another program.
        first.kill(&groups);
        thread::sleep(Duration::from_millis(200));
        assert!(
            second_child.try_wait().unwrap().is_none(),
            "the second command runs"
        );
        assert_eq!(groups.lock().unwrap().groups.len(), 1);
        end_all(&groups);
        second_child.wait().unwrap();
        assert!(
            long_running(&groups).is_err(),
            "nothing starts after the end"
        );
    }

    // Once the program is reaped its pid may name another process, so nobody may still take it for the command's: when
    // the exit is told, the command is already forgotten, or what it left goes by its session.
    #[cfg(unix)]
    #[test]
    fn a_command_is_settled_before_anybody_hears_of_its_exit() {
        for (script, kept) in [("true", 0), ("sleep 60 >/dev/null 2>&1 &", 1)] {
            let groups = Groups::default();
            let tmpdir = sys::tmpdir();
            let start = Launch {
                cwd: &tmpdir,
                env: &Map::new(),
                inherit_env: true,
            };
            let args = ["-c".into(), script.into()];
            let spawn = || Ok(sys::spawn("sh", &args, &start, Input::Null).unwrap());
            let (child, registered) = launch(&groups, spawn).unwrap();
            let (sender, receiver) = mpsc::channel();
            let ending = Ending {
                groups: groups.clone(),
                registered,
                keeps: true,
            };
            assert!(start_waiter(child, ending, sender).is_ok());
            assert!(matches!(receiver.recv(), Ok(Message::Exit(_))));
            let started = groups.lock().unwrap();
            assert_eq!(started.groups.len(), kept, "{script}");
            assert!(started.groups.values().all(sys::Group::settled), "{script}");
            drop(started);
            end_all(&groups);
        }
    }

    // Zack: a session on somebody's computer leaves nothing behind, also not what a finished command started.
    #[cfg(unix)]
    #[test]
    fn what_a_command_leaves_in_the_background_ends_with_the_session() {
        let groups = Groups::default();
        let control = Control::default();
        let script = "sleep 60 >/dev/null 2>&1 & echo $!";
        let (result, stdout) = exec_in(
            &groups,
            &["sh", "-c", script],
            &sys::tmpdir(),
            None,
            &control,
        );
        assert_eq!(result.unwrap()["exitCode"], 0);
        let sleeper: i32 = stdout.trim().parse().unwrap();
        // SAFETY: signal 0 only checks that the process exists.
        let runs = || unsafe { libc::kill(sleeper, 0) } == 0;
        assert!(runs(), "it goes on after its command");
        // A command that left nothing is not remembered.
        exec_in(&groups, &["true"], &sys::tmpdir(), None, &control)
            .0
            .unwrap();
        assert_eq!(groups.lock().unwrap().groups.len(), 1);
        end_all(&groups);
        let deadline = Instant::now() + Duration::from_secs(5);
        while runs() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        assert!(!runs(), "it ends with the session");
    }

    /// Commands whose grandchild outlives its parent, which a walk of the process tree from the command's pid misses.
    #[cfg(windows)]
    mod orphans {
        use super::*;
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        use std::process::{Command, Stdio};
        use windows_sys::Win32::Foundation::{FALSE, WAIT_OBJECT_0, WAIT_TIMEOUT};
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess,
            WaitForSingleObject,
        };

        /// The environment variable naming the file `grandchild_process` writes its pid to.
        const PID_FILE: &str = "ZACK_HANDS_TEST_GRANDCHILD_PID";

        /// Not a test: the grandchild the commands below start, this test binary run again. It writes its pid to the
        /// file `PID_FILE` names, then sleeps for a minute. A script interpreter would be slower to start: Windows
        /// PowerShell took over 20 s on CI's ARM runner, past the deadlines of these tests.
        #[test]
        #[ignore = "started by the other tests of this module"]
        fn grandchild_process() {
            let Ok(path) = std::env::var(PID_FILE) else {
                return;
            };
            // Renamed into place, so a reader never sees it half written.
            let draft = format!("{path}.tmp");
            std::fs::write(&draft, std::process::id().to_string()).unwrap();
            std::fs::rename(&draft, &path).unwrap();
            thread::sleep(Duration::from_secs(60));
        }

        /// Starts the grandchild through a `cmd` that exits at once, so its parent is gone.
        const ORPHAN: &str = "cmd /c start \"\" /b %GRANDCHILD%\r\n";

        /// Starts the grandchild as a child of the command.
        const CHILD: &str = "start \"\" /b %GRANDCHILD%\r\n";

        /// Keeps the command running for a minute.
        const WAIT: &str = "ping -n 60 127.0.0.1 >nul\r\n";

        /// A folder with `command.cmd`, which runs `lines`; `%GRANDCHILD%` in them starts `grandchild_process`, which
        /// writes its pid to `pid` in the folder.
        fn scripts(lines: &str) -> String {
            let prefix = std::env::temp_dir().join("zack-hands-orphans-");
            let folder = sys::mkdtemp(&prefix.to_string_lossy()).unwrap();
            let binary = std::env::current_exe().unwrap();
            let grandchild = format!(
                "\"{}\" --ignored --exact exec::tests::orphans::grandchild_process",
                binary.display()
            );
            std::fs::write(
                Path::new(&folder).join("command.cmd"),
                format!(
                    "@echo off\r\nset \"{PID_FILE}=%~dp0pid\"\r\nset GRANDCHILD={grandchild}\r\n{lines}"
                ),
            )
            .unwrap();
            folder
        }

        fn command(folder: &str) -> String {
            format!("{folder}\\command.cmd")
        }

        /// The running grandchild, once it wrote its pid.
        fn grandchild(folder: &str) -> OwnedHandle {
            let path = Path::new(folder).join("pid");
            let deadline = Instant::now() + Duration::from_secs(30);
            loop {
                if let Some(pid) = std::fs::read_to_string(&path)
                    .ok()
                    .and_then(|text| text.trim().parse::<u32>().ok())
                {
                    // SAFETY: a plain process query; the handle is owned from here.
                    let handle =
                        unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, FALSE, pid) };
                    assert!(!handle.is_null(), "the grandchild runs");
                    // SAFETY: a valid process handle this function owns.
                    return unsafe { OwnedHandle::from_raw_handle(handle as _) };
                }
                assert!(Instant::now() < deadline, "the grandchild did not start");
                thread::sleep(Duration::from_millis(50));
            }
        }

        /// Whether `process` has ended within `wait`; one still running is killed, so no test leaves it behind.
        fn ended(process: &OwnedHandle, wait: Duration) -> bool {
            let handle = process.as_raw_handle() as _;
            // SAFETY: a valid process handle.
            let waited = unsafe { WaitForSingleObject(handle, wait.as_millis() as u32) };
            if waited == WAIT_TIMEOUT {
                // SAFETY: as above.
                unsafe {
                    TerminateProcess(handle, 1);
                    WaitForSingleObject(handle, 5000);
                }
            }
            waited == WAIT_OBJECT_0
        }

        #[test]
        fn an_abort_kills_what_the_command_started_also_after_its_parent_exited() {
            let folder = scripts(&format!("{ORPHAN}{WAIT}"));
            let control = Arc::new(Control::default());
            let running = {
                let (folder, control) = (folder.clone(), control.clone());
                thread::spawn(move || {
                    exec(
                        &["cmd.exe", "/c", command(&folder).as_str()],
                        &folder,
                        None,
                        &control,
                    )
                    .0
                })
            };
            let grandchild = grandchild(&folder);
            control.cancel(false);
            assert_eq!(running.join().unwrap().unwrap_err().code, "aborted");
            assert!(ended(&grandchild, Duration::from_secs(5)));
            let _ = std::fs::remove_dir_all(&folder);
        }

        #[test]
        fn a_timeout_kills_what_the_command_started_also_after_its_parent_exited() {
            let folder = scripts(&format!("{ORPHAN}{WAIT}"));
            let running = {
                let folder = folder.clone();
                thread::spawn(move || {
                    let timeout = Some(Duration::from_secs(10));
                    let control = Control::default();
                    exec(
                        &["cmd.exe", "/c", command(&folder).as_str()],
                        &folder,
                        timeout,
                        &control,
                    )
                    .0
                })
            };
            let grandchild = grandchild(&folder);
            assert_eq!(running.join().unwrap().unwrap_err().code, "timeout");
            assert!(ended(&grandchild, Duration::from_secs(5)));
            let _ = std::fs::remove_dir_all(&folder);
        }

        #[test]
        fn what_a_command_leaves_in_the_background_ends_with_the_session() {
            let groups = Groups::default();
            let folder = scripts(ORPHAN);
            let command = command(&folder);
            let argv = ["cmd.exe", "/c", command.as_str()];
            let (result, _) = exec_in(&groups, &argv, &folder, None, &Control::default());
            assert_eq!(result.unwrap()["exitCode"], 0);
            // It starts after the command settled: one killed with the command's job never writes its pid.
            let grandchild = grandchild(&folder);
            end_all(&groups);
            assert!(ended(&grandchild, Duration::from_secs(5)));
            let _ = std::fs::remove_dir_all(&folder);
        }

        #[test]
        fn a_running_command_ends_with_the_daemon() {
            let folder = scripts(&format!("{ORPHAN}{WAIT}"));
            let launch = Launch {
                cwd: &folder,
                env: &Map::new(),
                inherit_env: true,
            };
            let (mut child, group) = sys::spawn(
                "cmd.exe",
                &["/c".into(), command(&folder)],
                &launch,
                Input::Null,
            )
            .unwrap();
            let grandchild = grandchild(&folder);
            // The daemon's handle closes when it ends, however it ends.
            drop(group);
            assert!(ended(&grandchild, Duration::from_secs(5)));
            child.wait().unwrap();
            let _ = std::fs::remove_dir_all(&folder);
        }

        #[test]
        fn ending_a_group_kills_the_programs_children_outside_its_job() {
            // A child outside the job, as a packaged (MSIX) program's are: here one started before the assignment.
            let folder = scripts(&format!("{CHILD}{WAIT}"));
            let mut child = Command::new("cmd.exe")
                .args(["/c", &command(&folder)])
                .current_dir(&folder)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let grandchild = grandchild(&folder);
            let group = sys::group(&child).unwrap();
            group.end();
            assert!(ended(&grandchild, Duration::from_secs(5)));
            child.wait().unwrap();
            let _ = std::fs::remove_dir_all(&folder);
        }
    }
}
