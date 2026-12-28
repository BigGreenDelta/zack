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
use std::sync::Arc;
use zack_core::{access::Viewer, now};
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
    let (parts, body) = read(request).await?;
    let who = installation(&app, &parts, &body).await?;
    if !is_json(&parts.headers) {
        return Ok(not_json());
    }
    let told: Told = serde_json::from_slice(&body)
        .map_err(|_| Problem::new(ErrorCode::InvalidInput, "Send sessions with what they do."))?;
    let mut tx = app.scoped(who.workspace, who.actor).await?;
    let viewer = Viewer::load(&mut tx, who).await?;
    now::tell(&mut tx, &viewer, &told).await?;
    tx.commit().await.map_err(db)?;
    Ok(json(200, "{}"))
}
