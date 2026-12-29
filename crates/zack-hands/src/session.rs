//! One session on this machine: its level, its end, and the requests of the other side.

use crate::budget::{Budget, Share};
use crate::clock::Clock;
use crate::errors::Failure;
use crate::exec::{self, Control};
use crate::frame::{self, CANCEL, ERROR, EVENT, Frame, PING, REQUEST, RESULT};
use crate::output::Output;
use crate::staged::StagedWrite;
use crate::{fs, list, process, pty, sys};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::env;
use std::fs::{File, ReadDir};
use std::io::{BufReader, Read, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

pub const PROTOCOL: u64 = 1;
/// Threads for file operations; commands run on their own threads.
const WORKERS: usize = 16;
/// Commands, programs and terminals running at once, beyond which starting one fails with `EMFILE`.
const MAX_COMMANDS: usize = 32;
/// Open handles per session, beyond which opening fails with `EMFILE`.
const MAX_HANDLES: usize = 4096;
/// Replies with larger payloads queue behind command output instead of going first.
const CONTROL_PAYLOAD: usize = 64 * 1024;
pub const PING_INTERVAL: Duration = Duration::from_secs(5);
/// Without a byte from the other side for this long, contact is lost.
pub const SILENCE_LIMIT: Duration = Duration::from_secs(30);
/// How often the end is looked at: a machine that slept past it stops this soon after it wakes up.
const TICK: Duration = Duration::from_secs(1);
/// How long stopping may take before the session says what is left.
const STOP_LIMIT: Duration = Duration::from_secs(5);
/// How long the last word may take to go out over a link that may be dead.
const GOODBYE_LIMIT: Duration = Duration::from_secs(2);
/// In the environment of everything a session starts, so its end also finds what left its process group.
const MARK: &str = "ZACK_HANDS_SESSION";

/// What `Level::Look` allows. Everything else is refused, also what is added later.
const LOOK: &[&str] = &[
    "hello",
    "end",
    "lstat",
    "realpath",
    "open",
    "pread",
    "fstat",
    "opendir",
    "readdir",
    "listFiles",
    "close",
];

/// What the other side may do here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// Read files and folders. Nothing is written, nothing runs.
    Look,
    /// Also write files and run commands, as this user.
    Work,
}

impl Level {
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Look => "look",
            Level::Work => "work",
        }
    }
}

impl std::str::FromStr for Level {
    type Err = String;

    fn from_str(level: &str) -> Result<Level, String> {
        match level {
            "look" => Ok(Level::Look),
            "work" => Ok(Level::Work),
            _ => Err(format!("{level} is no level: look or work")),
        }
    }
}

/// Why a session ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Somebody ended it, here or on the other side.
    Asked,
    /// Its time is over.
    Time,
    /// Nothing came from the other side for 30 seconds.
    Silent,
    /// The connection closed.
    Gone,
}

impl Why {
    pub fn as_str(self) -> &'static str {
        match self {
            Why::Asked => "asked",
            Why::Time => "time",
            Why::Silent => "silent",
            Why::Gone => "gone",
        }
    }
}

/// The session is over. Only with `left == 0` is everything it started known to have stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stopped {
    pub why: Why,
    /// Programs and file operations that did not stop within five seconds, such as a program somebody ran as root.
    pub left: usize,
}

/// One session: what it may do, until when, and everything it started. Clones are the same session, so one can end it
/// while another serves it.
#[derive(Clone)]
pub struct Session(Arc<Inner>);

struct Inner {
    level: Level,
    began: Clock,
    time: Option<Duration>,
    mark: String,
    groups: exec::Groups,
    /// File operations running now.
    working: AtomicUsize,
    /// Commands, programs and terminals running now.
    commands: AtomicUsize,
    /// What the other side sent and what still waits here.
    budget: Arc<Budget>,
    why: Mutex<Option<Why>>,
    ending: Condvar,
    stopped: OnceLock<Stopped>,
}

impl Session {
    /// A session that begins now and ends after `time`, if one is given.
    pub fn new(level: Level, time: Option<Duration>) -> Session {
        Session(Arc::new(Inner {
            level,
            began: Clock::now(),
            time,
            mark: sys::random_name(),
            groups: Default::default(),
            working: AtomicUsize::new(0),
            commands: AtomicUsize::new(0),
            budget: Default::default(),
            why: Mutex::new(None),
            ending: Condvar::new(),
            stopped: OnceLock::new(),
        }))
    }

    /// Ends the session now, whoever serves it, and waits until everything it started has stopped.
    pub fn end(&self) -> Stopped {
        self.stop(Why::Asked)
    }

    /// The time left, `None` without an end.
    pub fn left(&self) -> Option<Duration> {
        let time = self.0.time?;
        Some(time.saturating_sub(self.0.began.elapsed()))
    }

    /// Answers the other side until the session ends, then stops everything it started. A read of `input` may still
    /// wait when this returns: close the stream behind it.
    pub fn serve(
        &self,
        input: impl Read + Send + 'static,
        output: impl Write + Send + 'static,
    ) -> Stopped {
        let replies = Arc::new(Output::default());
        let written = replies.start(output);
        let heard = Arc::new(Mutex::new(Clock::now()));
        let server = Arc::new(Server::new(self.clone(), replies.clone()));
        {
            let (server, session) = (server.clone(), self.clone());
            let mut input = BufReader::with_capacity(1 << 20, Heard::new(input, heard.clone()));
            thread::spawn(move || {
                server.answer(&mut input);
                session.because(Why::Gone);
            });
        }
        let why = self.wait_for_end(&heard, &replies);
        let stopped = self.stop(why);
        // Commands answer once they are gone; what else still waits for this request ends here.
        server.cancel_all();
        let last = json!({ "kind": "ended", "why": stopped.why.as_str(), "left": stopped.left });
        replies.control(Frame::new(EVENT, 0, last));
        replies.close();
        let _ = written.recv_timeout(GOODBYE_LIMIT);
        stopped
    }

    /// Why the session has to end now. Greets the other side meanwhile.
    fn wait_for_end(&self, heard: &Mutex<Clock>, replies: &Output) -> Why {
        let mut pinged = Clock::now();
        let mut why = self.0.why.lock().unwrap();
        loop {
            if let Some(why) = *why {
                return why;
            }
            // Whoever reads no answers cannot say either that this has to stop.
            if replies.lost() {
                return Why::Gone;
            }
            let left = self.left().unwrap_or(TICK);
            if left.is_zero() {
                return Why::Time;
            }
            if heard.lock().unwrap().elapsed() > SILENCE_LIMIT {
                return Why::Silent;
            }
            if pinged.elapsed() >= PING_INTERVAL {
                pinged = Clock::now();
                replies.control(Frame::new(PING, 0, json!({})));
            }
            why = self.0.ending.wait_timeout(why, left.min(TICK)).unwrap().0;
        }
    }

    /// Notes why the session ends; the first reason stays.
    fn because(&self, why: Why) -> Why {
        let why = *self.0.why.lock().unwrap().get_or_insert(why);
        self.0.ending.notify_all();
        why
    }

    /// Whether requests are refused: also when the time is over and nobody has looked yet.
    fn over(&self) -> bool {
        self.0.why.lock().unwrap().is_some() || self.left().is_some_and(|left| left.is_zero())
    }

    /// Refuses everything new, then ends what runs.
    fn stop(&self, why: Why) -> Stopped {
        let why = self.because(why);
        // Whoever comes second waits for the first.
        *self.0.stopped.get_or_init(|| {
            let begun = Clock::now();
            loop {
                exec::end_all(&self.0.groups);
                sys::kill_marked(&self.0.mark_line());
                let left = exec::left(&self.0.groups, &self.0.mark_line())
                    + self.0.working.load(Ordering::SeqCst);
                if left == 0 || begun.elapsed() > STOP_LIMIT {
                    return Stopped { why, left };
                }
                thread::sleep(Duration::from_millis(20));
            }
        })
    }
}

impl Inner {
    fn mark_line(&self) -> String {
        format!("{MARK}={}", self.mark)
    }
}

/// Input that records when bytes last arrived, so a large frame arriving slowly counts as contact.
pub struct Heard<R> {
    inner: R,
    at: Arc<Mutex<Clock>>,
}

impl<R> Heard<R> {
    pub fn new(inner: R, at: Arc<Mutex<Clock>>) -> Heard<R> {
        Heard { inner, at }
    }
}

impl<R: Read> Read for Heard<R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let read = self.inner.read(buffer)?;
        if read > 0 {
            *self.at.lock().unwrap() = Clock::now();
        }
        Ok(read)
    }
}

struct FileHandle {
    file: File,
    path: String,
    /// A failed chunk write poisons a write handle, so later chunks cannot leave a gap.
    failed: AtomicBool,
    /// Chunk writes run one at a time in arrival order, though the client sends several at once.
    serial: Mutex<Serial>,
}

#[derive(Default)]
struct Serial {
    jobs: VecDeque<Job>,
    running: bool,
}

struct DirHandle {
    entries: ReadDir,
    path: String,
}

enum Handle {
    File(Arc<FileHandle>),
    Dir(Arc<Mutex<DirHandle>>),
    Staged(Arc<StagedWrite>),
}

type Job = Box<dyn FnOnce() + Send>;
type Reply = Result<(Value, Vec<u8>), Failure>;

struct Server {
    session: Session,
    output: Arc<Output>,
    handles: Mutex<HashMap<u64, Handle>>,
    next_handle: AtomicU64,
    controls: Mutex<HashMap<u32, Arc<Control>>>,
    terminals: pty::Terminals,
    processes: process::Processes,
}

fn field<'a>(json: &'a Value, key: &str) -> Result<&'a str, Failure> {
    json[key]
        .as_str()
        .ok_or_else(|| Failure::new("EINVAL", format!("missing field {key}")))
}

fn number(json: &Value, key: &str) -> Result<u64, Failure> {
    json[key]
        .as_u64()
        .ok_or_else(|| Failure::new("EINVAL", format!("missing or invalid field {key}")))
}

fn flag(json: &Value, key: &str) -> bool {
    json[key].as_bool().unwrap_or(false)
}

fn op(request: &Frame) -> &str {
    request.json["op"].as_str().unwrap_or_default()
}

/// Commands run on threads of their own and answer after their output.
fn is_command(op: &str) -> bool {
    matches!(op, "exec" | "pty" | "process")
}

/// Input for a running program. Answered by the thread that reads frames, in arrival order: through the worker pool,
/// two writes could swap.
fn is_input(op: &str) -> bool {
    matches!(
        op,
        "ptyWrite" | "ptyResize" | "ptyForeground" | "processWrite" | "processCloseStdin"
    )
}

/// What a request takes of the budget while it waits. Its JSON takes more room here than it did on the stream.
fn cost(request: &Frame) -> usize {
    let payload = request.payload.len();
    payload + 16 * request.size.saturating_sub(payload)
}

impl Server {
    fn new(session: Session, output: Arc<Output>) -> Server {
        Server {
            session,
            output,
            handles: Default::default(),
            next_handle: AtomicU64::new(1),
            controls: Default::default(),
            terminals: Default::default(),
            processes: Default::default(),
        }
    }

    fn hello(&self) -> Value {
        json!({
            "protocol": PROTOCOL,
            "level": self.session.0.level.as_str(),
            "secondsLeft": self.session.left().map(|left| left.as_secs()),
            "os": env::consts::OS,
            "arch": env::consts::ARCH,
            "home": sys::home(),
            "separator": sys::PATH_SEPARATOR,
            "tmpdir": sys::tmpdir(),
            "shell": if cfg!(windows) { "powershell" } else { "bash" },
        })
    }

    /// The one place that decides whether a request may run at all.
    fn allowed(&self, op: &str) -> Result<(), Failure> {
        if self.output.lost() {
            self.session.because(Why::Gone);
        }
        if self.session.over() {
            return Err(Failure::new("ended", "the session is over"));
        }
        if self.session.0.level == Level::Look && !LOOK.contains(&op) {
            return Err(Failure::new(
                "EPERM",
                "this session may only look: it writes nothing and runs nothing",
            ));
        }
        Ok(())
    }

    fn file(&self, json: &Value) -> Result<Arc<FileHandle>, Failure> {
        match self.handles.lock().unwrap().get(&number(json, "handle")?) {
            Some(Handle::File(file)) => Ok(file.clone()),
            Some(_) => Err(Failure::new("EBADF", "not a file handle")),
            None => Err(Failure::new("EBADF", "unknown handle")),
        }
    }

    fn staged(&self, json: &Value) -> Result<Arc<StagedWrite>, Failure> {
        match self.handles.lock().unwrap().get(&number(json, "handle")?) {
            Some(Handle::Staged(staged)) => Ok(staged.clone()),
            Some(_) => Err(Failure::new("EBADF", "not a staged write handle")),
            None => Err(Failure::new("EBADF", "unknown handle")),
        }
    }

    fn insert(&self, handle: Handle) -> Result<u64, Failure> {
        let mut handles = self.handles.lock().unwrap();
        if handles.len() >= MAX_HANDLES {
            return Err(Failure::new("EMFILE", "EMFILE: too many open files"));
        }
        let id = self.next_handle.fetch_add(1, Ordering::Relaxed);
        handles.insert(id, handle);
        Ok(id)
    }

    fn insert_file(&self, file: File, path: &str) -> Result<u64, Failure> {
        self.insert(Handle::File(Arc::new(FileHandle {
            file,
            path: path.to_string(),
            failed: AtomicBool::new(false),
            serial: Mutex::new(Serial::default()),
        })))
    }

    /// Runs one request that `allowed` let through.
    fn run(&self, id: u32, mut request: Frame, control: &Control) -> Reply {
        let plain = |value: Result<Value, Failure>| value.map(|value| (value, Vec::new()));
        let groups = &self.session.0.groups;
        for key in ["path", "to", "cwd"] {
            if let Some(path) = request.json[key].as_str() {
                sys::check_path(path)?;
            }
        }
        if is_command(op(&request)) {
            exec::environment(&request.json)?;
            request.json["env"][MARK] = json!(self.session.0.mark);
        }
        let json = &request.json;
        match op(&request) {
            "hello" => plain(Ok(self.hello())),
            "lstat" => plain(fs::lstat(field(json, "path")?)),
            "realpath" => plain(fs::realpath(field(json, "path")?)),
            "write" if flag(json, "stage") => {
                let path = field(json, "path")?;
                let parents = json["parents"].as_bool().unwrap_or(true);
                let size = number(json, "size")?;
                let budget = &self.session.0.budget;
                let staged = StagedWrite::new(path, parents, size, &request.payload, budget)?;
                let handle = self.insert(Handle::Staged(Arc::new(staged)))?;
                plain(Ok(json!({ "handle": handle })))
            }
            "write" => {
                let path = field(json, "path")?;
                let parents = json["parents"].as_bool().unwrap_or(true);
                let (append, keep) = (flag(json, "append"), flag(json, "keep"));
                if !append && !keep {
                    fs::replace(path, parents, &request.payload)?;
                    return plain(Ok(json!({})));
                }
                let file = fs::write(path, append, parents, &request.payload)?;
                if !keep {
                    return plain(Ok(json!({})));
                }
                plain(Ok(json!({ "handle": self.insert_file(file, path)? })))
            }
            "writeChunk" => {
                let handle = self.file(json)?;
                if handle.failed.load(Ordering::SeqCst) {
                    return Err(Failure::new("EBADF", "an earlier write failed"));
                }
                (&handle.file)
                    .write_all(&request.payload)
                    .map_err(|error| {
                        handle.failed.store(true, Ordering::SeqCst);
                        Failure::io(&error, "write", &handle.path)
                    })?;
                plain(Ok(json!({})))
            }
            "stageChunk" => {
                let staged = self.staged(json)?;
                staged.put(number(json, "offset")?, &request.payload)?;
                plain(Ok(json!({})))
            }
            "commit" => {
                // Taken out under one lock, so a second commit cannot write again; a failed commit leaves nothing to
                // retry, as a failed `write` would.
                let id = number(json, "handle")?;
                let staged = self.staged(json)?;
                if self.handles.lock().unwrap().remove(&id).is_none() {
                    return Err(Failure::new("EBADF", "unknown handle"));
                }
                staged.commit()?;
                plain(Ok(json!({})))
            }
            "truncate" => plain(fs::truncate(field(json, "path")?, number(json, "size")?)),
            "fsync" => plain(fs::fsync(field(json, "path")?)),
            "fsyncdir" => plain(fs::fsync_dir(field(json, "path")?)),
            "rename" => plain(fs::rename(field(json, "path")?, field(json, "to")?)),
            "mkdir" => plain(fs::mkdir(field(json, "path")?, flag(json, "recursive"))),
            "rm" => plain(fs::rm(
                field(json, "path")?,
                flag(json, "recursive"),
                flag(json, "force"),
            )),
            "mkdtemp" => plain(fs::mkdtemp(field(json, "path")?)),
            "open" => {
                let path = field(json, "path")?;
                let (file, info) = fs::open_reader(path, flag(json, "noFollow"))?;
                let handle = self.insert_file(file, path)?;
                plain(Ok(json!({ "handle": handle, "info": info })))
            }
            "pread" => {
                let handle = self.file(json)?;
                let length = (number(json, "length")? as usize).min(frame::MAX_PAYLOAD);
                let offset = number(json, "offset")?;
                let bytes = fs::pread(&handle.file, &handle.path, offset, length)?;
                Ok((json!({}), bytes))
            }
            "fstat" => {
                let handle = self.file(json)?;
                let metadata = handle
                    .file
                    .metadata()
                    .map_err(|error| Failure::io(&error, "fstat", &handle.path))?;
                plain(Ok(fs::info(&handle.path, &metadata)))
            }
            "opendir" => {
                let path = field(json, "path")?;
                let entries =
                    sys::read_dir(path).map_err(|error| Failure::io(&error, "opendir", path))?;
                let path = path.to_string();
                let directory = DirHandle { entries, path };
                let handle = self.insert(Handle::Dir(Arc::new(Mutex::new(directory))))?;
                plain(Ok(json!({ "handle": handle })))
            }
            "readdir" => plain(self.read_dir(json)),
            "listFiles" => list::run(json, &|| {
                control.aborted.load(Ordering::SeqCst) || self.session.over()
            }),
            "close" => {
                let handle = number(json, "handle")?;
                self.handles.lock().unwrap().remove(&handle);
                plain(Ok(json!({})))
            }
            "exec" => plain(exec::run(
                id,
                exec::ExecRequest::from_json(json)?,
                &self.output,
                control,
                groups,
            )),
            "pty" => plain(pty::run(
                id,
                pty::PtyRequest::from_json(json)?,
                &self.output,
                control,
                groups,
                &self.terminals,
            )),
            "process" => plain(process::run(
                id,
                process::ProcessRequest::from_json(json)?,
                &self.output,
                control,
                groups,
                &self.processes,
            )),
            unknown => Err(Failure::new(
                "EINVAL",
                format!("unknown operation {unknown}"),
            )),
        }
    }

    fn read_dir(&self, json: &Value) -> Result<Value, Failure> {
        let max = number(json, "max")?.max(1) as usize;
        // Lock only this directory, so other requests are not held up by a slow listing.
        let dir = match self.handles.lock().unwrap().get(&number(json, "handle")?) {
            Some(Handle::Dir(dir)) => dir.clone(),
            _ => return Err(Failure::new("EBADF", "not a directory handle")),
        };
        let mut dir = dir.lock().unwrap();
        let mut entries = Vec::new();
        let mut done = false;
        let mut size = 0;
        while entries.len() < max && size < frame::MAX_JSON {
            match dir.entries.next() {
                None => {
                    done = true;
                    break;
                }
                Some(Err(error)) => return Err(Failure::io(&error, "readdir", &dir.path)),
                Some(Ok(entry)) => {
                    let entry = fs::dir_entry(&dir.path, &entry.file_name());
                    size += entry.to_string().len();
                    entries.push(entry);
                }
            }
        }
        Ok(json!({ "entries": entries, "done": done }))
    }

    /// Runs what `is_input` names.
    fn steer(&self, request: Frame, share: Share) -> Result<Value, Failure> {
        let (op, json) = (op(&request), &request.json);
        match op {
            "ptyWrite" => pty::write(&self.terminals, json, request.payload, share),
            "ptyResize" => pty::resize(&self.terminals, json),
            "ptyForeground" => pty::foreground(&self.terminals, json),
            "processWrite" => process::write(&self.processes, json, request.payload, share),
            _ => process::close_stdin(&self.processes, json),
        }
    }

    fn respond(&self, id: u32, request: Frame, control: Arc<Control>) {
        let is_command = is_command(op(&request));
        // Counted before the look at the end, so that the end waits for a file operation that got past it.
        let working = &self.session.0.working;
        working.fetch_add(usize::from(!is_command), Ordering::SeqCst);
        let reply = self.allowed(op(&request)).and_then(|()| {
            // A mistake here costs this one answer, not the count of what works or a thread.
            catch_unwind(AssertUnwindSafe(|| self.run(id, request, &control)))
                .unwrap_or_else(|_| Err(Failure::new("EIO", "this request failed inside zack")))
        });
        working.fetch_sub(usize::from(!is_command), Ordering::SeqCst);
        let commands = &self.session.0.commands;
        commands.fetch_sub(usize::from(is_command), Ordering::SeqCst);
        self.controls.lock().unwrap().remove(&id);
        let reply = match reply {
            Ok((json, payload)) => Frame::with_payload(RESULT, id, json, payload),
            Err(failure) => Frame::new(ERROR, id, failure.to_json()),
        };
        // A command's result follows its output; large payloads do not hold up pings and small replies.
        if is_command {
            self.output.bulk(reply);
        } else if reply.payload.len() <= CONTROL_PAYLOAD {
            self.output.control(reply);
        } else {
            self.output.answer(reply);
        }
    }

    fn refuse(&self, id: u32, failure: Failure) {
        self.output
            .control(Frame::new(ERROR, id, failure.to_json()));
    }

    fn cancel_all(&self) {
        for control in self.controls.lock().unwrap().values() {
            control.cancel(false);
        }
    }

    /// Answers requests until the input ends.
    fn answer(self: &Arc<Self>, input: &mut dyn Read) {
        let jobs = start_workers();
        while let Ok(Some(request)) = frame::read_frame(input) {
            let id = request.id;
            match request.kind {
                REQUEST => {
                    if let Err(failure) = self.allowed(op(&request)) {
                        self.refuse(id, failure);
                        continue;
                    }
                    // Answered by the last word of the session.
                    if op(&request) == "end" {
                        self.session.because(Why::Asked);
                        continue;
                    }
                    if request.size - request.payload.len() > frame::MAX_JSON {
                        let failure =
                            Failure::new("EFBIG", "a request takes at most 1 MiB of JSON");
                        self.refuse(id, failure);
                        continue;
                    }
                    let started = self
                        .session
                        .0
                        .budget
                        .share(cost(&request))
                        .and_then(|share| {
                            if !is_input(op(&request)) {
                                return self.start(id, request, share, &jobs);
                            }
                            let json = self.steer(request, share)?;
                            self.output.control(Frame::new(RESULT, id, json));
                            Ok(())
                        });
                    if let Err(failure) = started {
                        self.refuse(id, failure);
                    }
                }
                CANCEL => {
                    let control = self.controls.lock().unwrap().get(&id).cloned();
                    if let Some(control) = control {
                        control.cancel(request.json["mode"].as_str() == Some("kill"));
                    }
                }
                _ => {}
            }
        }
    }

    /// Hands a request to a worker, a command to a thread of its own.
    fn start(
        self: &Arc<Self>,
        id: u32,
        request: Frame,
        share: Share,
        jobs: &Sender<Job>,
    ) -> Result<(), Failure> {
        let is_command = is_command(op(&request));
        // Registered before the request runs, so a cancel right behind it is not lost.
        let control = Arc::new(Control::default());
        {
            let mut controls = self.controls.lock().unwrap();
            // Events of the session carry 0. A second request under one number would take the first one's cancel.
            if id == 0 || controls.contains_key(&id) {
                return Err(Failure::new(
                    "EINVAL",
                    format!("a request with the number {id} is running already"),
                ));
            }
            let commands = &self.session.0.commands;
            if is_command && commands.load(Ordering::SeqCst) >= MAX_COMMANDS {
                return Err(Failure::new(
                    "EMFILE",
                    format!(
                        "{MAX_COMMANDS} commands and terminals already run here, that is the most at once. This one was not started, everything else goes on."
                    ),
                ));
            }
            commands.fetch_add(usize::from(is_command), Ordering::SeqCst);
            controls.insert(id, control.clone());
        }
        let serial = match op(&request) {
            "writeChunk" => self.file(&request.json).ok(),
            _ => None,
        };
        let worker = self.clone();
        let job: Job = Box::new(move || {
            let _share = share;
            worker.respond(id, request, control);
        });
        if is_command {
            thread::Builder::new().spawn(job).map_err(|error| {
                self.controls.lock().unwrap().remove(&id);
                self.session.0.commands.fetch_sub(1, Ordering::SeqCst);
                Failure::new("spawn_error", error.to_string())
            })?;
        } else if let Some(handle) = serial {
            run_in_order(jobs, handle, job);
        } else {
            let _ = jobs.send(job);
        }
        Ok(())
    }
}

fn start_workers() -> Sender<Job> {
    let (jobs, queue) = mpsc::channel::<Job>();
    let queue = Arc::new(Mutex::new(queue));
    for _ in 0..WORKERS {
        let queue: Arc<Mutex<Receiver<Job>>> = queue.clone();
        thread::spawn(move || {
            loop {
                let job = queue.lock().unwrap().recv();
                match job {
                    Ok(job) => job(),
                    Err(_) => return,
                }
            }
        });
    }
    jobs
}

/// Queue `job` behind the handle's earlier chunk writes; one pool job drains the queue.
fn run_in_order(jobs: &Sender<Job>, handle: Arc<FileHandle>, job: Job) {
    let mut serial = handle.serial.lock().unwrap();
    serial.jobs.push_back(job);
    if serial.running {
        return;
    }
    serial.running = true;
    drop(serial);
    let _ = jobs.send(Box::new(move || {
        loop {
            let next = {
                let mut serial = handle.serial.lock().unwrap();
                let next = serial.jobs.pop_front();
                if next.is_none() {
                    serial.running = false;
                }
                next
            };
            match next {
                Some(job) => job(),
                None => return,
            }
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A server that heard these requests, numbered from 1, and whose answers nobody takes.
    fn heard(requests: Vec<Value>) -> Arc<Server> {
        let session = Session::new(Level::Look, None);
        let server = Arc::new(Server::new(session, Default::default()));
        let mut sent = Vec::new();
        for (id, json) in (1..).zip(requests) {
            sent.extend(Frame::new(REQUEST, id, json).encode().unwrap());
        }
        server.answer(&mut sent.as_slice());
        server
    }

    #[test]
    fn content_nobody_takes_does_not_pile_up() {
        let path = env::temp_dir().join(format!("zack-hands-pile-{}", std::process::id()));
        std::fs::write(&path, vec![0; 1 << 20]).unwrap();
        let mut requests = vec![json!({ "op": "open", "path": path })];
        let read = json!({ "op": "pread", "handle": 1, "offset": 0, "length": 1 << 20 });
        requests.extend(vec![read; 64]);
        let server = heard(requests);
        for _ in 0..50 {
            thread::sleep(Duration::from_millis(10));
            assert!(server.output.waiting() <= crate::output::LIMIT);
        }
        server.output.close();
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_folder_is_told_in_pieces_that_fit() {
        let folder = env::temp_dir().join(format!("zack-hands-many-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for number in 0..6000 {
            File::create(folder.join(format!("{number:0200}"))).unwrap();
        }
        let server = heard(Vec::new());
        let entries = sys::read_dir(&folder.to_string_lossy()).unwrap();
        let path = folder.to_string_lossy().into_owned();
        let dir = Handle::Dir(Arc::new(Mutex::new(DirHandle { entries, path })));
        let handle = server.insert(dir).unwrap();
        let (mut told, mut pieces) = (0, 0);
        loop {
            let part = server.read_dir(&json!({ "handle": handle, "max": u32::MAX }));
            let part = part.unwrap();
            assert!(part.to_string().len() < 2 * frame::MAX_JSON);
            told += part["entries"].as_array().unwrap().len();
            pieces += 1;
            if part["done"] == true {
                break;
            }
        }
        assert!(told == 6000 && pieces > 1, "{told} in {pieces}");
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
