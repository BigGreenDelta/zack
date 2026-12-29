//! What the listener on a computer asks before it starts work, and how it says that it stops.
//!
//! These are routes and no operations, so they are in no catalog and no agent tool. The first only
//! reads. The second can only switch the calling computer off, and the third only carries out what a
//! person decided about an issue that this computer has. On is a page for people.
use crate::{App, AppRef, Problem, auth, db, json, oauth, read};
use axum::{
    Router,
    extract::{Query, Request, State},
    http::request::Parts,
    response::Response,
    routing,
};
use serde::Deserialize;
use std::sync::Arc;
use zack_core::{access::Viewer, runner};
use zack_proto::{
    ErrorCode, Id,
    runner::{Account, Arrived, Left, Said},
};

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/api/v1/runner", routing::get(work))
        .route("/api/v1/runner/stop", routing::post(stop))
        .route("/api/v1/runner/left", routing::post(left))
        .route("/api/v1/runner/arrived", routing::post(arrived))
        .route("/api/v1/runner/account", routing::post(account))
        .route("/api/v1/runner/talk", routing::post(talk))
        .route("/api/v1/runner/places", routing::get(places))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Known {
    /// The issue the computer works on.
    issue: Option<Id>,
    /// All that its sessions took on, with commas between.
    held: Option<String>,
}

/// The installation of an agent that signed this very request. A copied token is not enough.
async fn signed(app: &App, parts: &Parts, body: &[u8]) -> Result<auth::Caller, ErrorCode> {
    let caller = auth::authenticate(app, parts, body).await?;
    let signed = caller.via == auth::Via::Bearer && caller.principal.private;
    if caller.human || !signed {
        return Err(ErrorCode::Forbidden);
    }
    Ok(caller)
}
/// One that only asks.
pub(crate) async fn installation(
    app: &App,
    parts: &Parts,
    body: &[u8],
) -> Result<zack_core::Principal, ErrorCode> {
    let caller = signed(app, parts, body).await?;
    let reads = caller.reads().then_some(caller.principal);
    reads.ok_or(ErrorCode::Forbidden)
}
/// One that takes work or changes something.
pub(crate) async fn working(
    app: &App,
    parts: &Parts,
    body: &[u8],
) -> Result<auth::Caller, ErrorCode> {
    let caller = signed(app, parts, body).await?;
    let works = caller.reads() && caller.writes();
    works.then_some(caller).ok_or(ErrorCode::Forbidden)
}
pub(crate) async fn acting(
    app: &App,
    parts: &Parts,
    body: &[u8],
) -> Result<zack_core::Principal, ErrorCode> {
    Ok(working(app, parts, body).await?.principal)
}

async fn work(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (parts, body) = read(request).await?;
    let who = installation(&app, &parts, &body).await?;
    let Query(known) = Query::<Known>::try_from_uri(&parts.uri)
        .map_err(|_| Problem::new(ErrorCode::InvalidInput, "Use issue with an id."))?;
    let held = known.held.as_deref().map(|held| {
        let held = held.split(',').filter_map(|id| id.parse().ok());
        held.take(100).collect::<Vec<Id>>()
    });
    let mut tx = app.scoped(who.workspace, who.actor).await?;
    let viewer = Viewer::load(&mut tx, who).await?;
    let work = runner::work(&mut tx, &viewer, known.issue, held.as_deref()).await?;
    // Before a person picks, the app says so if this one is too old to go on with the work of others.
    sqlx::query(
        "UPDATE connections SET hands_over=$3 WHERE workspace_id=$1 AND id=$2 AND hands_over<>$3",
    )
    .bind(who.workspace)
    .bind(who.connection)
    .bind(held.is_some())
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    tx.commit().await.map_err(db)?;
    let body = serde_json::to_vec(&work).map_err(|_| ErrorCode::Unavailable)?;
    Ok(json(200, body))
}

async fn left(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (parts, body) = read(request).await?;
    let who = acting(&app, &parts, &body).await?;
    let input: Left = serde_json::from_slice(&body).map_err(|_| ErrorCode::InvalidInput)?;
    app.core.leave(who, input).await?;
    Ok(json(200, "{}"))
}

async fn arrived(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (parts, body) = read(request).await?;
    let who = acting(&app, &parts, &body).await?;
    let input: Arrived = serde_json::from_slice(&body).map_err(|_| ErrorCode::InvalidInput)?;
    app.core.arrive(who, input).await?;
    Ok(json(200, "{}"))
}

/// How the account of its agent is. What stopped with it goes on elsewhere only by a person's word.
async fn account(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (parts, body) = read(request).await?;
    let who = acting(&app, &parts, &body).await?;
    let input: Account = serde_json::from_slice(&body).map_err(|_| ErrorCode::InvalidInput)?;
    let paused = app.core.account(who, input).await?;
    let body = serde_json::to_vec(&paused).map_err(|_| ErrorCode::Unavailable)?;
    Ok(json(200, body))
}
async fn talk(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (parts, body) = read(request).await?;
    let who = acting(&app, &parts, &body).await?;
    let input: Said = serde_json::from_slice(&body).map_err(|_| ErrorCode::InvalidInput)?;
    app.core.talk(who, input).await?;
    Ok(json(200, "{}"))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct For {
    issue: Option<Id>,
    /// Of an issue that is not there yet.
    project: Option<Id>,
}
/// Where the agents are, for the choice of who works on it.
async fn places(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (parts, body) = read(request).await?;
    let caller = auth::authenticate(&app, &parts, &body).await?;
    if !caller.reads() {
        return Err(ErrorCode::Forbidden.into());
    }
    let who = caller.principal;
    let Query(what) = Query::<For>::try_from_uri(&parts.uri)
        .map_err(|_| Problem::new(ErrorCode::InvalidInput, "Use issue or project with an id."))?;
    let mut tx = app.scoped(who.workspace, who.actor).await?;
    let viewer = Viewer::load(&mut tx, who).await?;
    let places = runner::places(&mut tx, &viewer, what.issue, what.project).await?;
    let body = serde_json::to_vec(&places).map_err(|_| ErrorCode::Unavailable)?;
    Ok(json(200, body))
}

async fn stop(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (parts, body) = read(request).await?;
    let who = acting(&app, &parts, &body).await?;
    let (workspace, actor, connection) = (who.workspace, who.actor, who.connection);
    let mut tx = app.scoped(workspace, actor).await?;
    // Workspace first, the lock order every write uses.
    sqlx::query("SELECT id FROM workspaces WHERE id=$1 FOR UPDATE")
        .bind(workspace)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    let changed = sqlx::query(
        "UPDATE connections SET starts_work=false WHERE workspace_id=$1 AND id=$2 AND starts_work",
    )
    .bind(workspace)
    .bind(connection)
    .execute(&mut *tx)
    .await
    .map_err(db)?
    .rows_affected();
    if changed > 0 {
        let (by, on) = (Some(connection), [("connection", connection)]);
        let hint = oauth::record(&mut tx, workspace, actor, by, "runner.off", &on).await?;
        tx.commit().await.map_err(db)?;
        app.core.publish_hint(hint);
    }
    Ok(json(200, "{\"on\":false}"))
}
