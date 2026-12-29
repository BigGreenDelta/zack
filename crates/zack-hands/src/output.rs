//! The single writer of the stream. Small frames (results, errors, pings, the end) always go before bulk command
//! output, so a slow link delays output but never a cancel's result or a ping. What waits to be sent is bounded: readers
//! of commands and whoever answers with content wait while too much of it is unsent, which slows a command down like a
//! full pipe would. If the stream breaks, or the other side takes nothing at all, it is `lost`.

use crate::errors::Failure;
use crate::frame::Frame;
use std::collections::VecDeque;
use std::io::{BufWriter, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

/// Unsent bytes above which whoever has more waits.
pub const LIMIT: usize = 4 * 1024 * 1024;
/// Bytes that a command's readers read and that are not queued yet, above which they wait.
const READ_LIMIT: usize = 1024 * 1024;
/// Unsent bytes of frames that wait for nothing, above which the other side counts as gone: it reads no answer.
const LOST: usize = 32 * 1024 * 1024;

#[derive(Default)]
struct Queue {
    frames: VecDeque<Vec<u8>>,
    bytes: usize,
}

impl Queue {
    fn push(&mut self, frame: Vec<u8>) {
        self.bytes += frame.len();
        self.frames.push_back(frame);
    }

    fn pop(&mut self) -> Option<Vec<u8>> {
        let frame = self.frames.pop_front()?;
        self.bytes -= frame.len();
        Some(frame)
    }

    /// Whether `bytes` more fit. A frame larger than the limit goes alone.
    fn has_room(&self, bytes: usize) -> bool {
        self.frames.is_empty() || self.bytes + bytes <= LIMIT
    }
}

#[derive(Default)]
struct Queues {
    control: Queue,
    bulk: Queue,
    /// Nothing more is taken; what waits still goes out.
    closed: bool,
    /// Nothing goes out any more.
    lost: bool,
}

#[derive(Default)]
pub struct Output {
    queues: Mutex<Queues>,
    /// Signalled when a frame is queued or the output closes.
    queued: Condvar,
    /// Signalled when bytes were written.
    drained: Condvar,
}

impl Output {
    /// Queues a small frame, which goes before all bulk ones.
    pub fn control(&self, frame: Frame) {
        if let Ok(frame) = frame.encode() {
            self.push_or_lose(frame, |queues| &mut queues.control);
        }
    }

    /// Queues a request before bulk ones and in its order, once there is room for it.
    pub fn request(&self, frame: Frame) -> Result<(), Failure> {
        self.push_with_room(frame.encode()?, |queues| &mut queues.control);
        Ok(())
    }

    /// Queues output of a command. Its readers wait for room (`Gate`), so that it can be cancelled meanwhile.
    pub fn bulk(&self, frame: Frame) {
        if let Ok(frame) = frame.encode() {
            self.push_or_lose(frame, |queues| &mut queues.bulk);
        }
    }

    /// Queues an answer with content behind command output, once there is room for it.
    pub fn answer(&self, frame: Frame) {
        if let Ok(frame) = frame.encode() {
            self.push_with_room(frame, |queues| &mut queues.bulk);
        }
    }

    fn push_or_lose(&self, frame: Vec<u8>, queue: impl Fn(&mut Queues) -> &mut Queue) {
        let mut queues = self.queues.lock().unwrap();
        if queue(&mut queues).bytes + frame.len() > LOST {
            return self.lose(queues);
        }
        self.push(&mut queues, frame, queue);
    }

    fn push_with_room(&self, frame: Vec<u8>, queue: impl Fn(&mut Queues) -> &mut Queue) {
        let mut queues = self.queues.lock().unwrap();
        while !queue(&mut queues).has_room(frame.len()) && !queues.closed {
            queues = self.drained.wait(queues).unwrap();
        }
        self.push(&mut queues, frame, queue);
    }

    fn push(&self, queues: &mut Queues, frame: Vec<u8>, queue: impl Fn(&mut Queues) -> &mut Queue) {
        if !queues.closed {
            queue(queues).push(frame);
            self.queued.notify_one();
        }
    }

    /// Wait while more than the limit is unsent, or `read` and not queued yet, unless `stop` is set.
    fn wait_for_room(&self, read: &AtomicUsize, stop: &AtomicBool) {
        let mut queues = self.queues.lock().unwrap();
        while (queues.bulk.bytes > LIMIT || read.load(Ordering::SeqCst) > READ_LIMIT)
            && !queues.closed
            && !stop.load(Ordering::SeqCst)
        {
            queues = self
                .drained
                .wait_timeout(queues, Duration::from_millis(100))
                .unwrap()
                .0;
        }
    }

    /// Takes nothing more. What waits still goes out.
    pub fn close(&self) {
        self.queues.lock().unwrap().closed = true;
        self.queued.notify_all();
        self.drained.notify_all();
    }

    /// Whether nothing goes out any more: the stream broke or nobody reads it.
    pub fn lost(&self) -> bool {
        self.queues.lock().unwrap().lost
    }

    #[cfg(test)]
    pub fn waiting(&self) -> usize {
        let queues = self.queues.lock().unwrap();
        queues.control.bytes + queues.bulk.bytes
    }

    fn lose(&self, mut queues: MutexGuard<Queues>) {
        *queues = Queues {
            closed: true,
            lost: true,
            ..Default::default()
        };
        self.queued.notify_all();
        self.drained.notify_all();
    }

    /// Writes to `output` on a thread of its own; the receiver hears once everything is written or a write failed.
    pub fn start(self: &Arc<Self>, output: impl Write + Send + 'static) -> Receiver<()> {
        let (done, written) = mpsc::channel();
        let queue = self.clone();
        thread::spawn(move || {
            queue.run(&mut BufWriter::with_capacity(1 << 20, output));
            let _ = done.send(());
        });
        written
    }

    /// Write frames to `writer` until closed or a write fails.
    pub fn run(&self, writer: &mut impl Write) {
        loop {
            let frame = {
                let mut queues = self.queues.lock().unwrap();
                loop {
                    let next = queues.control.pop().or_else(|| queues.bulk.pop());
                    if let Some(frame) = next {
                        break frame;
                    }
                    if queues.closed {
                        return;
                    }
                    queues = self.queued.wait(queues).unwrap();
                }
            };
            let written = writer.write_all(&frame).and_then(|()| writer.flush());
            self.drained.notify_all();
            if written.is_err() {
                return self.lose(self.queues.lock().unwrap());
            }
        }
    }
}

/// Backpressure for the readers of one command: like a full pipe, a reader that read a chunk waits for room before it
/// reads the next. A reader counts as held while it hands a chunk over and waits, so the command can tell a reader the
/// link holds up from a pipe that went silent.
#[derive(Clone)]
pub struct Gate {
    output: Arc<Output>,
    held: Arc<AtomicUsize>,
    /// Bytes handed over and not queued yet.
    read: Arc<AtomicUsize>,
}

impl Gate {
    pub fn new(output: &Arc<Output>) -> Gate {
        Gate {
            output: output.clone(),
            held: Default::default(),
            read: Default::default(),
        }
    }

    /// Run `deliver` for a chunk of this size just read, then wait for room unless `stop` is set; returns what `deliver`
    /// returned.
    pub fn pass(&self, bytes: usize, stop: &AtomicBool, deliver: impl FnOnce() -> bool) -> bool {
        self.held.fetch_add(1, Ordering::SeqCst);
        self.read.fetch_add(bytes, Ordering::SeqCst);
        let delivered = deliver();
        self.output.wait_for_room(&self.read, stop);
        self.held.fetch_sub(1, Ordering::SeqCst);
        delivered
    }

    /// A chunk of this size that `pass` delivered is queued now.
    pub fn queued(&self, bytes: usize) {
        let _queues = self.output.queues.lock().unwrap();
        self.read.fetch_sub(bytes, Ordering::SeqCst);
        self.output.drained.notify_all();
    }

    /// Whether a reader is handing over a chunk or waiting for room: its silence is not the end of the output.
    pub fn held(&self) -> bool {
        self.held.load(Ordering::SeqCst) > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::{EVENT, RESULT};
    use serde_json::json;

    fn content(bytes: usize) -> Frame {
        Frame::with_payload(RESULT, 1, json!({}), vec![0; bytes])
    }

    #[test]
    fn answers_with_content_wait_while_nobody_reads() {
        let output = Arc::new(Output::default());
        for _ in 0..16 {
            let output = output.clone();
            thread::spawn(move || (0..4).for_each(|_| output.answer(content(1024 * 1024))));
        }
        for _ in 0..20 {
            thread::sleep(Duration::from_millis(10));
            assert!(output.waiting() <= LIMIT);
        }
        // Whoever waits is let go at the end.
        output.close();
        output.answer(content(1));
    }

    // A busy machine reads faster than it packs: what lies between must not grow either.
    #[test]
    fn a_reader_waits_until_what_it_read_is_queued() {
        let gate = Gate::new(&Arc::default());
        let read = Arc::new(AtomicUsize::new(0));
        let reader = {
            let (gate, read) = (gate.clone(), read.clone());
            thread::spawn(move || {
                for _ in 0..64 {
                    gate.pass(64 * 1024, &AtomicBool::new(false), || {
                        read.fetch_add(1, Ordering::SeqCst);
                        true
                    });
                }
            })
        };
        thread::sleep(Duration::from_millis(300));
        assert_eq!(read.load(Ordering::SeqCst), READ_LIMIT / (64 * 1024) + 1);
        while !reader.is_finished() {
            if gate.read.load(Ordering::SeqCst) > 0 {
                gate.queued(64 * 1024);
            }
        }
        assert_eq!(read.load(Ordering::SeqCst), 64);
    }

    #[test]
    fn small_answers_nobody_reads_lose_the_stream_instead_of_growing() {
        let output = Output::default();
        let text = "x".repeat(1024);
        for _ in 0..LOST / 1024 + 1 {
            output.control(Frame::new(EVENT, 1, json!({ "text": text })));
        }
        assert!(output.lost());
        assert_eq!(output.waiting(), 0);
    }

    #[test]
    fn a_broken_stream_is_lost_and_takes_nothing_more() {
        struct Broken;
        impl Write for Broken {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let output = Output::default();
        output.control(Frame::new(EVENT, 1, json!({})));
        output.run(&mut Broken);
        assert!(output.lost());
        output.answer(content(LIMIT * 2));
        output.bulk(Frame::new(EVENT, 1, json!({})));
        assert_eq!(output.waiting(), 0);
    }
}
