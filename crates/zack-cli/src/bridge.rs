//! The half of the wake-up that lives in `zack mcp`, next to the agent.
//!
//! It knows which session is open here, notes what that session asks, and keeps one line to the
//! listener. The line is open as long as the client runs. The key to Claude's inbox stays in this
//! process: the listener sends the text, and this process puts it in.
use crate::{
    asks::{self, Ask, Asks, Role},
    client::{Client, backoff},
    daemon,
    error::Result,
    seat::{self, Host, Seat},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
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
        let begins: Vec<_> = writes
            .iter()
            .filter_map(|(op, input)| Some((*op, asks::waits_for(op, input)?)))
            .collect();
        let wanted = !begins.is_empty() || writes.iter().any(|(op, _)| *op == "key.request");
        // Codex and OpenCode name themselves in every call, and that is all we ever learn of them.
        let seat = match wanted || self.host != Host::Claude {
            true => self.seat(meta).await,
            false => None,
        };
        let mut begun = vec![];
        if let Some(seat) = &seat {
            for (op, (id, role)) in begins {
                match self
                    .asks
                    .begin(id, role, op != "request.handoff", seat.clone())
                {
                    Ok(true) => begun.push(id),
                    Ok(false) => {}
                    // The agent can still wait for the answer itself.
                    Err(e) => eprintln!("Zack cannot note who asked: {e}"),
                }
            }
        }
        Noted { seat, begun }
    }
    /// Called with the replies. `refused` means that the server took none of the writes.
    pub fn after(self: &Arc<Self>, noted: Noted, refused: bool, replies: &[(&str, &Value)]) {
        if refused {
            for id in &noted.begun {
                self.asks.done(*id);
            }
        }
        for (op, data) in replies {
            if let (Some(id), Some(seat)) = (asks::got(op, data), &noted.seat) {
                let _ = self.asks.begin(id, Role::Asked, true, seat.clone());
            }
            // Some are decided at once, for example work that needs no release.
            let id = data["id"].as_str().and_then(|id| id.parse().ok());
            if let (Some(id), Some(state)) = (id, data["state"].as_str())
                && noted.begun.contains(&id)
                && let Ok(Some(ask)) = self.asks.get(id)
                && asks::settled(ask.role, state)
            {
                self.asks.done(id);
            }
        }
        if !noted.begun.is_empty() {
            self.news.notify_one();
        }
    }
    /// The agent reads what became of its requests. Nobody has to wake it for those any more.
    pub async fn read(self: &Arc<Self>, meta: &Value, op: &str, data: &Value) {
        let found: Vec<&Value> = match op {
            "request.list" => data["items"].as_array().into_iter().flatten().collect(),
            "request.wait" => data["items"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|signal| &signal["outcome"])
                .chain([&data["current"]])
                .collect(),
            _ => return,
        };
        let mut read: Vec<Ask> = found
            .into_iter()
            .filter_map(|r| {
                let ask = self.asks.get(r["id"].as_str()?.parse().ok()?).ok()??;
                asks::settled(ask.role, r["state"].as_str()?).then_some(ask)
            })
            .collect();
        if read.is_empty() {
            return;
        }
        let Some(seat) = self.seat(meta).await else {
            return;
        };
        // Another session of this connection sees the answer too, and is not the one that waits.
        read.retain(|ask| ask.seat.session == seat.session && self.asks.done(ask.request));
        if read.is_empty() {
            return;
        }
        let client = self.client.clone();
        // The agent does not wait for this. If it gets lost, the card says a little less.
        tokio::spawn(async move {
            let receipts: Vec<Value> = read
                .iter()
                .map(|ask| {
                    json!({"request":ask.request,"state":"working","at":crate::now(),
                        "client":seat.host.name()})
                })
                .collect();
            let input = json!({"session_id":seat.id(),"state":"working","listener":true,
                "receipts":receipts});
            if let Err(e) = client.call_op("session.beat", &input, None).await {
                eprintln!("Zack cannot report that the work goes on: {e}");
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
            if self.line(&mut attempt).await.is_err() {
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
