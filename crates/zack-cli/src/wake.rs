//! The listener's half of the wake-up: an answer goes to exactly the session that asked, once.
//!
//! Before anything reaches a client, the intent is on disk. Afterwards the client's own record says
//! whether the text arrived. Only what provably did not is repeated. When nobody can say, the answer
//! stays unread and the card asks a person to open the session: a wake-up that is missing is an
//! annoyance, a second start is damage.
use crate::{
    asks::{self, Answered, Ask, Asks, Leaves, Left, Read, Receipt, Role, What},
    bridge::{Open, Posted, Prompt},
    client::{Client, backoff},
    course::{Seen, Watch},
    dir::Dir,
    door::own,
    ending::{self, Ending, Why},
    error::{Error, Result},
    os,
    profile::Store,
    runner,
    seat::{self, Host, Look, Mark, Proof, Seat},
    t3::{self, Stand, Thread},
    terms::{self, Allowed, Terms},
    window,
};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    process::Stdio,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};
use tokio::sync::{Notify, Semaphore, mpsc, watch};
use zack_proto::{
    Brief, ErrorCode, Id, NotStarted, Presence, Ref, Seq, T3, Time, WaitPage,
    now::{Did, Doing, Heard, SESSIONS, Told},
    nudge::Taken,
    runner::{Account, Halted},
};

/// Answers that arrive this close together are one wake-up. It also leaves an agent that waits
/// for the answer itself the time to take it.
const TOGETHER: Duration = Duration::from_millis(1200);
/// How often a wake-up under way is looked at.
const CHECK: Duration = Duration::from_secs(1);
const BEAT: Duration = Duration::from_secs(30);
/// How often the records of open sessions are looked at, together with `CHECK`.
const GLANCE: Duration = Duration::from_secs(4);
/// While nothing changes, a session is told anew after this long, with its age.
const STEP: Duration = Duration::from_secs(15);
/// A server without a place for what sessions do is asked again after this long. It can be updated.
const DEAF: Duration = Duration::from_secs(600);
const NOW: &str = "/api/v1/now";
/// After a start the open sessions need a moment to find this listener.
const GATHER: Duration = Duration::from_secs(20);
/// A request that the server does not know after this long never got there.
const LOST: i64 = 10;
/// A client that did not take the text gets it this many times.
const TRIES: u32 = 2;
const COMMAND: Duration = Duration::from_secs(60);
/// A message that T3 Code took is in its thread within this time.
const SHOWN: Duration = Duration::from_secs(15);
/// Without a proof the card says so after this long.
const LIMIT: Duration = Duration::from_secs(100);
/// When a text that did not arrive in an open window is sent again, counted from the first time.
const POSTS: [Duration; 3] = [
    Duration::ZERO,
    Duration::from_secs(5),
    Duration::from_secs(20),
];
/// A session gets the same news again this often, if a limit or the service kept it from reading.
const RESTS: u32 = 2;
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
    /// T3 Code, which gives it to the thread as the next message.
    Thread,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Wake {
    /// Whoever takes it twice can see that it is the same one.
    id: Id,
    requests: Vec<Id>,
    text: String,
    route: Route,
    at: Time,
    /// The client accepted it. That is not yet a proof that the session took it.
    sent: bool,
    #[serde(default)]
    tries: u32,
    /// Only asks for the Stand of an issue. No person hears of it, whatever comes of it.
    #[serde(default)]
    stand: bool,
    /// The session's record at that moment. Only what is new can be the proof.
    #[serde(default)]
    from: Option<Mark>,
}
impl Wake {
    fn new(text: String, requests: Vec<Id>, route: Route, from: Option<Mark>) -> Self {
        Self {
            id: Id::new_v4(),
            requests,
            text,
            route,
            at: crate::now(),
            sent: false,
            tries: 0,
            stand: false,
            from,
        }
    }
    /// For a thread. T3 Code gives its messages no id that this side knows, so the text has one.
    /// Two deliveries can have the same words otherwise.
    fn for_thread(requests: Vec<Id>) -> Self {
        let mut wake = Self::new(text(&requests), requests, Route::Thread, None);
        let id = wake.id.simple().to_string();
        wake.text += &format!(" (Delivery {})", &id[..12]);
        wake
    }
}
/// Everything about one session, in one private file.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Desk {
    version: u32,
    seat: Seat,
    #[serde(default)]
    wake: Option<Wake>,
    /// Not yet with the server.
    #[serde(default)]
    receipts: Vec<Receipt>,
    /// Wake-ups since a person last answered.
    #[serde(default)]
    log: Vec<Time>,
    /// The question whether this session may go on. Only the answer to it takes this away.
    #[serde(default)]
    paused: Option<Id>,
    /// The owner said no. It starts for nothing any more, until a person opens it.
    #[serde(default)]
    stopped: bool,
    /// Wake-ups in a row that the client did not take.
    #[serde(default)]
    failed: u32,
    /// The session was started again for these and has not read them yet.
    #[serde(default)]
    started: Vec<Id>,
    /// Its open window got the news of these and has not read them yet.
    #[serde(default)]
    told: Vec<Id>,
    /// A person has to open the session for these. The card is in `receipts` already, and the
    /// notes about them may not say it yet, see `leave`.
    #[serde(default)]
    shut: Vec<Id>,
    /// Those of them that a thread may have got already.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    unsure: Vec<Id>,
    /// It was asked for a Stand after it ended. Once is enough.
    #[serde(default)]
    stood: bool,
    /// The client that was started last, see `seat::born`. It is noted before that client can do
    /// anything, so without it nothing was started.
    #[serde(default)]
    runner: Option<String>,
    /// Each one that was started for the runner. What an earlier one left is still in its group.
    #[serde(default)]
    groups: Vec<String>,
}
impl Desk {
    fn new(seat: Seat) -> Self {
        Self {
            version: asks::VERSION,
            seat,
            wake: None,
            receipts: vec![],
            log: vec![],
            paused: None,
            stopped: false,
            failed: 0,
            started: vec![],
            told: vec![],
            shut: vec![],
            unsure: vec![],
            stood: false,
            runner: None,
            groups: vec![],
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
/// The line that a woken session reads. It points to the requests and says nothing else.
pub fn text(requests: &[Id]) -> String {
    const NAMED: usize = 5;
    if let [one] = requests {
        return format!(
            "Zack: request {one} changed. Read it with request.list, then continue the work that waited for it."
        );
    }
    let count = requests.len();
    if count > NAMED {
        return format!(
            "Zack: {count} requests changed. Read them all with request.list and the input {{\"answered\":true}}, and call it again until left is 0. Then continue the work that waited for them."
        );
    }
    let named: Vec<String> = requests.iter().map(Id::to_string).collect();
    format!(
        "Zack: requests {} changed. Read them with request.list, then continue the work that waited for them.",
        named.join(", ")
    )
}

/// OpenCode's record does not say whether it changed. It is asked again after this long, so often.
const AGAIN: (Duration, u8) = (Duration::from_secs(300), 12);
/// What `Waker::limits` knows of a session.
enum Looked {
    Working,
    /// The record was read this far, and how often so far.
    Read(Option<Mark>, Instant, u8),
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
    pub(crate) asks: Asks,
    desks: Dir,
    /// This computer may start work, so it is there also without a session.
    pub(crate) on: AtomicBool,
    /// It has started an issue, and takes no other one before that is over.
    pub(crate) busy: AtomicBool,
    peers: Mutex<HashMap<u64, Peer>>,
    replies: Mutex<HashMap<Id, tokio::sync::oneshot::Sender<Posted>>>,
    started: Instant,
    /// The wake-ups under way.
    watched: Mutex<HashMap<Id, Watched>>,
    /// Sessions that a person opened, and the line on which each of them came.
    came: Mutex<HashMap<(u64, Id), Seat>>,
    /// The ones of these that are noted. The line repeats itself until it hears so.
    noted: Mutex<HashSet<(u64, Id)>>,
    /// Since when a session with unread news is not open any more.
    gone: Mutex<HashMap<Id, Instant>>,
    /// Since when a line leads to a session that no client has open, see `fades`.
    fading: Mutex<HashMap<Id, Instant>>,
    /// Cards that this process has already sent without a note on the disk.
    warned: Mutex<HashSet<Id>>,
    /// When T3 Code is asked again about a session that it could not take a message for.
    later: Mutex<HashMap<Id, Instant>>,
    /// What T3 Code said about a thread, and when.
    places: Mutex<HashMap<Thread, (Instant, Option<T3>)>>,
    /// What T3 Code is asked or told right now.
    errands: Errands,
    /// This server is from before threads.
    no_threads: AtomicBool,
    /// An account here may be known as one that cannot work. The first turn that ends well says more.
    halted: AtomicBool,
    /// There may be something to deliver.
    nudge: Arc<Notify>,
    /// Who is open changed.
    pub(crate) moved: Notify,
}
/// Everything that needs the command of T3 Code, which can take its whole time to answer. So no round
/// waits for it. One at a time for each thread, which keeps its messages in order, and a few beside
/// each other.
struct Errands {
    all: Arc<Mutex<HashMap<Thread, Errand>>>,
    free: Arc<Semaphore>,
}
impl Default for Errands {
    fn default() -> Self {
        Self {
            all: Arc::default(),
            free: Arc::new(Semaphore::new(8)),
        }
    }
}
struct Errand {
    /// For which session or wake-up.
    id: Id,
    what: Job,
    came: Option<(Instant, Came)>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Job {
    Stand,
    Find,
    Send,
}
enum Came {
    Stand(Option<Stand>),
    /// Whether the text is in the thread.
    Found(Option<bool>),
    /// See `Thread::send`.
    Sent(std::io::Result<bool>),
}
/// What everybody may see of a session.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Here {
    state: Presence,
    listener: bool,
    on: Option<Id>,
}
impl Here {
    const GONE: Self = Self {
        state: Presence::Idle,
        listener: false,
        on: None,
    };
}
/// What the server was told about the sessions here, and what their records said last.
#[derive(Default)]
struct Course {
    watches: HashMap<Id, Watch>,
    seen: HashMap<Id, (Seat, Seen)>,
    told: BTreeMap<Id, (Here, Instant)>,
    did: HashMap<Id, (Option<Doing>, Instant)>,
    deaf: Option<Instant>,
}
impl Course {
    fn deaf(&self) -> bool {
        self.deaf.is_some_and(|at| at.elapsed() < DEAF)
    }
    /// Reads what is new in the records of these sessions.
    async fn look(&mut self, open: HashMap<Id, (Seat, Option<Seen>)>) {
        let mut watches = std::mem::take(&mut self.watches);
        (self.watches, self.seen) = blocking(move || {
            watches.retain(|id, _| open.contains_key(id));
            let look = |(id, (seat, said)): (Id, (Seat, Option<Seen>))| {
                let watch = watches.entry(id);
                let watch = watch.or_insert_with(|| Watch::new(seat.clone()));
                // Its own client said it already.
                let seen = said.unwrap_or_else(|| watch.look());
                (id, (seat, seen))
            };
            let seen = open.into_iter().map(look).collect();
            (watches, seen)
        })
        .await;
    }
}
struct Watched {
    /// Since when this process knows it, and how old it was then.
    since: Instant,
    before: Duration,
    look: Look,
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
            on: Default::default(),
            busy: Default::default(),
            peers: Default::default(),
            replies: Default::default(),
            started: Instant::now(),
            watched: Default::default(),
            came: Default::default(),
            noted: Default::default(),
            gone: Default::default(),
            fading: Default::default(),
            warned: Default::default(),
            later: Default::default(),
            places: Default::default(),
            errands: Errands::default(),
            no_threads: Default::default(),
            halted: AtomicBool::new(true),
            nudge: Default::default(),
            moved: Default::default(),
        }))
    }
    fn key(seat: &Seat) -> String {
        format!("{}.json", seat.id())
    }
    /// `None` if this version cannot read it. Then nobody knows what was started, so nothing is.
    fn desk(&self, seat: &Seat) -> Result<Option<Desk>> {
        let mut desk = match self.desks.read_private(Self::key(seat)) {
            Ok(bytes) => parse(&bytes),
            Err(e) if e.is_not_found() => Some(Desk::new(seat.clone())),
            Err(e) => return Err(e),
        };
        // An earlier listener can have ended in the middle of it.
        if let Some(desk) = &mut desk {
            self.shut(desk)?;
        }
        Ok(desk)
    }
    fn save(&self, desk: &Desk) -> Result<()> {
        let bytes = serde_json::to_vec(desk).map_err(|_| Error::invalid("wake-up"))?;
        own::write(&self.desks, &Self::key(&desk.seat), &bytes)
    }
    fn desks(&self) -> Result<Vec<Desk>> {
        let names = self.desks.names()?;
        let files = names
            .iter()
            .filter(|n| n.to_string_lossy().ends_with(".json"));
        Ok(files
            .filter_map(|n| parse(&self.desks.read_private(n).ok()?))
            .filter(|desk| desk.seat.machine == seat::machine())
            .collect())
    }

    /// Runs until the sign-in ends.
    pub async fn run(self: Arc<Self>, hints: watch::Receiver<u64>) -> Error {
        tokio::select! {
            error = self.listen(hints) => error,
            error = self.deliver() => error,
            error = self.presence() => error,
        }
    }

    /// This session was started for this issue. What it takes on itself comes first.
    pub(crate) fn starts_on(&self, issue: Id, seat: &Seat) {
        if self.asks.on(seat.id()).is_none() {
            self.asks.is_on(issue, Some(seat.id()));
            self.moved.notify_one();
        }
    }

    // ---- Who is open ----

    pub fn attach(&self, peer: u64, to: &mpsc::UnboundedSender<Value>, mut open: Vec<Open>) {
        // All of them are in one client, and the first one says how that was started.
        if let Some((first, more)) = open.split_first_mut() {
            for open in more.iter_mut().filter(|o| o.seat.terms.is_none()) {
                open.seat.path.clone_from(&first.seat.path);
                open.seat.terms.clone_from(&first.seat.terms);
            }
        }
        let mut noted = held(&self.noted);
        // A window can show another session and then this one again.
        noted.retain(|(line, id)| *line != peer || open.iter().any(|o| o.seat.id() == *id));
        for open in open.iter().filter(|o| o.new) {
            let key = (peer, open.seat.id());
            if !noted.contains(&key) {
                held(&self.came).insert(key, open.seat.clone());
            }
        }
        drop(noted);
        let to = to.clone();
        held(&self.peers).insert(peer, Peer { to, open });
        self.moved.notify_one();
        self.nudge.notify_one();
    }
    /// A person opened these. Whatever they have not read can go into their windows now, also what
    /// a client got before and did not get to.
    fn welcome(&self) -> Result<()> {
        // Out of the lock first. The loop puts some of them back.
        let came = std::mem::take(&mut *held(&self.came));
        for (key, seat) in came {
            let Some(mut desk) = self.desk(&seat)? else {
                continue;
            };
            // It can be the client that we started, and that tells its name too.
            if !self.free(&desk) || desk.wake.is_some() {
                held(&self.came).insert(key, seat);
                continue;
            }
            let Place::Here(to) = self.place(&seat) else {
                continue;
            };
            // T3 Code opens it for our own message too, and keeps that until the session takes it.
            let theirs = seat.t3.is_some();
            let mut told = vec![];
            for ask in self.asks.list()? {
                let waits = ask.role.waits() && ask.answered.is_some() && ask.seat.same(&seat);
                let again = ask.left == Left::Closed || ask.woken.is_some() && !theirs;
                if waits && again {
                    self.asks.change(ask.request, |ask| {
                        ask.left = Left::Open;
                        ask.woken = None;
                    })?;
                } else if desk.told.contains(&ask.request) {
                    told.push(ask.request);
                }
            }
            if desk.stopped || !desk.started.is_empty() || desk.told != told {
                desk.stopped = false;
                desk.started.clear();
                desk.told = told;
                self.save(&desk)?;
            }
            held(&self.noted).insert(key);
            let _ = to.send(json!({"type":"welcomed","session":seat.session}));
        }
        Ok(())
    }
    pub fn detach(&self, peer: u64) {
        if held(&self.peers).remove(&peer).is_some() {
            held(&self.noted).retain(|(line, _)| *line != peer);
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
            open.any(|o| o.seat.same(seat)).then(|| peer.to.clone())
        });
        match (here, seat.open()) {
            (Some(to), _) => Place::Here(to),
            (None, Some(false)) => Place::Closed,
            (None, _) => Place::Elsewhere,
        }
    }

    /// The thread of T3 Code that an open session works in.
    fn thread(&self, seat: &Seat) -> Option<Thread> {
        let peers = held(&self.peers);
        let mut open = peers.values().flat_map(|peer| &peer.open);
        open.find(|o| o.seat.same(seat))?.seat.t3.clone()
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
    /// The questions of which nobody here knows an answer yet.
    fn waiting(&self) -> Result<Vec<Id>> {
        let asks = self.asks.list()?.into_iter();
        let open = asks.filter(|a| a.answered.is_none() && a.role != Role::Stand);
        let mut waiting: Vec<Id> = open.map(|a| a.request).collect();
        for strange in self.asks.strange()? {
            if !held(&self.warned).contains(&strange.request) {
                waiting.push(strange.request);
            }
        }
        Ok(waiting)
    }
    async fn signals(&self, cursor: &mut Option<Seq>) -> Result<()> {
        loop {
            let waiting = self.waiting()?;
            if waiting.is_empty() {
                *cursor = None;
                return Ok(());
            }
            let Some(mut since) = *cursor else {
                // Whatever was missed is in the requests themselves. The position comes first, so
                // nothing falls between the two.
                let brief = self.client.call_op("prime", &json!({}), None).await?;
                let through = brief.parse::<Brief>()?.through;
                // Also what was asked while this was under way.
                self.settle(&self.waiting()?).await?;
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
                // Looked at after the page. A question can come and be answered while it is under
                // way, and the next page does not have its answer any more.
                let waiting = self.waiting()?;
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
            let Some(ask) = self.asks.get(*id)? else {
                self.stranger(*id, found["state"].as_str()).await?;
                continue;
            };
            let Some(state) = found["state"].as_str() else {
                if !ask.known && crate::now() - ask.at > chrono::Duration::minutes(LOST) {
                    self.asks.forget(*id);
                }
                continue;
            };
            if !asks::settled(ask.role, state) {
                self.asks.change(*id, |ask| ask.known = true)?;
                continue;
            }
            if asks::void(state) && ask.role.waits() {
                self.asks.done(*id);
                continue;
            }
            // A card about a limit. Every other answer leaves the session as it is.
            let now = crate::now();
            let at = match &ask.go {
                // Its own words are not here yet, see `limited`.
                Some((go, _)) if go.is_empty() => continue,
                Some((go, _)) if found["outcome"]["text"] != **go => {
                    self.asks.done(*id);
                    continue;
                }
                Some((_, at)) => now.max(*at),
                None => now,
            };
            // What it means for the session is decided in `round`.
            let go_on = ask.role == Role::Guard && found["outcome"]["text"] == GO_ON;
            self.asks.change(*id, |ask| {
                ask.answered = Some(Answered {
                    at,
                    person: ask.person && state != "fallback",
                    go_on,
                });
            })?;
        }
        if !ids.is_empty() {
            self.nudge.notify_one();
        }
        Ok(())
    }

    /// The answer to a question that another version of Zack noted. The file stays as it is.
    async fn stranger(&self, id: Id, state: Option<&str>) -> Result<()> {
        let strange = self.asks.strange()?;
        let Some(strange) = strange.into_iter().find(|s| s.request == id) else {
            return Ok(());
        };
        let over = state.is_some_and(|s| asks::settled(Role::Claimed, s) && !asks::void(s));
        if over && !held(&self.warned).contains(&id) {
            let mut receipt = json!({"request":id,"state":What::OpenSession,"at":crate::now()});
            let mut known = id;
            if let Some(host) = strange.host {
                receipt["client"] = json!(host);
                if let Some(session) = strange.session {
                    known = seat::known_as(host, &session);
                    if let Some(name) = seat::short_name(host, &session) {
                        receipt["session"] = json!(name);
                    }
                }
            }
            let input = json!({"session_id":known,"state":Presence::Idle,
                "listener":false,"receipts":[receipt]});
            let reply = asks::beat(&self.client, input, self.asks.on(known)).await?;
            // Not decided for the server yet. Its next signal about it brings us back here.
            let owed = reply.data()["undecided"].as_array();
            if !owed.is_some_and(|ids| ids.contains(&json!(id))) {
                held(&self.warned).insert(id);
            }
        }
        Ok(())
    }
    /// The same card as `leave`, for when there can be no note about it on the disk.
    async fn warn(&self, seat: &Seat, ids: impl Iterator<Item = Id>) -> Result<()> {
        let ids: Vec<Id> = ids.filter(|id| !held(&self.warned).contains(id)).collect();
        let new = |id: &Id| Receipt::new(*id, What::OpenSession, seat);
        let mut news: Vec<Receipt> = ids.iter().map(new).collect();
        let open = matches!(self.place(seat), Place::Here(_));
        let state = if open { "working" } else { "idle" };
        {
            let (id, news) = (seat.id(), &mut news);
            asks::report(&self.client, id, self.asks.on(id), state, open, news).await?;
        }
        let owed = |id: &Id| news.iter().any(|r| r.request == *id);
        held(&self.warned).extend(ids.into_iter().filter(|id| !owed(id)));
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
        let torn = self.torn().await?;
        let young = self.asks.unreported(|read| {
            // Without a desk only the word about it is lost.
            let Some(mut desk) = self.desk(&read.seat)? else {
                return Ok(());
            };
            desk.receipts.extend(read.receipts.clone());
            self.save(&desk)
        })?;
        self.welcome()?;
        let mut sessions: BTreeMap<Id, (Seat, Vec<Ask>)> = BTreeMap::new();
        for desk in self.desks()? {
            if desk.busy() {
                sessions.insert(desk.seat.id(), (desk.seat, vec![]));
            }
        }
        let mut later = 20 * BEAT;
        for ask in self.asks.list()? {
            if ask.role == Role::Guard && ask.answered.is_some() {
                self.decided(&ask)?;
            }
            if ask.ready() {
                let entry = sessions
                    .entry(ask.seat.id())
                    .or_insert_with(|| (ask.seat.clone(), vec![]));
                entry.1.push(ask);
            } else if let Some(answered) = ask.answered
                && let Ok(wait) = (answered.at - crate::now()).to_std()
            {
                later = later.min(wait + CHECK);
            }
        }
        let mut next = self.stands().await?.min(later);
        if young || torn {
            next = next.min(5 * CHECK);
        }
        for (seat, ready) in sessions.into_values() {
            let old = |a: &Ask| {
                let since = a.answered.map(|x| crate::now() - x.at);
                let since = since.map(|s| s.to_std().unwrap_or(LIMIT));
                a.left == Left::No && since.is_some_and(|s| s >= LIMIT)
            };
            // Whatever holds it up, for example a session at work or a full disk.
            let late: Vec<Id> = ready.iter().filter(|a| old(a)).map(|a| a.request).collect();
            if !late.is_empty() {
                next = next.min(BEAT);
            }
            let done = self.session(seat.clone(), ready).await;
            let reading = self.asks.in_reading()?;
            let still = |id: &Id| {
                let ask = self.asks.get(*id);
                ask.is_ok_and(|a| a.is_some_and(|a| a.ready())) && !reading.contains(id)
            };
            match self.warn(&seat, late.into_iter().filter(still)).await {
                Err(e) if e.is_final() => return Err(e),
                Err(e) => eprintln!("Receipt: {e}"),
                Ok(()) => {}
            }
            let wait = match done {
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
    /// Replies whose process ended before it could say that they are out. The client's own record
    /// says whether they arrived. Until that is decided nobody is started or told for them. Returns
    /// whether one is left for later.
    async fn torn(&self) -> Result<bool> {
        let mut left = false;
        for (name, read) in self.asks.on_the_way()? {
            // It can have come to the end between these two looks.
            let writes = read.writer.as_deref().is_some_and(seat::runs) && read.age() < LIMIT;
            if writes || !self.asks.is_sent(&name)? {
                left = true;
                continue;
            }
            match got(&read).await {
                Proof::Told => {
                    let _ = self.asks.arrived(&name);
                }
                // The answer still waits for the session, as if nobody had asked for it.
                Proof::NotTold => self.asks.unsent(&name),
                Proof::Unknown if self.unclear(&read)? => self.asks.unsent(&name),
                Proof::Unknown => left = true,
            }
        }
        Ok(left)
    }
    /// Nobody can say whether this session has read it, so a person looks. `false` as long as the
    /// record can still say it.
    fn unclear(&self, read: &Read) -> Result<bool> {
        let mut asks = vec![];
        for id in read.requests() {
            asks.extend(self.asks.get(id)?);
        }
        let Some(mut desk) = self.desk(&read.seat)?.filter(|_| !asks.is_empty()) else {
            return Ok(true);
        };
        let age = read.age();
        // What was started for it is over, or its window is gone.
        let ours = !desk.started.is_empty() && self.free(&desk);
        let over = ours || matches!(self.place(&read.seat), Place::Closed);
        if age < LIMIT && (desk.wake.is_some() || !(over && age >= 5 * CHECK)) {
            return Ok(false);
        }
        // A wake-up for the same answer waited for this. It ends here, with all that it was for.
        let same = |wake: &mut Wake| asks.iter().any(|a| wake.requests.contains(&a.request));
        if let Some(wake) = desk.wake.take_if(same) {
            held(&self.watched).remove(&wake.id);
            if wake.route == Route::Thread {
                desk.unsure.extend(&wake.requests);
            }
            for id in wake.requests {
                if asks.iter().all(|ask| ask.request != id) {
                    asks.extend(self.asks.get(id)?);
                }
            }
        }
        let other = |id: &Id| asks.iter().all(|ask| ask.request != *id);
        desk.started.retain(other);
        desk.told.retain(other);
        self.leave(&mut desk, &asks, Some(NotStarted::Unclear))?;
        Ok(true)
    }
    /// Sessions that ended in the middle of an issue, without a word for whoever comes next.
    async fn stands(&self) -> Result<Duration> {
        let mut next = 20 * BEAT;
        for ask in self.asks.list()? {
            if ask.role != Role::Stand {
                continue;
            }
            if let Some(leaves) = &ask.leaves {
                if !leaves.told && !self.part(&ask, leaves).await? {
                    next = next.min(CHECK);
                }
                continue;
            }
            if crate::now() - ask.at > chrono::Duration::days(4 * RECENT_DAYS) {
                self.asks.forget(ask.request);
                continue;
            }
            if ask.known {
                continue;
            }
            if !matches!(self.place(&ask.seat), Place::Closed) {
                self.asks.change(ask.request, |ask| ask.answered = None)?;
                continue;
            }
            let desk = self.desk(&ask.seat)?;
            let Some(mut desk) = desk.filter(|d| !d.stood && !d.stopped && !ask.seat.hosted) else {
                self.asks.change(ask.request, |ask| ask.known = true)?;
                continue;
            };
            // It may write it now that it was started for something else, or come back at once.
            let Some(closed) = ask.answered else {
                let closed = Answered {
                    at: crate::now(),
                    person: false,
                    go_on: false,
                };
                self.asks
                    .change(ask.request, |ask| ask.answered = Some(closed))?;
                next = next.min(PATIENCE);
                continue;
            };
            let age = (crate::now() - closed.at).to_std().unwrap_or(PATIENCE);
            let busy = desk.wake.is_some() || desk.paused.is_some() || !self.free(&desk);
            if age < PATIENCE || busy {
                next = next.min(PATIENCE.saturating_sub(age).max(BEAT));
                continue;
            }
            // The rules of the time when it took the issue on.
            desk.seat = ask.seat.clone();
            if let Some(why) = Allowed::of(&desk.seat).await.err() {
                eprintln!("Nobody writes the Stand of {}: {why}", ask.request);
                self.asks.change(ask.request, |ask| ask.known = true)?;
                continue;
            }
            desk.stood = true;
            let text = format!(
                "Zack: this session ended while issue {} is in progress, and its Stand is not up to date. Write it with issue.update: what is done, what is next, what is open. Do nothing else.",
                ask.request
            );
            let from = ask.seat.mark();
            let wake = Wake {
                stand: true,
                ..Wake::new(text, vec![ask.request], Route::Resume, from)
            };
            next = next.min(self.send(&mut desk, wake).await?);
        }
        Ok(next)
    }
    /// Tells a session once that its issue went to somebody else. Returns whether that is over.
    async fn part(&self, ask: &Ask, leaves: &Leaves) -> Result<bool> {
        let (seat, issue) = (&ask.seat, ask.request);
        let place = self.place(seat);
        if let Some(mut desk) = self.desk(seat)? {
            if desk.wake.is_some() || !self.free(&desk) {
                return Ok(false);
            }
            let starts = !leaves.gone && !desk.stopped && !seat.hosted;
            let route = match (seat.host, place) {
                (Host::Codex, _) if seat.open() == Some(true) => Some(Route::Queue),
                (_, Place::Here(_)) if self.fades(seat) => return Ok(false),
                (Host::Claude | Host::Opencode, Place::Here(_)) => Some(Route::Inbox),
                // It may be switched off since the last look.
                (_, Place::Closed) if starts && runner::gives(&self.client, issue).await? => {
                    Some(Route::Resume)
                }
                _ => None,
            };
            if let Some(route) = route {
                let say = match leaves.gone {
                    true => "Another agent is at it already. Stop working on it.",
                    false => {
                        "Save your files, write its Stand with issue.update (what is done, what is next, what to watch out for), and stop. Do not commit or push. Zack takes the files along."
                    }
                };
                let text = format!("Zack: a person gave issue {issue} to somebody else. {say}");
                desk.seat = seat.clone();
                let wake = Wake {
                    stand: true,
                    ..Wake::new(text, vec![issue], route, seat.mark())
                };
                self.send(&mut desk, wake).await?;
            }
        }
        self.asks.change(issue, |ask| {
            ask.leaves.iter_mut().for_each(|leaves| leaves.told = true);
        })?;
        Ok(true)
    }
    /// The issues that sessions here took on.
    pub(crate) fn held(&self) -> Result<Vec<Id>> {
        let mut asks = self.asks.list()?;
        asks.retain(|ask| ask.role == Role::Stand);
        Ok(asks.iter().map(|ask| ask.request).collect())
    }
    /// A person gave this issue to somebody else, and that one may be at it already. Returns whether
    /// nothing is left to wait for from the session that had it, so its folder does not change now.
    pub(crate) fn leaves(&self, issue: Id, gone: bool) -> Result<bool> {
        let Some(ask) = self.asks.get(issue)? else {
            return Ok(true);
        };
        let place = self.place(&ask.seat);
        let closed = matches!(place, Place::Closed) && ask.seat.open() != Some(true);
        let same = |o: &Open| o.seat.same(&ask.seat) && o.state == Presence::Working;
        let busy = self.state(&ask.seat)? == Presence::Working
            || held(&self.peers).values().any(|p| p.open.iter().any(same));
        if let Some(leaves) = ask.leaves.filter(|l| l.gone == gone) {
            if leaves.out.is_some() {
                return Ok(true);
            }
            // Three minutes are for the words. Nobody takes files from under a session at work, and
            // of one inside another program only its end says that it is not.
            let late = crate::now() - leaves.since > chrono::Duration::minutes(3);
            let quiet = matches!(place, Place::Here(_)) && !ask.seat.hosted;
            let silent = closed && self.desk(&ask.seat)?.is_none_or(|d| d.wake.is_none());
            let words = gone || ask.stand || silent || late && quiet;
            return Ok(leaves.told && !busy && words);
        }
        let over = closed && !busy && (gone || ask.stand);
        // An account at its limit has no last words. What it wrote before goes along.
        let mute = closed && !busy && runner::full(self.client.store(), &ask.seat)?;
        self.asks.change(issue, |ask| {
            ask.stand &= over;
            ask.leaves = Some(Leaves {
                since: crate::now(),
                gone,
                told: over || mute,
                out: None,
            });
        })?;
        self.nudge.notify_one();
        self.moved.notify_one();
        Ok(over)
    }
    async fn session(&self, seat: Seat, ready: Vec<Ask>) -> Result<Duration> {
        let Some(mut desk) = self.desk(&seat)? else {
            // It says what was started last, and nobody here can read it.
            let shut = |ask: &Ask| self.asks.change(ask.request, |ask| ask.left = Left::Closed);
            self.warn(&seat, ready.iter().map(|a| a.request)).await?;
            ready.iter().try_for_each(shut)?;
            return Ok(20 * BEAT);
        };
        // Where it lives can have changed since an earlier wake-up.
        desk.seat = ready.last().map_or(desk.seat, |ask| ask.seat.clone());
        if desk.seat.t3.is_none() {
            // A shell does not know the thread it runs in. The client itself does.
            desk.seat.t3 = self.thread(&desk.seat);
        }
        if let Some(wake) = desk.wake.clone()
            && let Some(wait) = self.follow(&mut desk, wake).await?
        {
            return Ok(wait);
        }
        self.ended(&mut desk).await?;
        let unread = !desk.started.is_empty() || !desk.told.is_empty();
        let owed = self.report(&mut desk).await? || unread;
        let idle = if owed { BEAT } else { 20 * BEAT };
        // Some may have been part of the wake-up that just ended, or read in the meantime.
        let mut now = vec![];
        let reading = self.asks.in_reading()?;
        for ask in ready.iter().filter(|a| !reading.contains(&a.request)) {
            now.extend(self.asks.get(ask.request)?.filter(Ask::ready));
        }
        let Some(newest) = now.iter().filter_map(|a| a.answered.map(|x| x.at)).max() else {
            return Ok(idle);
        };
        let age = (crate::now() - newest).to_std().unwrap_or(TOGETHER);
        if age < TOGETHER {
            return Ok(TOGETHER - age);
        }
        if desk.stopped {
            return self.leave(&mut desk, &now, Some(NotStarted::Stopped));
        }
        if let Some(card) = desk.paused
            && self.asks.get(card)?.is_some()
        {
            return Ok(idle);
        }
        // Without its note the question was never decided, so it is asked again.
        let paused = desk.paused.is_some();
        if !paused && now.iter().any(|a| a.answered.is_some_and(|x| x.person)) {
            desk.log.clear();
        }
        if paused || desk.tired(crate::now()) {
            let question = format!(
                "{} on {} was started {} times by answers of other agents, without a person. Let it go on? After Stop nothing starts here until you open the session yourself.",
                desk.seat.host.name(),
                self.client.profile().label,
                desk.log.len(),
            );
            self.pause(&mut desk, &question).await?;
            return Ok(idle);
        }
        self.start(&mut desk, &now).await
    }
    /// Counted with a clock that nobody sets. What an earlier listener began counts as old if the
    /// time on the wall is before that.
    fn age(&self, wake: &Wake) -> Duration {
        let mut watched = held(&self.watched);
        let watched = watched.entry(wake.id).or_insert_with(|| Watched {
            since: Instant::now(),
            before: (crate::now() - wake.at).to_std().unwrap_or(LIMIT),
            look: Look::from(wake.from),
        });
        watched.before + watched.since.elapsed()
    }
    /// How a wake-up under way stands. `None` when it is over.
    async fn follow(&self, desk: &mut Desk, wake: Wake) -> Result<Option<Duration>> {
        if wake.route == Route::Thread {
            return self.follow_thread(desk, wake).await;
        }
        let age = self.age(&wake);
        // Long tool calls delay the moment in which the session takes the text.
        let again = if age < 15 * CHECK { CHECK } else { 5 * CHECK };
        // A record is written a moment after the fact.
        let settled = age > 5 * CHECK;
        let place = self.place(&desk.seat);
        // Two clients would write into the same session. The person's one stays.
        let opened = wake.route == Route::Resume && desk.seat.opened_beside(desk.runner.as_deref());
        // Nothing can come any more. The look at the record has to come after it.
        let over = match (wake.route, &place) {
            (Route::Inbox, Place::Here(_)) => false,
            (Route::Inbox, Place::Elsewhere) => settled && self.started.elapsed() > GATHER,
            (Route::Inbox, Place::Closed) => settled,
            // It is noted before the client can begin, so there was none.
            (Route::Resume, _) if desk.runner.is_none() => true,
            (Route::Resume, _) => (settled || opened) && self.free(desk),
            // Codex keeps its queue to itself, and the service refuses an id that it knows.
            (Route::Queue | Route::Server | Route::Thread, _) => false,
        };
        let mut proof = self.proof(&desk.seat, &wake).await?;
        if wake.route == Route::Resume && desk.runner.is_none() && proof == Proof::Unknown {
            proof = Proof::NotTold;
        }
        if proof == Proof::Told {
            self.finish(desk, &wake)?;
            return Ok(None);
        }
        let early = !over && age < LIMIT;
        if early
            && opened
            && let Some(runner) = &desk.runner
        {
            // Two clients must not write one record. Windows has no way to ask ours to end.
            stop(runner, cfg!(windows) || age > 15 * CHECK).await;
        }
        // The session may be getting an answer right now. `torn` says what became of that.
        let reading = self.asks.in_reading()?;
        for id in wake.requests.iter().filter(|id| reading.contains(id)) {
            if self.asks.get(*id)?.is_some() {
                return Ok(Some(CHECK));
            }
        }
        if early {
            let next = match wake.route {
                Route::Inbox => POSTS.get(wake.tries as usize).copied(),
                Route::Server => Some(Duration::ZERO),
                _ => None,
            };
            return match next.filter(|_| !wake.sent) {
                Some(at) if at <= age => self.send(desk, wake).await.map(Some),
                _ => Ok(Some(again)),
            };
        }
        desk.wake = None;
        held(&self.watched).remove(&wake.id);
        if wake.stand || opened && over {
            // The answer goes into the window now.
            self.save(desk)?;
        } else if over && proof == Proof::NotTold {
            desk.failed += 1;
            self.save(desk)?;
        } else {
            let mut unread = vec![];
            for id in &wake.requests {
                unread.extend(self.asks.get(*id)?);
            }
            self.leave(desk, &unread, None)?;
        }
        Ok(None)
    }
    /// T3 Code has the message, or nobody knows because its command ended in the middle. It is only
    /// said again when it surely did not go out: a thread that does not show it may show it later.
    async fn follow_thread(&self, desk: &mut Desk, wake: Wake) -> Result<Option<Duration>> {
        let mut unread = vec![];
        let read = self.asks.have_read()?;
        for id in wake.requests.iter().filter(|id| !read.contains(id)) {
            unread.extend(self.asks.get(*id)?);
        }
        if unread.is_empty() {
            self.finish(desk, &wake)?;
            return Ok(None);
        }
        let Some(thread) = desk.seat.t3.clone() else {
            return self.unproven(desk, &wake, &unread).map(|()| None);
        };
        if self.sends(&thread, wake.id) {
            match self.errand(&desk.seat, &thread, wake.id, Job::Send, &wake.text) {
                Some(Came::Sent(Ok(true))) => {
                    self.finish(desk, &wake)?;
                    return Ok(None);
                }
                Some(Came::Sent(Err(e))) => {
                    eprintln!("{} was not reached: {e}", t3::NAME);
                    desk.wake = None;
                    desk.failed += 1;
                    held(&self.watched).remove(&wake.id);
                    self.save(desk)?;
                    return Ok(None);
                }
                // The time to look for it begins now.
                Some(_) => {
                    let since = Instant::now();
                    if let Some(watched) = held(&self.watched).get_mut(&wake.id) {
                        (watched.since, watched.before) = (since, Duration::ZERO);
                    }
                }
                None => return Ok(Some(BEAT)),
            }
        }
        if let Some(wait) = self.not_yet(&desk.seat) {
            return Ok(Some(wait));
        }
        let found = self.errand(&desk.seat, &thread, wake.id, Job::Find, &wake.text);
        let Some(Came::Found(found)) = found else {
            return Ok(Some(BEAT));
        };
        let wait = match found {
            Some(true) => {
                self.finish(desk, &wake)?;
                return Ok(None);
            }
            Some(false) => (self.age(&wake) < SHOWN).then_some(5 * CHECK),
            None => t3::again(wake.at),
        };
        if let Some(wait) = wait {
            return Ok(Some(self.put_off(&desk.seat, wait)));
        }
        self.unproven(desk, &wake, &unread).map(|()| None)
    }
    /// Nobody can say whether it arrived, so a person looks.
    fn unproven(&self, desk: &mut Desk, wake: &Wake, unread: &[Ask]) -> Result<()> {
        desk.wake = None;
        desk.unsure.extend(unread.iter().map(|ask| ask.request));
        held(&self.watched).remove(&wake.id);
        self.leave(desk, unread, Some(NotStarted::Unclear))
            .map(drop)
    }
    /// Runs an errand to T3 Code, and returns what came of it once it is over. Until then `None`, and
    /// another round follows as soon as it is.
    fn errand(&self, seat: &Seat, thread: &Thread, id: Id, what: Job, text: &str) -> Option<Came> {
        let mut all = held(&self.errands.all);
        if let Some(errand) = all.get(thread) {
            let (at, _) = errand.came.as_ref()?;
            // A stand from a while ago says nothing about now. What nobody fetches any more goes.
            let fresh = what == Job::Send || at.elapsed() < 5 * CHECK;
            if (errand.id, errand.what) == (id, what) && fresh {
                // Another session can wait for its turn in this thread.
                self.nudge.notify_one();
                return all.remove(thread)?.came.map(|(_, came)| came);
            }
            if (errand.id, errand.what) != (id, what) && at.elapsed() < 5 * CHECK {
                return None;
            }
        }
        let came = None;
        all.insert(thread.clone(), Errand { id, what, came });
        let (seat, thread, text) = (seat.clone(), thread.clone(), text.to_owned());
        let (all, free) = (self.errands.all.clone(), self.errands.free.clone());
        let nudge = self.nudge.clone();
        tokio::spawn(async move {
            let _turn = free.acquire_owned().await;
            let came = match what {
                Job::Stand => Came::Stand(thread.stand(&seat).await),
                Job::Find => Came::Found(thread.has(&seat, &text).await),
                Job::Send => Came::Sent(thread.send(&seat, &text).await),
            };
            if let Some(errand) = held(&all).get_mut(&thread) {
                errand.came = Some((Instant::now(), came));
            }
            nudge.notify_one();
        });
        None
    }
    /// Whether this process is still at it, or knows how it ended.
    fn sends(&self, thread: &Thread, wake: Id) -> bool {
        let all = held(&self.errands.all);
        let mine = |errand: &Errand| (errand.id, errand.what) == (wake, Job::Send);
        all.get(thread).is_some_and(mine)
    }
    /// How long T3 Code is left alone for this session. A round can come at any moment, and each
    /// question is a process.
    fn not_yet(&self, seat: &Seat) -> Option<Duration> {
        let at = held(&self.later).get(&seat.id()).copied()?;
        let left = at.saturating_duration_since(Instant::now());
        (!left.is_zero()).then_some(left)
    }
    fn put_off(&self, seat: &Seat, wait: Duration) -> Duration {
        held(&self.later).insert(seat.id(), Instant::now() + wait);
        wait
    }
    /// The next message of a thread. `Err` says why there is none now, and what becomes of it.
    async fn takes(
        &self,
        desk: &mut Desk,
        asks: &[Ask],
        thread: &Thread,
    ) -> Result<std::result::Result<(), Duration>> {
        if let Some(wait) = self.not_yet(&desk.seat) {
            return Ok(Err(wait));
        }
        if !thread.reachable(&desk.seat) {
            return self.leave(desk, asks, Some(NotStarted::Hosted)).map(Err);
        }
        let id = desk.seat.id();
        let Some(Came::Stand(stand)) = self.errand(&desk.seat, thread, id, Job::Stand, "") else {
            return Ok(Err(BEAT));
        };
        match stand {
            Some(Stand::Takes) => {
                held(&self.later).remove(&desk.seat.id());
                Ok(Ok(()))
            }
            // The person put it away, and only the person takes it out again.
            Some(Stand::Archived) => self.leave(desk, asks, None).map(Err),
            // A message would be the answer to what a person is asked there. Or nobody answers.
            Some(Stand::Asks) | None => {
                let since = asks.iter().filter_map(|a| a.answered.map(|x| x.at)).max();
                match since.and_then(t3::again) {
                    Some(wait) => Ok(Err(self.put_off(&desk.seat, wait))),
                    None => self.leave(desk, asks, None).map(Err),
                }
            }
        }
    }
    /// The text is in the session's own record, or the agent has read every answer.
    async fn proof(&self, seat: &Seat, wake: &Wake) -> Result<Proof> {
        // OpenCode confirms each message. The others say nothing.
        if seat.host == Host::Opencode && wake.route != Route::Resume && wake.sent {
            return Ok(Proof::Told);
        }
        let mut unread = wake.stand;
        let read = self.asks.have_read()?;
        for id in &wake.requests {
            unread |= !read.contains(id) && self.asks.get(*id)?.is_some();
        }
        if !unread {
            return Ok(Proof::Told);
        }
        if seat.host == Host::Opencode {
            // As long as something has the session open, its own server is the one to ask.
            let ask = wake.route == Route::Resume && !matches!(self.place(seat), Place::Here(_));
            let told = ask
                && record(seat)
                    .await
                    .is_some_and(|said| took(&said, &wake.text, wake.at));
            return Ok(if told { Proof::Told } else { Proof::Unknown });
        }
        let (seat, text) = (seat.clone(), wake.text.clone());
        let known = held(&self.watched).get(&wake.id).map(|w| w.look);
        let mut look = known.unwrap_or(Look::from(wake.from));
        let (proof, look) = blocking(move || (seat.told(&text, &mut look), look)).await;
        if let Some(watched) = held(&self.watched).get_mut(&wake.id) {
            watched.look = look;
        }
        Ok(proof)
    }
    fn finish(&self, desk: &mut Desk, wake: &Wake) -> Result<()> {
        desk.wake = None;
        desk.failed = 0;
        held(&self.watched).remove(&wake.id);
        if wake.stand {
            return self.save(desk);
        }
        let state = match wake.route {
            Route::Resume => What::Resumed,
            _ => What::Delivered,
        };
        // The requests first. If this process ends in between, the proof is still there.
        for id in &wake.requests {
            self.asks
                .change(*id, |ask| ask.woken = Some(crate::now()))?;
        }
        desk.receipt(&wake.requests, state);
        match wake.route {
            Route::Resume => desk.started.extend(&wake.requests),
            _ => desk.told.extend(&wake.requests),
        }
        self.save(desk)
    }
    /// A session that got the news and stopped without reading the answer needs a person, for
    /// example because its client may not call Zack without asking.
    async fn ended(&self, desk: &mut Desk) -> Result<()> {
        let mut over = vec![];
        let free = self.free(desk);
        let mut told = vec![];
        for id in std::mem::take(&mut desk.told) {
            if self.asks.get(id)?.is_some() {
                told.push(id);
            }
        }
        let closed = !told.is_empty() && self.closed(&desk.seat);
        if told.is_empty() {
            held(&self.gone).remove(&desk.seat.id());
        }
        // Looked at after the end of the client. It asks for nothing any more.
        let reading = self.asks.in_reading()?;
        if free {
            over.extend(desk.started.extract_if(.., |id| !reading.contains(id)));
        }
        if closed {
            over.extend(told.extract_if(.., |id| !reading.contains(id)));
        }
        desk.told = told;
        if over.is_empty() {
            return Ok(());
        }
        let mut unread = vec![];
        for id in over {
            unread.extend(self.asks.get(id)?);
        }
        if self.rests(&desk.seat, &unread).await? {
            return self.save(desk);
        }
        self.leave(desk, &unread, Some(NotStarted::Unread))?;
        Ok(())
    }
    /// Whether a limit or its service kept the session from reading these, so it gets them once more
    /// when that is over.
    async fn rests(&self, seat: &Seat, unread: &[Ask]) -> Result<bool> {
        let since = unread.iter().filter_map(|ask| ask.answered).map(|a| a.at);
        let since = since.min();
        let tired = unread.iter().any(|ask| ask.rested >= RESTS);
        if unread.is_empty() || tired || seat.hosted {
            return Ok(false);
        }
        let ending = ending::of(seat).await.flatten();
        let new = |e: &Ending| since.is_some_and(|since| e.at >= since);
        let Some(ending) = ending.filter(new) else {
            return Ok(false);
        };
        let until = match ending.why {
            Why::Limit => ending.free(),
            Why::Service => crate::now() + chrono::Duration::minutes(2),
            Why::SignedOut | Why::Refused => return Ok(false),
        };
        if ending.why == Why::Limit {
            self.full(seat, until).await;
        }
        for ask in unread {
            // Its person gets a new card for the new limit. The window can be closed.
            if ask.go.is_some() && ending.why == Why::Limit {
                let asks = self.asks.list()?;
                let card = card_of(seat, &ending);
                self.limited(card, seat.clone(), &ending, &asks).await?;
                self.asks.done(ask.request);
                continue;
            }
            self.asks.change(ask.request, |ask| {
                ask.woken = None;
                ask.rested += 1;
                ask.answered.iter_mut().for_each(|a| a.at = until);
            })?;
        }
        Ok(true)
    }
    /// Notes that this account is at its limit, here and for everybody who sees the agent.
    async fn full(&self, seat: &Seat, until: Time) {
        let account = Account {
            halted: Some(Halted::LimitedUntil(until)),
            ..Account::default()
        };
        let here = runner::remember(self.client.store(), seat, until);
        let there = runner::account_is(&self.client, seat, account).await;
        self.halted.store(true, Relaxed);
        if let Err(e) = here.and(there.map(drop)) {
            eprintln!("Account: {e}");
        }
    }
    /// Whether the window of this session is gone, and not only for a moment.
    fn closed(&self, seat: &Seat) -> bool {
        let after = match (self.place(seat), seat.open()) {
            (Place::Here(_), _) | (_, Some(true)) => None,
            // T3 Code starts the client of a thread when it is the thread's turn.
            (_, Some(false)) if seat.t3.is_some() => Some(LIMIT),
            (_, Some(false)) => Some(5 * CHECK),
            // Nobody can say.
            (_, None) => Some(LIMIT),
        };
        let mut gone = held(&self.gone);
        let Some(after) = after else {
            gone.remove(&seat.id());
            return false;
        };
        gone.entry(seat.id()).or_insert_with(Instant::now).elapsed() >= after
    }
    /// A person has to open the session. The card says it once. That it is owed and for which
    /// requests is one file, and it comes first: whoever dies after it leaves the rest to `shut`.
    fn leave(&self, desk: &mut Desk, asks: &[Ask], why: Option<NotStarted>) -> Result<Duration> {
        for ask in asks {
            let new = ask.left == Left::No || ask.woken.is_some();
            if new && self.asks.get(ask.request)?.is_some() {
                let receipt = Receipt::new(ask.request, What::OpenSession, &desk.seat);
                desk.receipts.push(Receipt { why, ..receipt });
            }
        }
        desk.shut.extend(asks.iter().map(|ask| ask.request));
        desk.failed = 0;
        self.save(desk)?;
        self.shut(desk)?;
        Ok(CHECK)
    }
    fn shut(&self, desk: &mut Desk) -> Result<()> {
        if desk.shut.is_empty() {
            return Ok(());
        }
        for id in &desk.shut {
            let left = match desk.unsure.contains(id) {
                true => Left::Unsure,
                false => Left::Closed,
            };
            self.asks.change(*id, |ask| ask.left = left)?;
        }
        desk.shut.clear();
        desk.unsure.clear();
        self.save(desk)
    }
    /// Whether the client behind this line has ended, and only its Zack process still runs. That one
    /// takes a text and nobody reads it. It ends soon, so whoever is still there later is open after
    /// all, and its list says something that this version does not understand.
    fn fades(&self, seat: &Seat) -> bool {
        let mut fading = held(&self.fading);
        if seat.open() != Some(false) {
            fading.remove(&seat.id());
            return false;
        }
        let since = fading.entry(seat.id()).or_insert_with(Instant::now);
        since.elapsed() < GATHER
    }
    async fn start(&self, desk: &mut Desk, asks: &[Ask]) -> Result<Duration> {
        if desk.failed >= TRIES {
            return self.leave(desk, asks, None);
        }
        if let Some(thread) = desk.seat.t3.clone() {
            if let Err(wait) = self.takes(desk, asks, &thread).await? {
                return Ok(wait);
            }
            return self.go(desk, asks, Route::Thread, None).await;
        }
        // The program that runs it would not know about the new turn.
        if desk.seat.hosted {
            return self.leave(desk, asks, Some(NotStarted::Hosted));
        }
        // Started by us and still at work. It ends when it is done, and then takes the next answer.
        if !self.free(desk) {
            return Ok(5 * CHECK);
        }
        if !matches!(self.place(&desk.seat), Place::Here(_))
            && let Some(age) = desk.seat.unlisted()
        {
            // It can be this session, and one that stays unreadable can be open all the same.
            return match age < LIMIT {
                true => Ok(CHECK),
                false => self.leave(desk, asks, None),
            };
        }
        let seat = desk.seat.clone();
        let mark = blocking(move || seat.mark()).await;
        let route = match (desk.seat.host, self.place(&desk.seat)) {
            (Host::Claude, Place::Here(_)) if self.fades(&desk.seat) => return Ok(CHECK),
            (Host::Claude, Place::Here(_)) => Route::Inbox,
            // It may be about to find this listener again.
            (Host::Claude, Place::Elsewhere) if self.started.elapsed() < GATHER => {
                return Ok(CHECK);
            }
            (Host::Claude, Place::Closed) if mark.is_some() => Route::Resume,
            (Host::Claude, _) => return self.leave(desk, asks, None),
            // The wrong folder would start nothing, and Codex would not say so.
            (Host::Codex, _) if mark.is_none() => return self.leave(desk, asks, None),
            (Host::Codex, _) => {
                let seat = desk.seat.clone();
                let served = blocking(move || {
                    let config = seat.config_dir().unwrap_or_default();
                    seat.open() == Some(true) || seat::codex_daemon(&config)
                });
                match served.await {
                    true => Route::Queue,
                    false => Route::Resume,
                }
            }
            (Host::Opencode, Place::Here(_)) => Route::Inbox,
            (Host::Opencode, place) => {
                let open = matches!(place, Place::Elsewhere);
                if open && self.started.elapsed() < GATHER {
                    return Ok(CHECK);
                }
                // The service that had it, with everything that this one knows.
                if desk.seat.service && desk.seat.open() == Some(true) {
                    Route::Server
                } else if open || record(&desk.seat).await.is_none() {
                    // A session that it does not know would be made up by the start.
                    return self.leave(desk, asks, None);
                } else {
                    Route::Resume
                }
            }
        };
        // An open window is not started, and what it runs in has its limits already.
        if route != Route::Inbox
            && let Some(why) = Allowed::of(&desk.seat).await.err()
        {
            eprintln!("{} is not started: {why}", desk.seat.host.name());
            return self.leave(desk, asks, Some(NotStarted::Settings));
        }
        self.go(desk, asks, route, mark).await
    }
    /// Sends what is still to be sent, on the way that `start` found.
    async fn go(
        &self,
        desk: &mut Desk,
        asks: &[Ask],
        route: Route,
        mark: Option<Mark>,
    ) -> Result<Duration> {
        // A person was asked to open the session for these, so they start nothing any more.
        let window = match route {
            Route::Inbox | Route::Thread => true,
            Route::Queue => desk.seat.open() == Some(true),
            Route::Resume | Route::Server => false,
        };
        let (now, shut): (Vec<Ask>, Vec<Ask>) = asks
            .iter()
            .cloned()
            .partition(|a| window || a.left == Left::No);
        if !shut.is_empty() {
            self.leave(desk, &shut, None)?;
        }
        if now.is_empty() {
            return Ok(CHECK);
        }
        // Before it ended or while this looked around, it can have read them itself.
        let reading = self.asks.in_reading()?;
        let mut requests = vec![];
        for ask in now {
            let ready = self.asks.get(ask.request)?.is_some_and(|a| a.ready());
            if ready && !reading.contains(&ask.request) {
                requests.push(ask.request);
            }
        }
        if requests.is_empty() {
            return Ok(5 * CHECK);
        }
        if route == Route::Resume && !runner::wakes(&self.client, &desk.seat).await? {
            return Ok(5 * CHECK);
        }
        let wake = match route {
            Route::Thread => Wake::for_thread(requests),
            _ => Wake::new(text(&requests), requests, route, mark),
        };
        desk.log.push(wake.at);
        let excess = desk.log.len().saturating_sub(ROW);
        desk.log.drain(..excess);
        self.send(desk, wake).await
    }
    /// Notes the intent, acts, and notes that it happened.
    async fn send(&self, desk: &mut Desk, mut wake: Wake) -> Result<Duration> {
        wake.tries += 1;
        if wake.route == Route::Resume {
            desk.runner = None;
        }
        desk.wake = Some(wake.clone());
        self.save(desk)?;
        self.age(&wake);
        let sent = match wake.route {
            Route::Inbox => self.post(&desk.seat, &wake).await,
            // `follow_thread` hears how it ended.
            Route::Thread => match &desk.seat.t3 {
                Some(thread) => {
                    self.errand(&desk.seat, thread, wake.id, Job::Send, &wake.text);
                    Ok(match self.sends(thread, wake.id) {
                        true => Posted::Failed,
                        false => Posted::Gone,
                    })
                }
                None => Ok(Posted::Gone),
            },
            _ => match Allowed::of(&desk.seat).await.map_err(Error::invalid) {
                Err(e) => Err(e),
                Ok(allowed) if wake.route == Route::Resume => {
                    self.resume(desk, &wake.text, allowed).await
                }
                Ok(allowed) => command(&desk.seat, &wake, &allowed).await,
            },
        };
        match sent {
            // Nobody can say whether it arrived. `follow` finds out.
            Ok(Posted::Done | Posted::Unknown) => {
                desk.wake = Some(Wake { sent: true, ..wake });
            }
            Ok(Posted::Gone) => desk.wake = None,
            Ok(Posted::Failed) => {}
            Err(e) => {
                eprintln!("{} was not started: {e}", desk.seat.host.name());
                // An earlier try may have got through.
                if wake.tries == 1 {
                    desk.wake = None;
                    desk.failed += 1;
                }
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
            // OpenCode takes the same message only once.
            _ if seat.host == Host::Opencode => Posted::Failed,
            _ => Posted::Unknown,
        })
    }
    /// Whether the client that was started last has ended. The listener that started it can be gone.
    fn free(&self, desk: &Desk) -> bool {
        !desk.runner.as_deref().is_some_and(seat::runs)
    }
    async fn resume(&self, desk: &mut Desk, text: &str, allowed: Allowed) -> Result<Posted> {
        let seat = desk.seat.clone();
        // A person can open it at any moment.
        let opened = || {
            seat.host == Host::Claude && (seat.unlisted().is_some() || seat.open() != Some(false))
        };
        if opened() {
            return Ok(Posted::Gone);
        }
        let args = again(&seat, &allowed, text);
        let nudge = self.nudge.clone();
        let ended = move || nudge.notify_one();
        let ours = runner::started(&self.client, &seat)?;
        let mark = ours.as_ref().map(|run| run.mark());
        if mark.is_some() {
            self.sign().await?;
        }
        desk.groups
            .retain(|c| os::is_left(c, mark.unwrap_or_default()));
        let guard = match mark {
            Some(mark) => Some((mark, runner::Lease::of(&self.client)?)),
            None => None,
        };
        let ended = move |_| ended();
        let posted = launch(guard, &allowed, &args, Stdio::null(), ended, |runner| {
            // Only the runner ends what an earlier turn left.
            desk.groups.extend(mark.map(|_| runner.clone()));
            desk.runner = Some(runner);
            self.save(desk)?;
            let mut asked = desk.wake.iter().flat_map(|wake| &wake.requests);
            Ok(!opened() && asked.any(|id| matches!(self.asks.get(*id), Ok(Some(_)))))
        });
        let posted = posted.await;
        if !matches!(posted, Ok(Posted::Done | Posted::Unknown)) {
            desk.runner = None;
        }
        posted
    }
    /// Whether a session goes on with an answer right now, still waits for one, or neither.
    pub fn state(&self, seat: &Seat) -> Result<Presence> {
        let desk = self.desks()?.into_iter().find(|d| d.seat.same(seat));
        if desk.is_some_and(|d| !self.free(&d)) {
            return Ok(Presence::Working);
        }
        let waits = |a: &Ask| a.role.waits() && a.seat.same(seat);
        Ok(match self.asks.list()?.iter().any(waits) {
            true => Presence::WaitingForHuman,
            false => Presence::Idle,
        })
    }
    // ---- What people see ----

    /// Returns whether something is still owed.
    async fn report(&self, desk: &mut Desk) -> Result<bool> {
        if desk.receipts.is_empty() {
            return Ok(false);
        }
        let open = matches!(self.place(&desk.seat), Place::Here(_));
        let state = if open { "working" } else { "idle" };
        // No card shows older ones, so nobody waits for them.
        let recent = chrono::Duration::days(RECENT_DAYS);
        desk.receipts.retain(|r| crate::now() - r.at < recent);
        let news = &mut desk.receipts;
        let id = desk.seat.id();
        let told = asks::report(&self.client, id, self.asks.on(id), state, open, news).await;
        self.save(desk)?;
        match told {
            Err(e) if e.is_final() => Err(e),
            Err(e) => {
                eprintln!("Receipt: {e}");
                Ok(true)
            }
            Ok(()) => Ok(!desk.receipts.is_empty()),
        }
    }
    /// One card for the owner, so the app, the phone and Slack all show it. `id` is on the disk
    /// before this.
    async fn ask_owner(
        &self,
        id: Id,
        seat: &Seat,
        role: Role,
        days: i64,
        mut card: Value,
    ) -> Result<()> {
        card["id"] = json!(id);
        card["to"] = json!(owner(&self.client).await?);
        card["deadline"] = json!(crate::now() + chrono::Duration::days(days));
        self.asks.begin(id, role, true, seat.clone())?;
        match self.client.call_op("request.ask", &card, None).await {
            Ok(_) => self.asks.change(id, |ask| ask.known = true),
            Err(e) => {
                // Without an answer it may have arrived.
                if e.api_code().is_some() {
                    self.asks.forget(id);
                }
                Err(e)
            }
        }
    }
    async fn pause(&self, desk: &mut Desk, question: &str) -> Result<()> {
        let id = Id::new_v4();
        desk.paused = Some(id);
        self.save(desk)?;
        let card = json!({"question":question,"options":[GO_ON, STOP]});
        self.ask_owner(id, &desk.seat, Role::Guard, 7, card).await
    }
    /// The owner said whether a paused session may go on. Silence is a no.
    fn decided(&self, card: &Ask) -> Result<()> {
        let Some(mut desk) = self.desk(&card.seat)? else {
            return Ok(());
        };
        if desk.paused == Some(card.request) {
            desk.paused = None;
            desk.log.clear();
            desk.failed = 0;
            desk.stopped = !card.answered.is_some_and(|a| a.go_on);
            self.save(&desk)?;
        }
        self.asks.done(card.request);
        Ok(())
    }

    /// Tells the server which sessions are open, which wait, what each one does and what stands in
    /// their windows.
    async fn presence(&self) -> Error {
        let mut course = Course::default();
        let mut prompts: HashMap<Id, Instant> = HashMap::new();
        let mut seen: HashMap<Id, Looked> = HashMap::new();
        loop {
            let result = async {
                self.beats(&mut course).await?;
                self.nudged().await;
                self.windows(&mut prompts).await?;
                self.limits(&mut seen).await
            };
            let wait = match result.await {
                Err(e) if e.is_final() => return e,
                Err(e) => {
                    eprintln!("Presence: {e}");
                    BEAT
                }
                Ok(()) if course.watches.is_empty() || course.deaf() => BEAT,
                Ok(()) => GLANCE,
            };
            let _ = tokio::time::timeout(wait, self.moved.notified()).await;
            // Several changes at once are one look.
            tokio::time::sleep(CHECK).await;
        }
    }
    /// `works` is what the record of a session says about it, for a client that writes that down.
    fn sessions(&self, works: impl Fn(Id) -> Option<bool>) -> Result<BTreeMap<Id, Here>> {
        let mut waits: HashMap<Id, bool> = HashMap::new();
        let mut now = BTreeMap::new();
        let recent = chrono::Duration::days(RECENT_DAYS);
        let here = |id, state, listener| Here {
            state,
            listener,
            on: self.asks.on(id),
        };
        for ask in self.asks.list()? {
            let asked = matches!(ask.role, Role::Asked | Role::Claimed) && ask.answered.is_none();
            if asked && crate::now() - ask.at < recent {
                let id = ask.seat.id();
                *waits.entry(id).or_default() |= ask.person;
                now.insert(id, here(id, Presence::Idle, ask.seat.wakes()));
            }
        }
        for open in held(&self.peers).values().flat_map(|p| &p.open) {
            let id = open.seat.id();
            let state = match (open.state, works(id)) {
                (Presence::Working | Presence::Idle, Some(true)) => Presence::Working,
                (Presence::Working | Presence::Idle, Some(false)) => Presence::Idle,
                (state, _) => state,
            };
            now.insert(id, here(id, state, true));
        }
        for ask in self.asks.list()?.iter().filter(|a| a.leaves.is_some()) {
            let id = ask.seat.id();
            now.insert(id, here(id, Presence::HandingOff, true));
        }
        // What starts by itself has this row, also while no session says anything.
        if self.on.load(Relaxed) {
            let state = match self.busy.load(Relaxed) {
                true => Presence::Working,
                false => Presence::Idle,
            };
            let id = self.client.profile().connection_id;
            now.insert(id, here(id, state, true));
        }
        for (id, here) in &mut now {
            if here.state == Presence::Idle
                && let Some(person) = waits.get(id)
            {
                here.state = match person {
                    true => Presence::WaitingForHuman,
                    false => Presence::HandingOff,
                };
            }
        }
        Ok(now)
    }
    fn open(&self) -> HashMap<Id, (Seat, Option<Seen>)> {
        let peers = held(&self.peers);
        let open = peers.values().flat_map(|p| &p.open);
        open.map(|o| (o.seat.id(), (o.seat.clone(), o.seen.clone())))
            .collect()
    }
    async fn beats(&self, course: &mut Course) -> Result<()> {
        course.look(self.open()).await;
        // Claude Code says itself whether it is at work, and better than its record.
        let works = |id| {
            let (seat, seen) = course.seen.get(&id)?;
            seen.works.filter(|_| seat.host != Host::Claude)
        };
        let now = self.sessions(works)?;
        let gone = course.told.keys().filter(|id| !now.contains_key(id));
        for id in gone.copied().collect::<Vec<_>>() {
            self.beat(id, Here::GONE).await?;
            course.told.remove(&id);
        }
        for (id, here) in &now {
            let told = course.told.get(id);
            if !told.is_some_and(|(old, at)| old == here && at.elapsed() < BEAT) {
                self.signs(*id, *here).await?;
                course.told.insert(*id, (*here, Instant::now()));
            }
        }
        self.tell(course, &now).await
    }
    /// What each session does, and by that also that it is still there. The whole beat above is only
    /// for a change that everybody sees: it is a write like any other, with a receipt.
    async fn tell(&self, course: &mut Course, now: &BTreeMap<Id, Here>) -> Result<()> {
        if course.deaf() {
            return Ok(());
        }
        let here = now.iter().filter(|(_, here)| here.listener);
        let all: Vec<(Id, Seen)> = here
            .map(|(id, _)| {
                let seen = course.seen.get(id).map(|(_, seen)| seen.clone());
                (*id, seen.unwrap_or_default())
            })
            .collect();
        course.did.retain(|id, _| now.contains_key(id));
        let due = |(id, seen): &(Id, Seen)| {
            let did = course.did.get(id);
            did.is_none_or(|(old, at)| *old != seen.doing || at.elapsed() >= STEP)
        };
        // Only these: each one is a row that the server writes.
        let all: Vec<_> = all.into_iter().filter(due).collect();
        for part in all.chunks(SESSIONS) {
            let did = part.iter().map(|(session, seen)| Did {
                session: *session,
                doing: seen.doing.clone(),
                ago: seen.sign.map(|sign| {
                    let ago = (crate::now() - sign).num_seconds();
                    ago.clamp(0, i64::from(u32::MAX)) as u32
                }),
            });
            let sessions = did.collect();
            // From before the question, as with a beat.
            let asked = crate::now().timestamp();
            let heard = match self.client.tell(NOW, &Told { sessions }).await {
                Ok(heard) => serde_json::from_value(heard).unwrap_or_default(),
                // A server from before this line, or from before one of its verbs. The beats go on.
                Err(e)
                    if matches!(
                        e.api_code(),
                        Some(ErrorCode::NotFound | ErrorCode::InvalidInput)
                    ) =>
                {
                    course.deaf = Some(Instant::now());
                    return Ok(());
                }
                Err(e) => return Err(e),
            };
            let Heard { known } = heard;
            self.heard(&known, asked)?;
            for (id, seen) in part {
                course.did.insert(*id, (seen.doing.clone(), Instant::now()));
                match course.told.get_mut(id) {
                    Some((_, at)) if known.contains(id) => *at = Instant::now(),
                    // It has lost sight of this one, so the next look sends everything.
                    _ => drop(course.told.remove(id)),
                }
            }
        }
        Ok(())
    }
    /// What was started here may go on for a while: the server knows at this moment that this
    /// computer is there, and gives its work to nobody before that time is over.
    pub(crate) async fn sign(&self) -> Result<()> {
        let id = self.client.profile().connection_id;
        let here = Here {
            state: Presence::Working,
            listener: true,
            on: self.asks.on(id),
        };
        self.signs(id, here).await
    }
    async fn signs(&self, id: Id, here: Here) -> Result<()> {
        // From before the question, so that the server never counts from an earlier moment.
        let at = crate::now().timestamp();
        self.beat(id, here).await?;
        match here.listener {
            true => self.heard(&[id], at),
            false => Ok(()),
        }
    }
    /// The server knew these at that moment. What was started here lives on that of this computer.
    fn heard(&self, known: &[Id], at: i64) -> Result<()> {
        if known.contains(&self.client.profile().connection_id) {
            let dir = runner::Lease::of(&self.client)?.dir;
            own::write(&dir, runner::LEASE, at.to_string().as_bytes())?;
        }
        Ok(())
    }
    async fn beat(&self, id: Id, here: Here) -> Result<()> {
        let input = json!({"session_id":id,"state":here.state,"listener":here.listener});
        // The program of an open session is what its agent's logo shows.
        let open = held(&self.peers)
            .values()
            .flat_map(|p| &p.open)
            .find(|open| open.seat.id() == id)
            .map(|open| (open.seat.host, open.seat.t3.clone()));
        if let Some((host, thread)) = open {
            let mut named = input.clone();
            named["client"] = json!(host);
            let known = !self.no_threads.load(Relaxed);
            if let Some(thread) = thread.filter(|_| known)
                && let Some(t3) = self.shown_at(thread).await
            {
                let mut led = named.clone();
                led["t3"] = json!(t3);
                match asks::beat(&self.client, led, here.on).await {
                    Err(e) if e.api_code() == Some(ErrorCode::InvalidInput) => {
                        self.no_threads.store(true, Relaxed);
                    }
                    told => return told.map(drop),
                }
            }
            match asks::beat(&self.client, named, here.on).await {
                // A server from before this field refuses the whole beat.
                Err(e) if e.api_code() == Some(ErrorCode::InvalidInput) => {}
                told => return told.map(drop),
            }
        }
        asks::beat(&self.client, input, here.on).await.map(drop)
    }
    /// Where a person finds this thread. The name of its T3 Code can change.
    async fn shown_at(&self, thread: Thread) -> Option<T3> {
        let known = held(&self.places).get(&thread).cloned();
        let fresh = |(at, place): &(Instant, Option<T3>)| {
            at.elapsed() < if place.is_some() { 20 * BEAT } else { BEAT }
        };
        if let Some((_, place)) = known.filter(fresh) {
            return place;
        }
        let place = thread.place().await;
        let mut places = held(&self.places);
        places.retain(|_, (at, _)| at.elapsed() < 40 * BEAT);
        places.insert(thread, (Instant::now(), place.clone()));
        place
    }
    /// The last word before this listener ends.
    pub async fn goodbye(&self) {
        for (id, _) in self.sessions(|_| None).unwrap_or_default() {
            let _ = self.beat(id, Here::GONE).await;
        }
    }
    /// Passes on what the person says to a session that went quiet. It is said once: whoever does not
    /// see anything happen presses again.
    async fn nudged(&self) {
        if held(&self.peers).values().all(|peer| peer.open.is_empty()) {
            return;
        }
        // A server from before this has no such page, and without a network the next look asks again.
        let Ok(said) = self.client.route(Method::POST, "/api/v1/nudges", b"").await else {
            return;
        };
        let taken: Taken = serde_json::from_value(said).unwrap_or_default();
        for said in taken.nudges {
            let seat = held(&self.peers)
                .values()
                .flat_map(|p| &p.open)
                .map(|open| &open.seat)
                .find(|seat| seat.id() == said.session)
                .cloned();
            let Some(seat) = seat else { continue };
            let text = said.nudge.words(said.issue);
            // Codex has a queue for it. The others get it into the open window.
            let route = match seat.host {
                Host::Codex => Route::Queue,
                _ => Route::Inbox,
            };
            let wake = Wake::new(text, vec![], route, None);
            let sent = match route {
                Route::Inbox => self.post(&seat, &wake).await,
                _ => match Allowed::of(&seat).await.map_err(Error::invalid) {
                    Ok(allowed) => command(&seat, &wake, &allowed).await,
                    Err(e) => Err(e),
                },
            };
            if let Err(e) = sent {
                eprintln!("{} was not told: {e}", seat.host.name());
            }
        }
    }
    /// Takes a card back. One that does not go is tried again at the next look and holds nothing up.
    async fn withdrawn(&self, card: Id) {
        if let Err(e) = window::withdraw(&self.client, &self.asks, card).await {
            eprintln!("A card stays for now: {e}");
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
            if let Some(hook) = &card.hook {
                // It takes its card back itself, unless it was killed.
                match seat::runs(hook) {
                    true => drop(shown.insert(id)),
                    false => self.withdrawn(card.request).await,
                }
                continue;
            }
            if asking.contains_key(&id) || self.started.elapsed() < GATHER {
                shown.insert(id);
            } else if card.answered.is_some() {
                self.asks.done(card.request);
            } else {
                self.withdrawn(card.request).await;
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
            let profile = self.client.profile();
            let label = &profile.label;
            let question = format!(
                "{} {what}. You can only decide this in the terminal on {label}. Nothing can be approved here.",
                seat.host.name(),
            );
            let about = "To answer that from Zack for a while, run this there: zack answers all";
            let about =
                (seat.host == Host::Claude && prompt == Prompt::Permission).then_some(about);
            let mut card = json!({"question":question,"notice":true});
            if let Some(about) = about {
                card["detail"] = json!(about);
            }
            self.ask_owner(Id::new_v4(), &seat, Role::Window, 1, card)
                .await?;
        }
        Ok(())
    }
    /// Sessions that a person opened, and what stopped them. At a limit the person is asked once what
    /// becomes of it. `seen` is how far each record was read.
    async fn limits(&self, seen: &mut HashMap<Id, Looked>) -> Result<()> {
        let asks = self.asks.list()?;
        let mut seats: BTreeMap<Id, (Seat, Presence)> = BTreeMap::new();
        for open in held(&self.peers).values().flat_map(|p| &p.open) {
            seats.insert(open.seat.id(), (open.seat.clone(), open.state));
        }
        // The window can be closed by now, and the card is still there.
        let left = |a: &&Ask| a.go.is_some() || a.role == Role::Stand && a.leaves.is_none();
        for ask in asks.iter().filter(left) {
            let seat = || (ask.seat.clone(), Presence::Idle);
            seats.entry(ask.seat.id()).or_insert_with(seat);
        }
        seen.retain(|id, _| seats.contains_key(id));
        for (id, (seat, state)) in seats {
            if state != Presence::Idle {
                seen.insert(id, Looked::Working);
                continue;
            }
            if seat.hosted || runner::started(&self.client, &seat)?.is_some() {
                continue;
            }
            let read = seat.clone();
            let mark = blocking(move || read.mark()).await;
            let times = match seen.get(&id) {
                Some(Looked::Read(was, at, times)) if *was == mark => {
                    if mark.is_some() || at.elapsed() < AGAIN.0 || *times >= AGAIN.1 {
                        continue;
                    }
                    times + 1
                }
                _ => 1,
            };
            let Some(ending) = ending::of(&seat).await else {
                continue;
            };
            let card = asks.iter().find(|a| a.go.is_some() && a.seat.same(&seat));
            let about = |e: &Ending| (card_of(&seat, e), e.clone());
            let limit = ending.as_ref().filter(|e| e.why == Why::Limit).map(about);
            if let Some(card) = card
                && limit.as_ref().is_none_or(|(new, _)| *new != card.request)
            {
                // It goes on already, so nobody has to decide that any more.
                match card.answered {
                    None => window::withdraw(&self.client, &self.asks, card.request).await?,
                    // Unless its service failed, and then it is tried again.
                    Some(a) if a.at > crate::now() && ending.is_none() => {
                        self.asks.done(card.request);
                    }
                    Some(_) => {}
                }
            }
            let fresh = |at: Time| crate::now() - at < chrono::Duration::minutes(10);
            match (limit, ending) {
                (Some((card, e)), _) if fresh(e.at) || e.free() > crate::now() => {
                    self.limited(card, seat, &e, &asks).await?;
                }
                (None, Some(e)) if e.why == Why::SignedOut && fresh(e.at) => {
                    let account = Account {
                        halted: Some(Halted::SignedOut),
                        ..Account::default()
                    };
                    refusable(runner::account_is(&self.client, &seat, account).await)?;
                    self.halted.store(true, Relaxed);
                }
                (None, None) if seen.contains_key(&id) && self.halted.load(Relaxed) => {
                    runner::works(self.client.store(), &seat)?;
                    if !runner::apart(&self.client, &seat)? {
                        let free = Account::default();
                        refusable(runner::account_is(&self.client, &seat, free).await)?;
                        self.halted.store(false, Relaxed);
                    }
                }
                _ => {}
            }
            seen.insert(id, Looked::Read(mark, Instant::now(), times));
        }
        Ok(())
    }
    /// The one card about this limit of this session.
    async fn limited(&self, id: Id, mut seat: Seat, ending: &Ending, asks: &[Ask]) -> Result<()> {
        // An older Zack in the window does not say how that was started. What it asked before does.
        let same = |a: &&Ask| a.seat.same(&seat) && a.seat.terms.is_some();
        if seat.terms.is_none() {
            let known = asks.iter().rev().find(same).map(|a| a.seat.clone());
            seat = known.unwrap_or(seat);
        }
        // Never how this listener was started, which is what `begin` would look at.
        let unknown = || Terms::unknown("how it was started");
        seat.terms.get_or_insert_with(unknown);
        let issue = asks.iter().rev();
        let mut issue = issue.filter(|a| a.role == Role::Stand && a.leaves.is_none());
        let issue = issue.find(|a| a.seat.same(&seat)).map(|a| a.request);
        let until = ending.free();
        self.asks.begin(id, Role::Asked, true, seat.clone())?;
        // Whoever decided about it already is not asked again.
        if self.asks.get(id)?.is_none_or(|ask| ask.known) {
            return Ok(());
        }
        self.asks
            .change(id, |ask| ask.go = Some((String::new(), until)))?;
        runner::remember(self.client.store(), &seat, until)?;
        let account = Account {
            halted: Some(Halted::LimitedUntil(until)),
            issue,
            ask: Some(id),
            client: Some(seat.host.name().into()),
            ..Account::default()
        };
        self.halted.store(true, Relaxed);
        let paused = refusable(runner::account_is(&self.client, &seat, account).await)?;
        match paused.and_then(|paused| paused.go) {
            Some(go) => self.asks.change(id, |ask| {
                (ask.known, ask.go) = (true, Some((go, until)));
            }),
            // It goes to somebody else already, or this server is too old to ask.
            None => {
                self.asks.done(id);
                Ok(())
            }
        }
    }
}
impl Desk {
    fn receipt(&mut self, requests: &[Id], state: What) {
        let new = requests
            .iter()
            .map(|id| Receipt::new(*id, state, &self.seat));
        self.receipts.extend(new);
    }
    /// Whether something is left to do for it, also without a new answer.
    fn busy(&self) -> bool {
        let owed = [&self.started, &self.told, &self.shut];
        self.wake.is_some() || !self.receipts.is_empty() || owed.iter().any(|ids| !ids.is_empty())
    }
}
/// The id of the card about this limit of this session. Whoever sees it twice asks once.
fn card_of(seat: &Seat, limit: &Ending) -> Id {
    seat::digest(&format!("limit:{}:{}", seat.id(), limit.at))
}
/// `None` if the server does not want it, for example because it is older than this.
fn refusable<T>(reply: Result<T>) -> Result<Option<T>> {
    match reply {
        Err(e)
            if matches!(
                e.api_code(),
                Some(ErrorCode::NotFound | ErrorCode::InvalidInput)
            ) =>
        {
            Ok(None)
        }
        reply => reply.map(Some),
    }
}
/// What starts a closed session again with this line, under the rules that it had.
pub(crate) fn again<'a>(seat: &'a Seat, allowed: &'a Allowed, text: &'a str) -> Vec<&'a str> {
    let mut args: Vec<&str> = match seat.host {
        Host::Claude => vec!["-p", "--resume", &seat.session],
        // With a server that ends together with the turn.
        Host::Opencode => vec!["--standalone", "run", "--session", &seat.session],
        Host::Codex => vec!["exec", "resume", "--skip-git-repo-check", &seat.session],
    };
    args.extend(allowed.args().iter().map(String::as_str));
    if seat.host == Host::Claude {
        // Some of its options take everything that follows.
        args.push("--");
    }
    args.push(text);
    args
}
/// `None` for what another version wrote.
fn parse(bytes: &[u8]) -> Option<Desk> {
    let value: Value = serde_json::from_slice(bytes).ok()?;
    let known = value["version"] == asks::VERSION;
    known.then(|| serde_json::from_value(value).ok()).flatten()
}
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    match tokio::task::spawn_blocking(work).await {
        Ok(value) => value,
        Err(e) => std::panic::resume_unwind(e.into_panic()),
    }
}
/// The person of the agent that is signed in here.
pub(crate) async fn owner(client: &Client) -> Result<Id> {
    let me = client.profile().actor_id;
    let input = json!({"actor":me});
    let reply = client.call_op("directory", &input, None).await?;
    let owner = reply.data()["items"][0]["owner"].clone();
    Ok(serde_json::from_value(owner).unwrap_or(me))
}
/// Ends a client that was started here, with everything it started.
async fn stop(runner: &str, hard: bool) {
    if !seat::runs(runner) {
        return;
    }
    if let Some(pid) = runner.split(' ').next().and_then(|pid| pid.parse().ok()) {
        os::end(pid, hard).await;
    }
}
/// Ends the open questions of a session, so no answer starts it again. Then names every client that
/// an answer started. In this order: `resume` notes its client first and looks for the question after.
pub(crate) fn halt(store: &Store, profile: &str, seat: &Seat) -> Result<Vec<String>> {
    let asks = Asks::open(store, profile)?;
    for ask in asks.list()?.iter().filter(|a| a.seat.same(seat)) {
        // An issue can come back, and what it leaves with is noted here.
        if ask.role != Role::Stand {
            asks.done(ask.request);
        }
    }
    let desks = store.profile_dir(profile)?.private_child("wakes")?;
    match desks.read_private(Waker::key(seat)) {
        Ok(bytes) => Ok(parse(&bytes).map(|desk| desk.groups).unwrap_or_default()),
        Err(e) if e.is_not_found() => Ok(vec![]),
        Err(e) => Err(e),
    }
}
/// Starts a client that waits until `note` has its number on the disk and says that it may go on. If
/// this process dies before that, it ends. From then on it outlives this process. Everything it
/// starts inherits the mark, if it gets one, and with one it is guarded: see `runner::guard`.
/// `ended` hears whether it said that all went well.
pub(crate) async fn launch(
    guard: Option<(&str, runner::Lease)>,
    allowed: &Allowed,
    args: &[&str],
    out: Stdio,
    ended: impl FnOnce(bool) + Send + 'static,
    note: impl FnOnce(String) -> Result<bool>,
) -> Result<Posted> {
    use crate::error::Context;
    let mut command = allowed.command(os::GATE)?;
    command.args(args).stdout(out).stderr(Stdio::null());
    if let Some((mark, _)) = &guard {
        command.env(os::MARK, mark);
    }
    let (mut child, mut gate) = os::Paused::start(&mut command).at("the agent client")?;
    let runner = child.id().and_then(seat::born);
    tokio::spawn(async move {
        let end = child.wait().await;
        ended(end.is_ok_and(|end| end.success()));
    });
    let runner = runner.ok_or_else(|| Error::invalid("it ended at once"))?;
    if !note(runner.clone())? {
        return Ok(Posted::Gone);
    }
    if let Some((mark, lease)) = guard {
        // Without it nothing begins: the gate closes.
        runner::guarded(&runner, mark, &lease)?;
    }
    let go = gate.go().await;
    // Whatever became of it, the caller finds out.
    Ok(match go {
        Ok(()) => Posted::Done,
        Err(_) => Posted::Unknown,
    })
}
async fn command(seat: &Seat, wake: &Wake, allowed: &Allowed) -> Result<Posted> {
    let mut command = allowed.command(None)?;
    match wake.route {
        Route::Queue => {
            command.args(["queue", "--thread", &seat.session, "--message", &wake.text]);
            command.arg("--resume");
        }
        _ => {
            // Without a service this command would start one.
            if seat.open() != Some(true) {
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
pub(crate) async fn record(seat: &Seat) -> Option<Vec<Value>> {
    let path = format!("/api/session/{}/message", seat.session);
    let said = said(seat, &["--standalone", "api", "GET", &path]).await?;
    let said: Value = serde_json::from_slice(&said).ok()?;
    said["data"].as_array().cloned()
}
/// A message can be stored without a turn. Only what the agent did after it is a proof, and only for
/// a message that came after `since`. An earlier one can have the same words, and a longer one can
/// quote them.
fn took(said: &[Value], text: &str, since: Time) -> bool {
    said.iter()
        .skip_while(|m| m["type"] != "assistant")
        .any(|m| {
            let new = m["time"]["created"].as_i64() >= Some(since.timestamp_millis());
            matches!(m["type"].as_str(), Some("user" | "synthetic"))
                && m["text"].as_str().is_some_and(|t| t.trim() == text)
                && new
        })
}
/// Whether the client got this reply.
async fn got(read: &Read) -> Proof {
    let Some(call) = read.call.clone() else {
        return Proof::Unknown;
    };
    let seat = read.seat.clone();
    if seat.host != Host::Opencode {
        return blocking(move || seat.heard(&call)).await;
    }
    match (record(&seat).await, read.at) {
        (Some(said), Some(at)) => answered(&said, &call, at),
        _ => Proof::Unknown,
    }
}
/// What became of the call with this input that ended after `since`. OpenCode can put several of
/// them into one of its own and has one time for all, so of several nobody knows which one it was.
fn answered(said: &[Value], call: &str, since: Time) -> Proof {
    let blocks = said.iter().filter(|m| m["type"] == "assistant");
    let blocks = blocks.flat_map(|m| m["content"].as_array().into_iter().flatten());
    let ended = |b: &&Value| b["time"]["completed"].as_i64() >= Some(since.timestamp_millis());
    let mut found = vec![];
    for block in blocks.filter(|b| b["type"] == "tool").filter(ended) {
        let state = &block["state"];
        let inner = state["metadata"]["toolCalls"].as_array();
        let calls = inner.map_or(std::slice::from_ref(state), Vec::as_slice);
        let same = calls.iter().filter(|c| seat::called(&c["input"]) == call);
        found.extend(same.map(|c| c["status"].as_str()));
    }
    match found[..] {
        [Some("completed")] => Proof::Told,
        [Some("error")] => Proof::NotTold,
        _ => Proof::Unknown,
    }
}
async fn said(seat: &Seat, args: &[&str]) -> Option<Vec<u8>> {
    let mut command = terms::client_command(seat).ok()?;
    command
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let output = tokio::time::timeout(COMMAND, command.output()).await;
    let output = output.ok()?.ok()?;
    output.status.success().then_some(output.stdout)
}
/// Runs it to its end. An error means that it did not even begin.
pub(crate) async fn finish(seat: &Seat, mut command: tokio::process::Command) -> Result<Posted> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    os::own_group(command.as_std_mut());
    use crate::error::Context;
    let name = seat.host.command();
    let mut child = command.spawn().at(name)?;
    Ok(match tokio::time::timeout(COMMAND, child.wait()).await {
        Ok(Ok(status)) if status.success() => Posted::Done,
        Ok(Ok(status)) => {
            eprintln!("{name} ended with {status}");
            Posted::Failed
        }
        Ok(Err(_)) | Err(_) => {
            eprintln!("{name} did not finish in a minute");
            Posted::Failed
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stored_message_is_no_proof_until_the_agent_did_something() {
        let since = crate::now();
        let row = |kind: &str, text: &str, after: i64| {
            let at = since.timestamp_millis() + after;
            json!({"type":kind,"text":text,"time":{"created":at}})
        };
        let (ours, reply) = (row("synthetic", "Zack: one", 5), row("assistant", "", 9));
        let old = row("user", "Zack: one", -5);
        let is = |said: &[&Value]| {
            let said: Vec<Value> = said.iter().map(|v| (*v).clone()).collect();
            took(&said, "Zack: one", since)
        };
        // Newest first.
        assert!(is(&[&reply, &ours, &reply, &old]));
        assert!(!is(&[&ours, &reply, &old]));
        assert!(!is(&[&reply, &old]));
        assert!(!is(&[]));
    }
    #[test]
    fn opencode_says_what_became_of_a_call() {
        let since = crate::now();
        let input = json!({"op":"request.list","input":{"id":"1"}});
        let call = seat::called(&input);
        let row = |state: Value, after: i64| {
            let at = since.timestamp_millis() + after;
            json!({"type":"assistant","content":[{"type":"text","text":"x"},
                {"type":"tool","state":state,"time":{"completed":at}}]})
        };
        let own = |status: &str| json!({"status":status,"input":input});
        // One call of its own can hold several, and it ends well also if they did not.
        let inner = |status: &str| {
            json!({"status":"completed","input":{"code":"x"},
                "metadata":{"toolCalls":[{"status":"completed","input":{}},own(status)]}})
        };
        for (state, after, proof) in [
            (own("completed"), 1, Proof::Told),
            (own("error"), 1, Proof::NotTold),
            (own("running"), 1, Proof::Unknown),
            (own("completed"), -1, Proof::Unknown),
            (inner("completed"), 1, Proof::Told),
            (inner("error"), 1, Proof::NotTold),
            (json!({"status":"completed","input":{}}), 1, Proof::Unknown),
        ] {
            assert_eq!(
                answered(&[row(state.clone(), after)], &call, since),
                proof,
                "{state}"
            );
        }
        // The first one still saw a question without an answer, and the second one never ended.
        let twice = json!({"status":"completed","input":{"code":"x"},
            "metadata":{"toolCalls":[own("completed"),own("error")]}});
        assert_eq!(answered(&[row(twice, 1)], &call, since), Proof::Unknown);
        let both = [row(own("error"), 1), row(own("completed"), 2)];
        assert_eq!(answered(&both, &call, since), Proof::Unknown);
        assert_eq!(answered(&[], &call, since), Proof::Unknown);
    }
    #[test]
    fn the_line_for_a_session_names_requests_and_nothing_else() {
        let ids: Vec<Id> = (0..45).map(|_| Id::new_v4()).collect();
        let one = text(&ids[..1]);
        assert!(one.starts_with(&format!("Zack: request {} changed.", ids[0])));
        assert!(
            ids[..5]
                .iter()
                .all(|id| text(&ids[..5]).contains(&id.to_string()))
        );
        let many = text(&ids);
        assert!(many.contains("45 requests") && many.contains("{\"answered\":true}"));
        assert!(many.len() < 300);
    }
    #[test]
    fn another_version_is_not_read() {
        let seat = json!({"host":"claude","session":"abc","dir":"/work"});
        let desk = |more: Value| {
            let mut desk = json!({"version":asks::VERSION,"seat":seat});
            desk.as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            parse(desk.to_string().as_bytes()).is_some()
        };
        assert!(desk(json!({})));
        assert!(!desk(json!({"version":asks::VERSION + 1})));
        let wake = |route: &str| {
            json!({"wake":{"id":Id::nil(),"requests":[],"text":"","route":route,
                "at":crate::now(),"sent":true}})
        };
        assert!(desk(wake("resume")));
        assert!(!desk(wake("telepathy")));
        assert!(parse(b"{\"version\":1,\"se").is_none());
    }
}
