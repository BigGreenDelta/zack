//! What the listener on a computer asks before it starts work, and how it says that it stops.
//!
//! These are routes and no operations, so they are in no catalog and no agent tool. The first only
//! reads. The second can only switch the calling computer off. On is a page for people.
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
use zack_proto::{ErrorCode, Id};

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/api/v1/runner", routing::get(work))
        .route("/api/v1/runner/stop", routing::post(stop))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Known {
    /// The issue the computer works on.
    issue: Option<Id>,
}

/// The installation of an agent that signed this very request. A copied token is not enough.
pub(crate) async fn installation(
    app: &App,
    parts: &Parts,
    body: &[u8],
) -> Result<zack_core::Principal, ErrorCode> {
    let caller = auth::authenticate(app, parts, body).await?;
    let signed = caller.via == auth::Via::Bearer && caller.principal.private;
    if caller.human || !signed || !caller.reads() {
        return Err(ErrorCode::Forbidden);
    }
    Ok(caller.principal)
}

async fn work(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (parts, body) = read(request).await?;
    let who = installation(&app, &parts, &body).await?;
    let Query(known) = Query::<Known>::try_from_uri(&parts.uri)
        .map_err(|_| Problem::new(ErrorCode::InvalidInput, "Use issue with an id."))?;
    let mut tx = app.scoped(who.workspace, who.actor).await?;
    let viewer = Viewer::load(&mut tx, who).await?;
    let work = runner::work(&mut tx, &viewer, known.issue).await?;
    let body = serde_json::to_vec(&work).map_err(|_| ErrorCode::Unavailable)?;
    Ok(json(200, body))
}

async fn stop(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (parts, body) = read(request).await?;
    let who = installation(&app, &parts, &body).await?;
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
