//! Services that Zack calls for agents, over MCP. A person signs in once in the browser and says who
//! may use it. The sign-in stays here: no answer, log or error ever has it.
//!
//! A call goes like this: [`services::usable`] says whether the tool is open to the caller, the call
//! is noted, and only then it leaves.
pub(crate) mod account;
pub(crate) mod catalog;
mod client;
pub(crate) mod setup;

use crate::{
    App,
    auth::Caller,
    calls::refuse,
    db,
    outside::{self, Outside, Seat, Seats},
    problem,
};
use chrono::{TimeDelta, Utc};
use serde_json::{Map, Value};
use sqlx::Row;
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::time::{Instant, timeout_at};
use zack_core::{
    Principal, Tx, rights,
    services::{self, No, Usable},
};
use zack_proto::{ApiError, ErrorCode, Id, Time, ToolCallInput, ToolCallOutput, operation};
use zeroize::Zeroizing;

/// Agents on MCP wait for the whole answer.
const LONGEST: Duration = Duration::from_secs(60);
/// A list of tools that is older is read again before the next call.
const STALE: TimeDelta = TimeDelta::hours(1);

/// A service that Zack knows how to connect.
pub(crate) struct Known {
    pub slug: &'static str,
    pub name: &'static str,
    pub about: &'static str,
    pub url: &'static str,
    /// What a sign-in asks for. `None` needs no account.
    pub scopes: Option<&'static [&'static str]>,
}
pub(crate) const KNOWN: [Known; 2] = [
    Known {
        slug: "railway",
        name: "Railway",
        about: "Projects, deployments and logs",
        url: "https://mcp.railway.com",
        scopes: Some(&["workspace:member", "offline_access"]),
    },
    Known {
        slug: "context7",
        name: "Context7",
        about: "Current documentation of libraries",
        url: "https://mcp.context7.com/mcp",
        scopes: None,
    },
];
pub(crate) fn known(slug: &str) -> Option<&'static Known> {
    KNOWN.iter().find(|known| known.slug == slug)
}

pub(crate) struct Hub {
    /// Opens public addresses only.
    pub(crate) http: reqwest::Client,
    seats: Seats,
    /// One sign-in is renewed once, however many calls wait for it.
    renewing: std::sync::Mutex<HashMap<Id, Arc<tokio::sync::Mutex<()>>>>,
}
impl Hub {
    pub fn new(outside: Option<&Outside>) -> Self {
        let http = outside::builder(outside)
            // One call takes several requests. Nothing stays open for long after it.
            .pool_idle_timeout(Duration::from_secs(5))
            .read_timeout(LONGEST)
            .build()
            .expect("HTTP client");
        Self {
            http,
            seats: Seats::default(),
            renewing: std::sync::Mutex::default(),
        }
    }
    pub(crate) fn renewal(&self, account: Id) -> Arc<tokio::sync::Mutex<()>> {
        let mut all = crate::lock(&self.renewing);
        all.retain(|_, one| Arc::strong_count(one) > 1);
        all.entry(account).or_default().clone()
    }
}

/// Why a service could not be used. None of these has a word of the service in it, since that could
/// be the token.
pub(crate) enum Trouble {
    /// A person has to sign in there again.
    SignIn,
    /// It did not take this token.
    Rejected(Zeroizing<String>),
    /// It names an address that Zack does not open.
    Barred,
    /// It cannot be reached, or says something that is not MCP.
    Away,
    /// It was asked, and no whole answer came back.
    Unknown,
    TooLarge,
    Code(ErrorCode),
}
impl From<ErrorCode> for Trouble {
    fn from(code: ErrorCode) -> Self {
        Self::Code(code)
    }
}
impl Trouble {
    /// For the log, which gets nothing else about it.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::SignIn => "sign-in",
            Self::Rejected(_) => "rejected token",
            Self::Barred => "address not public",
            Self::Away => "not reachable",
            Self::Unknown => "no answer",
            Self::TooLarge => "too large",
            Self::Code(_) => "Zack itself",
        }
    }
    fn told(self, app: &App, server: &Server) -> ApiError {
        let Server { slug, name, .. } = server;
        let page = format!("{}/tools/{slug}", app.core.public_origin);
        match self {
            Self::SignIn | Self::Rejected(_) => refuse(
                ErrorCode::Forbidden,
                format!("{name} asks for a new sign-in."),
                format!("Send an owner or admin {page} with request.ask."),
            ),
            Self::Barred => refuse(
                ErrorCode::Forbidden,
                format!("{name} leads to an address that is not public. Nothing was sent."),
                format!("Tell an owner or admin: {page}"),
            ),
            Self::Away => refuse(
                ErrorCode::Unavailable,
                format!("{name} cannot be reached right now. The tool was not called."),
                "Try again later.",
            ),
            Self::Unknown => refuse(
                ErrorCode::Unavailable,
                format!("{name} did not answer. It may have acted on the call all the same."),
                "Look at the service first. To call it again, use a new idempotency key.",
            ),
            Self::TooLarge => refuse(
                ErrorCode::TooLarge,
                format!(
                    "The answer of {name} is over {} MiB.",
                    client::LARGEST >> 20
                ),
                "Ask for less of it, with a new idempotency key.",
            ),
            Self::Code(code) => problem(code, None),
        }
    }
}

/// A connected service.
#[derive(Clone)]
pub(crate) struct Server {
    pub id: Id,
    pub slug: String,
    pub name: String,
    pub url: String,
    /// Whether calls need the sign-in that everybody shares.
    pub account: bool,
    pub listed_at: Option<Time>,
}
pub(crate) async fn servers(tx: &mut Tx<'_>, workspace: Id) -> Result<Vec<Server>, ErrorCode> {
    let rows = sqlx::query(
        "SELECT id,slug,name,url,account<>'none' AS account,listed_at
         FROM hub_servers WHERE workspace_id=$1 ORDER BY slug",
    )
    .bind(workspace)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let server = |row: &sqlx::postgres::PgRow| Server {
        id: row.get("id"),
        slug: row.get("slug"),
        name: row.get("name"),
        url: row.get("url"),
        account: row.get("account"),
        listed_at: row.get("listed_at"),
    };
    Ok(rows.iter().map(server).collect())
}

fn closed(app: &App, tool: &str, no: &No) -> ApiError {
    let (code, message) = match no {
        No::Code(code) => return problem(*code, None),
        No::Nothing => (
            ErrorCode::NotFound,
            "No tool with this name is open to you.",
        ),
        _ => (ErrorCode::Forbidden, "You may not call this tool now."),
    };
    refuse(code, message, no.told(tool, &app.core.public_origin))
}
fn repeated(outcome: Option<&str>) -> ApiError {
    let first = match outcome {
        Some("answered") => "It worked.",
        Some(_) => "The service said that it failed.",
        None => "Its answer is not known.",
    };
    refuse(
        ErrorCode::Consumed,
        format!("This call was already made once. {first}"),
        "Look at the service first. To call it again, use a new idempotency key.",
    )
}

/// Everything about a call that does not change on the way.
struct Job {
    p: Principal,
    /// As the caller wrote it.
    name: String,
    arguments: Map<String, Value>,
    /// The card on which a person allowed it.
    approved: Option<Id>,
    key: String,
}
impl Job {
    /// Whether nobody allowed a call that has to be allowed.
    async fn unasked(&self, tx: &mut Tx<'_>, tool: &Usable) -> Result<bool, ErrorCode> {
        Ok(tool.asks
            && match self.approved {
                Some(id) => {
                    !services::approved(tx, self.p, id, &self.name, &self.arguments).await?
                }
                None => true,
            })
    }
}
/// Calls one tool. Everything in `input` is the caller's word.
pub(crate) async fn call(
    app: &Arc<App>,
    caller: &Caller,
    input: ToolCallInput,
    key: &str,
) -> Result<ToolCallOutput, ApiError> {
    let op = operation("tool.call").expect("registered operation");
    if !caller.permits(op) {
        return Err(problem(ErrorCode::Forbidden, None));
    }
    let until = Instant::now() + LONGEST;
    let p = caller.principal;
    let job = Job {
        p,
        name: input.name,
        arguments: input.arguments,
        approved: input.approved,
        // One yes is one call, whatever key the caller picks.
        key: match input.approved {
            Some(id) => format!("approved:{id}"),
            None => key.into(),
        },
    };
    let server = {
        let mut tx = app.scoped(p.workspace, p.actor).await?;
        let tool = services::usable(&mut tx, p.workspace, p.actor, &job.name).await;
        let tool = tool.map_err(|no| closed(app, &job.name, &no))?;
        // Said before the service is asked for anything, which may be away now.
        let made: Option<Option<String>> = sqlx::query_scalar(
            "SELECT outcome FROM hub_calls
             WHERE workspace_id=$1 AND connection_id=$2 AND idempotency_key=$3",
        )
        .bind(p.workspace)
        .bind(p.connection)
        .bind(&job.key)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db)?;
        if let Some(outcome) = made {
            return Err(repeated(outcome.as_deref()));
        }
        if job.unasked(&mut tx, &tool).await? {
            return Err(closed(app, &job.name, &No::Asks));
        }
        let all = servers(&mut tx, p.workspace).await?;
        let server = all.into_iter().find(|server| server.id == tool.server);
        server.ok_or(ErrorCode::Unavailable)?
    };
    let seat = timeout_at(until, app.hub.seats.wait(p.workspace, p.actor)).await;
    let seat = seat.map_err(|_| {
        refuse(
            ErrorCode::RateLimited,
            "Too many calls are running. This one was not made.",
            "Wait until one of them is done.",
        )
    })?;
    // In a task of its own: when the caller goes away, the outcome is still noted.
    let app = app.clone();
    tokio::spawn(async move { made(&app, job, server, until, seat).await })
        .await
        .map_err(|_| problem(ErrorCode::Unavailable, None))?
}

/// A call that is noted. From then on its idempotency key is used up.
struct Noted {
    id: Id,
    used: Id,
}
async fn made(
    app: &Arc<App>,
    job: Job,
    server: Server,
    until: Instant,
    _seat: Seat,
) -> Result<ToolCallOutput, ApiError> {
    let mut noted = None;
    let work = async {
        let mut rejected = None;
        loop {
            let again = rejected.is_some();
            match attempt(app, &job, &server, rejected.take(), &mut noted).await {
                Err(Stop::Trouble(Trouble::Rejected(token))) if !again => rejected = Some(token),
                other => return other,
            }
        }
    };
    let done = timeout_at(until, work).await;
    let done = done.unwrap_or(Err(Stop::Trouble(Trouble::Unknown)));
    let outcome = match &done {
        Ok(answer) if !answer.failed => Some("answered"),
        // It answered, only not with a result.
        Ok(_) | Err(Stop::Trouble(Trouble::SignIn | Trouble::Rejected(_))) => Some("failed"),
        Err(_) => None,
    };
    if let Some(noted) = &noted
        && finished(app, job.p, noted, outcome).await.is_err()
    {
        tracing::error!(id = %noted.id, outcome, "the outcome of a tool call was not recorded");
    }
    if let Err(Stop::Trouble(trouble)) = &done {
        tracing::warn!(
            service = server.slug,
            trouble = trouble.kind(),
            "a tool call failed"
        );
    }
    done.map_err(|stop| match stop {
        Stop::Told(error) => *error,
        // Without a note nothing was asked for yet.
        Stop::Trouble(Trouble::Unknown) if noted.is_none() => Trouble::Away.told(app, &server),
        Stop::Trouble(trouble) => trouble.told(app, &server),
    })
}
enum Stop {
    Trouble(Trouble),
    Told(Box<ApiError>),
}
impl<T: Into<Trouble>> From<T> for Stop {
    fn from(trouble: T) -> Self {
        Self::Trouble(trouble.into())
    }
}
async fn attempt(
    app: &Arc<App>,
    job: &Job,
    server: &Server,
    rejected: Option<Zeroizing<String>>,
    noted: &mut Option<Noted>,
) -> Result<ToolCallOutput, Stop> {
    let workspace = job.p.workspace;
    let link = client::connect(app, workspace, server, rejected.as_ref()).await?;
    if noted.is_none() {
        if server.listed_at.is_none_or(|at| at < Utc::now() - STALE) {
            let tools = link.tools().await?;
            catalog::store(app, workspace, server, tools).await?;
        }
        *noted = Some(note(app, job).await?);
    }
    let tool = job.name.split_once('/').map_or("", |(_, tool)| tool);
    let (failed, content) = link.call(tool, job.arguments.clone()).await?;
    Ok(ToolCallOutput {
        from: server.name.clone(),
        untrusted: true,
        failed,
        content,
    })
}
/// The last check and the note, together. A pass that ended while the call waited counts here.
async fn note(app: &App, job: &Job) -> Result<Noted, Stop> {
    let p = job.p;
    let told = |error| Stop::Told(Box::new(error));
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let tool = services::usable(&mut tx, p.workspace, p.actor, &job.name)
        .await
        .map_err(|no| told(closed(app, &job.name, &no)))?;
    // The service may have changed what it says about the tool a moment ago.
    if job.unasked(&mut tx, &tool).await? {
        return Err(told(closed(app, &job.name, &No::Asks)));
    }
    let Usable {
        server, name, pass, ..
    } = tool;
    let used = rights::use_pass(&mut tx, p.workspace, p.actor, pass.id, "call").await?;
    let id: Option<Id> = sqlx::query_scalar(
        "INSERT INTO hub_calls(workspace_id,actor_id,connection_id,use_id,server_id,tool,idempotency_key)
         VALUES($1,$2,$3,$4,$5,$6,$7)
         ON CONFLICT(workspace_id,connection_id,idempotency_key) DO NOTHING RETURNING id",
    )
    .bind(p.workspace)
    .bind(p.actor)
    .bind(p.connection)
    .bind(used)
    .bind(server)
    .bind(name)
    .bind(&job.key)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?;
    // Another one with this key was faster and is on its way.
    let id = id.ok_or_else(|| told(repeated(None)))?;
    tx.commit().await.map_err(db)?;
    Ok(Noted { id, used })
}
async fn finished(
    app: &App,
    p: Principal,
    noted: &Noted,
    outcome: Option<&str>,
) -> Result<(), ErrorCode> {
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    rights::used_pass(&mut tx, p.workspace, noted.used).await?;
    sqlx::query("UPDATE hub_calls SET outcome=$3 WHERE workspace_id=$1 AND id=$2")
        .bind(p.workspace)
        .bind(noted.id)
        .bind(outcome)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    tx.commit().await.map_err(db)
}

/// Reads the tools of a service that was just connected.
pub(crate) async fn list(app: &Arc<App>, workspace: Id, server: &Server) -> Result<(), Trouble> {
    let mut rejected = None;
    loop {
        let again = rejected.is_some();
        let read = async {
            let link = client::connect(app, workspace, server, rejected.take().as_ref()).await?;
            link.tools().await
        };
        match read.await {
            Ok(tools) => return Ok(catalog::store(app, workspace, server, tools).await?),
            Err(Trouble::Rejected(token)) if !again => rejected = Some(token),
            Err(Trouble::Rejected(_)) => return Err(Trouble::SignIn),
            Err(trouble) => return Err(trouble),
        }
    }
}
