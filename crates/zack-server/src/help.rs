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
use chrono::{TimeDelta, Utc};
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::{Notify, broadcast, oneshot, watch};
use zack_core::{
    Deadline, Envelope, Principal,
    access::{Viewer, visible},
};
use zack_proto::{
    ErrorCode, HelpLookInput, HelpLookOutput, Id, Input, NoteSaveInput, Picture, Rev, Time,
};

/// How long a link waits for the person outside.
pub(crate) const INVITED: TimeDelta = TimeDelta::minutes(15);
/// What the person outside can choose at the start, in minutes.
pub(crate) const MINUTES: [i64; 2] = [30, 60];
/// What "Longer" adds, in minutes, and what is the most in all.
const MORE: i64 = 30;
const MOST: i64 = 4 * 60;
/// Without a word from their page it is over. The page counts the same on its own.
const LOST: Duration = Duration::from_secs(20);
/// An ended visit still answers its two pages for this long.
const KEPT: TimeDelta = TimeDelta::minutes(15);
/// Links and visits of one person at the same time.
const EACH: usize = 10;
/// One message with everything that changed since the one before.
const LARGEST: usize = 4 * 1024 * 1024;
/// The picture for an agent, which its model has to take in whole.
const LARGEST_LOOK: usize = 3 * 1024 * 1024;
/// Pictures on their way to somebody slow. Whoever falls behind gets a whole new one instead.
const AHEAD: usize = 8;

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
    Server,
}
impl By {
    pub fn word(self) -> &'static str {
        match self {
            Self::Customer => "customer",
            Self::Helper => "helper",
            Self::Time => "time",
            Self::Lost => "lost",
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
#[derive(Clone, Debug)]
pub(crate) struct Now {
    pub stage: Stage,
    /// The end of the link, then of the visit, then of what these pages still know.
    pub until: Time,
    /// Since when we see something.
    pub since: Option<Time>,
    /// Whether the person outside lets the agents look. Their page says so, nothing else can.
    pub agents: bool,
    /// Whether an agent was ever allowed to.
    agents_ever: bool,
    /// Pages of ours that show the picture.
    pub watching: usize,
    /// The socket of their page. A newer one replaces an older one.
    socket: u64,
    heard: Instant,
    /// The way back in for the page that shared, after a short break. A digest.
    token: [u8; 32],
}
impl Now {
    /// Whether the clocks say that it is over.
    fn over(&self, now: Time, silent: Duration) -> Option<By> {
        if self.until <= now {
            Some(By::Time)
        } else if silent > LOST {
            Some(By::Lost)
        } else {
            None
        }
    }
    /// Half an hour more, as long as there is some left to give.
    fn longer(&mut self) -> bool {
        let most = self.since.map(|since| since + TimeDelta::minutes(MOST));
        let longer = self.until + TimeDelta::minutes(MORE);
        let may = self.stage == Stage::Live && most.is_some_and(|most| longer <= most);
        if may {
            self.until = longer;
        }
        may
    }
}
pub(crate) struct Visit {
    pub id: Id,
    /// As people read it: `BCDF-1234`.
    pub code: String,
    /// The browser session that made the link. When it ends, so does the visit.
    caller: Caller,
    pub company: String,
    pub contact: Option<(Id, String)>,
    /// Whether the person outside is asked about agents at all.
    pub asks: bool,
    pub now: watch::Sender<Now>,
    pictures: broadcast::Sender<Bytes>,
    /// Somebody of us needs a whole picture.
    whole: Notify,
    /// Agents that wait for one.
    looks: Mutex<Vec<oneshot::Sender<Bytes>>>,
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
    /// The first end counts.
    pub fn end(&self, by: By) {
        self.now.send_if_modified(|now| {
            let over = matches!(now.stage, Stage::Ended(_));
            if !over {
                now.stage = Stage::Ended(by);
                now.until = Utc::now() + KEPT;
                now.agents = false;
            }
            !over
        });
    }
}

/// Everything that is open. One process serves a workspace, so memory is enough, and a restart ends
/// every visit.
#[derive(Default)]
pub(crate) struct Desk(Mutex<HashMap<Id, Arc<Visit>>>);
impl Desk {
    fn all(&self) -> Vec<Arc<Visit>> {
        let now = Utc::now();
        let mut all = crate::lock(&self.0);
        // A running one is taken out by its own end.
        all.retain(|_, v| {
            let state = v.now.borrow();
            state.stage == Stage::Live || state.until > now
        });
        all.values().cloned().collect()
    }
    /// The invitation behind a code, as long as nobody used it.
    pub fn invited(&self, code: &str) -> Option<Arc<Visit>> {
        self.all().into_iter().find(|v| {
            v.now.borrow().stage == Stage::Invited && same(v.code.as_bytes(), code.as_bytes())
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
}
/// Who of us may use a visit: the second of the two consents. Only whoever made the link, until the
/// passes of `rights` answer this. The first consent is that of the person outside, `Stage::Live`.
fn may_use(visit: &Visit, workspace: Id, person: Id) -> bool {
    visit.by().workspace == workspace && visit.by().actor == person
}

/// Makes a link. Only the page of a signed-in person calls this.
pub(crate) async fn invite(
    app: &App,
    caller: &Caller,
    company: &str,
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
    // Everybody here helps in the name of the same company, so it is asked for once.
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    sqlx::query("UPDATE workspaces SET company=$2 WHERE id=$1 AND company IS DISTINCT FROM $2")
        .bind(p.workspace)
        .bind(company)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    tx.commit().await.map_err(db)?;
    let now = Now {
        stage: Stage::Invited,
        until: Utc::now() + INVITED,
        since: None,
        agents: false,
        agents_ever: false,
        watching: 0,
        socket: 0,
        heard: Instant::now(),
        token: random(),
    };
    let open = app.help.of(p);
    let open = open
        .iter()
        .filter(|v| !matches!(v.now.borrow().stage, Stage::Ended(_)));
    if open.count() >= EACH {
        return Err(ErrorCode::RateLimited);
    }
    let mut all = crate::lock(&app.help.0);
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
        company: company.into(),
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
/// The name of a contact this person may read.
pub(crate) async fn contact_name(
    app: &App,
    p: Principal,
    id: Id,
) -> Result<Option<String>, ErrorCode> {
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let viewer = Viewer::load(&mut tx, p).await?;
    if !visible(&mut tx, &viewer, "contact", id).await? {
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
    since: Time,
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
    let input = Input::NoteSave(Box::new(NoteSaveInput {
        id: visit.id,
        expected: Rev::ZERO,
        contact: Some(contact),
        kind: None,
        at: Some(since),
        text: Some(note(by, Utc::now() - since, agents)),
        attendees: None,
        archived: None,
    }));
    let envelope = Envelope {
        input,
        idempotency_key: Some(format!("visit-note-{}", visit.id)),
    };
    let deadline = Deadline::now() + Duration::from_secs(5);
    app.core.dispatch(p, envelope, deadline).await.map(|_| ())
}
/// What the contact keeps about it.
fn note(by: By, took: TimeDelta, agents: bool) -> String {
    let minutes = (took.num_seconds() + 59) / 60;
    let end = match by {
        By::Customer => "They ended it.",
        By::Helper => "We ended it.",
        By::Time => "The time was over.",
        By::Lost => "The connection broke off.",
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
/// Visits that a crash left open are over. Runs once, before anybody can start one.
pub async fn sweep(pool: &sqlx::PgPool, workspace: Id) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT set_config('zack.workspace_id',$1,true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE visits SET ended_at=now(),ended_by='server' WHERE workspace_id=$1 AND ended_at IS NULL")
        .bind(workspace)
        .execute(&mut *tx)
        .await?;
    tx.commit().await
}

/// Stays with a visit from its start to its end, whatever becomes of the two pages.
async fn keep(app: Arc<App>, visit: Arc<Visit>) {
    // The process waits for this lock before it closes the database.
    let _open = app.config.visits.clone().read_owned().await;
    let mut feed = Feed::new(app.clone(), visit.caller.clone(), None, false);
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    let mut now = visit.now.subscribe();
    loop {
        tokio::select! {
            step = feed.next() => if matches!(step, Step::Closed) {
                let stopping = app.config.stopping.as_ref().is_some_and(|s| *s.borrow());
                // Otherwise the person signed out or is no longer one of us.
                visit.end(if stopping { By::Server } else { By::Helper });
            },
            _ = now.changed() => {}
            _ = tick.tick() => {
                let over = {
                    let now = visit.now.borrow();
                    now.over(Utc::now(), now.heard.elapsed())
                };
                if let Some(by) = over {
                    visit.end(by);
                }
            }
        }
        let state = now.borrow_and_update().clone();
        if let Stage::Ended(by) = state.stage {
            crate::lock(&visit.looks).clear();
            let since = state.since.unwrap_or_else(Utc::now);
            if let Err(code) = ended(&app, &visit, by, since, state.agents_ever).await {
                tracing::warn!(?code, "the end of a visit is not on its contact");
            }
            return;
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
async fn show(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (mut parts, _) = request.into_parts();
    let upgrade = upgrade(&app, &mut parts).await?;
    auth::throttle(&app, &parts, "help", 120)?;
    Ok(upgrade
        .max_message_size(LARGEST)
        .max_frame_size(LARGEST)
        .on_upgrade(|socket| showing(app, socket)))
}
async fn send(socket: &mut WebSocket, message: Message) -> bool {
    let sent = tokio::time::timeout(Duration::from_secs(10), socket.send(message));
    matches!(sent.await, Ok(Ok(())))
}
async fn say(socket: &mut WebSocket, value: serde_json::Value) -> bool {
    send(socket, Message::Text(value.to_string().into())).await
}
async fn showing(app: Arc<App>, mut socket: WebSocket) {
    let first = tokio::time::timeout(Duration::from_secs(10), socket.recv()).await;
    let hello = match first {
        Ok(Some(Ok(Message::Text(text)))) => serde_json::from_str::<Hello>(&text).ok(),
        _ => None,
    };
    let entered = match hello {
        Some(hello) => enter(&app, hello).await,
        None => None,
    };
    let Some((visit, own, token)) = entered else {
        say(&mut socket, json!({ "end": "gone" })).await;
        return;
    };
    let mut now = visit.now.subscribe();
    if say(&mut socket, json!({ "visit": visit.id, "token": token })).await {
        relay(&visit, own, &mut now, &mut socket).await;
    }
    // Not the end yet. The page may come back within `LOST`.
}
/// The visit, the number of this socket and the way back in.
async fn enter(app: &Arc<App>, hello: Hello) -> Option<(Arc<Visit>, u64, String)> {
    if let (Some(id), Some(old)) = (hello.visit, hello.token) {
        let visit = app.help.all().into_iter().find(|v| v.id == id)?;
        let digest = sha256(old.as_bytes());
        let mut own = 0;
        let back = visit.now.send_if_modified(|now| {
            let theirs = now.stage == Stage::Live && same(&now.token, &digest);
            if theirs {
                now.socket += 1;
                now.heard = Instant::now();
                own = now.socket;
            }
            theirs
        });
        return back.then_some((visit, own, old));
    }
    let minutes = hello.minutes.filter(|m| MINUTES.contains(m))?;
    let visit = app.help.invited(&oauth::normal_code(&hello.code?)?)?;
    let agents = hello.agents && visit.asks;
    let token = b64(&random::<32>());
    // Two browsers with the same code get here at the same moment. One of them is the first.
    let first = visit.now.send_if_modified(|now| {
        let first = now.stage == Stage::Invited && now.until > Utc::now();
        if first {
            let start = Utc::now();
            now.stage = Stage::Live;
            now.since = Some(start);
            now.until = start + TimeDelta::minutes(minutes);
            now.agents = agents;
            now.agents_ever = agents;
            now.socket = 1;
            now.heard = Instant::now();
            now.token = sha256(token.as_bytes());
        }
        first
    });
    if !first {
        return None;
    }
    // Nobody looks at a screen without a record of it.
    if started(app, &visit).await.is_err() {
        visit.end(By::Server);
        return None;
    }
    app.access_changed();
    tokio::spawn(keep(app.clone(), visit.clone()));
    Some((visit, 1, token))
}
async fn relay(visit: &Visit, own: u64, now: &mut watch::Receiver<Now>, socket: &mut WebSocket) {
    let mut told = None;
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
        if told.replace(state.watching) != Some(state.watching)
            && !say(socket, json!({ "watching": state.watching })).await
        {
            return;
        }
        let sent = tokio::select! {
            changed = now.changed() => changed.is_ok(),
            () = visit.whole.notified() => say(socket, json!({ "whole": true })).await,
            () = visit.look.notified() => say(socket, json!({ "look": true })).await,
            message = socket.recv() => match message {
                // A browser says goodbye when its page is closed. A broken line says nothing.
                Some(Ok(Message::Close(_))) => {
                    visit.end(By::Customer);
                    return;
                }
                Some(Ok(message)) => {
                    visit.now.send_if_modified(|now| {
                        now.heard = Instant::now();
                        false
                    });
                    match hear(visit, message) {
                        Heard::Asks => say(socket, json!({ "here": true })).await,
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
    /// The page wants to know that the line is still there.
    Asks,
    Strange,
}
fn hear(visit: &Visit, message: Message) -> Heard {
    let fine = match message {
        Message::Binary(bytes) => match bytes.first() {
            Some(1) => {
                // Nobody has to look. Then it is gone.
                let _ = visit.pictures.send(bytes);
                true
            }
            Some(2) => {
                let picture = bytes.slice(1..);
                let fits =
                    picture.len() <= LARGEST_LOOK && picture.starts_with(&[0xFF, 0xD8, 0xFF]);
                if fits && visit.now.borrow().agents {
                    for waiting in crate::lock(&visit.looks).drain(..) {
                        let _ = waiting.send(picture.clone());
                    }
                }
                true
            }
            _ => false,
        },
        Message::Text(text) => match serde_json::from_str(&text) {
            Ok(Said::Here) => return Heard::Asks,
            Ok(Said::Longer) => {
                visit.now.send_if_modified(Now::longer);
                true
            }
            Ok(Said::Agents { may }) => {
                visit.now.send_if_modified(|now| {
                    let may = may && visit.asks && now.stage == Stage::Live;
                    now.agents_ever |= may;
                    std::mem::replace(&mut now.agents, may) != may
                });
                if !may {
                    crate::lock(&visit.looks).clear();
                }
                true
            }
            Ok(Said::End) => {
                visit.end(By::Customer);
                true
            }
            Err(_) => false,
        },
        Message::Ping(_) | Message::Pong(_) | Message::Close(_) => true,
    };
    if fine { Heard::Fine } else { Heard::Strange }
}

// Our page

/// Counts a page of ours for as long as it is open.
struct Watching(Arc<Visit>);
impl Watching {
    fn new(visit: Arc<Visit>) -> Self {
        visit.now.send_modify(|now| now.watching += 1);
        visit.whole.notify_one();
        Self(visit)
    }
}
impl Drop for Watching {
    fn drop(&mut self) {
        self.0.now.send_modify(|now| now.watching -= 1);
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
        "left": (state.until - Utc::now()).num_seconds().max(0),
    })
}
async fn watching(visit: Arc<Visit>, mut feed: Feed, mut socket: WebSocket) {
    let mut pictures = visit.pictures.subscribe();
    let mut now = visit.now.subscribe();
    let _here = Watching::new(visit.clone());
    let mut last = None;
    loop {
        let state = now.borrow_and_update().clone();
        let key = (state.stage, state.until, state.agents);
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
                Ok(picture) => send(&mut socket, Message::Binary(picture)).await,
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    pictures = pictures.resubscribe();
                    visit.whole.notify_one();
                    true
                }
                Err(broadcast::error::RecvError::Closed) => false,
            },
            step = feed.next() => match step {
                Step::Closed => false,
                _ => send(&mut socket, Message::Ping(Bytes::new())).await,
            },
            message = socket.recv() => match message {
                Some(Ok(Message::Text(text))) if text.as_str() == "end" => {
                    visit.end(By::Helper);
                    true
                }
                Some(Ok(Message::Close(_)) | Err(_)) | None => false,
                Some(Ok(_)) => true,
            },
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
    let person = Viewer::load(&mut tx, p).await?.owner;
    drop(tx);
    let nobody = || {
        let mut problem = Problem::new(
            ErrorCode::NotFound,
            "Nobody shows a screen that you may see right now.",
        );
        problem.0.next_step = "Your person makes a link under Help a customer and ticks that agents may look. The customer has to allow it on their page.".into();
        problem
    };
    let theirs = Principal { actor: person, ..p };
    let visit = app
        .help
        .of(theirs)
        .into_iter()
        .filter(|v| input.visit.is_none_or(|id| id == v.id))
        .find(|v| {
            let now = v.now.borrow();
            now.stage == Stage::Live && now.agents
        })
        .ok_or_else(nobody)?;
    let (sender, picture) = oneshot::channel();
    crate::lock(&visit.looks).push(sender);
    visit.look.notify_one();
    let picture = match tokio::time::timeout(Duration::from_secs(8), picture).await {
        Ok(Ok(picture)) => picture,
        // It ended meanwhile, or the agents may no longer look.
        Ok(Err(_)) => return Err(nobody()),
        Err(_) => {
            return Err(Problem::new(
                ErrorCode::Unavailable,
                "The browser of the customer did not answer.",
            ));
        }
    };
    let now = visit.state();
    if now.stage != Stage::Live || !now.agents {
        return Err(nobody());
    }
    Ok(HelpLookOutput {
        visit: visit.id,
        contact: visit.contact.as_ref().map(|c| c.0),
        until: now.until,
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
        let said = |by, seconds, agents| note(by, TimeDelta::seconds(seconds), agents);
        assert_eq!(
            said(By::Customer, 1_741, false),
            "Showed us their screen for 30 min. They ended it."
        );
        assert_eq!(
            said(By::Time, 0, true),
            "Showed us their screen for 1 min. The time was over. An AI assistant was allowed to look."
        );
    }
    #[test]
    fn the_clocks_end_it_and_four_hours_are_the_most() {
        let start = Utc::now();
        let mut now = Now {
            stage: Stage::Live,
            until: start + TimeDelta::minutes(60),
            since: Some(start),
            agents: false,
            agents_ever: false,
            watching: 0,
            socket: 1,
            heard: Instant::now(),
            token: [0; 32],
        };
        let at = |minutes| start + TimeDelta::minutes(minutes);
        assert_eq!(now.over(at(59), LOST), None);
        assert_eq!(now.over(at(60), Duration::ZERO), Some(By::Time));
        assert_eq!(
            now.over(at(1), LOST + Duration::from_secs(1)),
            Some(By::Lost)
        );
        let times = std::iter::from_fn(|| now.longer().then_some(())).count();
        assert_eq!((times, now.until), (6, at(240)));
        // Nothing wakes an ended one.
        now.stage = Stage::Ended(By::Customer);
        now.until = at(60);
        assert!(!now.longer());
    }
    #[test]
    fn only_four_messages_exist_and_one_prolongs() {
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
