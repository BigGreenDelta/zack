//! A person outside shows one of us their screen, in their browser. This is the junction in between:
//! what lives only in memory, the two WebSockets and the picture for an agent. See docs/HELP.md.
//!
//! No picture is ever written anywhere. The database learns who looked, from when to when, and who
//! ended it.
use crate::{
    App, AppRef, Problem,
    auth::{self, Caller, Via},
    db, is_json,
    keys::{b64, random, same, sha256},
    not_json, oauth, read,
    stream::{Feed, Step},
};
use axum::{
    Router,
    body::Bytes,
    extract::{
        FromRequestParts, Path, Request, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::request::Parts,
    response::Response,
    routing,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{SubsecRound, Utc};
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore, broadcast, oneshot, watch};
use zack_core::{
    Core, Deadline, Envelope, Principal, Tx,
    access::{Viewer, visible},
};
use zack_proto::{
    ErrorCode, HelpLookInput, HelpLookOutput, Id, Input, NoteSaveInput, Picture, Rev, Time,
    parts::Part,
};

/// How long a link waits for the person outside.
pub(crate) const INVITED: Duration = Duration::from_mins(15);
/// What the person outside can choose at the start, in minutes.
pub(crate) const MINUTES: [i64; 2] = [30, 60];
/// What "Longer" adds, in minutes, and what is the most in all.
const MORE: i64 = 30;
const MOST: i64 = 4 * 60;
/// Without a word from their page it is over. The page counts the same on its own.
const LOST: Duration = Duration::from_secs(20);
/// A visit goes on for so long after the last time the database said that whoever helps may do it.
const UNSURE: Duration = Duration::from_secs(40);
/// After this long without a word a line counts as broken, and nobody sees an old picture on it.
const SILENT: Duration = Duration::from_secs(10);
/// How often our side says something, so that both ends notice a silent line.
const HEART: Duration = Duration::from_secs(3);
/// An ended visit still answers its two pages for this long.
const KEPT: Duration = Duration::from_mins(15);

// What a visit and the whole server take at the most. docs/HELP.md names these numbers.

/// Links and visits of one person at the same time.
const EACH: usize = 10;
/// Links, visits and what is kept of ended ones. The oldest ended one goes first.
const ALL: usize = 200;
/// Screens that are shown at the same time.
const LIVE: usize = 32;
/// Windows of ours on one visit.
const WINDOWS: usize = 4;
/// Agents that wait for a picture of one visit.
const ASKING: usize = 4;
/// Sockets that did not say yet what they want: without a valid code, and with one.
const DOORS: usize = 16;
/// The first message of somebody without a valid code, and all others.
const SMALL: usize = 1024;
const LARGEST: usize = 1024 * 1024;
/// Bytes of pictures on their way to a window of ours, in the whole server.
const WAITING: usize = 64 * 1024 * 1024;
/// Messages with pictures that one visit may send: per second, and at once.
const PACE: u32 = 12;
const BURST: u32 = 24;
/// Messages on their way to somebody slow. Whoever falls behind gets a whole new picture instead.
const AHEAD: usize = 64;
/// The longest side of a picture, and the most parts in one message.
const WIDEST: u32 = 3840;
const PARTS: u16 = 400;

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/api/v1/help/show", routing::get(show))
        .route("/api/v1/help/{id}/watch", routing::get(watch_it))
        .route("/api/v1/help/look", routing::post(look))
}

/// Who ended it. The words are for the database and our own pages, never for a screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum By {
    Customer,
    Helper,
    Time,
    Lost,
    /// Their browser shares, but gives no picture.
    Blank,
    Server,
}
impl By {
    pub fn word(self) -> &'static str {
        match self {
            Self::Customer => "customer",
            Self::Helper => "helper",
            Self::Time => "time",
            Self::Lost => "lost",
            Self::Blank => "blank",
            Self::Server => "server",
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Stage {
    Invited,
    Live,
    Ended(By),
}
/// Every deadline is on the monotonic clock. Setting the clock of the server neither prolongs nor
/// ends anything.
#[derive(Clone, Debug)]
pub(crate) struct Now {
    pub stage: Stage,
    /// The end of the link, then of the visit, then of what these pages still know.
    until: Instant,
    /// Since when it is shown, and what the clock on the wall said then, for the record.
    since: Option<(Instant, Time)>,
    /// How long it may take in all, in minutes. Only the person outside adds to it.
    minutes: i64,
    /// Whether the person outside lets the agents look. Their page says so, nothing else can.
    pub agents: bool,
    /// Whether an agent was ever allowed to, and whether one got a picture.
    agents_ever: bool,
    looked: bool,
    /// Our open windows, each with the last picture that it says it has painted.
    windows: Vec<(u64, Option<u32>)>,
    /// The socket of their page. A newer one replaces an older one.
    socket: u64,
    heard: Instant,
    /// Their line is broken or silent.
    away: bool,
    /// The way back in for the page that shared, after a short break. A digest.
    token: [u8; 32],
}
impl Now {
    /// Whether the clock says that it is over.
    fn over(&self, now: Instant) -> Option<By> {
        if self.until <= now {
            Some(By::Time)
        } else if now.saturating_duration_since(self.heard) > LOST {
            Some(By::Lost)
        } else {
            None
        }
    }
    /// Half an hour more, as long as there is some left to give.
    fn longer(&mut self) -> bool {
        let may = self.stage == Stage::Live && self.minutes + MORE <= MOST;
        if may {
            self.minutes += MORE;
            self.until += minutes(MORE);
        }
        may
    }
    /// Since when it is shown, and when it ends, on the clock on the wall. Whole seconds, so that the
    /// same visit says the same at every look.
    pub fn times(&self) -> (Option<Time>, Time) {
        let until = Utc::now() + self.left();
        (self.since.map(|s| s.1), until.trunc_subsecs(0))
    }
    pub fn left(&self) -> Duration {
        self.until.saturating_duration_since(Instant::now())
    }
    /// Their page is there. True if it was away: then our windows start from nothing.
    fn hears(&mut self) -> bool {
        self.heard = Instant::now();
        let back = std::mem::take(&mut self.away);
        if back {
            self.blank();
        }
        back
    }
    fn blank(&mut self) {
        self.windows.iter_mut().for_each(|w| w.1 = None);
    }
}
fn minutes(n: i64) -> Duration {
    Duration::from_mins(n.unsigned_abs())
}
/// A part of the picture on its way. It holds its share of `WAITING`.
#[derive(Clone)]
enum Piece {
    Part(Bytes, #[expect(dead_code)] Arc<OwnedSemaphorePermit>),
    /// Everything up to the picture with this number was sent.
    Done(u32),
}
/// Questions of agents. Each one gets a picture that was taken for it, or none.
#[derive(Default)]
struct Looks {
    last: u32,
    open: Vec<(u32, oneshot::Sender<Bytes>)>,
}
pub(crate) struct Visit {
    pub id: Id,
    /// As people read it: `BCDF-1234`.
    pub code: String,
    /// The browser session that made the link. When it ends, so does the visit.
    caller: Caller,
    pub company: Option<String>,
    pub contact: Option<(Id, String)>,
    /// Whether the person outside is asked about agents at all.
    pub asks: bool,
    pub now: watch::Sender<Now>,
    pictures: broadcast::Sender<Piece>,
    /// Somebody of us needs a whole picture.
    whole: Notify,
    looks: Mutex<Looks>,
    look: Notify,
}
impl Visit {
    /// Who asks, as the person outside reads it.
    pub fn helper(&self) -> &str {
        &self.caller.name
    }
    fn by(&self) -> Principal {
        self.caller.principal
    }
    pub fn state(&self) -> Now {
        self.now.borrow().clone()
    }
    fn stage(&self) -> Stage {
        self.now.borrow().stage
    }
    fn over(&self) -> bool {
        matches!(self.stage(), Stage::Ended(_))
    }
    /// The first end counts.
    pub fn end(&self, by: By) {
        self.now.send_if_modified(|now| {
            let over = matches!(now.stage, Stage::Ended(_));
            if !over {
                now.stage = Stage::Ended(by);
                now.until = Instant::now() + KEPT;
                now.agents = false;
            }
            !over
        });
        crate::lock(&self.looks).open.clear();
    }
    /// A place in the line of agents, and the number of the question.
    fn ask(&self) -> Option<oneshot::Receiver<Bytes>> {
        let mut looks = crate::lock(&self.looks);
        // Whoever gave up needs no place.
        looks.open.retain(|(_, waiting)| !waiting.is_closed());
        if looks.open.len() >= ASKING {
            return None;
        }
        let (sender, picture) = oneshot::channel();
        looks.last += 1;
        let n = looks.last;
        looks.open.push((n, sender));
        drop(looks);
        self.look.notify_one();
        Some(picture)
    }
    /// The first open question after this one. Another may come while one is on its way.
    fn question(&self, after: u32) -> Option<u32> {
        let looks = crate::lock(&self.looks);
        looks.open.iter().map(|l| l.0).filter(|n| *n > after).min()
    }
}

/// Everything that is open. One process serves a workspace, so memory is enough, and a restart ends
/// every visit.
pub(crate) struct Desk {
    open: Mutex<HashMap<Id, Arc<Visit>>>,
    strangers: Arc<Semaphore>,
    guests: Arc<Semaphore>,
    live: Arc<Semaphore>,
    waiting: Arc<Semaphore>,
}
impl Default for Desk {
    fn default() -> Self {
        let room = |n| Arc::new(Semaphore::new(n));
        Self {
            open: Mutex::default(),
            strangers: room(DOORS),
            guests: room(DOORS),
            live: room(LIVE),
            waiting: room(WAITING),
        }
    }
}
/// Without what is long over.
fn tidy(all: &mut HashMap<Id, Arc<Visit>>) {
    let now = Instant::now();
    // A running one is taken out by its own end.
    all.retain(|_, v| {
        let state = v.now.borrow();
        state.stage == Stage::Live || state.until > now
    });
}
impl Desk {
    fn all(&self) -> Vec<Arc<Visit>> {
        let mut all = crate::lock(&self.open);
        tidy(&mut all);
        all.values().cloned().collect()
    }
    /// The invitation behind a code, as long as nobody used it.
    pub fn invited(&self, code: &str) -> Option<Arc<Visit>> {
        self.all()
            .into_iter()
            .find(|v| v.stage() == Stage::Invited && same(v.code.as_bytes(), code.as_bytes()))
    }
    /// Whether this is the code of an invitation or the token of a page that shares.
    fn knows(&self, pass: &str) -> bool {
        let digest = sha256(pass.as_bytes());
        oauth::normal_code(pass).is_some_and(|code| self.invited(&code).is_some())
            || self.all().iter().any(|v| {
                let now = v.now.borrow();
                now.stage == Stage::Live && same(&now.token, &digest)
            })
    }
    /// Visits of this person, the newest first.
    pub fn of(&self, person: Principal) -> Vec<Arc<Visit>> {
        let mut all = self.all();
        all.retain(|v| may_use(v, person.workspace, person.actor));
        all.sort_by_key(|v| std::cmp::Reverse(v.now.borrow().until));
        all
    }
    pub fn one(&self, person: Principal, id: Id) -> Option<Arc<Visit>> {
        self.of(person).into_iter().find(|v| v.id == id)
    }
    /// A browser session is over, and with it everything that it opened.
    pub fn leave(&self, connection: Id) {
        for visit in self.all() {
            if visit.by().connection == connection {
                visit.end(By::Helper);
            }
        }
    }
}
/// Who of us may use a visit: the second of the two consents. Only whoever made the link, until the
/// passes of `rights` answer this. The first consent is that of the person outside, `Stage::Live`.
fn may_use(visit: &Visit, workspace: Id, person: Id) -> bool {
    visit.by().workspace == workspace && visit.by().actor == person
}

/// How this team calls itself towards people outside. Only an owner or admin says it, with a button
/// of its own. `first` never changes what is there already.
pub(crate) async fn call_us(
    app: &App,
    caller: &Caller,
    company: &str,
    first: bool,
) -> Result<(), ErrorCode> {
    let p = caller.principal;
    if !caller.admin {
        return Err(ErrorCode::Forbidden);
    }
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    sqlx::query("UPDATE workspaces SET company=$2 WHERE id=$1 AND (company IS NULL OR NOT $3)")
        .bind(p.workspace)
        .bind(company)
        .bind(first)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    tx.commit().await.map_err(db)
}
pub(crate) async fn company(app: &App, p: Principal) -> Result<Option<String>, ErrorCode> {
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    sqlx::query_scalar("SELECT company FROM workspaces WHERE id=$1")
        .bind(p.workspace)
        .fetch_one(&mut *tx)
        .await
        .map_err(db)
}
/// Makes a link. Only the page of a signed-in person calls this. `RateLimited` is the limit of the
/// person, `TooLarge` that of the server.
pub(crate) async fn invite(
    app: &App,
    caller: &Caller,
    contact: Option<Id>,
    asks: bool,
) -> Result<Arc<Visit>, ErrorCode> {
    let p = caller.principal;
    let contact = match contact {
        Some(id) => Some((
            id,
            contact_name(app, p, id).await?.ok_or(ErrorCode::NotFound)?,
        )),
        None => None,
    };
    let company = company(app, p).await?;
    app.help.add(caller, company, contact, asks)
}
impl Desk {
    fn add(
        &self,
        caller: &Caller,
        company: Option<String>,
        contact: Option<(Id, String)>,
        asks: bool,
    ) -> Result<Arc<Visit>, ErrorCode> {
        let p = caller.principal;
        let start = Instant::now();
        let now = Now {
            stage: Stage::Invited,
            until: start + INVITED,
            since: None,
            minutes: 0,
            agents: false,
            agents_ever: false,
            looked: false,
            windows: Vec::new(),
            socket: 0,
            heard: start,
            away: false,
            token: random(),
        };
        // Counted and added under one lock, or many presses at once get past the limit.
        let mut all = crate::lock(&self.open);
        tidy(&mut all);
        let open = all
            .values()
            .filter(|v| may_use(v, p.workspace, p.actor) && !v.over());
        if open.count() >= EACH {
            return Err(ErrorCode::RateLimited);
        }
        if all.len() >= ALL {
            let ended = all.values().filter(|v| v.over());
            let oldest = ended.min_by_key(|v| v.now.borrow().until).map(|v| v.id);
            all.remove(&oldest.ok_or(ErrorCode::TooLarge)?);
        }
        let code = loop {
            let code = oauth::user_code();
            if all.values().all(|v| v.code != code) {
                break code;
            }
        };
        let visit = Arc::new(Visit {
            id: Id::new_v4(),
            code,
            caller: caller.clone(),
            company,
            contact,
            asks,
            now: watch::Sender::new(now),
            pictures: broadcast::Sender::new(AHEAD),
            whole: Notify::new(),
            looks: Mutex::default(),
            look: Notify::new(),
        });
        all.insert(visit.id, visit.clone());
        Ok(visit)
    }
}
/// Whether this company uses contacts. Without them a visit belongs to nobody by name.
pub(crate) async fn names_contacts(tx: &mut Tx<'_>, p: Principal) -> Result<bool, ErrorCode> {
    let off = zack_core::parts::off(tx, p.workspace).await?;
    Ok(!off.contains(&Part::Contacts))
}
/// The name of a contact this person may read.
pub(crate) async fn contact_name(
    app: &App,
    p: Principal,
    id: Id,
) -> Result<Option<String>, ErrorCode> {
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let viewer = Viewer::load(&mut tx, p).await?;
    if !names_contacts(&mut tx, p).await? || !visible(&mut tx, &viewer, "contact", id).await? {
        return Ok(None);
    }
    sqlx::query_scalar("SELECT name FROM contacts WHERE workspace_id=$1 AND id=$2")
        .bind(p.workspace)
        .bind(id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db)
}

// What the database learns

async fn started(app: &App, visit: &Visit) -> Result<(), ErrorCode> {
    let p = visit.by();
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    sqlx::query("INSERT INTO visits(workspace_id,id,actor_id,contact_id) VALUES($1,$2,$3,$4)")
        .bind(p.workspace)
        .bind(visit.id)
        .bind(p.actor)
        .bind(visit.contact.as_ref().map(|c| c.0))
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    tx.commit().await.map_err(db)
}
/// The end, and a line on the contact.
async fn ended(
    app: &App,
    visit: &Visit,
    by: By,
    (start, since): (Instant, Time),
    agents: bool,
) -> Result<(), ErrorCode> {
    app.access_changed();
    let p = visit.by();
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    sqlx::query(
        "UPDATE visits SET ended_at=now(),ended_by=$3,agents=$4 WHERE workspace_id=$1 AND id=$2 AND ended_at IS NULL",
    )
    .bind(p.workspace)
    .bind(visit.id)
    .bind(by.word())
    .bind(agents)
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    tx.commit().await.map_err(db)?;
    let Some((contact, _)) = visit.contact else {
        return Ok(());
    };
    let text = note(by, start.elapsed(), agents);
    keep_note(&app.core, p, visit.id, contact, since, text).await
}
/// What the contact keeps about it.
fn note(by: By, took: Duration, agents: bool) -> String {
    let minutes = took.as_secs().div_ceil(60);
    let end = match by {
        By::Customer => "They ended it.",
        By::Helper => "We ended it.",
        By::Time => "The time was over.",
        By::Lost => "The connection broke off.",
        By::Blank => "Their browser gave no picture.",
        By::Server => "The server restarted.",
    };
    let agents = if agents {
        " An AI assistant was allowed to look."
    } else {
        ""
    };
    format!(
        "Showed us their screen for {} min. {end}{agents}",
        minutes.max(1)
    )
}
/// What only a running process ends and a crash left open is over: visits, and the uses of access. Runs once,
/// before anybody can start one. Whether a call that was on its way arrived stays unknown.
pub async fn sweep(core: &Core, workspace: Id) -> Result<(), sqlx::Error> {
    let mut tx = core.pool.begin().await?;
    sqlx::query("SELECT set_config('zack.workspace_id',$1,true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE pass_uses SET ended_at=greatest(started_at,clock_timestamp())
         WHERE workspace_id=$1 AND ended_at IS NULL",
    )
    .bind(workspace)
    .execute(&mut *tx)
    .await?;
    // Their person writes the note, as at any other end. Without a sign-in of theirs nobody does.
    type Left = (Id, Id, Option<Id>, Option<Id>, Time);
    let left: Vec<Left> = sqlx::query_as(&format!(
        "UPDATE visits v SET ended_at=now(),ended_by='server' WHERE workspace_id=$1 AND ended_at IS NULL
         RETURNING id,actor_id,contact_id,(SELECT c.id FROM connections c WHERE c.workspace_id=$1
           AND c.actor_id=v.actor_id AND {} ORDER BY c.created_at DESC,c.id LIMIT 1),created_at",
        zack_core::auth::signed_in_sql("c")
    ))
    .bind(workspace)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    for (id, actor, contact, connection, since) in left {
        let (Some(contact), Some(connection)) = (contact, connection) else {
            continue;
        };
        let p = Principal {
            workspace,
            actor,
            connection,
            private: false,
        };
        // Nobody knows how long it was.
        let text = "Showed us their screen. The server restarted.".into();
        if let Err(code) = keep_note(core, p, id, contact, since, text).await {
            tracing::warn!(?code, "the end of a visit is not on its contact");
        }
    }
    Ok(())
}
async fn keep_note(
    core: &Core,
    p: Principal,
    visit: Id,
    contact: Id,
    since: Time,
    text: String,
) -> Result<(), ErrorCode> {
    let input = Input::NoteSave(Box::new(NoteSaveInput {
        id: visit,
        expected: Rev::ZERO,
        contact: Some(contact),
        kind: None,
        at: Some(since),
        text: Some(text),
        attendees: None,
        archived: None,
        about: None,
        title: None,
        outcome: None,
        direction: None,
        minutes: None,
        from: None,
        to: None,
        pinned: None,
    }));
    let envelope = Envelope {
        input,
        idempotency_key: Some(format!("visit-note-{visit}")),
    };
    let deadline = Deadline::now() + Duration::from_secs(5);
    core.dispatch(p, envelope, deadline).await.map(|_| ())
}

/// Stays with a visit from its start to its end, whatever becomes of the two pages.
async fn keep(app: Arc<App>, visit: Arc<Visit>, _place: OwnedSemaphorePermit) {
    // The process waits for this lock before it closes the database.
    let _open = app.config.visits.clone().read_owned().await;
    let mut now = visit.now.subscribe();
    // Side by side: a database that does not answer never holds up the clock.
    let by = tokio::select! {
        _ = now.wait_for(|now| matches!(now.stage, Stage::Ended(_))) => None,
        by = clock(&visit) => Some(by),
        by = allowed(&app, &visit) => Some(by),
    };
    if let Some(by) = by {
        visit.end(by);
    }
    let state = now.borrow().clone();
    let Stage::Ended(by) = state.stage else {
        return;
    };
    let since = state.since.unwrap_or_else(|| (Instant::now(), Utc::now()));
    if let Err(code) = ended(&app, &visit, by, since, state.agents_ever).await {
        tracing::warn!(?code, "the end of a visit is not on its contact");
    }
}
/// Returns when the time is over or their page is gone.
async fn clock(visit: &Visit) -> By {
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    loop {
        tick.tick().await;
        let over = visit.now.borrow().over(Instant::now());
        if let Some(by) = over {
            return by;
        }
        visit.now.send_if_modified(|now| {
            let silent = !now.away && now.heard.elapsed() > SILENT;
            now.away |= silent;
            silent
        });
    }
}
/// Asks again and again whether whoever helps still may. [`still_ours`] ends the visit when they
/// signed out. This returns when the server stops or nobody could say it for too long.
async fn allowed(app: &Arc<App>, visit: &Visit) -> By {
    // `sure` is the last time that the database said yes.
    let (mut feed, mut sure) = (None, Instant::now());
    loop {
        // Wakes at once when something changed for this person, and every `KEEPALIVE`.
        let news = feed
            .get_or_insert_with(|| Feed::new(app.clone(), visit.caller.clone(), None, false))
            .next();
        let news = tokio::time::timeout_at((sure + UNSURE).into(), news).await;
        if !matches!(news, Ok(Step::Change(_) | Step::KeepAlive)) {
            feed = None;
        }
        let stopping = app.config.stopping.as_ref().is_some_and(|s| *s.borrow());
        if stopping || sure.elapsed() >= UNSURE {
            return By::Server;
        }
        let asked = tokio::time::timeout_at((sure + UNSURE).into(), still_ours(app, visit));
        match asked.await {
            Ok(true) => sure = Instant::now(),
            _ => tokio::time::sleep(Duration::from_secs(1)).await,
        }
    }
}

// Their page

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Hello {
    /// The first time: the code, the time they chose and whether agents may look.
    code: Option<String>,
    minutes: Option<i64>,
    #[serde(default)]
    agents: bool,
    /// After a break: which visit, and what only its page knows.
    visit: Option<Id>,
    token: Option<String>,
}
#[derive(Deserialize)]
#[serde(tag = "say", rename_all = "snake_case", deny_unknown_fields)]
enum Said {
    Here,
    /// Half an hour more. No other message prolongs a visit.
    Longer,
    Agents {
        may: bool,
    },
    /// The picture with this number is complete.
    Sent {
        n: u32,
    },
    /// The browser gives no picture.
    Blank,
    End,
}

/// Browsers do not apply CORS to WebSockets, so whoever opens one has to be a page of ours.
async fn upgrade(app: &App, parts: &mut Parts) -> Result<WebSocketUpgrade, Problem> {
    if !auth::same_origin(app, &parts.headers) {
        return Err(ErrorCode::Forbidden.into());
    }
    WebSocketUpgrade::from_request_parts(parts, &())
        .await
        .map_err(|_| Problem::new(ErrorCode::InvalidInput, "This address takes a WebSocket."))
}
/// The page names its code or token twice: beside the request, so that a stranger gets no room for
/// large messages, and in the first message, which uses it.
async fn show(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (mut parts, _) = request.into_parts();
    let upgrade = upgrade(&app, &mut parts).await?;
    auth::throttle(&app, &parts, "help", 120)?;
    let pass = crate::text(&parts.headers, "sec-websocket-protocol")
        .and_then(|all| all.split(',').nth(1))
        .is_some_and(|pass| app.help.knows(pass.trim()));
    let (doors, most) = if pass {
        (&app.help.guests, LARGEST)
    } else {
        (&app.help.strangers, SMALL)
    };
    let place = doors.clone().try_acquire_owned().map_err(|_| {
        Problem::new(
            ErrorCode::Unavailable,
            "Too many people are connecting right now. Try again in a minute.",
        )
    })?;
    Ok(upgrade
        .protocols(["zack"])
        .max_message_size(most)
        .max_frame_size(most)
        .on_upgrade(|socket| showing(app, socket, place)))
}
async fn send(socket: &mut WebSocket, message: Message) -> bool {
    let sent = tokio::time::timeout(SILENT, socket.send(message));
    matches!(sent.await, Ok(Ok(())))
}
async fn say(socket: &mut WebSocket, value: serde_json::Value) -> bool {
    send(socket, Message::Text(value.to_string().into())).await
}
async fn showing(app: Arc<App>, mut socket: WebSocket, place: OwnedSemaphorePermit) {
    let first = tokio::time::timeout(SILENT, socket.recv()).await;
    let hello = match first {
        Ok(Some(Ok(Message::Text(text)))) => serde_json::from_str::<Hello>(&text).ok(),
        _ => None,
    };
    let entered = match hello {
        Some(hello) => enter(&app, hello).await,
        None => Err("gone"),
    };
    drop(place);
    let (visit, own, token) = match entered {
        Ok(entered) => entered,
        Err(why) => {
            say(&mut socket, json!({ "end": why })).await;
            return;
        }
    };
    let mut now = visit.now.subscribe();
    let minutes = now.borrow().minutes;
    let hello = json!({ "visit": visit.id, "token": token, "minutes": minutes });
    if say(&mut socket, hello).await {
        relay(&app, &visit, own, &mut now, &mut socket).await;
    }
    // Not the end yet. The page may come back within `LOST`.
    visit.now.send_if_modified(|now| {
        let left = now.socket == own && now.stage == Stage::Live && !now.away;
        now.away |= left;
        left
    });
}
/// Whether whoever made the link still is one of us and signed in.
pub(crate) async fn still_ours(app: &App, visit: &Visit) -> bool {
    match auth::recheck(app, &visit.caller).await {
        Ok(_) => true,
        Err(code) => {
            if code == ErrorCode::Unauthenticated {
                visit.end(By::Helper);
            }
            false
        }
    }
}
/// The visit, the number of this socket and the way back in. Otherwise the word for their page.
async fn enter(app: &Arc<App>, hello: Hello) -> Result<(Arc<Visit>, u64, String), &'static str> {
    const GONE: &str = "gone";
    if let (Some(id), Some(old)) = (hello.visit, hello.token) {
        let visit = app.help.all().into_iter().find(|v| v.id == id);
        let visit = visit.ok_or(GONE)?;
        let digest = sha256(old.as_bytes());
        let mut own = 0;
        let back = visit.now.send_if_modified(|now| {
            let theirs = now.stage == Stage::Live && same(&now.token, &digest);
            if theirs {
                now.socket += 1;
                now.hears();
                now.blank();
                own = now.socket;
            }
            theirs
        });
        return back.then_some((visit, own, old)).ok_or(GONE);
    }
    let chosen = hello.minutes.filter(|m| MINUTES.contains(m)).ok_or(GONE)?;
    let code = hello.code.and_then(|code| oauth::normal_code(&code));
    let visit = code.and_then(|code| app.help.invited(&code)).ok_or(GONE)?;
    if !still_ours(app, &visit).await {
        return Err(GONE);
    }
    // The link stays good for when somebody else is done.
    let place = app.help.live.clone().try_acquire_owned();
    let place = place.map_err(|_| "full")?;
    let agents = hello.agents && visit.asks;
    let token = b64(&random::<32>());
    // Two browsers with the same code get here at the same moment. One of them is the first.
    let first = visit.now.send_if_modified(|now| {
        let start = Instant::now();
        let first = now.stage == Stage::Invited && now.until > start;
        if first {
            now.stage = Stage::Live;
            now.since = Some((start, Utc::now()));
            now.minutes = chosen;
            now.until = start + minutes(chosen);
            now.agents = agents;
            now.agents_ever = agents;
            now.socket = 1;
            now.heard = start;
            now.token = sha256(token.as_bytes());
        }
        first
    });
    if !first {
        return Err(GONE);
    }
    // Nobody looks at a screen without a record of it.
    if started(app, &visit).await.is_err() {
        visit.end(By::Server);
        return Err(GONE);
    }
    app.access_changed();
    tokio::spawn(keep(app.clone(), visit.clone(), place));
    Ok((visit, 1, token))
}
/// Lets `PACE` messages a second through and `BURST` at once. Whoever sends more has to wait, and
/// their browser notices that the line is full.
struct Pace(Instant);
impl Pace {
    fn took(&mut self, now: Instant) {
        self.0 = self.0.max(now) + Duration::from_secs(1) / PACE;
    }
    fn open(&self) -> tokio::time::Instant {
        let burst = Duration::from_secs(1) * BURST / PACE;
        self.0.checked_sub(burst).unwrap_or(self.0).into()
    }
}
/// What their page has to know: our open windows, those that painted a picture, and the last one
/// that all of them have.
fn windows(now: &Now) -> serde_json::Value {
    let seen = now.windows.iter().map(|w| w.1);
    json!({
        "watching": now.windows.len(),
        "seeing": seen.clone().flatten().count(),
        "seen": seen.min().flatten(),
    })
}
async fn relay(
    app: &App,
    visit: &Visit,
    own: u64,
    now: &mut watch::Receiver<Now>,
    socket: &mut WebSocket,
) {
    let (mut told, mut asked, mut pace) = (None, 0, Pace(Instant::now()));
    // An agent may have asked while the line was broken.
    visit.look.notify_one();
    loop {
        let state = now.borrow_and_update().clone();
        if state.socket != own {
            return;
        }
        if let Stage::Ended(by) = state.stage {
            say(socket, json!({ "end": by.word() })).await;
            let _ = socket.send(Message::Close(None)).await;
            return;
        }
        // Their page draws nothing while nobody looks.
        let news = windows(&state);
        if told.as_ref() != Some(&news) {
            if !say(socket, news.clone()).await {
                return;
            }
            told = Some(news);
        }
        let sent = tokio::select! {
            changed = now.changed() => changed.is_ok(),
            () = visit.whole.notified() => say(socket, json!({ "whole": true })).await,
            () = visit.look.notified() => {
                let mut fine = true;
                while fine && let Some(n) = visit.question(asked) {
                    fine = say(socket, json!({ "look": n })).await;
                    asked = n;
                }
                fine
            }
            message = async {
                tokio::time::sleep_until(pace.open()).await;
                socket.recv().await
            } => match message {
                // A browser says goodbye when its page is closed. A broken line says nothing.
                Some(Ok(Message::Close(_))) => {
                    visit.end(By::Customer);
                    return;
                }
                Some(Ok(message)) => {
                    if matches!(message, Message::Binary(_)) {
                        pace.took(Instant::now());
                    }
                    visit.now.send_if_modified(|now| {
                        let back = now.hears();
                        if back {
                            visit.whole.notify_one();
                        }
                        back
                    });
                    match hear(app, visit, message) {
                        Heard::Asks(answer) => say(socket, answer).await,
                        Heard::Fine => true,
                        Heard::Strange => false,
                    }
                }
                _ => return,
            },
        };
        if !sent {
            return;
        }
    }
}
enum Heard {
    Fine,
    /// The page waits for an answer.
    Asks(serde_json::Value),
    Strange,
}
fn hear(app: &App, visit: &Visit, message: Message) -> Heard {
    match message {
        Message::Binary(bytes) => match bytes.first() {
            Some(1) if parts_fit(&bytes) => {
                let room = u32::try_from(bytes.len()).expect("LARGEST");
                match app.help.waiting.clone().try_acquire_many_owned(room) {
                    // Nobody has to look. Then it is gone.
                    Ok(room) => drop(visit.pictures.send(Piece::Part(bytes, Arc::new(room)))),
                    // No room for it. A whole one later says the same.
                    Err(_) => visit.whole.notify_one(),
                }
                Heard::Fine
            }
            Some(2) if bytes.len() > 5 && jpeg_fits(&bytes[5..]) => {
                let n = u32::from_be_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]);
                let mut looks = crate::lock(&visit.looks);
                let waiting = looks.open.iter().position(|l| l.0 == n);
                let waiting = waiting.map(|at| looks.open.swap_remove(at).1);
                drop(looks);
                if !visit.now.borrow().agents
                    || waiting.is_none_or(|w| w.send(bytes.slice(5..)).is_err())
                {
                    return Heard::Fine;
                }
                visit
                    .now
                    .send_if_modified(|now| !std::mem::replace(&mut now.looked, true));
                Heard::Asks(json!({ "looked": true }))
            }
            _ => Heard::Strange,
        },
        Message::Text(text) => match serde_json::from_str(&text) {
            Ok(Said::Here) => Heard::Asks(json!({ "here": true })),
            Ok(Said::Longer) => {
                visit.now.send_if_modified(Now::longer);
                Heard::Asks(json!({ "minutes": visit.now.borrow().minutes }))
            }
            Ok(Said::Agents { may }) => {
                visit.now.send_if_modified(|now| {
                    let may = may && visit.asks && now.stage == Stage::Live;
                    now.agents_ever |= may;
                    std::mem::replace(&mut now.agents, may) != may
                });
                if !may {
                    crate::lock(&visit.looks).open.clear();
                }
                Heard::Fine
            }
            Ok(Said::Sent { n }) => {
                let _ = visit.pictures.send(Piece::Done(n));
                Heard::Fine
            }
            Ok(Said::Blank) => {
                visit.end(By::Blank);
                Heard::Fine
            }
            Ok(Said::End) => {
                visit.end(By::Customer);
                Heard::Fine
            }
            Err(_) => Heard::Strange,
        },
        Message::Ping(_) | Message::Pong(_) | Message::Close(_) => Heard::Fine,
    }
}
/// Whether a message is what our page sends: the size of the screen, then parts that lie on it, each
/// a WebP picture no larger than its place. Another browser of ours takes it apart, so a small
/// message must not unfold into a huge picture there.
fn parts_fit(bytes: &[u8]) -> bool {
    fn fits(bytes: &[u8]) -> Option<()> {
        let two = |at: usize| Some(u16::from_be_bytes(*bytes.get(at..)?.first_chunk()?));
        let (width, height, count) = (two(1)?, two(3)?, two(5)?);
        let (width, height) = (u32::from(width), u32::from(height));
        let screen = 1..=WIDEST;
        if !screen.contains(&width) || !screen.contains(&height) || !(1..=PARTS).contains(&count) {
            return None;
        }
        let mut at = 7;
        for _ in 0..count {
            let (x, y) = (u32::from(two(at)?), u32::from(two(at + 2)?));
            let size = u32::from_be_bytes(*bytes.get(at + 4..)?.first_chunk()?);
            let end = (at + 8).checked_add(usize::try_from(size).ok()?)?;
            let (wide, tall) = webp_size(bytes.get(at + 8..end)?)?;
            if x + wide > width || y + tall > height {
                return None;
            }
            at = end;
        }
        (at == bytes.len()).then_some(())
    }
    fits(bytes).is_some()
}
/// The size that a WebP picture unfolds to. <https://www.rfc-editor.org/rfc/rfc9649>
fn webp_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.get(..4)? != b"RIFF" || bytes.get(8..12)? != b"WEBP" {
        return None;
    }
    let four = |at: usize| Some(u32::from_le_bytes(*bytes.get(at..)?.first_chunk()?));
    match bytes.get(12..16)? {
        b"VP8 " if bytes.get(23..26)? == [0x9D, 0x01, 0x2A] => {
            let both = four(26)?;
            Some((both & 0x3FFF, both >> 16 & 0x3FFF))
        }
        b"VP8L" if *bytes.get(20)? == 0x2F => {
            let both = four(21)?;
            Some(((both & 0x3FFF) + 1, (both >> 14 & 0x3FFF) + 1))
        }
        // The long form, without the bit for several pictures.
        b"VP8X" if bytes.get(20)? & 2 == 0 => {
            Some(((four(24)? & 0xFF_FFFF) + 1, (four(26)? >> 8) + 1))
        }
        _ => None,
    }
    .filter(|(width, height)| *width > 0 && *height > 0)
}
/// Whether this is a JPEG of at most the size of a screen. It ends up in the memory of an agent.
fn jpeg_fits(bytes: &[u8]) -> bool {
    fn size(bytes: &[u8]) -> Option<(u16, u16)> {
        let two = |at: usize| Some(u16::from_be_bytes(*bytes.get(at..)?.first_chunk()?));
        let mut at = 2;
        loop {
            match two(at)? {
                // The start of a frame says how large it is.
                0xFFC0..=0xFFC2 => return Some((two(at + 5)?, two(at + 7)?)),
                0xFFC3..=0xFFFE => at += 2 + usize::from(two(at + 2)?),
                _ => return None,
            }
        }
    }
    let screen = 1..=WIDEST;
    bytes.starts_with(&[0xFF, 0xD8, 0xFF])
        && size(bytes).is_some_and(|(height, width)| {
            screen.contains(&height.into()) && screen.contains(&width.into())
        })
}

// Our page

/// A window of ours, for as long as it is open and answers.
struct Window(Arc<Visit>, u64);
impl Window {
    fn open(visit: &Arc<Visit>) -> Option<Self> {
        let own = u64::from_be_bytes(random());
        let room = visit.now.send_if_modified(|now| {
            let room = now.windows.len() < WINDOWS;
            if room {
                now.windows.push((own, None));
            }
            room
        });
        visit.whole.notify_one();
        room.then(|| Self(visit.clone(), own))
    }
    /// It painted everything up to this picture.
    fn painted(&self, n: u32) {
        self.0.now.send_if_modified(|now| {
            let mine = now.windows.iter_mut().find(|w| w.0 == self.1);
            mine.is_some_and(|w| w.1.replace(n) != Some(n))
        });
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        self.0
            .now
            .send_modify(|now| now.windows.retain(|w| w.0 != self.1));
    }
}
async fn watch_it(
    State(app): AppRef,
    Path(id): Path<Id>,
    request: Request,
) -> Result<Response, Problem> {
    let (mut parts, _) = request.into_parts();
    let caller = auth::authenticate(&app, &parts, &[]).await?;
    if !caller.human || caller.via != Via::Cookie {
        return Err(ErrorCode::Forbidden.into());
    }
    let visit = app
        .help
        .one(caller.principal, id)
        .ok_or(ErrorCode::NotFound)?;
    let upgrade = upgrade(&app, &mut parts).await?;
    let feed = Feed::new(app, caller, None, false);
    Ok(upgrade
        .max_message_size(1024)
        .on_upgrade(|socket| watching(visit, feed, socket)))
}
/// What our page has to know, without a word that is shown.
fn told(state: &Now) -> serde_json::Value {
    let (stage, by) = match state.stage {
        Stage::Invited => ("invited", None),
        Stage::Live => ("live", None),
        Stage::Ended(by) => ("ended", Some(by.word())),
    };
    json!({
        "stage": stage,
        "by": by,
        "agents": state.agents,
        "looked": state.looked,
        "away": state.away,
        "left": state.left().as_secs(),
    })
}
async fn watching(visit: Arc<Visit>, mut feed: Feed, mut socket: WebSocket) {
    let mut pictures = visit.pictures.subscribe();
    let mut now = visit.now.subscribe();
    let Some(window) = Window::open(&visit) else {
        say(&mut socket, json!({ "stage": "full" })).await;
        let _ = socket.send(Message::Close(None)).await;
        return;
    };
    // One question to the end. Asked anew for every picture, a slow database would never answer it.
    let closed = async { while !matches!(feed.next().await, Step::Closed) {} };
    tokio::pin!(closed);
    let mut heart = tokio::time::interval(HEART);
    let mut heard = Instant::now();
    let mut last = None;
    loop {
        let state = now.borrow_and_update().clone();
        let key = (
            state.stage,
            state.until,
            state.agents,
            state.looked,
            state.away,
        );
        if last.replace(key) != Some(key) && !say(&mut socket, told(&state)).await {
            return;
        }
        if matches!(state.stage, Stage::Ended(_)) {
            let _ = socket.send(Message::Close(None)).await;
            return;
        }
        let going = tokio::select! {
            changed = now.changed() => changed.is_ok(),
            picture = pictures.recv() => match picture {
                // The part keeps its share of `WAITING` until it is out.
                Ok(Piece::Part(ref bytes, _)) => {
                    send(&mut socket, Message::Binary(bytes.clone())).await
                }
                Ok(Piece::Done(n)) => say(&mut socket, json!({ "done": n })).await,
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    pictures = pictures.resubscribe();
                    visit.whole.notify_one();
                    true
                }
                Err(broadcast::error::RecvError::Closed) => false,
            },
            () = &mut closed => false,
            // A page cannot see a ping and a sleeping one does not answer it, so both are sent.
            _ = heart.tick() => {
                heard.elapsed() <= SILENT
                    && send(&mut socket, Message::Ping(Bytes::new())).await
                    && say(&mut socket, json!({ "here": true })).await
            }
            message = socket.recv() => {
                heard = Instant::now();
                match message {
                    Some(Ok(Message::Text(text))) => {
                        if text.as_str() == "end" {
                            visit.end(By::Helper);
                        } else if let Ok(n) = text.parse() {
                            window.painted(n);
                        }
                        true
                    }
                    Some(Ok(Message::Close(_)) | Err(_)) | None => false,
                    Some(Ok(_)) => true,
                }
            }
        };
        if !going {
            return;
        }
    }
}

// The picture for an agent

async fn look(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    if !is_json(request.headers()) {
        return Ok(not_json());
    }
    let (parts, body) = read(request).await?;
    let caller = auth::authenticate(&app, &parts, &body).await?;
    let input = serde_json::from_slice(&body).map_err(|_| ErrorCode::InvalidInput)?;
    let seen = seen(&app, &caller, input).await?;
    Ok(crate::json(200, json!({ "data": seen }).to_string()))
}
/// `help.look`, for both ways in. An agent sees what its person may see, while the person outside
/// allows it.
pub(crate) async fn seen(
    app: &App,
    caller: &Caller,
    input: HelpLookInput,
) -> Result<HelpLookOutput, Problem> {
    if !caller.reads() {
        return Err(ErrorCode::Forbidden.into());
    }
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let viewer = Viewer::load(&mut tx, p).await?;
    let nobody = || {
        let mut problem = Problem::new(
            ErrorCode::NotFound,
            "Nobody shows a screen that you may see right now.",
        );
        problem.0.next_step = "Your person makes a link under Help a customer and ticks that agents may look. The customer has to allow it on their page.".into();
        problem
    };
    let theirs = Principal {
        actor: viewer.owner,
        ..p
    };
    let mut live = app.help.of(theirs);
    live.retain(|v| v.stage() == Stage::Live && input.visit.is_none_or(|id| id == v.id));
    if live.len() > 1 {
        let ids: Vec<String> = live.iter().map(|v| v.id.to_string()).collect();
        let mut problem = Problem::new(
            ErrorCode::InvalidInput,
            format!("{} customers show their screens. Which one?", ids.len()),
        );
        problem.0.next_step = format!(
            "Ask your person, then send visit. It is at the end of the address of the page where they look, /help/<visit>. Open now: {}.",
            ids.join(", ")
        );
        return Err(problem);
    }
    let visit = live.pop().filter(|v| v.now.borrow().agents);
    let visit = visit.ok_or_else(nobody)?;
    // An agent without its private view does not learn that a private contact exists.
    let contact = match visit.contact.as_ref().map(|c| c.0) {
        Some(id)
            if names_contacts(&mut tx, p).await?
                && visible(&mut tx, &viewer, "contact", id).await? =>
        {
            Some(id)
        }
        _ => None,
    };
    drop(tx);
    let picture = visit.ask().ok_or_else(|| {
        Problem::new(
            ErrorCode::RateLimited,
            "Four agents wait for a picture of this screen already. Try again in a few seconds.",
        )
    })?;
    let picture = match tokio::time::timeout(Duration::from_secs(8), picture).await {
        Ok(Ok(picture)) => picture,
        // It ended meanwhile, or the agents may no longer look.
        Ok(Err(_)) => return Err(nobody()),
        Err(_) => {
            return Err(Problem::new(
                ErrorCode::Unavailable,
                "No picture. The browser of the customer gave no new one in time.",
            ));
        }
    };
    let now = visit.state();
    if now.stage != Stage::Live || !now.agents {
        return Err(nobody());
    }
    Ok(HelpLookOutput {
        visit: visit.id,
        contact,
        until: Utc::now() + now.left(),
        picture: Picture {
            mime: "image/jpeg".into(),
            base64: STANDARD.encode(&picture),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_says_how_long_and_who_ended_it() {
        let said = |by, seconds, agents| note(by, Duration::from_secs(seconds), agents);
        assert_eq!(
            said(By::Customer, 1_741, false),
            "Showed us their screen for 30 min. They ended it."
        );
        assert_eq!(
            said(By::Time, 0, true),
            "Showed us their screen for 1 min. The time was over. An AI assistant was allowed to look."
        );
    }
    fn desk() -> (Desk, Caller) {
        (Desk::default(), Caller::of_a_test(Id::new_v4()))
    }
    fn live(minutes_: i64) -> Now {
        let (desk, caller) = desk();
        let mut now = desk.add(&caller, None, None, true).unwrap().state();
        let start = Instant::now();
        now.stage = Stage::Live;
        now.minutes = minutes_;
        now.since = Some((start, Utc::now()));
        now.until = start + minutes(minutes_);
        now.heard = start;
        now
    }
    #[test]
    fn now_deadline_uses_monotonic_clock() {
        let mut now = live(60);
        let start = now.heard;
        // What the clock on the wall says has no part in it, whatever it was set to.
        for jump in [-600, 600] {
            now.since = Some((start, Utc::now() + chrono::TimeDelta::minutes(jump)));
            now.heard = start;
            assert_eq!(now.over(start + LOST), None);
            assert_eq!(
                now.over(start + LOST + Duration::from_millis(1)),
                Some(By::Lost)
            );
            now.heard = start + minutes(60);
            assert_eq!(now.over(start + minutes(59)), None);
            assert_eq!(now.over(start + minutes(60)), Some(By::Time));
        }
        // Four hours are the most.
        let times = std::iter::from_fn(|| now.longer().then_some(())).count();
        assert_eq!((times, now.minutes), (6, 240));
        assert_eq!(now.until, start + minutes(240));
        // Nothing wakes an ended one.
        now.stage = Stage::Ended(By::Customer);
        now.minutes = 60;
        assert!(!now.longer());
    }
    #[test]
    fn the_desk_never_holds_more_than_it_says() {
        let (desk, caller) = desk();
        let first = desk.add(&caller, None, None, false).unwrap();
        for _ in 1..EACH {
            desk.add(&caller, None, None, false).unwrap();
        }
        let refused = |caller: &Caller| desk.add(caller, None, None, false).err();
        assert_eq!(refused(&caller), Some(ErrorCode::RateLimited));
        first.end(By::Helper);
        // Others come and go, far more than there is room for.
        for _ in 0..ALL {
            let other = Caller::of_a_test(Id::new_v4());
            desk.add(&other, None, None, false).unwrap().end(By::Helper);
            assert!(desk.all().len() <= ALL);
        }
        // The oldest ended one made room, no open one did.
        assert!(desk.all().iter().all(|v| v.id != first.id));
        assert_eq!(desk.of(caller.principal).len(), EACH - 1);
        while desk.all().iter().any(|v| v.over()) {
            let other = Caller::of_a_test(Id::new_v4());
            desk.add(&other, None, None, false).unwrap();
        }
        let other = Caller::of_a_test(Id::new_v4());
        assert_eq!(refused(&other), Some(ErrorCode::TooLarge));
    }
    #[test]
    fn whoever_gave_up_waiting_leaves_nothing_behind() {
        let (desk, caller) = desk();
        let visit = desk.add(&caller, None, None, true).unwrap();
        for _ in 0..100 {
            drop(visit.ask().expect("nobody waits"));
        }
        assert_eq!(crate::lock(&visit.looks).open.len(), 1);
        let waiting: Vec<_> = std::iter::from_fn(|| visit.ask()).collect();
        assert_eq!(waiting.len(), ASKING);
        visit.end(By::Customer);
        assert!(crate::lock(&visit.looks).open.is_empty());
    }
    #[test]
    fn a_question_that_comes_while_another_is_sent_is_not_skipped() {
        let (desk, caller) = desk();
        let visit = desk.add(&caller, None, None, true).unwrap();
        let _one = visit.ask().unwrap();
        assert_eq!(visit.question(0), Some(1));
        // The first one is still on its way to the page.
        let _two = visit.ask().unwrap();
        assert_eq!(visit.question(1), Some(2));
        assert_eq!(visit.question(2), None);
    }
    #[test]
    fn a_visit_may_send_a_burst_and_then_has_to_wait() {
        let start = Instant::now();
        let mut pace = Pace(start);
        for _ in 0..BURST {
            assert!(pace.open().into_std() <= start);
            pace.took(start);
        }
        pace.took(start);
        assert!(pace.open().into_std() > start);
        let later = start + Duration::from_secs(60);
        pace.took(later);
        assert!(pace.open().into_std() <= later);
    }
    #[test]
    fn every_form_of_webp_says_how_large_it_is() {
        let head = |kind: &[u8], rest: &[u8]| [b"RIFF\0\0\0\0WEBP", kind, &[0; 4], rest].concat();
        let lossy = [0, 0, 0, 0x9D, 1, 0x2A, 0x00, 0x05, 0x80, 0x00];
        assert_eq!(webp_size(&head(b"VP8 ", &lossy)), Some((1280, 128)));
        let long = [0, 0, 0, 0, 0xFF, 0x04, 0, 0x7F, 0, 0];
        assert_eq!(webp_size(&head(b"VP8X", &long)), Some((1280, 128)));
        let moving = [2, 0, 0, 0, 0xFF, 0x04, 0, 0x7F, 0, 0];
        assert_eq!(webp_size(&head(b"VP8X", &moving)), None);
        assert_eq!(webp_size(&head(b"VP8 ", &[0; 10])), None);
        assert_eq!(webp_size(b"RIFF"), None);
        assert!(!jpeg_fits(&[0xFF, 0xD8, 0xFF, 0xE0, 0, 0]));
        assert!(!jpeg_fits(&[
            0xFF, 0xD8, 0xFF, 0xC0, 0, 11, 8, 0xFF, 0, 0, 200
        ]));
    }
    #[test]
    fn only_one_message_prolongs_it() {
        for bad in [
            r#"{"say":"until","at":"2030-01-01T00:00:00Z"}"#,
            r#"{"say":"agents"}"#,
            "{}",
            "[]",
        ] {
            assert!(serde_json::from_str::<Said>(bad).is_err(), "{bad}");
        }
        // How much longer is not for the page to say.
        for longer in [r#"{"say":"longer"}"#, r#"{"say":"longer","minutes":600}"#] {
            assert!(matches!(serde_json::from_str(longer), Ok(Said::Longer)));
        }
    }
}
