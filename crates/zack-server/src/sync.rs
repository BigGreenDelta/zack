//! Replica pages. Core owns the visibility rules and the page format.
use crate::{App, AppRef, Problem, auth, db, json, read};
use axum::{
    Router,
    extract::{Query, Request, State},
    response::Response,
    routing,
};
use serde::Deserialize;
use std::{sync::Arc, time::Duration};
use zack_core::Tx;
use zack_proto::{ErrorCode, Hint, Id, Seq};

pub fn routes() -> Router<Arc<App>> {
    Router::new().route("/api/v1/sync", routing::get(page))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SyncQuery {
    since: Option<Seq>,
    epoch: Option<Seq>,
    limit: Option<u32>,
    cursor: Option<String>,
}
async fn page(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (parts, body) = read(request).await?;
    let caller = auth::authenticate(&app, &parts, &body).await?;
    if !caller.reads() {
        return Err(ErrorCode::Forbidden.into());
    }
    let Query(query) = Query::<SyncQuery>::try_from_uri(&parts.uri).map_err(|_| {
        Problem::new(
            ErrorCode::InvalidInput,
            "Use since, epoch, limit and cursor.",
        )
    })?;
    let work = zack_core::sync::sync_page(
        &app.core.pool,
        caller.principal,
        query.since.unwrap_or_default(),
        query.epoch,
        query.limit,
        query.cursor.as_deref(),
    );
    let page = tokio::time::timeout(Duration::from_secs(30), work)
        .await
        .map_err(|_| ErrorCode::Unavailable)??;
    let body = serde_json::to_vec(&page).map_err(|_| ErrorCode::Unavailable)?;
    Ok(json(200, body))
}

/// Takes the next sequence number for a change that is not an operation, such
/// as a new connection or a verified webhook. The caller holds the workspace
/// lock and has changed the records already: the entry keeps them as they are now. Entries have the shape of core's stored touches and audiences.
pub(crate) async fn advance(
    tx: &mut Tx<'_>,
    workspace: Id,
    touched: &[(&str, Id, i64)],
    event: Option<Id>,
) -> Result<Hint, ErrorCode> {
    let everyone = serde_json::json!({ "workspace": true, "owners": [], "actors": [] });
    let touches: Vec<_> = touched
        .iter()
        .map(|(kind, id, rev)| {
            serde_json::json!({ "kind": kind, "id": id, "rev": rev.to_string(), "removed": false, "audience": everyone })
        })
        .collect();
    let audiences: serde_json::Map<_, _> = event
        .iter()
        .map(|id| (id.to_string(), everyone.clone()))
        .collect();
    let (seq, epoch): (i64, i64) = sqlx::query_as(
        "UPDATE workspaces SET sync_seq=sync_seq+1 WHERE id=$1 RETURNING sync_seq,access_epoch",
    )
    .bind(workspace)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    sqlx::query(
        // Core may have staged something under this number in the same transaction.
        "INSERT INTO sync_log(workspace_id,sync_seq,event_ids,mutations,audiences) VALUES($1,$2,$3,$4,$5)
         ON CONFLICT(workspace_id,sync_seq) DO UPDATE SET event_ids=sync_log.event_ids||excluded.event_ids,
           mutations=sync_log.mutations||excluded.mutations,audiences=sync_log.audiences||excluded.audiences",
    )
    .bind(workspace)
    .bind(seq)
    .bind(Vec::from_iter(event))
    .bind(serde_json::Value::Array(touches))
    .bind(serde_json::Value::Object(audiences))
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    let seq = Seq::new(seq)?;
    zack_core::sync::seal(tx, workspace, seq).await?;
    Ok(Hint {
        through: seq,
        epoch: Seq::new(epoch)?,
    })
}
