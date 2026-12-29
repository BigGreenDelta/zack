//! The side that works on the other machine: requests over any byte stream, their events and answers.

use crate::clock::Clock;
use crate::errors::Failure;
use crate::frame::{self, CANCEL, ERROR, EVENT, Frame, PING, REQUEST, RESULT};
use crate::output::Output;
use crate::session::{Heard, PING_INTERVAL, PROTOCOL, SILENCE_LIMIT, Stopped, Why};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufReader, Read, Write};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

/// Bytes of one request nobody took yet, beyond which it is stopped: the output of the far side has no end.
const UNREAD_LIMIT: usize = 64 * 1024 * 1024;
/// Bytes read or written per request.
const CHUNK: usize = 1024 * 1024;
/// Bytes of the first read of a file: often its beginning is enough.
const FIRST_CHUNK: u64 = 64 * 1024;
/// The largest file `read` hands over as a whole.
const MAX_CONTENT: usize = 64 * 1024 * 1024;

/// The other machine's session. Clones are the same connection.
#[derive(Clone)]
pub struct Client(Arc<Inner>);

struct Inner {
    output: Arc<Output>,
    calls: Mutex<Calls>,
    ended: Condvar,
    next: AtomicU32,
}

#[derive(Default)]
struct Calls {
    waiting: HashMap<u32, (Sender<Frame>, Arc<AtomicUsize>)>,
    /// What the other side said last; `Err` when it was lost before that.
    ended: Option<Result<Stopped, ()>>,
}

/// One running request.
pub struct Call {
    client: Client,
    id: u32,
    frames: Receiver<Frame>,
    unread: Arc<AtomicUsize>,
}

/// What a request sends before its answer.
pub enum Event {
    /// Something on the way: output, or that a program started.
    Event(Frame),
    Done(Frame),
}

impl Client {
    /// Speaks with the session at the other end of a stream. It ends when `input` ends or stays silent for 30 seconds.
    pub fn new(input: impl Read + Send + 'static, output: impl Write + Send + 'static) -> Client {
        let client = Client(Arc::new(Inner {
            output: Default::default(),
            calls: Default::default(),
            ended: Condvar::new(),
            next: AtomicU32::new(1),
        }));
        client.0.output.start(output);
        let heard = Arc::new(Mutex::new(Clock::now()));
        {
            let client = client.clone();
            let mut input = BufReader::with_capacity(1 << 20, Heard::new(input, heard.clone()));
            thread::spawn(move || {
                while let Ok(Some(frame)) = frame::read_frame(&mut input) {
                    client.take(frame);
                }
                client.over(Err(()));
            });
        }
        {
            let client = client.clone();
            thread::spawn(move || {
                while !client.is_over() {
                    client.0.output.control(Frame::new(PING, 0, json!({})));
                    thread::sleep(PING_INTERVAL);
                    if heard.lock().unwrap().elapsed() > SILENCE_LIMIT {
                        client.over(Err(()));
                    }
                }
            });
        }
        client
    }

    /// What the other machine is and what may be done there.
    pub fn hello(&self) -> Result<Value, Failure> {
        let hello = self.ask(json!({ "op": "hello", "protocol": PROTOCOL }), Vec::new())?;
        if hello.json["protocol"] != PROTOCOL {
            return Err(Failure::new(
                "EPROTO",
                "the other machine speaks another version",
            ));
        }
        Ok(hello.json)
    }

    /// Starts a request; its events and its answer come from the call.
    pub fn start(&self, json: Value, payload: Vec<u8>) -> Result<Call, Failure> {
        let (sender, frames) = mpsc::channel();
        let unread = Arc::new(AtomicUsize::new(0));
        let id = self.0.next.fetch_add(1, Ordering::Relaxed);
        let mut calls = self.0.calls.lock().unwrap();
        if calls.ended.is_some() {
            return Err(lost());
        }
        calls.waiting.insert(id, (sender, unread.clone()));
        drop(calls);
        let call = Call {
            client: self.clone(),
            id,
            frames,
            unread,
        };
        let request = Frame::with_payload(REQUEST, id, json, payload);
        self.0.output.request(request)?;
        Ok(call)
    }

    /// Asks and waits for the answer.
    pub fn ask(&self, json: Value, payload: Vec<u8>) -> Result<Frame, Failure> {
        let call = self.start(json, payload)?;
        loop {
            if let Event::Done(frame) = call.next()? {
                return Ok(frame);
            }
        }
    }

    /// The content of a file of at most 64 MiB; `read_to` takes any.
    pub fn read(&self, path: &str) -> Result<Vec<u8>, Failure> {
        let mut content = Vec::new();
        self.read_to(path, |part| {
            content.extend_from_slice(part);
            content.len() <= MAX_CONTENT
        })?;
        if content.len() > MAX_CONTENT {
            return Err(Failure::new(
                "EFBIG",
                format!("{path} is larger than 64 MiB: read a part of it"),
            ));
        }
        Ok(content)
    }

    /// Hands over a file piece by piece, as long as `take` wants more. What is added to the file meanwhile is left out,
    /// so a log that grows has an end, too.
    pub fn read_to(&self, path: &str, mut take: impl FnMut(&[u8]) -> bool) -> Result<(), Failure> {
        let open = self.ask(json!({ "op": "open", "path": path }), Vec::new())?;
        let handle = &open.json["handle"];
        // The files of `/proc` say 0 and have content.
        let size = open.json["info"]["size"].as_u64().filter(|&size| size > 0);
        let (mut offset, mut length) = (0, FIRST_CHUNK);
        let read = loop {
            let wanted = size.map_or(length, |size| length.min(size - offset));
            if wanted == 0 {
                break Ok(());
            }
            let json =
                json!({ "op": "pread", "handle": handle, "offset": offset, "length": wanted });
            match self.ask(json, Vec::new()) {
                Ok(part) => {
                    if part.payload.is_empty() || !take(&part.payload) {
                        break Ok(());
                    }
                    offset += part.payload.len() as u64;
                    length = (length * 2).min(CHUNK as u64);
                }
                Err(failure) => break Err(failure),
            }
        };
        self.close(handle);
        read
    }

    /// Lets go of a file over there. It does with the session at the latest, so a failure means nothing.
    fn close(&self, handle: &Value) {
        let _ = self.ask(json!({ "op": "close", "handle": handle }), Vec::new());
    }

    /// What is in a folder, as `readdir` describes it.
    pub fn entries(&self, path: &str) -> Result<Vec<Value>, Failure> {
        let open = self.ask(json!({ "op": "opendir", "path": path }), Vec::new())?;
        let handle = &open.json["handle"];
        let mut entries = Vec::new();
        let read = loop {
            match self.ask(
                json!({ "op": "readdir", "handle": handle, "max": 1000 }),
                Vec::new(),
            ) {
                Ok(part) => {
                    entries.extend(part.json["entries"].as_array().cloned().unwrap_or_default());
                    if part.json["done"] != false {
                        break Ok(entries);
                    }
                }
                Err(failure) => break Err(failure),
            }
        };
        self.close(handle);
        read
    }

    /// Writes a file and the folders it needs. It changes only once all of the content has arrived.
    pub fn write(&self, path: &str, content: &[u8]) -> Result<(), Failure> {
        self.write_while(path, content, || true)
    }

    /// Like `write`, unless it is no longer `wanted` before all of it is there: then the file stays as it is.
    pub fn write_while(
        &self,
        path: &str,
        content: &[u8],
        wanted: impl Fn() -> bool,
    ) -> Result<(), Failure> {
        let send = |json: Value, payload: &[u8]| match wanted() {
            true => self.ask(json, payload.to_vec()),
            false => Err(Failure::new("aborted", "aborted")),
        };
        let (first, rest) = content.split_at(content.len().min(CHUNK));
        let mut json = json!({ "op": "write", "path": path });
        if rest.is_empty() {
            return send(json, first).map(drop);
        }
        json["stage"] = json!(true);
        json["size"] = json!(content.len());
        let staged = send(json, first)?;
        let handle = &staged.json["handle"];
        let written = (|| {
            for (index, chunk) in rest.chunks(CHUNK).enumerate() {
                let offset = (index + 1) * CHUNK;
                let json = json!({ "op": "stageChunk", "handle": handle, "offset": offset });
                send(json, chunk)?;
            }
            send(json!({ "op": "commit", "handle": handle }), &[]).map(drop)
        })();
        if written.is_err() {
            self.close(handle);
        }
        written
    }

    /// Ends the session over there and waits for its word that everything stopped. An error means that nobody knows:
    /// contact was lost first. The other machine then ends it by itself after 30 seconds.
    pub fn end(&self) -> Result<Stopped, Failure> {
        let id = self.0.next.fetch_add(1, Ordering::Relaxed);
        self.0
            .output
            .control(Frame::new(REQUEST, id, json!({ "op": "end" })));
        self.wait()
    }

    /// Waits until the session is over, however it ends.
    pub fn wait(&self) -> Result<Stopped, Failure> {
        let mut calls = self.0.calls.lock().unwrap();
        loop {
            match calls.ended {
                Some(Ok(stopped)) => return Ok(stopped),
                Some(Err(())) => return Err(lost()),
                None => calls = self.0.ended.wait(calls).unwrap(),
            }
        }
    }

    pub fn is_over(&self) -> bool {
        self.0.calls.lock().unwrap().ended.is_some()
    }

    fn over(&self, ended: Result<Stopped, ()>) {
        let mut calls = self.0.calls.lock().unwrap();
        calls.ended.get_or_insert(ended);
        // Dropping the senders fails every request that still waits.
        calls.waiting.clear();
        self.0.ended.notify_all();
        self.0.output.close();
    }

    fn take(&self, frame: Frame) {
        if frame.kind == EVENT && frame.id == 0 && frame.json["kind"] == "ended" {
            let why = match frame.json["why"].as_str() {
                Some("time") => Why::Time,
                Some("silent") => Why::Silent,
                Some("gone") => Why::Gone,
                _ => Why::Asked,
            };
            // Without a number nobody knows what is left, which is not the same as nothing.
            let left = frame.json["left"].as_u64().unwrap_or(1);
            let left = usize::try_from(left).unwrap_or(usize::MAX);
            return self.over(Ok(Stopped { why, left }));
        }
        let mut calls = self.0.calls.lock().unwrap();
        let id = frame.id;
        let Some((sender, unread)) = calls.waiting.get(&id) else {
            return;
        };
        let answered = matches!(frame.kind, RESULT | ERROR);
        let waiting = unread.fetch_add(frame.size, Ordering::SeqCst);
        let mut given_up = sender.send(frame).is_err();
        if waiting > UNREAD_LIMIT && !answered {
            // Not as if the session were over: whoever reads on learns why there is no more.
            let failure = Failure::new(
                "output_limit",
                "More than 64 MiB of output waited to be read. Only this command was stopped, everything else goes on.",
            );
            let _ = sender.send(Frame::new(ERROR, id, failure.to_json()));
            given_up = true;
        }
        if answered || given_up {
            calls.waiting.remove(&id);
        }
        if given_up && !answered {
            self.0.output.control(Frame::new(CANCEL, id, json!({})));
        }
    }
}

fn lost() -> Failure {
    Failure::new("ended", "the session is over")
}

impl Call {
    /// The number other requests name as `target`: input for a terminal or a program.
    pub fn id(&self) -> u32 {
        self.id
    }

    /// The next event or the answer; waits for it. A refusal is an error.
    pub fn next(&self) -> Result<Event, Failure> {
        self.taken(self.frames.recv().map_err(|_| lost())?)
    }

    /// Like `next`, but `None` when nothing came in time.
    pub fn next_within(&self, time: Duration) -> Option<Result<Event, Failure>> {
        match self.frames.recv_timeout(time) {
            Ok(frame) => Some(self.taken(frame)),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(mpsc::RecvTimeoutError::Disconnected) => Some(Err(lost())),
        }
    }

    fn taken(&self, frame: Frame) -> Result<Event, Failure> {
        self.unread.fetch_sub(frame.size, Ordering::SeqCst);
        match frame.kind {
            RESULT => Ok(Event::Done(frame)),
            ERROR => Err(Failure::from_json(&frame.json)),
            _ => Ok(Event::Event(frame)),
        }
    }

    /// Stops the request; a command is killed and answers `aborted`.
    pub fn cancel(&self) {
        self.client
            .0
            .output
            .control(Frame::new(CANCEL, self.id, json!({})));
    }
}

/// A call nobody waits for any more is stopped.
impl Drop for Call {
    fn drop(&mut self) {
        let waited = self.client.0.calls.lock().unwrap().waiting.remove(&self.id);
        if waited.is_some() {
            self.cancel();
        }
    }
}
