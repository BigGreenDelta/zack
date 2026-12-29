//! One stream of bytes that outlasts the connections it goes over. When the Zack server restarts, or a
//! laptop changes its network, a shell just stops for a moment and then goes on.
//!
//! Each side keeps what it sent until the other one says that it has it. After a break both say how
//! much they have, and go on from there. The end of the stream counts as one more byte.
use std::{
    any::Any,
    collections::VecDeque,
    io,
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufWriter},
    sync::Notify,
    time::timeout,
};

/// How much one side keeps. More does not get in before the other side has some of it.
const KEPT: usize = 4 * 1024 * 1024;
const PART: usize = 64 * 1024;
/// How long the last words may take.
const LAST: Duration = Duration::from_secs(2);

const DATA: u8 = 0;
const GOT: u8 = 1;
const END: u8 = 2;

/// One connection to the other side.
pub struct Way {
    pub read: Box<dyn AsyncRead + Send + Unpin>,
    pub write: Box<dyn AsyncWrite + Send + Unpin>,
    /// How much the other side has.
    pub got: u64,
    /// Whatever has to live as long as this.
    pub holds: Box<dyn Any + Send>,
}
/// Where the connections come from.
pub trait Ways: Send {
    /// One more, after this side has `got` so much. `None`: there will be no other.
    fn next(&mut self, got: u64) -> impl Future<Output = Option<Way>> + Send;
    /// Ready when another one waits, although nobody saw this one break.
    fn newer(&mut self) -> impl Future<Output = ()> + Send {
        std::future::pending()
    }
}

#[derive(Default)]
struct State {
    /// What the other side does not have yet, from byte `base` on.
    out: VecDeque<u8>,
    base: u64,
    /// This side says no more, and the other one knows it.
    ended: bool,
    known: bool,
    /// What this side has, with the end of the other one.
    got: u64,
    over: bool,
}
impl State {
    fn has(&mut self, got: u64) -> io::Result<()> {
        let more = got
            .checked_sub(self.base)
            .ok_or(io::ErrorKind::InvalidData)?;
        let bytes = more.min(self.out.len() as u64);
        self.known |= more > bytes;
        if more > bytes + u64::from(self.ended) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        self.out.drain(..bytes as usize);
        self.base += bytes;
        Ok(())
    }
}
struct Flow {
    state: Mutex<State>,
    /// There is something to send.
    send: Notify,
    /// There is room for more.
    room: Notify,
}
impl Flow {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// Reads what is said here. Never ends, because whoever says no more may still listen.
    async fn take(&self, local: &mut (impl AsyncRead + Unpin)) -> io::Error {
        let mut part = vec![0; PART];
        loop {
            let (full, ended) = {
                let state = self.state();
                (state.out.len() >= KEPT, state.ended)
            };
            if ended {
                return std::future::pending().await;
            }
            if full {
                self.room.notified().await;
                continue;
            }
            // Nothing is lost if this is dropped while it waits.
            let read = local.read(&mut part).await.unwrap_or(0);
            let mut state = self.state();
            state.out.extend(&part[..read]);
            state.ended = read == 0;
            drop(state);
            self.send.notify_one();
        }
    }
    /// Until everything is said and heard on both sides.
    async fn send(&self, to: &mut (impl AsyncWrite + Unpin)) -> io::Result<()> {
        let mut to = BufWriter::with_capacity(PART + 64, to);
        let (mut sent, mut told) = {
            let state = self.state();
            (state.base, state.got)
        };
        let mut end = false;
        loop {
            let (part, got, last, done) = {
                let state = self.state();
                let from = (sent - state.base) as usize;
                let part: Vec<u8> = state.out.range(from..).take(PART).copied().collect();
                let last = state.ended && from + part.len() == state.out.len();
                let done = state.ended && state.known && state.over;
                (part, state.got, last, done)
            };
            let idle = part.is_empty() && got == told && (!last || end);
            if got != told {
                to.write_all(&[GOT, 0, 0, 0, 8]).await?;
                to.write_all(&got.to_be_bytes()).await?;
                told = got;
            }
            if !part.is_empty() {
                to.write_u8(DATA).await?;
                to.write_u32(part.len() as u32).await?;
                to.write_all(&part).await?;
                sent += part.len() as u64;
            }
            if last && !end {
                to.write_all(&[END, 0, 0, 0, 0]).await?;
                end = true;
            }
            to.flush().await?;
            if done {
                return to.shutdown().await;
            }
            if idle {
                self.send.notified().await;
            }
        }
    }
    /// Ends only when the connection does.
    async fn receive(
        &self,
        from: &mut (impl AsyncRead + Unpin),
        local: &mut (impl AsyncWrite + Unpin),
    ) -> io::Result<()> {
        let mut part = vec![0; PART];
        loop {
            let kind = from.read_u8().await?;
            let size = from.read_u32().await? as usize;
            let part = part.get_mut(..size).ok_or(io::ErrorKind::InvalidData)?;
            from.read_exact(part).await?;
            match kind {
                GOT => {
                    let got = (&*part)
                        .try_into()
                        .map_err(|_| io::ErrorKind::InvalidData)?;
                    self.state().has(u64::from_be_bytes(got))?;
                    self.room.notify_one();
                }
                DATA if !self.state().over => {
                    let mut rest = &*part;
                    while !rest.is_empty() {
                        // Counted at once, because this may be dropped at the next `await`.
                        let wrote = local.write(rest).await.unwrap_or(0);
                        // Nobody listens here any more, so it is gone and does not have to come again.
                        let wrote = if wrote == 0 { rest.len() } else { wrote };
                        self.state().got += wrote as u64;
                        rest = &rest[wrote..];
                    }
                    let _ = local.flush().await;
                }
                END => {
                    let first = {
                        let mut state = self.state();
                        let first = !std::mem::replace(&mut state.over, true);
                        state.got += u64::from(first);
                        first
                    };
                    if first {
                        let _ = local.shutdown().await;
                    }
                }
                _ => return Err(io::ErrorKind::InvalidData.into()),
            }
            self.send.notify_one();
        }
    }
}

/// Carries what is said here to the other side and back, until both said all they had to say. `false`:
/// it broke, and nobody came back in time.
pub async fn carry(
    mut read: impl AsyncRead + Send + Unpin,
    mut write: impl AsyncWrite + Send + Unpin,
    ways: &mut impl Ways,
) -> bool {
    let flow = Flow {
        state: Mutex::default(),
        send: Notify::new(),
        room: Notify::new(),
    };
    loop {
        let got = flow.state().got;
        let Some(mut way) = ways.next(got).await else {
            return false;
        };
        if flow.state().has(way.got).is_err() {
            return false;
        }
        flow.room.notify_one();
        let done = tokio::select! {
            sent = flow.send(&mut way.write) => sent.is_ok(),
            _ = flow.receive(&mut way.read, &mut write) => false,
            _ = flow.take(&mut read) => false,
            () = ways.newer() => false,
        };
        let heard = {
            let state = flow.state();
            state.ended && state.known && state.over
        };
        if done || heard {
            // The connection ends with `way`, and the last words have to arrive before.
            let mut rest = [0; 256];
            let end = async { while way.read.read(&mut rest).await.is_ok_and(|n| n > 0) {} };
            let _ = timeout(LAST, end).await;
            return true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{io::duplex, sync::mpsc};

    /// Hands out connections. The other half goes to the other side.
    struct Test {
        ways: mpsc::Receiver<(Way, tokio::sync::oneshot::Sender<u64>)>,
        make: Option<mpsc::Sender<(Way, tokio::sync::oneshot::Sender<u64>)>>,
        /// Each connection breaks after so many bytes.
        size: usize,
        tries: usize,
    }
    /// Passes on `left` bytes and then breaks without a word.
    fn cut(left: usize) -> (tokio::io::DuplexStream, tokio::io::DuplexStream) {
        let (a, mut one) = duplex(1000);
        let (mut two, b) = duplex(1000);
        tokio::spawn(async move {
            let mut left = left;
            let (mut up, mut down) = ([0; 700], [0; 700]);
            while left > 0 {
                let n = tokio::select! {
                    n = one.read(&mut up) => match n {
                        Ok(n) if n > 0 => two.write_all(&up[..n]).await.map(|()| n),
                        _ => return,
                    },
                    n = two.read(&mut down) => match n {
                        Ok(n) if n > 0 => one.write_all(&down[..n]).await.map(|()| n),
                        _ => return,
                    },
                };
                left = left.saturating_sub(n.unwrap_or(left));
            }
        });
        (a, b)
    }
    fn way(stream: tokio::io::DuplexStream, got: u64) -> Way {
        let (read, write) = tokio::io::split(stream);
        Way {
            read: Box::new(read),
            write: Box::new(write),
            got,
            holds: Box::new(()),
        }
    }
    impl Ways for Test {
        async fn next(&mut self, got: u64) -> Option<Way> {
            if let Some(make) = &self.make {
                if self.tries == 0 {
                    return None;
                }
                self.tries -= 1;
                let (a, b) = cut(self.size);
                // Later ones live longer, so that it ends.
                self.size *= 2;
                let (tell, told) = tokio::sync::oneshot::channel();
                make.send((way(b, got), tell)).await.ok()?;
                return Some(way(a, told.await.ok()?));
            }
            let (way, tell) = timeout(Duration::from_secs(1), self.ways.recv())
                .await
                .ok()??;
            tell.send(got).ok()?;
            Some(way)
        }
    }
    fn pair(size: usize, tries: usize) -> (Test, Test) {
        let (make, ways) = mpsc::channel(4);
        let (_, none) = mpsc::channel(1);
        let one = Test {
            ways: none,
            make: Some(make),
            size,
            tries,
        };
        let two = Test {
            ways,
            make: None,
            size: 0,
            tries: 0,
        };
        (one, two)
    }

    #[tokio::test]
    async fn every_byte_arrives_once_over_connections_that_break() {
        let (mut one, mut two) = pair(5_000, 20);
        let up: Vec<u8> = (0..700_001_u32).map(|n| (n * 7 % 251) as u8).collect();
        let down: Vec<u8> = (0..300_003_u32).map(|n| (n * 3 % 241) as u8).collect();
        let (mut got_up, mut got_down) = (vec![], vec![]);
        let (a, b) = tokio::join!(
            carry(&up[..], &mut got_down, &mut one),
            carry(&down[..], &mut got_up, &mut two),
        );
        assert!(a && b);
        assert!(got_up == up && got_down == down);
    }
    #[tokio::test]
    async fn nobody_waits_forever_for_one_that_does_not_come_back() {
        let (mut one, mut two) = pair(100, 1);
        let up = vec![1; 10_000];
        let (mut got, mut none) = (vec![], vec![]);
        let (a, b) = tokio::join!(
            carry(&up[..], &mut none, &mut one),
            carry(tokio::io::empty(), &mut got, &mut two),
        );
        assert!(!a && !b);
        assert!(got.len() < up.len());
    }
}
