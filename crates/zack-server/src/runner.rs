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
    /// Issues the computer works on, with commas in between.
    #[serde(default)]
    issues: String,
}

/// The installation of an agent that signed this very request. A copied token is not enough.
async fn installation(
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
    let known = Query::<Known>::try_from_uri(&parts.uri)
        .ok()
        .and_then(|Query(known)| {
            let ids = known.issues.split(',').filter(|id| !id.is_empty());
            ids.map(|id| id.parse().ok()).collect::<Option<Vec<Id>>>()
        })
        .filter(|ids| ids.len() <= 100)
        .ok_or_else(|| {
            Problem::new(
                ErrorCode::InvalidInput,
                "issues takes up to 100 ids, with commas.",
            )
        })?;
    let mut tx = app.scoped(who.workspace, who.actor).await?;
    let viewer = Viewer::load(&mut tx, who).await?;
    let work = runner::work(&mut tx, &viewer, &known).await?;
    let body = serde_json::to_vec(&work).map_err(|_| ErrorCode::Unavailable)?;
    Ok(json(200, body))
}

async fn stop(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (parts, body) = read(request).await?;
    let who = installation(&app, &parts, &body).await?;
    let mut tx = app.scoped(who.workspace, who.actor).await?;
    // Workspace first, the lock order every write uses.
    sqlx::query("SELECT id FROM workspaces WHERE id=$1 FOR UPDATE")
        .bind(who.workspace)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    let changed = sqlx::query(
        "UPDATE connections SET starts_work=false WHERE workspace_id=$1 AND id=$2 AND starts_work",
    )
    .bind(who.workspace)
    .bind(who.connection)
    .execute(&mut *tx)
    .await
    .map_err(db)?
    .rows_affected();
    if changed > 0 {
        let subjects = [("connection", who.connection)];
        let by = Some(who.connection);
        let hint = oauth::record(
            &mut tx,
            who.workspace,
            who.actor,
            by,
            "runner.off",
            &subjects,
        )
        .await?;
        tx.commit().await.map_err(db)?;
        app.core.publish_hint(hint);
    }
    Ok(json(200, "{\"on\":false}"))
}
