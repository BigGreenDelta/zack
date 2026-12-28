//! The listener's half of the wake-up: an answer goes to exactly the session that asked, once.
//!
//! Before anything reaches a client, the intent is on disk. After a crash the next listener asks
//! the client's own record whether the text arrived, and repeats only what provably did not.
use crate::{
    asks::{self, Answered, Ask, Asks, Role},
    bridge::{Open, Posted, Prompt},
    client::{Client, backoff},
    dir::{Access, Dir},
    error::{Error, Result},
    keys::strip_credentials,
    seat::{self, Host, Proof, Seat},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};
use tokio::sync::{Notify, mpsc, watch};
use zack_proto::{Brief, ErrorCode, Id, Presence, Ref, Seq, Time, WaitPage};

/// Answers that arrive this close together are one wake-up. It also leaves an agent that waits
/// for the answer itself the time to take it.
const TOGETHER: Duration = Duration::from_millis(1200);
/// How often a wake-up under way is looked at.
const CHECK: Duration = Duration::from_secs(1);
const BEAT: Duration = Duration::from_secs(30);
/// After a start the open sessions need a moment to find this listener.
const GATHER: Duration = Duration::from_secs(20);
/// A request that the server does not know after this long never got there.
const LOST: i64 = 10;
/// A client that did not take the text gets it this many times.
const TRIES: u32 = 2;
const COMMAND: Duration = Duration::from_secs(60);
/// Wake-ups without a person: at most this many in ten minutes, and in a row.
const BURST: usize = 5;
const ROW: usize = 20;
/// A question in a window is a card only if nobody answers it there in this time.
const PATIENCE: Duration = Duration::from_secs(60);
/// Shown as waiting for this long after the session was closed.
const RECENT_DAYS: i64 = 7;

const GO_ON: &str = "Continue";
const STOP: &str = "Stop";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Route {
    /// Into the inbox of the open session, through its own Zack process.
    Inbox,
    /// The closed session is started again.
    Resume,
    /// The client's own queue.
    Queue,
    /// The client's own server, which refuses an id that it knows.
    Server,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Wake {
    id: Id,
    requests: Vec<Id>,
    text: String,
    route: Route,
    at: Time,
    /// The client accepted it. That is not yet a proof that the session took it.
    sent: bool,
    /// Only asks for the Stand of an issue. No person hears of it, whatever comes of it.
    #[serde(default)]
    stand: bool,
    /// Length of the session's record at that moment. Only what is new can be the proof.
    from: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum What {
    Delivered,
    Resumed,
    OpenSession,
}
/// For the card of the person who answered.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Receipt {
    request: Id,
    state: What,
    at: Time,
    client: String,
}
/// Everything about one session, in one private file.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Desk {
    seat: Seat,
    #[serde(default)]
    wake: Option<Wake>,
    /// Not yet with the server.
    #[serde(default)]
    receipts: Vec<Receipt>,
    /// Wake-ups since a person last answered.
    #[serde(default)]
    log: Vec<Time>,
    /// The question whether this session may go on.
    #[serde(default)]
    paused: Option<Id>,
    /// Wake-ups in a row that the client did not take.
    #[serde(default)]
    failed: u32,
    /// The session was started again for these and has not read them yet.
    #[serde(default)]
    started: Vec<Id>,
    /// It was asked for a Stand after it ended. Once is enough.
    #[serde(default)]
    stood: bool,
}
impl Desk {
    fn new(seat: Seat) -> Self {
        Self {
            seat,
            wake: None,
            receipts: vec![],
            log: vec![],
            paused: None,
            failed: 0,
            started: vec![],
            stood: false,
        }
    }
    fn tired(&self, now: Time) -> bool {
        let recent = self
            .log
            .iter()
            .filter(|at| now - **at < chrono::Duration::minutes(10));
        recent.count() >= BURST || self.log.len() >= ROW
    }
}
/// The line that a woken session reads. It points to the request and says nothing else.
pub fn text(requests: &[Id]) -> String {
    const NAMED: usize = 5;
    let named: Vec<String> = requests.iter().take(NAMED).map(Id::to_string).collect();
    let (one, more) = (requests.len() == 1, requests.len().saturating_sub(NAMED));
    format!(
        "Zack: request{} {}{} changed. Read {} with request.list, then continue the work that waited for {}.",
        if one { "" } else { "s" },
        named.join(", "),
        if more > 0 {
            format!(" and {more} more")
        } else {
            String::new()
        },
        if one { "it" } else { "them" },
        if one { "it" } else { "them" },
    )
}

/// A client that keeps a line open, and what it said last.
struct Peer {
    to: mpsc::UnboundedSender<Value>,
    open: Vec<Open>,
}
/// Where a session is right now.
enum Place {
    /// This line leads to it.
    Here(mpsc::UnboundedSender<Value>),
    Closed,
    /// Open, but not reachable, or nobody can say.
    Elsewhere,
}

pub struct Waker {
    client: Arc<Client>,
    asks: Asks,
    desks: Dir,
    peers: Mutex<HashMap<u64, Peer>>,
    replies: Mutex<HashMap<Id, tokio::sync::oneshot::Sender<Posted>>>,
    started: Instant,
    /// There may be something to deliver.
    nudge: Notify,
    /// Who is open changed.
    moved: Notify,
}
fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Waker {
    pub fn new(client: Arc<Client>) -> Result<Arc<Self>> {
        let (store, id) = (client.store(), client.id());
        Ok(Arc::new(Self {
            asks: Asks::open(store, id)?,
            desks: store.profile_dir(id)?.private_child("wakes")?,
            client,
            peers: Default::default(),
            replies: Default::default(),
            started: Instant::now(),
            nudge: Default::default(),
            moved: Default::default(),
        }))
    }
    fn key(seat: &Seat) -> String {
        format!("{}.json", seat.id())
    }
    fn desk(&self, seat: &Seat) -> Result<Desk> {
        match self.desks.read_private(Self::key(seat)) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes).unwrap_or(Desk::new(seat.clone()))),
            Err(e) if e.is_not_found() => Ok(Desk::new(seat.clone())),
            Err(e) => Err(e),
        }
    }
    fn save(&self, desk: &Desk) -> Result<()> {
        let bytes = serde_json::to_vec(desk).map_err(|_| Error::invalid("wake-up"))?;
        self.desks.write(Self::key(&desk.seat), &bytes, 0o600)
    }
    fn desks(&self) -> Result<Vec<Desk>> {
        let names = self.desks.names()?;
        let files = names
            .iter()
            .filter(|n| n.to_string_lossy().ends_with(".json"));
        Ok(files
            .filter_map(|n| serde_json::from_slice(&self.desks.read_private(n).ok()?).ok())
            .filter(|desk: &Desk| desk.seat.machine == seat::machine())
            .collect())
    }

    /// Runs until the sign-in ends.
    pub async fn run(self: Arc<Self>, hints: watch::Receiver<u64>) -> Error {
        if let Err(e) = self.asks.expire() {
            eprintln!("Old requests: {e}");
        }
        tokio::select! {
            error = self.listen(hints) => error,
            error = self.deliver() => error,
            error = self.presence() => error,
        }
    }

    // ---- Who is open ----

    pub fn attach(&self, peer: u64, to: &mpsc::UnboundedSender<Value>, open: Vec<Open>) {
        let sessions = |open: &[Open]| -> HashSet<String> {
            open.iter().map(|o| o.seat.session.clone()).collect()
        };
        let now = sessions(&open);
        let to = to.clone();
        let old = held(&self.peers).insert(peer, Peer { to, open });
        let before = old.map_or_else(HashSet::new, |old| sessions(&old.open));
        let came: HashSet<&String> = now.difference(&before).collect();
        if !came.is_empty() {
            // An answer that found nobody can go there now.
            for mut ask in self.asks.list().unwrap_or_default() {
                if ask.left && came.contains(&ask.seat.session) {
                    ask.left = false;
                    let _ = self.asks.save(&ask);
                }
            }
        }
        self.moved.notify_one();
        self.nudge.notify_one();
    }
    pub fn detach(&self, peer: u64) {
        if held(&self.peers).remove(&peer).is_some() {
            self.moved.notify_one();
            self.nudge.notify_one();
        }
    }
    pub fn posted(&self, wake: Id, result: Posted) {
        if let Some(reply) = held(&self.replies).remove(&wake) {
            let _ = reply.send(result);
        }
    }
    fn place(&self, seat: &Seat) -> Place {
        let here = held(&self.peers).values().find_map(|peer| {
            let mut open = peer.open.iter();
            open.any(|o| o.seat.host == seat.host && o.seat.session == seat.session)
                .then(|| peer.to.clone())
        });
        match (here, seat.open()) {
            (Some(to), _) => Place::Here(to),
            (None, Some(false)) => Place::Closed,
            (None, _) => Place::Elsewhere,
        }
    }

    // ---- What was answered ----

    /// Follows the server until the sign-in ends. Reads nothing while nobody waits.
    async fn listen(&self, mut hints: watch::Receiver<u64>) -> Error {
        let mut cursor = None;
        let mut attempt = 0;
        loop {
            hints.borrow_and_update();
            match self.signals(&mut cursor).await {
                Ok(()) => {
                    attempt = 0;
                    // The timeout recovers a hint that was dropped on a live connection.
                    let _ = tokio::time::timeout(2 * BEAT, hints.changed()).await;
                }
                Err(e) if e.is_final() => return e,
                Err(e) => {
                    eprintln!("Answers: {e}");
                    tokio::time::sleep(backoff(attempt)).await;
                    attempt += 1;
                }
            }
        }
    }
    async fn signals(&self, cursor: &mut Option<Seq>) -> Result<()> {
        loop {
            let waiting: Vec<Id> = self
                .asks
                .list()?
                .into_iter()
                .filter(|a| a.answered.is_none() && a.role != Role::Stand)
                .map(|a| a.request)
                .collect();
            if waiting.is_empty() {
                *cursor = None;
                return Ok(());
            }
            let Some(mut since) = *cursor else {
                // Whatever was missed is in the requests themselves. The position comes first, so
                // nothing falls between the two.
                let brief = self.client.call_op("prime", &json!({}), None).await?;
                let through = brief.parse::<Brief>()?.through;
                self.settle(&waiting).await?;
                *cursor = Some(through);
                continue;
            };
            loop {
                let input = json!({"since":since,"seconds":0});
                let page: WaitPage = match self.client.call_op("request.wait", &input, None).await {
                    Err(e) if e.api_code() == Some(ErrorCode::CursorExpired) => {
                        *cursor = None;
                        break;
                    }
                    reply => reply?.parse()?,
                };
                let hit: HashSet<Id> = page
                    .items
                    .iter()
                    .filter_map(|signal| match &signal.subject {
                        Ref::Object { id, .. } => Some(*id),
                        _ => None,
                    })
                    .filter(|id| waiting.contains(id))
                    .collect();
                self.settle(&hit.into_iter().collect::<Vec<_>>()).await?;
                let moved = page.cursor > since;
                since = page.cursor;
                *cursor = Some(since);
                if !page.more || !moved {
                    return Ok(());
                }
            }
        }
    }
    /// Asks the server where these requests stand, and notes on disk which are decided.
    async fn settle(&self, ids: &[Id]) -> Result<()> {
        for id in ids {
            let reply = self
                .client
                .call_op("request.list", &json!({"id":id}), None)
                .await?;
            let found = &reply.data()["items"][0];
            // Read after the call, because the agent can have taken the answer itself by now.
            let Some(mut ask) = self.asks.get(*id)? else {
                continue;
            };
            let Some(state) = found["state"].as_str() else {
                if crate::now() - ask.at > chrono::Duration::minutes(LOST) {
                    self.asks.done(*id);
                }
                continue;
            };
            if !asks::settled(ask.role, state) {
                continue;
            }
            if ask.role == Role::Guard {
                self.decided(&ask, found["outcome"]["text"] == GO_ON)?;
                continue;
            }
            if asks::void(state) {
                self.asks.done(*id);
                continue;
            }
            ask.answered = Some(Answered {
                at: crate::now(),
                person: ask.person && state != "fallback",
            });
            self.asks.save(&ask)?;
        }
        if !ids.is_empty() {
            self.nudge.notify_one();
        }
        Ok(())
    }

    // ---- Delivery ----

    async fn deliver(&self) -> Error {
        loop {
            let wait = match self.round().await {
                Ok(wait) => wait,
                Err(e) if e.is_final() => return e,
                Err(e) => {
                    eprintln!("Wake-up: {e}");
                    BEAT
                }
            };
            let _ = tokio::time::timeout(wait, self.nudge.notified()).await;
        }
    }
    /// Looks at every session with something to deliver. Returns when to look again.
    async fn round(&self) -> Result<Duration> {
        let mut sessions: BTreeMap<Id, (Seat, Vec<Ask>)> = BTreeMap::new();
        for desk in self.desks()? {
            if desk.wake.is_some() || !desk.receipts.is_empty() || !desk.started.is_empty() {
                sessions.insert(desk.seat.id(), (desk.seat, vec![]));
            }
        }
        for ask in self.asks.list()? {
            let ready = ask.answered.is_some() && ask.woken.is_none() && !ask.left;
            if ready && matches!(ask.role, Role::Asked | Role::Claimed) {
                let entry = sessions
                    .entry(ask.seat.id())
                    .or_insert_with(|| (ask.seat.clone(), vec![]));
                entry.1.push(ask);
            }
        }
        let mut next = self.stands().await?;
        for (seat, ready) in sessions.into_values() {
            let wait = match self.session(seat, ready).await {
                Err(e) if e.is_final() => return Err(e),
                Err(e) => {
                    eprintln!("Wake-up: {e}");
                    BEAT
                }
                Ok(wait) => wait,
            };
            next = next.min(wait);
        }
        Ok(next)
    }
    /// Sessions that ended in the middle of an issue, without a word for whoever comes next.
    async fn stands(&self) -> Result<Duration> {
        let mut next = 20 * BEAT;
        for mut ask in self.asks.list()? {
            if ask.role != Role::Stand {
                continue;
            }
            if !matches!(self.place(&ask.seat), Place::Closed) {
                if ask.answered.take().is_some() {
                    self.asks.save(&ask)?;
                }
                continue;
            }
            let mut desk = self.desk(&ask.seat)?;
            if desk.stood || ask.seat.hosted {
                self.asks.done(ask.request);
                continue;
            }
            // It may write it now that it was started for something else, or come back at once.
            let Some(closed) = ask.answered else {
                let (at, person) = (crate::now(), false);
                ask.answered = Some(Answered { at, person });
                self.asks.save(&ask)?;
                next = next.min(PATIENCE);
                continue;
            };
            let age = (crate::now() - closed.at).to_std().unwrap_or_default();
            if age < PATIENCE || desk.wake.is_some() || !self.free(&ask.seat)? {
                next = next.min(PATIENCE.saturating_sub(age).max(BEAT));
                continue;
            }
            desk.stood = true;
            let text = format!(
                "Zack: this session ended while issue {} is in progress, and its Stand is not up to date. Write it with issue.update: what is done, what is next, what is open. Do nothing else.",
                ask.request
            );
            let wake = Wake {
                id: Id::new_v4(),
                text,
                requests: vec![ask.request],
                route: Route::Resume,
                at: crate::now(),
                sent: false,
                stand: true,
                from: ask.seat.size().unwrap_or(0),
            };
            next = next.min(self.send(&mut desk, wake).await?);
        }
        Ok(next)
    }
    async fn session(&self, seat: Seat, ready: Vec<Ask>) -> Result<Duration> {
        let mut desk = self.desk(&seat)?;
        // Where it lives can have changed since an earlier wake-up.
        desk.seat = ready.last().map_or(desk.seat, |ask| ask.seat.clone());
        if let Some(wake) = desk.wake.clone()
            && let Some(wait) = self.follow(&mut desk, wake).await?
        {
            return Ok(wait);
        }
        self.ended(&mut desk)?;
        let owed = self.report(&mut desk).await? || !desk.started.is_empty();
        let idle = if owed { BEAT } else { 20 * BEAT };
        // Some may have been part of the wake-up that just ended, or read in the meantime.
        let mut now = vec![];
        for ask in ready {
            now.extend(
                self.asks
                    .get(ask.request)?
                    .filter(|a| a.woken.is_none() && !a.left),
            );
        }
        let Some(newest) = now.iter().filter_map(|a| a.answered.map(|x| x.at)).max() else {
            return Ok(idle);
        };
        let age = (crate::now() - newest).to_std().unwrap_or(TOGETHER);
        if age < TOGETHER {
            return Ok(TOGETHER - age);
        }
        if let Some(card) = desk.paused {
            if self.asks.get(card)?.is_some() {
                return Ok(idle);
            }
            desk.paused = None;
        }
        if now.iter().any(|a| a.answered.is_some_and(|x| x.person)) {
            desk.log.clear();
        }
        if desk.tired(crate::now()) {
            let question = format!(
                "{} on {} was started {} times by answers of other agents, without a person. Let it go on?",
                desk.seat.host.name(),
                self.client.profile().label,
                desk.log.len(),
            );
            self.pause(&mut desk, &question).await?;
            return Ok(idle);
        }
        self.start(&mut desk, &now).await
    }
    /// How a wake-up under way stands. `None` when it is over.
    async fn follow(&self, desk: &mut Desk, wake: Wake) -> Result<Option<Duration>> {
        let age = (crate::now() - wake.at).to_std().unwrap_or_default();
        // Long tool calls delay the moment in which the session takes the text.
        let again = match age.as_secs() {
            0..15 => CHECK,
            15..120 => 5 * CHECK,
            _ => BEAT,
        };
        let proof = self.proof(&desk.seat, &wake).await?;
        if proof == Proof::Told {
            self.finish(desk, &wake)?;
            return Ok(None);
        }
        // A record is written a moment after the fact.
        let settled = age > Duration::from_secs(5);
        let host = desk.seat.host;
        let lost = match wake.route {
            Route::Inbox => match self.place(&desk.seat) {
                // The process there remembers the id, so this cannot arrive twice.
                Place::Here(_) if !wake.sent && (host == Host::Claude || age < COMMAND) => {
                    return self.send(desk, wake).await.map(Some);
                }
                // Its server refuses it, and asking on would not change that.
                Place::Here(_) if !wake.sent => {
                    desk.failed = TRIES;
                    true
                }
                Place::Here(_) => false,
                Place::Elsewhere if self.started.elapsed() < GATHER => false,
                Place::Elsewhere | Place::Closed => settled,
            },
            Route::Resume => settled && self.free(&desk.seat)?,
            Route::Queue => {
                let config = desk.seat.config_dir().unwrap_or_default();
                // What is in the queue stays there until the thread has time.
                let served = desk.seat.open() == Some(true) || seat::codex_daemon(&config);
                age > COMMAND && !(wake.sent && served)
            }
            // It refuses an id that it knows, so asking again is safe.
            Route::Server => return self.send(desk, wake).await.map(Some),
        };
        if !lost {
            return Ok(Some(again));
        }
        desk.wake = None;
        if wake.stand {
            self.save(desk)?;
            return Ok(None);
        }
        if wake.route != Route::Inbox {
            desk.failed += 1;
        }
        // Codex keeps its queue to itself, so there the record alone proves nothing.
        if proof == Proof::Unknown || wake.route == Route::Queue {
            let question = format!(
                "Zack cannot see whether {} on {} went on after an answer. Start it again?",
                desk.seat.host.name(),
                self.client.profile().label,
            );
            self.pause(desk, &question).await?;
        }
        self.save(desk)?;
        Ok(None)
    }
    /// The text is in the session's own record, or the agent has read every answer.
    async fn proof(&self, seat: &Seat, wake: &Wake) -> Result<Proof> {
        // OpenCode confirms each message. The others say nothing.
        if seat.host == Host::Opencode && wake.route != Route::Resume && wake.sent {
            return Ok(Proof::Told);
        }
        let mut unread = false;
        for id in &wake.requests {
            unread |= self.asks.get(*id)?.is_some();
        }
        if !unread {
            return Ok(Proof::Told);
        }
        if seat.host == Host::Opencode {
            // As long as something has the session open, its own server is the one to ask.
            if matches!(self.place(seat), Place::Here(_)) || !self.free(seat)? {
                return Ok(Proof::NotTold);
            }
            return Ok(record(seat)
                .await
                .map_or(Proof::Unknown, |said| took(&said, &wake.text)));
        }
        let (seat, text, from) = (seat.clone(), wake.text.clone(), wake.from);
        Ok(blocking(move || seat.told(&text, from)).await)
    }
    fn finish(&self, desk: &mut Desk, wake: &Wake) -> Result<()> {
        desk.wake = None;
        desk.failed = 0;
        if wake.stand {
            return self.save(desk);
        }
        let state = match wake.route {
            Route::Resume => What::Resumed,
            _ => What::Delivered,
        };
        // The requests first. If this process ends in between, the proof is still there.
        for id in &wake.requests {
            if let Some(mut ask) = self.asks.get(*id)? {
                ask.woken = Some(crate::now());
                self.asks.save(&ask)?;
            }
        }
        desk.receipt(&wake.requests, state);
        if wake.route == Route::Resume {
            desk.started.extend(&wake.requests);
        }
        self.save(desk)
    }
    /// A session that was started again and stopped without reading the answer needs a person, for
    /// example because its client may not call Zack without asking.
    fn ended(&self, desk: &mut Desk) -> Result<()> {
        if desk.started.is_empty() || !self.free(&desk.seat)? {
            return Ok(());
        }
        let mut unread = vec![];
        for id in std::mem::take(&mut desk.started) {
            unread.extend(self.asks.get(id)?);
        }
        self.leave(desk, &unread)?;
        Ok(())
    }
    fn leave(&self, desk: &mut Desk, asks: &[Ask]) -> Result<Duration> {
        for ask in asks {
            let left = true;
            self.asks.save(&Ask {
                left,
                ..ask.clone()
            })?;
        }
        let ids: Vec<Id> = asks.iter().map(|a| a.request).collect();
        desk.receipt(&ids, What::OpenSession);
        desk.failed = 0;
        self.save(desk)?;
        Ok(CHECK)
    }
    async fn start(&self, desk: &mut Desk, asks: &[Ask]) -> Result<Duration> {
        if desk.failed >= TRIES {
            return self.leave(desk, asks);
        }
        // The program that runs it would not know about the new turn.
        if desk.seat.hosted {
            return self.leave(desk, asks);
        }
        // Started by us and still at work. It ends when it is done, and then takes the next answer.
        if !self.free(&desk.seat)? {
            return Ok(5 * CHECK);
        }
        let route = match (desk.seat.host, self.place(&desk.seat)) {
            (Host::Claude, Place::Here(_)) => Route::Inbox,
            // It may be about to find this listener again.
            (Host::Claude, Place::Elsewhere) if self.started.elapsed() < GATHER => {
                return Ok(CHECK);
            }
            (Host::Claude, Place::Closed) => Route::Resume,
            (Host::Claude, Place::Elsewhere) => return self.leave(desk, asks),
            (Host::Codex, _) => {
                let seat = desk.seat.clone();
                // The wrong folder would start nothing, and Codex would not say so.
                let known = blocking(move || {
                    let config = seat.config_dir()?;
                    seat.size()?;
                    Some(seat.open() == Some(true) || seat::codex_daemon(&config))
                });
                match known.await {
                    Some(true) => Route::Queue,
                    Some(false) => Route::Resume,
                    None => return self.leave(desk, asks),
                }
            }
            (Host::Opencode, Place::Here(_)) => Route::Inbox,
            (Host::Opencode, place) => {
                let open = matches!(place, Place::Elsewhere);
                if open && self.started.elapsed() < GATHER {
                    return Ok(CHECK);
                }
                if service_runs(&desk.seat).await {
                    Route::Server
                } else if open || record(&desk.seat).await.is_none() {
                    // A session that it does not know would be made up by the start.
                    return self.leave(desk, asks);
                } else {
                    Route::Resume
                }
            }
        };
        let requests: Vec<Id> = asks.iter().map(|a| a.request).collect();
        let seat = desk.seat.clone();
        let wake = Wake {
            id: Id::new_v4(),
            text: text(&requests),
            requests,
            route,
            at: crate::now(),
            sent: false,
            stand: false,
            from: blocking(move || seat.size()).await.unwrap_or(0),
        };
        desk.log.push(wake.at);
        let excess = desk.log.len().saturating_sub(ROW);
        desk.log.drain(..excess);
        self.send(desk, wake).await
    }
    /// Notes the intent, acts, and notes that it happened.
    async fn send(&self, desk: &mut Desk, wake: Wake) -> Result<Duration> {
        desk.wake = Some(wake.clone());
        self.save(desk)?;
        let sent = match wake.route {
            Route::Inbox => self.post(&desk.seat, &wake).await,
            Route::Resume => self.resume(&desk.seat, &wake.text).map(|()| Posted::Done),
            Route::Queue | Route::Server => command(&desk.seat, &wake).await.map(|()| Posted::Done),
        };
        match sent {
            Ok(Posted::Done) => {
                desk.wake = Some(Wake { sent: true, ..wake });
            }
            Ok(Posted::Gone) => desk.wake = None,
            // Nobody can say. `follow` finds out.
            Ok(Posted::Failed) => return Ok(5 * CHECK),
            Err(e) => {
                eprintln!("{} was not started: {e}", desk.seat.host.name());
                desk.wake = None;
                desk.failed += 1;
            }
        }
        self.save(desk)?;
        Ok(CHECK)
    }
    async fn post(&self, seat: &Seat, wake: &Wake) -> Result<Posted> {
        let Place::Here(to) = self.place(seat) else {
            return Ok(Posted::Gone);
        };
        let (reply, answer) = tokio::sync::oneshot::channel();
        held(&self.replies).insert(wake.id, reply);
        let message = json!({"type":"post","wake":wake.id,"session":seat.session,"text":wake.text});
        let _ = to.send(message);
        let result = tokio::time::timeout(Duration::from_secs(10), answer).await;
        held(&self.replies).remove(&wake.id);
        Ok(match result {
            Ok(Ok(result)) => result,
            _ => Posted::Failed,
        })
    }
    /// The started client holds this file as its input, and with it the lock. So the next listener
    /// can see that it still runs, whoever started it.
    fn lock(&self, seat: &Seat) -> Result<Option<std::fs::File>> {
        let name = format!("{}.lock", seat.id());
        let file = self.desks.private_file(name, Access::Lock)?;
        Ok(file.try_lock().is_ok().then_some(file))
    }
    fn free(&self, seat: &Seat) -> Result<bool> {
        self.lock(seat).map(|lock| lock.is_some())
    }
    fn resume(&self, seat: &Seat, text: &str) -> Result<()> {
        let Some(lock) = self.lock(seat)? else {
            return Err(Error::invalid("it is still running from the last time"));
        };
        let args: Vec<&str> = match seat.host {
            Host::Claude => vec!["-p", "--resume", &seat.session, text],
            // With a server that ends together with the turn.
            Host::Opencode => vec!["--standalone", "run", "--session", &seat.session, text],
            Host::Codex => vec![
                "exec",
                "resume",
                "--skip-git-repo-check",
                &seat.session,
                text,
            ],
        };
        let mut command = client_command(seat)?;
        command
            .args(args)
            .stdin(Stdio::from(lock))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            // It outlives this listener.
            .process_group(0);
        use crate::error::Context;
        command.spawn().at(seat.host.command()).map(drop)
    }

    // ---- What people see ----

    /// Returns whether something is still owed.
    async fn report(&self, desk: &mut Desk) -> Result<bool> {
        if desk.receipts.is_empty() {
            return Ok(false);
        }
        let open = matches!(self.place(&desk.seat), Place::Here(_));
        let state = if open { "working" } else { "idle" };
        let input = json!({"session_id":desk.seat.id(),"state":state,
            "listener":open,"receipts":desk.receipts,"client":desk.seat.host.command()});
        match self.client.beat(&input).await {
            // An older server has no place for receipts.
            Err(e) if e.api_code() == Some(ErrorCode::InvalidInput) => {}
            Err(e) if e.is_final() => return Err(e),
            Err(e) => {
                eprintln!("Receipt: {e}");
                return Ok(true);
            }
            Ok(_) => {}
        }
        desk.receipts.clear();
        self.save(desk)?;
        Ok(false)
    }
    /// One ordinary question to the owner, so the app, the phone and Slack all show it.
    async fn ask_owner(
        &self,
        seat: &Seat,
        role: Role,
        question: &str,
        options: &[&str],
        days: i64,
    ) -> Result<Id> {
        let me = self.client.profile().actor_id;
        let reply = self
            .client
            .call_op("directory", &json!({"actor":me}), None)
            .await?;
        let owner = &reply.data()["items"][0]["owner"];
        let to = if owner.is_null() {
            json!(me)
        } else {
            owner.clone()
        };
        let id = Id::new_v4();
        self.asks.begin(id, role, true, seat.clone())?;
        let deadline: Time = crate::now() + chrono::Duration::days(days);
        let input = json!({"id":id,"to":to,"question":question,"options":options,
            "deadline":deadline});
        match self.client.call_op("request.ask", &input, None).await {
            Ok(_) => Ok(id),
            Err(e) => {
                self.asks.done(id);
                Err(e)
            }
        }
    }
    async fn pause(&self, desk: &mut Desk, question: &str) -> Result<()> {
        let options = [GO_ON, STOP];
        let card = self.ask_owner(&desk.seat, Role::Guard, question, &options, 7);
        desk.paused = Some(card.await?);
        self.save(desk)
    }
    /// The owner said whether a paused session may go on.
    fn decided(&self, card: &Ask, go_on: bool) -> Result<()> {
        let mut desk = self.desk(&card.seat)?;
        desk.log.clear();
        desk.failed = 0;
        desk.paused = None;
        if !go_on {
            let waiting: Vec<Ask> = self
                .asks
                .list()?
                .into_iter()
                .filter(|a| a.seat.session == card.seat.session)
                .filter(|a| a.answered.is_some() && a.woken.is_none())
                .collect();
            self.leave(&mut desk, &waiting)?;
        }
        self.save(&desk)?;
        self.asks.done(card.request);
        Ok(())
    }

    /// Tells the server which sessions are open, which wait, and what stands in their windows.
    async fn presence(&self) -> Error {
        let mut told: BTreeMap<Id, (Presence, bool, Instant)> = BTreeMap::new();
        let mut prompts: HashMap<Id, Instant> = HashMap::new();
        loop {
            let result = async {
                self.beats(&mut told).await?;
                self.windows(&mut prompts).await
            };
            match result.await {
                Err(e) if e.is_final() => return e,
                Err(e) => eprintln!("Presence: {e}"),
                Ok(()) => {}
            }
            let _ = tokio::time::timeout(BEAT, self.moved.notified()).await;
            // Several changes at once are one look.
            tokio::time::sleep(CHECK).await;
        }
    }
    fn sessions(&self) -> Result<BTreeMap<Id, (Presence, bool, Host)>> {
        let mut waits: HashMap<Id, (bool, &'static str)> = HashMap::new();
        let mut now = BTreeMap::new();
        let recent = chrono::Duration::days(RECENT_DAYS);
        for ask in self.asks.list()? {
            let asked = matches!(ask.role, Role::Asked | Role::Claimed) && ask.answered.is_none();
            if asked && crate::now() - ask.at < recent {
                let entry = waits.entry(ask.seat.id()).or_insert((false, ""));
                entry.0 |= ask.person;
                now.insert(
                    ask.seat.id(),
                    (Presence::Idle, !ask.seat.hosted, ask.seat.host),
                );
            }
        }
        for open in held(&self.peers).values().flat_map(|p| &p.open) {
            now.insert(open.seat.id(), (open.state, true, open.seat.host));
        }
        for (id, (state, ..)) in &mut now {
            if *state == Presence::Idle
                && let Some((person, _)) = waits.get(id)
            {
                *state = match person {
                    true => Presence::WaitingForHuman,
                    false => Presence::HandingOff,
                };
            }
        }
        Ok(now)
    }
    async fn beats(&self, told: &mut BTreeMap<Id, (Presence, bool, Instant)>) -> Result<()> {
        let now = self.sessions()?;
        let gone: Vec<Id> = told
            .keys()
            .filter(|id| !now.contains_key(id))
            .copied()
            .collect();
        for id in gone {
            self.beat(id, Presence::Idle, false, None).await?;
            told.remove(&id);
        }
        for (id, (state, listener, host)) in now {
            let known = told
                .get(&id)
                .is_some_and(|(s, l, at)| (*s, *l) == (state, listener) && at.elapsed() < BEAT);
            if !known {
                self.beat(id, state, listener, Some(host)).await?;
                told.insert(id, (state, listener, Instant::now()));
            }
        }
        Ok(())
    }
    /// Without a host the server keeps the tool it knows.
    async fn beat(
        &self,
        id: Id,
        state: Presence,
        listener: bool,
        host: Option<Host>,
    ) -> Result<()> {
        let mut input = json!({"session_id":id,"state":state,"listener":listener});
        if let Some(host) = host {
            input["client"] = json!(host.command());
        }
        self.client.beat(&input).await.map(drop)
    }
    /// The last word before this listener ends.
    pub async fn goodbye(&self) {
        for (id, _) in self.sessions().unwrap_or_default() {
            let _ = self.beat(id, Presence::Idle, false, None).await;
        }
    }
    /// A client that asks in its own window stops there, and nobody in the app would know.
    async fn windows(&self, since: &mut HashMap<Id, Instant>) -> Result<()> {
        let asking: HashMap<Id, (Seat, Prompt)> = held(&self.peers)
            .values()
            .flat_map(|p| &p.open)
            .filter(|o| !o.seat.hosted)
            .filter_map(|o| Some((o.seat.id(), (o.seat.clone(), o.prompt?))))
            .collect();
        since.retain(|id, _| asking.contains_key(id));
        let mut shown = HashSet::new();
        for card in self.asks.list()? {
            if card.role != Role::Window {
                continue;
            }
            let id = card.seat.id();
            if asking.contains_key(&id) || self.started.elapsed() < GATHER {
                shown.insert(id);
            } else {
                self.withdraw(&card).await?;
            }
        }
        for (id, (seat, prompt)) in asking {
            let first = *since.entry(id).or_insert_with(Instant::now);
            if first.elapsed() < PATIENCE || shown.contains(&id) {
                continue;
            }
            let what = match prompt {
                Prompt::Permission => "needs a permission",
                Prompt::Question => "asks a question",
            };
            let question = format!(
                "{} {what} in its window on {}. Answer it there.",
                seat.host.name(),
                self.client.profile().label,
            );
            self.ask_owner(&seat, Role::Window, &question, &["Seen"], 1)
                .await?;
        }
        Ok(())
    }
    async fn withdraw(&self, card: &Ask) -> Result<()> {
        let id = card.request;
        let reply = self
            .client
            .call_op("request.list", &json!({"id":id}), None)
            .await?;
        let found = &reply.data()["items"][0];
        if found["state"] == "pending" {
            let input = json!({"id":id,"expected":found["rev"],"reason":"Answered in the window."});
            match self.client.call_op("request.stop", &input, None).await {
                // Decided in the same moment.
                Err(Error::Api(_)) | Ok(_) => {}
                Err(e) => return Err(e),
            }
        }
        self.asks.done(id);
        Ok(())
    }
}
impl Desk {
    fn receipt(&mut self, requests: &[Id], state: What) {
        self.receipts.extend(requests.iter().map(|request| Receipt {
            request: *request,
            state,
            at: crate::now(),
            client: self.seat.host.name().into(),
        }));
    }
}
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    match tokio::task::spawn_blocking(work).await {
        Ok(value) => value,
        Err(e) => std::panic::resume_unwind(e.into_panic()),
    }
}
/// The client's own command as the session knew it, with nothing of Zack's in its environment.
pub(crate) fn client_command(seat: &Seat) -> Result<tokio::process::Command> {
    let program: PathBuf = seat::program(seat).ok_or_else(|| {
        Error::invalid(format!("the command {} was not found", seat.host.command()))
    })?;
    let mut command = tokio::process::Command::new(program);
    strip_credentials(&mut command);
    command.current_dir(Path::new(&seat.dir));
    if let Some(path) = &seat.path {
        command.env("PATH", path);
    }
    if let (Some(name), Some(config)) = (seat.host.config_var(), &seat.config) {
        command.env(name, config);
    }
    command.env(seat::WOKEN, "1");
    Ok(command)
}
async fn command(seat: &Seat, wake: &Wake) -> Result<()> {
    let mut command = client_command(seat)?;
    match wake.route {
        Route::Queue => {
            command.args(["queue", "--thread", &seat.session, "--message", &wake.text]);
            command.arg("--resume");
        }
        _ => {
            // Without a service this command would start one.
            if !service_runs(seat).await {
                return Err(Error::invalid("its background service ended"));
            }
            command.args(message(seat, wake.id, &wake.text));
        }
    }
    finish(seat, command).await
}
/// A message under an id of ours, which OpenCode takes only once.
pub(crate) fn message(seat: &Seat, wake: Id, text: &str) -> [String; 5] {
    let id = format!("msg_zack{}", wake.simple());
    let body = json!({"id":id,"text":text,"description":"Zack"});
    let path = format!("/api/session/{}/synthetic", seat.session);
    ["api", "POST", &path, "--data", &body.to_string()].map(String::from)
}
/// What OpenCode has of this session, newest first. `None` if it does not know the session. It is
/// read with a server that ends again.
async fn record(seat: &Seat) -> Option<Vec<Value>> {
    let path = format!("/api/session/{}/message", seat.session);
    let said = said(seat, &["--standalone", "api", "GET", &path]).await?;
    let said: Value = serde_json::from_slice(&said).ok()?;
    said["data"].as_array().cloned()
}
/// A message can be stored without a turn. Only what the agent did after it is a proof.
fn took(said: &[Value], text: &str) -> Proof {
    let told = said
        .iter()
        .skip_while(|m| m["type"] != "assistant")
        .any(|m| {
            matches!(m["type"].as_str(), Some("user" | "synthetic"))
                && m["text"].as_str().is_some_and(|t| t.contains(text))
        });
    if told { Proof::Told } else { Proof::NotTold }
}
/// Asked first, because every other command would start the service.
async fn service_runs(seat: &Seat) -> bool {
    let status = said(seat, &["service", "status"]).await;
    status.is_some_and(|s| !String::from_utf8_lossy(&s).trim().starts_with("stopped"))
}
async fn said(seat: &Seat, args: &[&str]) -> Option<Vec<u8>> {
    let mut command = client_command(seat).ok()?;
    command
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let output = tokio::time::timeout(COMMAND, command.output()).await;
    let output = output.ok()?.ok()?;
    output.status.success().then_some(output.stdout)
}
/// Runs it to its end.
pub(crate) async fn finish(seat: &Seat, mut command: tokio::process::Command) -> Result<()> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    use crate::error::Context;
    let name = seat.host.command();
    let mut child = command.spawn().at(name)?;
    let status = tokio::time::timeout(COMMAND, child.wait())
        .await
        .map_err(|_| Error::invalid(format!("{name} did not finish in a minute")))?
        .at(name)?;
    match status.success() {
        true => Ok(()),
        false => Err(Error::invalid(format!("{name} ended with {status}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stored_message_is_no_proof_until_the_agent_did_something() {
        let row = |kind: &str, text: &str| json!({"type":kind,"text":text});
        let (ours, reply) = (row("synthetic", "Zack: one"), row("assistant", ""));
        let old = row("user", "Hello");
        let is = |said: &[&Value]| {
            let said: Vec<Value> = said.iter().map(|v| (*v).clone()).collect();
            took(&said, "Zack: one")
        };
        // Newest first.
        assert_eq!(is(&[&reply, &ours, &reply, &old]), Proof::Told);
        assert_eq!(is(&[&ours, &reply, &old]), Proof::NotTold);
        assert_eq!(is(&[&reply, &old]), Proof::NotTold);
        assert_eq!(is(&[]), Proof::NotTold);
    }
}
