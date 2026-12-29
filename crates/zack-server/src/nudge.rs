//! "Ask it" and "Stop" for a session that went quiet: its person says it, its computer takes it.
use crate::{
    App, AppRef, Problem, auth, db, gate, is_json, json, not_json, read, runner::installation,
};
use axum::{
    Router,
    extract::{Path, Request, State},
    response::Response,
    routing,
};
use std::sync::Arc;
use zack_core::{access::Viewer, nudge};
use zack_proto::{
    ErrorCode, Id,
    nudge::{Nudge, Say},
};

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/api/v1/sessions/{id}/nudge", routing::post(say))
        .route("/api/v1/nudges", routing::post(take))
}

async fn say(
    State(app): AppRef,
    Path(session): Path<Id>,
    request: Request,
) -> Result<Response, Problem> {
    let (parts, body) = read(request).await?;
    let caller = auth::authenticate(&app, &parts, &body).await?;
    if !caller.meets(auth::Needs::Person) || !caller.reads() {
        return Err(ErrorCode::Forbidden.into());
    }
    if !is_json(&parts.headers) {
        return Ok(not_json());
    }
    let Say { nudge } = serde_json::from_slice(&body)
        .map_err(|_| Problem::new(ErrorCode::InvalidInput, "Say ask or stop."))?;
    // Stop only takes away.
    if nudge == Nudge::Ask {
        gate::person(&app, &caller).await?;
    }
    let who = caller.principal;
    let mut tx = app.scoped(who.workspace, who.actor).await?;
    let viewer = Viewer::load(&mut tx, who).await?;
    let reached = nudge::say(&mut tx, &viewer, session, nudge).await?;
    tx.commit().await.map_err(db)?;
    Ok(json(200, format!("{{\"reached\":{reached}}}")))
}

async fn take(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (parts, body) = read(request).await?;
    let who = installation(&app, &parts, &body).await?;
    let mut tx = app.scoped(who.workspace, who.actor).await?;
    let viewer = Viewer::load(&mut tx, who).await?;
    let taken = nudge::take(&mut tx, &viewer).await?;
    tx.commit().await.map_err(db)?;
    let body = serde_json::to_vec(&taken).map_err(|_| ErrorCode::Unavailable)?;
    Ok(json(200, body))
}
