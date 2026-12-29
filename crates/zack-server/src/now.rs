//! What the agents of a person do right now: their computers say it, that person reads it.
//!
//! Routes and no operations, like those of the runner. So no agent tool can write such a line, no
//! line is kept as a receipt, and nobody but the reader hears of it.
use crate::{App, AppRef, Problem, auth, db, is_json, json, not_json, read, runner::installation};
use axum::{
    Router,
    extract::{Request, State},
    response::Response,
    routing,
};
use serde::{Serialize, de::DeserializeOwned};
use std::sync::Arc;
use zack_core::{Tx, access::Viewer, now};
use zack_proto::{ErrorCode, now::Told};

pub fn routes() -> Router<Arc<App>> {
    Router::new().route("/api/v1/now", routing::get(shown).post(tell))
}

async fn shown(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (parts, body) = read(request).await?;
    let caller = auth::authenticate(&app, &parts, &body).await?;
    if !caller.reads() {
        return Err(ErrorCode::Forbidden.into());
    }
    let who = caller.principal;
    let mut tx = app.scoped(who.workspace, who.actor).await?;
    let viewer = Viewer::load(&mut tx, who).await?;
    let now = now::now(&mut tx, &viewer).await?;
    let body = serde_json::to_vec(&now).map_err(|_| ErrorCode::Unavailable)?;
    Ok(json(200, body))
}

async fn tell(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    quietly(&app, request, async |tx, viewer, told: Told| {
        now::tell(tx, viewer, &told).await
    })
    .await
}

/// A sign of life from an installation of an agent. It comes every few seconds, so it does not go
/// through `Core::dispatch`: that holds the workspace against every other writer and keeps a receipt
/// for ever. `note` changes rows of the caller and nothing that a replica or the log has to hear of.
pub(crate) async fn quietly<T: DeserializeOwned, R: Serialize>(
    app: &App,
    request: Request,
    note: impl AsyncFnOnce(&mut Tx<'_>, &Viewer, T) -> Result<R, ErrorCode>,
) -> Result<Response, Problem> {
    let (parts, body) = read(request).await?;
    let who = installation(app, &parts, &body).await?;
    if !is_json(&parts.headers) {
        return Ok(not_json());
    }
    let input = serde_json::from_slice(&body)
        .map_err(|_| Problem::new(ErrorCode::InvalidInput, "This sign has another form."))?;
    let mut tx = app.scoped(who.workspace, who.actor).await?;
    let viewer = Viewer::load(&mut tx, who).await?;
    let reply = note(&mut tx, &viewer, input).await?;
    tx.commit().await.map_err(db)?;
    let body = serde_json::to_vec(&reply).map_err(|_| ErrorCode::Unavailable)?;
    Ok(json(200, body))
}
