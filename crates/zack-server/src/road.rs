//! The computers of a person reach each other. See docs/ROAD.md.
//!
//! These are routes and no operations, so they are in no catalog and no agent tool. A computer uses
//! them itself, with its signature. None of them opens a computer that was closed: only somebody at that
//! computer can.
pub mod relay;

use crate::{
    App, AppRef, Problem, auth, db, json,
    keys::sha256,
    oauth::{self, Refusal},
    read,
};
use axum::{
    Router,
    extract::{Request, State},
    response::Response,
    routing,
};
use chrono::Utc;
use ring::signature::{ED25519, UnparsedPublicKey};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sqlx::Row;
use std::sync::Arc;
use zack_core::{Principal, Tx, machines};
use zack_proto::{
    ErrorCode, Id, Time,
    road::{Belongs, Computers, Key, LINE_MINUTES, RELAY, Said, is_code, is_name, unhex},
    screen::{Did, Screen, TurnState, What},
};

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/api/v1/computers", routing::get(list))
        .route("/api/v1/computers/first", routing::post(first))
        .route("/api/v1/computers/line", routing::post(line))
        .route("/api/v1/computers/join", routing::post(join))
        .route("/api/v1/computers/sign", routing::post(sign))
        .route("/api/v1/computers/close", routing::post(close))
        .route("/api/v1/computers/agents", routing::post(agents))
        .route("/api/v1/computers/remove", routing::post(remove))
        .route("/api/v1/computers/said", routing::post(said))
        .route("/api/v1/computers/screen", routing::post(screen))
        .route("/api/v1/computers/screen/stop", routing::post(stop_screen))
}

/// Where the computers of this server find their relay.
pub(crate) fn address(app: &App) -> String {
    format!("{}/{RELAY}", app.core.public_origin)
}

/// Whoever signed this very request, and for whom it works.
pub(crate) struct Asker {
    pub who: Principal,
    pub person: Id,
    pub human: bool,
}
impl Asker {
    /// `None` without a person: a service has no computers.
    pub(crate) async fn of(
        tx: &mut Tx<'_>,
        who: Principal,
        human: bool,
    ) -> Result<Self, ErrorCode> {
        let person: Option<Id> = match human {
            true => Some(who.actor),
            false => {
                sqlx::query_scalar("SELECT owner_id FROM actors WHERE workspace_id=$1 AND id=$2")
                    .bind(who.workspace)
                    .bind(who.actor)
                    .fetch_one(&mut **tx)
                    .await
                    .map_err(db)?
            }
        };
        let person = person.ok_or(ErrorCode::Forbidden)?;
        Ok(Self { who, person, human })
    }
    /// The history of the screens, for the person alone and not for their agents.
    pub(crate) async fn log(&self, tx: &mut Tx<'_>) -> Result<Vec<(String, Did)>, ErrorCode> {
        match self.human {
            true => machines::screen_log(tx, self.who.workspace, self.person).await,
            false => Err(ErrorCode::Forbidden),
        }
    }
}
/// A copied token is not enough, and neither is a sign-in that nobody signed for yet.
pub(crate) async fn signed(
    app: &App,
    request: Request,
) -> Result<(auth::Caller, axum::body::Bytes), Problem> {
    let (parts, body) = read(request).await?;
    let caller = auth::authenticate(app, &parts, &body).await?;
    if caller.via != auth::Via::Bearer || !caller.principal.private || !caller.reads() {
        return Err(ErrorCode::Forbidden.into());
    }
    Ok((caller, body))
}
/// The same for a change. A sign-in that may only read changes no computer.
async fn changes(
    app: &App,
    request: Request,
) -> Result<(auth::Caller, axum::body::Bytes), Problem> {
    let (caller, body) = signed(app, request).await?;
    if !caller.writes() {
        return Err(ErrorCode::Forbidden.into());
    }
    Ok((caller, body))
}
fn input<T: DeserializeOwned>(body: &[u8]) -> Result<T, ErrorCode> {
    serde_json::from_slice(body).map_err(|_| ErrorCode::InvalidInput)
}
fn answer<T: Serialize>(value: &T) -> Result<Response, Problem> {
    let body = serde_json::to_vec(value).map_err(|_| ErrorCode::Unavailable)?;
    Ok(json(200, body))
}
/// The audited end of a change. Every computer asks for the list again.
async fn done(
    app: &App,
    mut tx: Tx<'_>,
    asker: &Asker,
    op: &str,
    subjects: &[(&str, Id)],
) -> Result<(), ErrorCode> {
    let who = asker.who;
    let by = Some(who.connection);
    let hint = oauth::record(&mut tx, who.workspace, who.actor, by, op, subjects).await?;
    tx.commit().await.map_err(db)?;
    app.core.publish_hint(hint);
    app.computers_changed();
    tracing::info!(target: "security", workspace = %who.workspace, actor = %who.actor, op, "computers");
    Ok(())
}
impl App {
    /// The list changed, or somebody lost the right to be at the relay.
    pub(crate) fn computers_changed(&self) {
        self.relay.check();
        self.access_changed();
    }
    /// Something on the page Access is different now, of which no operation tells.
    pub(crate) fn access_changed(&self) {
        self.computers.send_modify(|n| *n += 1);
    }
}

pub(crate) async fn computers(
    app: &App,
    tx: &mut Tx<'_>,
    asker: &Asker,
) -> Result<Computers, ErrorCode> {
    let own = (!asker.human).then_some(asker.who.connection);
    let online = |key: &Key| app.relay.online(key);
    let relay = address(app);
    machines::list(tx, asker.who.workspace, asker.person, own, relay, online).await
}
async fn list(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (caller, _) = signed(&app, request).await?;
    let who = caller.principal;
    let mut tx = app.scoped(who.workspace, who.actor).await?;
    let asker = Asker::of(&mut tx, who, caller.human).await?;
    answer(&computers(&app, &mut tx, &asker).await?)
}

/// What a computer says about itself.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Itself {
    pub key: Key,
    pub system: String,
    pub root: bool,
}
impl Itself {
    fn check(&self) -> Result<(), ErrorCode> {
        let plain = |c: char| c.is_ascii_graphic() || c == ' ';
        let system = (1..=40).contains(&self.system.len()) && self.system.chars().all(plain);
        system.then_some(()).ok_or(ErrorCode::InvalidInput)
    }
    /// One that nobody signed for yet. It takes the place of an earlier one of the same sign-in.
    pub(crate) async fn insert(
        &self,
        tx: &mut Tx<'_>,
        (workspace, person, connection): (Id, Id, Id),
    ) -> Result<Id, ErrorCode> {
        self.check()?;
        sqlx::query(END)
            .bind(workspace)
            .bind(connection)
            .execute(&mut **tx)
            .await
            .map_err(db)?;
        let id: Option<Id> = sqlx::query_scalar(
            "INSERT INTO machines(workspace_id,person_id,connection_id,key,system,root)
             VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT (key) DO NOTHING RETURNING id",
        )
        .bind(workspace)
        .bind(person)
        .bind(connection)
        .bind(&self.key.0[..])
        .bind(&self.system)
        .bind(self.root)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
        id.ok_or(ErrorCode::InvalidInput)
    }
}
/// Removes the computer of a sign-in. `end_connection` does the same for every sign-in that ends.
pub(crate) const END: &str =
    "UPDATE machines SET removed_at=clock_timestamp(),asked_at=clock_timestamp(),looked_at=NULL
    WHERE workspace_id=$1 AND connection_id=$2 AND removed_at IS NULL";

/// The word of a computer that another one belongs to them.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Word {
    name: String,
    at: i64,
    reaches: bool,
    signature: String,
}
impl Word {
    /// Whether `by` said this about the computer `it`. Every computer checks this again, because it
    /// does not have to believe this server.
    fn check(&self, person: Id, it: &Itself, by: &Key) -> Result<[u8; 64], ErrorCode> {
        let signature: [u8; 64] = unhex(&self.signature).ok_or(ErrorCode::InvalidInput)?;
        let text = Belongs {
            person,
            key: &it.key,
            name: &self.name,
            system: &it.system,
            reaches: self.reaches,
            at: self.at,
            by,
        }
        .text();
        let now = Utc::now().timestamp_millis();
        if !is_name(&self.name) || self.at.abs_diff(now) > 3_600_000 {
            return Err(ErrorCode::InvalidInput);
        }
        UnparsedPublicKey::new(&ED25519, &by.0)
            .verify(&text, &signature)
            .map_err(|_| ErrorCode::Forbidden)?;
        Ok(signature)
    }
    async fn save(
        &self,
        tx: &mut Tx<'_>,
        workspace: Id,
        id: Id,
        by: &Key,
        signature: &[u8],
    ) -> Result<(), Problem> {
        let saved = sqlx::query(
            "UPDATE machines m SET name=$3,signed_by=$4,signed_ms=$5,signature=$6,reaches=$7
             WHERE m.workspace_id=$1 AND m.id=$2 AND m.name IS NULL AND NOT EXISTS(SELECT FROM machines o
               WHERE o.workspace_id=$1 AND o.person_id=m.person_id AND o.name=$3 AND o.removed_at IS NULL)",
        )
        .bind(workspace)
        .bind(id)
        .bind(&self.name)
        .bind(&by.0[..])
        .bind(self.at)
        .bind(signature)
        .bind(self.reaches)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        if saved.rows_affected() != 1 {
            let why = format!("Another computer is called {} already.", self.name);
            return Err(Problem::new(ErrorCode::InvalidTransition, why));
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct First {
    computer: Itself,
    word: Word,
}
/// The first computer of a person signs for itself.
async fn first(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (caller, body) = changes(&app, request).await?;
    let First { computer, word } = input(&body)?;
    let who = caller.principal;
    let mut tx = app.scoped(who.workspace, who.actor).await?;
    let asker = Asker::of(&mut tx, who, caller.human).await?;
    oauth::lock_workspace(&mut tx, who.workspace).await?;
    let known = computers(&app, &mut tx, &asker).await?;
    if caller.human {
        return Err(ErrorCode::Forbidden.into());
    }
    let live = known.computers.iter().filter(|c| !c.removed);
    let names: Vec<&str> = live.map(|c| &*c.name).take(3).collect();
    // Two that both begin would never know each other.
    if !names.is_empty() {
        let why = format!(
            "This computer is not one of yours yet. Run zack computer add on {}. If you no longer have them, remove them in the app or at {}/access. Then this one can be the first, and every other one needs a new line.",
            names.join(" or "),
            app.core.public_origin
        );
        return Err(Problem::new(ErrorCode::InvalidTransition, why));
    }
    let signature = word.check(asker.person, &computer, &computer.key)?;
    let own = (who.workspace, asker.person, who.connection);
    let id = computer.insert(&mut tx, own).await?;
    word.save(&mut tx, who.workspace, id, &computer.key, &signature)
        .await?;
    done(
        &app,
        tx,
        &asker,
        "computer.add",
        &[("connection", who.connection)],
    )
    .await?;
    answer(&serde_json::json!({ "id": id }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewLine {
    code: String,
}
/// The caller made the code and a key. It keeps the key to itself.
async fn line(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (caller, body) = changes(&app, request).await?;
    let new: NewLine = input(&body)?;
    if !is_code(&new.code) {
        return Err(ErrorCode::InvalidInput.into());
    }
    let who = caller.principal;
    let hour = std::time::Duration::from_secs(3600);
    app.limiter
        .hit(format!("line/{}", who.connection), 60, hour)?;
    let mut tx = app.scoped(who.workspace, who.actor).await?;
    let asker = Asker::of(&mut tx, who, caller.human).await?;
    oauth::lock_workspace(&mut tx, who.workspace).await?;
    auth::purge(&mut tx, who.workspace).await?;
    let ended = abandoned(&mut tx, who.workspace).await?;
    let me = computers(&app, &mut tx, &asker).await?.me;
    let me = me.ok_or(ErrorCode::InvalidTransition)?;
    sqlx::query(
        "INSERT INTO auth_challenges(workspace_id,actor_id,kind,purpose,lookup_digest,state,expires_at)
         VALUES($1,$2,'computer',$3,$4,'authorized',now()+make_interval(mins=>$5))",
    )
    .bind(who.workspace)
    .bind(who.actor)
    // The computer it was made on. It has the key and signs.
    .bind(me.to_string())
    .bind(sha256(new.code.as_bytes()).as_slice())
    .bind(LINE_MINUTES as i32)
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    tx.commit().await.map_err(db)?;
    ended.into_iter().for_each(|id| app.forget(id));
    answer(&serde_json::json!({ "minutes": LINE_MINUTES }))
}
/// Whether a code still adds a computer. The page of the code asks this and uses nothing up.
pub(crate) async fn is_open(app: &App, code: &str) -> Result<bool, ErrorCode> {
    if !is_code(code) {
        return Ok(false);
    }
    let mut tx = app.at_home().await?;
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM auth_challenges WHERE lookup_digest=$1 AND kind='computer'
           AND state='authorized' AND expires_at>now())",
    )
    .bind(sha256(code.as_bytes()).as_slice())
    .fetch_one(&mut *tx)
    .await
    .map_err(db)
}
/// Ends the sign-ins of those that nobody signed for in time.
async fn abandoned(tx: &mut Tx<'_>, workspace: Id) -> Result<Vec<Id>, ErrorCode> {
    let left: Vec<(Id, Option<Id>, bool)> = sqlx::query_as(
        "SELECT c.id,f.id,c.scopes='{}' FROM machines m
         JOIN connections c ON c.workspace_id=m.workspace_id AND c.id=m.connection_id
         LEFT JOIN token_families f ON f.workspace_id=c.workspace_id AND f.connection_id=c.id
         WHERE m.workspace_id=$1 AND m.name IS NULL AND m.removed_at IS NULL
           AND m.created_at<now()-make_interval(mins=>$2)",
    )
    .bind(workspace)
    .bind(LINE_MINUTES as i32)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let mut ended = vec![];
    for (connection, family, new) in left {
        if new {
            ended.push(connection);
            let family = family.unwrap_or_default();
            oauth::end_connection(tx, workspace, family, connection).await?;
        } else {
            // It was signed in before, and still is.
            let end = sqlx::query(END).bind(workspace).bind(connection);
            end.execute(&mut **tx).await.map_err(db)?;
        }
    }
    Ok(ended)
}

/// What a line that was just used up leads to.
pub(crate) struct Used {
    /// The agent that made the line, and its person.
    pub actor: Id,
    pub person: Id,
    /// The key of the computer that signs.
    pub by: Key,
}
/// Uses a code. It works once, whatever happens then. The caller holds the lock of the workspace.
pub(crate) async fn use_line(
    tx: &mut Tx<'_>,
    workspace: Id,
    code: &str,
) -> Result<Used, ErrorCode> {
    let row = sqlx::query(
        "UPDATE auth_challenges c SET state='consumed',consumed_at=now() FROM actors a
         WHERE c.workspace_id=$1 AND c.lookup_digest=$2 AND c.kind='computer' AND c.state='authorized'
           AND c.expires_at>clock_timestamp() AND a.workspace_id=c.workspace_id AND a.id=c.actor_id
         RETURNING c.purpose,a.id,a.owner_id",
    )
    .bind(workspace)
    .bind(sha256(code.as_bytes()).as_slice())
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .ok_or(ErrorCode::Expired)?;
    let computer: Id = row
        .get::<&str, _>("purpose")
        .parse()
        .map_err(|_| ErrorCode::Unavailable)?;
    let person: Id = row
        .get::<Option<Id>, _>("owner_id")
        .ok_or(ErrorCode::Forbidden)?;
    let key: Option<Vec<u8>> = sqlx::query_scalar(
        "SELECT key FROM machines WHERE workspace_id=$1 AND id=$2 AND removed_at IS NULL",
    )
    .bind(workspace)
    .bind(computer)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let key: Key = key
        .and_then(|key| Some(Key(key.try_into().ok()?)))
        .ok_or(ErrorCode::Expired)?;
    // The computer that made the line may have lost its sign-in since.
    if !machines::rooms(tx, workspace, &[key])
        .await?
        .contains_key(&key)
    {
        return Err(ErrorCode::Expired);
    }
    Ok(Used {
        actor: row.get("id"),
        person,
        by: key,
    })
}
/// What the new computer needs to find the one that signs for it.
#[derive(Serialize)]
pub(crate) struct Entered {
    pub id: Id,
    pub by: Key,
    pub person: Id,
    pub relay: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Join {
    code: String,
    computer: Itself,
}
/// A computer that is signed in already uses the code of a line. A new one does it with the grant in
/// `oauth.rs`, which signs it in.
async fn join(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (caller, body) = changes(&app, request).await?;
    let Join { code, computer } = input(&body)?;
    let who = caller.principal;
    let mut tx = app.scoped(who.workspace, who.actor).await?;
    let asker = Asker::of(&mut tx, who, caller.human).await?;
    oauth::lock_workspace(&mut tx, who.workspace).await?;
    let used = use_line(&mut tx, who.workspace, &code).await?;
    if used.person != asker.person || asker.human {
        let why = "This computer is signed in for somebody else. Run zack disconnect there first.";
        return Err(Problem::new(ErrorCode::Forbidden, why));
    }
    let own = (who.workspace, asker.person, who.connection);
    let id = computer.insert(&mut tx, own).await?;
    tx.commit().await.map_err(db)?;
    app.computers_changed();
    answer(&Entered {
        id,
        by: used.by,
        person: used.person,
        relay: address(&app),
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sign {
    id: Id,
    word: Word,
}
/// A computer says that the new one belongs to them. Only now the new one has any rights.
async fn sign(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (caller, body) = changes(&app, request).await?;
    let Sign { id, word } = input(&body)?;
    let who = caller.principal;
    let mut tx = app.scoped(who.workspace, who.actor).await?;
    let asker = Asker::of(&mut tx, who, caller.human).await?;
    oauth::lock_workspace(&mut tx, who.workspace).await?;
    let known = computers(&app, &mut tx, &asker).await?;
    let me = known.computers.iter().find(|c| Some(c.id) == known.me);
    let me = me.ok_or(ErrorCode::Forbidden)?;
    let row = sqlx::query(
        "SELECT key,system,root,connection_id FROM machines
         WHERE workspace_id=$1 AND id=$2 AND person_id=$3 AND name IS NULL AND removed_at IS NULL
           AND created_at>now()-make_interval(mins=>$4)",
    )
    .bind(who.workspace)
    .bind(id)
    .bind(asker.person)
    .bind(LINE_MINUTES as i32)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?
    .ok_or(ErrorCode::NotFound)?;
    let key: Vec<u8> = row.get("key");
    let computer = Itself {
        key: Key(key.try_into().map_err(|_| ErrorCode::Unavailable)?),
        system: row.get("system"),
        root: row.get("root"),
    };
    let signature = word.check(asker.person, &computer, &me.key)?;
    word.save(&mut tx, who.workspace, id, &me.key, &signature)
        .await?;
    let connection: Id = row.get("connection_id");
    // A new sign-in gets the rights of the one that let it in. One from before keeps its own.
    sqlx::query(
        "UPDATE connections c SET scopes=o.scopes FROM connections o
         WHERE c.workspace_id=$1 AND c.id=$2 AND c.scopes='{}' AND o.workspace_id=$1 AND o.id=$3",
    )
    .bind(who.workspace)
    .bind(connection)
    .bind(who.connection)
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    let subjects = [("connection", connection), ("actor", who.actor)];
    done(&app, tx, &asker, "computer.add", &subjects).await?;
    answer(&serde_json::json!({}))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct One {
    id: Id,
}
/// Asks a computer to let nobody in any more. Everybody may do this for their own, their agents as
/// well. Only somebody at that computer can open it again.
async fn close(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (caller, body) = changes(&app, request).await?;
    let One { id } = input(&body)?;
    let who = caller.principal;
    let mut tx = app.scoped(who.workspace, who.actor).await?;
    let asker = Asker::of(&mut tx, who, caller.human).await?;
    drop(tx);
    ask_to_close(&app, &asker, id).await?;
    answer(&serde_json::json!({}))
}
/// Asks a computer to let no agents in any more. Only a person at that computer lets them in again.
async fn agents(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (caller, body) = changes(&app, request).await?;
    let One { id } = input(&body)?;
    let who = caller.principal;
    let mut tx = app.scoped(who.workspace, who.actor).await?;
    let asker = Asker::of(&mut tx, who, caller.human).await?;
    drop(tx);
    ask_agents_out(&app, &asker, id).await?;
    answer(&serde_json::json!({}))
}
pub(crate) async fn ask_agents_out(app: &App, asker: &Asker, id: Id) -> Result<(), ErrorCode> {
    let who = asker.who;
    let mut tx = app.scoped(who.workspace, who.actor).await?;
    oauth::lock_workspace(&mut tx, who.workspace).await?;
    let connection: Option<Id> = sqlx::query_scalar(
        "UPDATE machines SET agents_asked_at=clock_timestamp()
         WHERE workspace_id=$1 AND id=$2 AND person_id=$3 AND name IS NOT NULL AND removed_at IS NULL
         RETURNING connection_id",
    )
    .bind(who.workspace)
    .bind(id)
    .bind(asker.person)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?;
    let connection = connection.ok_or(ErrorCode::NotFound)?;
    let subjects = [("connection", connection)];
    done(app, tx, asker, "computer.agents", &subjects).await
}
pub(crate) async fn ask_to_close(app: &App, asker: &Asker, id: Id) -> Result<(), ErrorCode> {
    let who = asker.who;
    let mut tx = app.scoped(who.workspace, who.actor).await?;
    oauth::lock_workspace(&mut tx, who.workspace).await?;
    let connection: Option<Id> = sqlx::query_scalar(
        "UPDATE machines SET asked_at=clock_timestamp(),looked_at=NULL
         WHERE workspace_id=$1 AND id=$2 AND person_id=$3 AND name IS NOT NULL AND removed_at IS NULL
         RETURNING connection_id",
    )
    .bind(who.workspace)
    .bind(id)
    .bind(asker.person)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?;
    let connection = connection.ok_or(ErrorCode::NotFound)?;
    done(
        app,
        tx,
        asker,
        "computer.close",
        &[("connection", connection)],
    )
    .await
}
/// What a computer says about itself: nobody comes in any more, or somebody there opened it again.
async fn said(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (caller, body) = changes(&app, request).await?;
    let Said {
        closed,
        asked,
        agents_allowed,
        agents_asked,
    } = input(&body)?;
    let who = caller.principal;
    let mut tx = app.scoped(who.workspace, who.actor).await?;
    // A word to stop that it has not heard yet stays.
    sqlx::query(
        "UPDATE machines SET closed=$3,looked_at=CASE WHEN $3 THEN clock_timestamp() END,
            asked_at=CASE WHEN $3 THEN asked_at END,agents_allowed=$5,agents_asked_at=NULL
         WHERE workspace_id=$1 AND connection_id=$2 AND removed_at IS NULL
           AND coalesce((extract(epoch FROM asked_at)*1000000)::bigint,0)=$4
           AND coalesce((extract(epoch FROM agents_asked_at)*1000000)::bigint,0)=$6",
    )
    .bind(who.workspace)
    .bind(who.connection)
    .bind(closed)
    .bind(asked)
    .bind(agents_allowed)
    .bind(agents_asked)
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    tx.commit().await.map_err(db)?;
    app.computers_changed();
    answer(&serde_json::json!({}))
}
/// How many lines of the history one computer keeps.
const LOG: usize = 50;
/// The history with what is new in `now`. What came between two reports is not in it, except for how it ended.
fn logged(mut log: Vec<Did>, before: &Screen, now: &Screen, at: Time) -> Vec<Did> {
    let state = |screen: &Screen| screen.turn.as_ref().map(|turn| (turn.id, turn.state));
    if let Some(last) = now.last.as_ref().filter(|_| now.last != before.last) {
        log.push(Did {
            at,
            from: last.from.clone(),
            agent: last.agent.clone(),
            what: What::Ended(last.how),
        });
    }
    if let Some(turn) = now.turn.as_ref().filter(|_| state(before) != state(now)) {
        log.push(Did {
            at,
            from: turn.from.clone(),
            agent: turn.agent.clone(),
            what: What::Now(turn.state),
        });
    }
    let old = log.len().saturating_sub(LOG);
    log.split_off(old)
}
/// What a computer says about its own screen. Nobody else can say that an agent may do more there.
async fn screen(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (caller, body) = changes(&app, request).await?;
    let mut now: Screen = input(&body)?;
    if let Some(turn) = &mut now.turn {
        turn.stopping = false;
        if !turn.is_sound(Utc::now()) {
            return Err(ErrorCode::InvalidInput.into());
        }
    }
    if now.last.as_ref().is_some_and(|last| !last.is_sound()) {
        return Err(ErrorCode::InvalidInput.into());
    }
    let who = caller.principal;
    let mut tx = app.scoped(who.workspace, who.actor).await?;
    let asker = Asker::of(&mut tx, who, caller.human).await?;
    type Kept = Option<sqlx::types::Json<serde_json::Value>>;
    let before: Option<(Kept, Kept)> = sqlx::query_as(
        "SELECT screen,screen_log FROM machines
         WHERE workspace_id=$1 AND connection_id=$2 AND name IS NOT NULL AND removed_at IS NULL FOR UPDATE",
    )
    .bind(who.workspace)
    .bind(who.connection)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?;
    let (before, log) = before.ok_or(ErrorCode::Forbidden)?;
    let before: Screen = before
        .and_then(|before| serde_json::from_value(before.0).ok())
        .unwrap_or_default();
    let log: Vec<Did> = log
        .and_then(|log| serde_json::from_value(log.0).ok())
        .unwrap_or_default();
    if let Some(turn) = &mut now.turn {
        let same = before.turn.as_ref().filter(|old| old.id == turn.id);
        turn.since = same.map_or(Some(Utc::now()), |old| old.since);
        turn.stop_at = same.and_then(|old| old.stop_at);
    }
    let log = logged(log, &before, &now, Utc::now());
    // A word to stop stays until that turn is over.
    sqlx::query(
        "UPDATE machines SET screen=$3,screen_log=$5,screen_stop=CASE WHEN screen_stop=$4 THEN screen_stop END
         WHERE workspace_id=$1 AND connection_id=$2 AND removed_at IS NULL",
    )
    .bind(who.workspace)
    .bind(who.connection)
    .bind(sqlx::types::Json(&now))
    .bind(now.turn.as_ref().map(|turn| turn.id))
    .bind(sqlx::types::Json(&log))
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    // Who and when, never what for or what was on the screen.
    let held = |screen: &Screen| {
        let turn = screen.turn.as_ref();
        turn.map(|turn| (turn.id, turn.state))
            .filter(|(_, state)| *state != TurnState::Asks)
    };
    let op = match (held(&before), held(&now)) {
        (old, new) if old == new => {
            tx.commit().await.map_err(db)?;
            app.computers_changed();
            return answer(&serde_json::json!({}));
        }
        (_, Some((_, TurnState::Acts))) => "screen.act",
        (_, Some(_)) => "screen.look",
        (_, None) => "screen.end",
    };
    done(&app, tx, &asker, op, &[("connection", who.connection)]).await?;
    answer(&serde_json::json!({}))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OneTurn {
    id: Id,
    turn: Id,
}
/// Asks a computer to end what an agent does or wants at its screen. This only takes away, so everybody may do it for
/// their own.
async fn stop_screen(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (caller, body) = changes(&app, request).await?;
    let OneTurn { id, turn } = input(&body)?;
    let who = caller.principal;
    let mut tx = app.scoped(who.workspace, who.actor).await?;
    let asker = Asker::of(&mut tx, who, caller.human).await?;
    drop(tx);
    end_turn(&app, &asker, id, turn).await?;
    answer(&serde_json::json!({}))
}
pub(crate) async fn end_turn(app: &App, asker: &Asker, id: Id, turn: Id) -> Result<(), ErrorCode> {
    let who = asker.who;
    let mut tx = app.scoped(who.workspace, who.actor).await?;
    let connection: Option<Id> = sqlx::query_scalar(
        "UPDATE machines SET screen_stop=$4,
           screen=jsonb_set(screen,'{turn,stop_at}',coalesce(screen->'turn'->'stop_at',to_jsonb(now())))
         WHERE workspace_id=$1 AND id=$2 AND person_id=$3 AND removed_at IS NULL AND screen->'turn'->>'id'=$4::text
         RETURNING connection_id",
    )
    .bind(who.workspace)
    .bind(id)
    .bind(asker.person)
    .bind(turn)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?;
    let connection = connection.ok_or(ErrorCode::NotFound)?;
    let subjects = [("connection", connection)];
    done(app, tx, asker, "screen.stop", &subjects).await
}
async fn remove(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (caller, body) = changes(&app, request).await?;
    let One { id } = input(&body)?;
    let who = caller.principal;
    let mut tx = app.scoped(who.workspace, who.actor).await?;
    let asker = Asker::of(&mut tx, who, caller.human).await?;
    drop(tx);
    take_out(&app, &asker, id, false).await?;
    answer(&serde_json::json!({}))
}
/// Ends the sign-in of a computer too, because whoever has it in their hands has that as well.
/// With `beside`, everything else of this person that is signed in there ends in the same step.
pub(crate) async fn take_out(
    app: &App,
    asker: &Asker,
    id: Id,
    beside: bool,
) -> Result<(), ErrorCode> {
    let who = asker.who;
    let mut tx = app.scoped(who.workspace, who.actor).await?;
    oauth::lock_workspace(&mut tx, who.workspace).await?;
    let found: Option<(Id, Option<Id>)> = sqlx::query_as(
        "SELECT m.connection_id,f.id FROM machines m
         LEFT JOIN token_families f ON f.workspace_id=m.workspace_id AND f.connection_id=m.connection_id
         WHERE m.workspace_id=$1 AND m.id=$2 AND m.person_id=$3 AND m.removed_at IS NULL",
    )
    .bind(who.workspace)
    .bind(id)
    .bind(asker.person)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?;
    let (connection, family) = found.ok_or(ErrorCode::NotFound)?;
    let mut ends = vec![(connection, family.unwrap_or_default())];
    if beside {
        let all = self::beside(&mut tx, asker).await?;
        let here = all.into_iter().filter(|one| one.computer == id);
        ends.extend(here.map(|one| (one.connection, one.family)));
    }
    let mut subjects = vec![];
    for (connection, family) in &ends {
        subjects.push(("connection", *connection));
        let leases = oauth::end_connection(&mut tx, who.workspace, *family, *connection).await?;
        subjects.extend(leases);
    }
    done(app, tx, asker, "computer.remove", &subjects).await?;
    ends.iter().for_each(|(id, _)| app.forget(*id));
    Ok(())
}
/// Something else of this person that is signed in on one of their computers: an agent, or the app.
pub(crate) struct Beside {
    pub computer: Id,
    pub connection: Id,
    family: Id,
    pub name: String,
    /// The person's own sign-in, which has their name.
    pub own: bool,
}
/// A computer says its name when something signs in there. Another computer in the list with the same
/// name is never one of them, and neither is whoever asks.
pub(crate) async fn beside(tx: &mut Tx<'_>, asker: &Asker) -> Result<Vec<Beside>, ErrorCode> {
    let rows: Vec<(Id, Id, Id, String, bool)> = sqlx::query_as(&format!(
        "SELECT m.id AS computer,c.id AS connection,f.id AS family,a.name,a.id=$2 AS own
         FROM machines m JOIN connections there ON there.workspace_id=m.workspace_id AND there.id=m.connection_id
         JOIN connections c ON c.workspace_id=m.workspace_id AND c.host=there.host AND c.id NOT IN (there.id,$3)
         JOIN token_families f ON f.workspace_id=c.workspace_id AND f.connection_id=c.id
         JOIN actors a ON a.workspace_id=c.workspace_id AND a.id=c.actor_id AND $2 IN (a.id,a.owner_id)
         WHERE m.workspace_id=$1 AND m.person_id=$2 AND m.removed_at IS NULL AND {}
           AND NOT EXISTS(SELECT FROM machines other WHERE other.workspace_id=c.workspace_id
             AND other.connection_id=c.id AND other.removed_at IS NULL)
         ORDER BY own,a.name,c.id",
        zack_core::auth::signed_in_sql("c")
    ))
    .bind(asker.who.workspace)
    .bind(asker.person)
    .bind(asker.who.connection)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let one = |(computer, connection, family, name, own)| Beside {
        computer,
        connection,
        family,
        name,
        own,
    };
    Ok(rows.into_iter().map(one).collect())
}

/// The grant that signs a new computer in with the code of a line.
pub(crate) const GRANT: &str = "urn:zack:oauth:grant-type:computer";
pub(crate) fn spent() -> Refusal {
    Refusal::expired(
        "This line was used already or is too old. Make a new one with zack computer add.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use zack_proto::screen::{Ended, Past, Turn};

    #[test]
    fn the_history_has_who_and_when_and_never_what_for() {
        let at = Utc::now();
        let id = Id::new_v4();
        let on = |state: Option<TurnState>, last: Option<Ended>| Screen {
            on: true,
            turn: state.map(|state| Turn {
                id,
                from: "a".into(),
                agent: "Codex".into(),
                job: "Read the secret letter".into(),
                state,
                until: at,
                stopping: false,
                since: None,
                stop_at: None,
            }),
            last: last.map(|how| Past {
                id,
                from: "a".into(),
                agent: "Codex".into(),
                how,
            }),
        };
        let steps = [
            on(None, None),
            on(Some(TurnState::Asks), None),
            on(Some(TurnState::Asks), None),
            on(Some(TurnState::Acts), None),
            on(None, Some(Ended::Stopped)),
            on(None, Some(Ended::Stopped)),
        ];
        let mut log = vec![];
        for two in steps.windows(2) {
            log = logged(log, &two[0], &two[1], at);
        }
        let what: Vec<What> = log.iter().map(|did| did.what).collect();
        let now = What::Now;
        assert_eq!(
            what,
            [
                now(TurnState::Asks),
                now(TurnState::Acts),
                What::Ended(Ended::Stopped)
            ]
        );
        assert!(!serde_json::to_string(&log).unwrap().contains("letter"));
        for _ in 0..LOG {
            log = logged(log, &steps[0], &steps[1], at);
        }
        assert_eq!(log.len(), LOG);
    }
}
