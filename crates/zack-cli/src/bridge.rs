//! The half of the wake-up that lives in `zack mcp`, next to the agent.
//!
//! It knows which session is open here, notes what that session asks, and keeps one line to the
//! listener. The line is open as long as the client runs. The key to Claude's inbox stays in this
//! process: the listener sends the text, and this process puts it in.
use crate::{
    asks::{self, Asks},
    client::{Client, backoff},
    daemon,
    error::{Error, Result},
    seat::{self, Host, Seat},
    wake,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::UnixStream,
};
use zack_proto::{Id, Presence};

/// How often this looks at the client's own record of the session, which is one small file.
const LOOK: Duration = Duration::from_secs(5);
/// Unchanged facts are repeated this often.
const REPEAT: Duration = Duration::from_secs(30);
/// A session that does not say what it does counts as working this long after a call.
const FRESH: Duration = Duration::from_secs(90);
/// A session of a client with many of them is forgotten after this long without a call.
const FORGET: Duration = Duration::from_secs(12 * 3600);

/// A session that is open in some client on this machine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Open {
    pub seat: Seat,
    pub state: Presence,
    /// What the client itself is asking in its window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<Prompt>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Prompt {
    Permission,
    Question,
}
/// What became of a text for an open session.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Posted {
    Done,
    /// This client shows another session now.
    Gone,
    Failed,
}

fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct Bridge {
    host: Host,
    client: Arc<Client>,
    asks: Asks,
    socket: PathBuf,
    /// Sessions that made a call here, for clients that name them.
    seen: Mutex<HashMap<String, (Seat, Instant)>>,
    /// Wake-ups this process has already put into the inbox.
    posted: Mutex<HashSet<Id>>,
    connected: AtomicBool,
    started: AtomicBool,
    /// Something changed that the listener should hear at once.
    news: tokio::sync::Notify,
}
/// What one call has to do with waiting.
pub struct Noted {
    seat: Option<Seat>,
    begun: Vec<Id>,
}

impl Bridge {
    pub fn new(host: Host, client: Arc<Client>) -> Result<Arc<Self>> {
        Ok(Arc::new(Self {
            host,
            asks: Asks::open(client.store(), client.id())?,
            socket: client.store().socket(client.id()),
            client,
            seen: Default::default(),
            posted: Default::default(),
            connected: Default::default(),
            started: Default::default(),
            news: Default::default(),
        }))
    }

    async fn seat(self: &Arc<Self>, meta: &Value) -> Option<Seat> {
        if self.host != Host::Claude {
            let seat = seat::from_meta(self.host, meta)?;
            let now = Instant::now();
            let mut seen = held(&self.seen);
            let old = seen.insert(seat.session.clone(), (seat.clone(), now));
            if old.is_none_or(|(_, at)| at.elapsed() > FRESH) {
                self.news.notify_one();
            }
            seen.retain(|_, (_, at)| at.elapsed() < FORGET);
            return Some(seat);
        }
        claude(true).await.map(|(seat, _)| seat)
    }
    /// Called with the writes of one call before they are sent.
    pub async fn before(self: &Arc<Self>, meta: &Value, writes: &[(&str, &Value)]) -> Noted {
        // Reads look for the session themselves, and only if they find an answer.
        let matters = |(op, _): &(&str, &Value)| {
            asks::concerns(op) && !matches!(*op, "request.list" | "request.wait")
        };
        // Codex and OpenCode name themselves in every call, and that is all we ever learn of them.
        let seat = match self.host != Host::Claude || writes.iter().any(matters) {
            true => self.seat(meta).await,
            false => None,
        };
        let begun = match &seat {
            Some(seat) => self.asks.sending(seat, writes),
            None => vec![],
        };
        if !begun.is_empty() && !self.connected.load(Ordering::Relaxed) {
            self.start_listener();
        }
        Noted { seat, begun }
    }
    /// Called with operation, input and reply. `refused` means that the server took none of them.
    pub fn after(&self, noted: Noted, refused: bool, replies: &[(&str, &Value, &Value)]) {
        if let Some(seat) = &noted.seat {
            self.asks.sent(seat, &noted.begun, refused, replies);
        }
        if !noted.begun.is_empty() {
            self.news.notify_one();
        }
    }
    /// The agent reads what became of its requests.
    pub async fn read(self: &Arc<Self>, meta: &Value, op: &str, data: &Value) {
        let answers = self.asks.answers(op, data);
        if answers.is_empty() {
            return;
        }
        let Some(seat) = self.seat(meta).await else {
            return;
        };
        let Some(news) = self.asks.read(&seat, answers) else {
            return;
        };
        let client = self.client.clone();
        let beat = tokio::spawn(async move {
            if let Err(e) = client.call_op("session.beat", &news, None).await {
                eprintln!("Zack cannot report that the work goes on: {e}");
            }
        });
        // A client without a window ends this process right after the last reply, so the word goes
        // out first. If it takes longer, the agent does not wait for it.
        let _ = tokio::time::timeout(Duration::from_secs(2), beat).await;
    }
    /// A listener that ran here once and is gone would leave the answer lying. Tried once.
    fn start_listener(&self) {
        let (store, id) = (self.client.store().clone(), self.client.id().to_owned());
        let ran = store
            .profile_dir(&id)
            .is_ok_and(|dir| dir.entry("daemon.lock").is_ok());
        if !ran || self.started.swap(true, Ordering::Relaxed) {
            return;
        }
        tokio::spawn(async move {
            let started = match std::env::current_exe() {
                Ok(exe) => daemon::start_detached(&store, &id, &exe, None)
                    .await
                    .map(drop),
                Err(e) => Err(Error::invalid(e.to_string())),
            };
            if let Err(e) = started {
                eprintln!("{e}");
            }
        });
    }

    async fn open(&self) -> Vec<Open> {
        if self.host == Host::Claude {
            let Some((seat, entry)) = claude(false).await else {
                return vec![];
            };
            let prompt = match entry.waiting_for.as_deref() {
                Some("permission prompt" | "sandbox request") => Some(Prompt::Permission),
                Some("input needed") => Some(Prompt::Question),
                _ => None,
            };
            let state = entry.presence();
            return vec![Open {
                seat,
                state,
                prompt: prompt.filter(|_| state == Presence::WaitingForHuman),
            }];
        }
        let seen = held(&self.seen);
        let mut open: Vec<Open> = seen
            .values()
            .map(|(seat, at)| Open {
                seat: seat.clone(),
                state: match at.elapsed() < FRESH {
                    true => Presence::Working,
                    false => Presence::Idle,
                },
                prompt: None,
            })
            .collect();
        open.sort_by(|a, b| a.seat.session.cmp(&b.seat.session));
        open
    }
    /// Keeps the line to the listener until the client ends this process.
    pub async fn run(self: Arc<Self>) {
        let mut attempt = 0;
        loop {
            let line = self.line(&mut attempt).await;
            self.connected.store(false, Ordering::Relaxed);
            if line.is_err() {
                attempt += 1;
            }
            tokio::time::sleep(Duration::from_secs(1) + backoff(attempt)).await;
        }
    }
    async fn line(&self, attempt: &mut u32) -> std::io::Result<()> {
        let stream = UnixStream::connect(&self.socket).await?;
        if !daemon::same_user(&stream) {
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
        *attempt = 0;
        self.connected.store(true, Ordering::Relaxed);
        let (read, mut write) = stream.into_split();
        let mut read = BufReader::new(read);
        let mut told: Option<(Vec<Open>, Instant)> = None;
        let mut line = vec![];
        loop {
            let open = self.open().await;
            let known = told
                .as_ref()
                .is_some_and(|(old, at)| *old == open && at.elapsed() < REPEAT);
            if !known {
                let news = json!({"type":"attach","open":open});
                write.write_all(format!("{news}\n").as_bytes()).await?;
                told = Some((open, Instant::now()));
            }
            // `read_until` keeps what it has in `line`, so nothing is lost when time runs out.
            let mut limited = (&mut read).take(daemon::MAX_IPC);
            let read = tokio::select! {
                read = limited.read_until(b'\n', &mut line) => read?,
                () = tokio::time::sleep(LOOK) => continue,
                () = self.news.notified() => continue,
            };
            if read == 0 || line.last() != Some(&b'\n') {
                return Ok(());
            }
            let message: Value = serde_json::from_slice(&line).unwrap_or_default();
            line.clear();
            if message["type"] == "post" {
                let result = self.post(&message).await;
                let reply = json!({"type":"posted","wake":message["wake"],"result":result});
                write.write_all(format!("{reply}\n").as_bytes()).await?;
            }
        }
    }
    /// Puts one line into the inbox of the session, at most once for each wake-up.
    async fn post(&self, message: &Value) -> Posted {
        let wake = message["wake"].as_str().and_then(|id| id.parse().ok());
        let (Some(wake), Some(text)) = (wake, message["text"].as_str()) else {
            return Posted::Failed;
        };
        if held(&self.posted).contains(&wake) {
            return Posted::Done;
        }
        if self.host == Host::Opencode {
            return self.pass(message, wake, text).await;
        }
        // The inbox belongs to the window, and the window can show another session by now.
        match claude(true).await {
            Some((seat, _)) if message["session"] == seat.session.as_str() => {}
            _ => return Posted::Gone,
        }
        match inbox(text).await {
            Ok(()) => {
                held(&self.posted).insert(wake);
                Posted::Done
            }
            Err(e) => {
                eprintln!("Zack cannot reach the inbox of this session: {e}");
                Posted::Failed
            }
        }
    }
}
impl Bridge {
    /// OpenCode's server started this process, so its address and its password are here. The same
    /// id arrives only once, however often it is sent.
    async fn pass(&self, message: &Value, wake: Id, text: &str) -> Posted {
        let session = message["session"].as_str().unwrap_or_default();
        let seat = held(&self.seen).get(session).map(|(seat, _)| seat.clone());
        let Some(seat) = seat else {
            return Posted::Gone;
        };
        let sent = async {
            let server = seat::opencode_server()
                .ok_or_else(|| Error::invalid("the address of its server is not known"))?;
            let mut command = wake::client_command(&seat)?;
            command.args(server).args(wake::message(&seat, wake, text));
            wake::finish(&seat, command).await
        };
        match sent.await {
            Ok(()) => {
                held(&self.posted).insert(wake);
                Posted::Done
            }
            Err(e) => {
                eprintln!("Zack cannot reach this session: {e}");
                Posted::Failed
            }
        }
    }
}
async fn claude(thorough: bool) -> Option<(Seat, seat::Entry)> {
    tokio::task::spawn_blocking(move || seat::claude_now(thorough))
        .await
        .ok()?
}
/// Claude Code hands the address and the key of its inbox only to its own children.
async fn inbox(text: &str) -> std::io::Result<()> {
    let var = |name| std::env::var(name).map_err(|_| std::io::ErrorKind::NotFound);
    let mut stream = UnixStream::connect(var("CLAUDE_CODE_MESSAGING_SOCKET")?).await?;
    let mut lines = zeroize::Zeroizing::new(String::with_capacity(1024));
    if let Ok(token) = var("CLAUDE_CODE_MESSAGING_TOKEN") {
        let token = zeroize::Zeroizing::new(token);
        lines.push_str(&format!("{}\n", json!({"type":"auth","token":*token})));
    }
    let message = json!({"type":"user","message":{"role":"user","content":text}});
    lines.push_str(&format!("{message}\n"));
    stream.write_all(lines.as_bytes()).await?;
    stream.shutdown().await?;
    // It says nothing back. The end of the stream means that it has read everything.
    let mut rest = [0; 256];
    let ended = async { while stream.read(&mut rest).await.is_ok_and(|n| n > 0) {} };
    let _ = tokio::time::timeout(Duration::from_secs(3), ended).await;
    Ok(())
}
