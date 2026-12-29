//! The file a wiki page was made from. It has the ID of its page, so it has no audience of its own:
//! whoever can open the page can fetch it, and nobody else.
//!
//! These are routes and no operations: a file is no JSON. Agents read the page, which has the words.
use crate::{App, AppRef, Problem, auth, db, json, open_body};
use axum::{
    Router,
    body::Body,
    extract::{Path, Query, Request, State},
    http::{HeaderValue, header},
    response::Response,
    routing,
};
use serde::Deserialize;
use std::{sync::Arc, time::Duration};
use zack_core::access::{Viewer, open_sql};
use zack_proto::{ErrorCode, Id, original};

/// All originals of a workspace together. They are rows of the database, and its disk has an end.
const ROOM: i64 = 4 * 1024 * 1024 * 1024;

/// True for a file that came before its page. It leaves after a day when no page followed. Files from
/// version 1 have no page either and stay.
const EARLY: &str = "f.deleted_at IS NOT DISTINCT FROM f.created_at + interval '24 hours'";

pub fn routes() -> Router<Arc<App>> {
    Router::new().route("/originals/{page}", routing::get(send).put(keep))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Named {
    name: String,
}

/// Keeps the original of a page that this person owns or is about to save.
async fn keep(
    State(app): AppRef,
    Path(page): Path<Id>,
    request: Request,
) -> Result<Response, Problem> {
    // The signature covers the body, so it can only be checked afterwards. A stranger is turned
    // away before the server holds 25 MB for them.
    let bearer = request.headers().get(header::AUTHORIZATION);
    let token = bearer.and_then(|v| v.to_str().ok()?.split_once(' '));
    if token.is_none_or(|(_, t)| auth::open_access(&app, t.trim()).is_none()) {
        return Err(ErrorCode::Unauthenticated.into());
    }
    let Query(Named { name }) = Query::try_from_uri(request.uri())
        .map_err(|_| Problem::new(ErrorCode::InvalidInput, "Say the name of the file."))?;
    let kind = original::kind(&name).filter(|_| original::is_name(&name));
    let kind = kind.ok_or_else(|| {
        Problem::new(ErrorCode::InvalidInput, "Zack keeps no files of this kind.")
    })?;
    let (parts, body) = open_body(request, original::MOST, Duration::from_secs(120))
        .await?
        .ok_or_else(|| Problem::new(ErrorCode::TooLarge, "The file is larger than 25 MB."))?;
    let caller = auth::authenticate(&app, &parts, &body).await?;
    if !caller.meets(auth::Needs::Person) || !caller.reads() {
        return Err(Problem::new(
            ErrorCode::Forbidden,
            "Only a person can add a file.",
        ));
    }
    let who = caller.principal;
    let mut tx = app.scoped(who.workspace, who.actor).await?;
    // Workspace first, the lock order every write uses. It also keeps two uploads from both seeing room.
    sqlx::query("SELECT id FROM workspaces WHERE id=$1 FOR UPDATE")
        .bind(who.workspace)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    Viewer::load(&mut tx, who).await?;
    // A file whose page never came, because the app ended in between, takes no room for ever.
    sqlx::query(&format!(
        "DELETE FROM files f WHERE f.workspace_id=$1 AND f.id<>$2 AND {EARLY} AND f.deleted_at<now()
            AND NOT EXISTS (SELECT FROM pages p WHERE p.workspace_id=f.workspace_id AND p.id=f.id)"
    ))
    .bind(who.workspace)
    .bind(page)
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    let (foreign, used): (bool, i64) = sqlx::query_as(&format!(
        "SELECT EXISTS (SELECT FROM pages WHERE workspace_id=$1 AND id=$2 AND owner_id<>$3),
            (SELECT coalesce(sum(f.size::bigint),0)::bigint FROM files f
                WHERE f.workspace_id=$1 AND (f.deleted_at IS NULL OR {EARLY}))"
    ))
    .bind(who.workspace)
    .bind(page)
    .bind(who.actor)
    .fetch_one(&mut *tx)
    .await
    .map_err(db)?;
    if foreign {
        return Err(ErrorCode::NotFound.into());
    }
    if used + body.len() as i64 > ROOM {
        return Err(Problem::new(
            ErrorCode::TooLarge,
            "This workspace has no room for more files.",
        ));
    }
    // An answer that got lost makes the app send the same file again. An original never changes.
    let kept: bool = sqlx::query_scalar(&format!(
        "WITH new AS (INSERT INTO files(workspace_id,id,name,mime,size,data,owner_only,created_by,deleted_at)
            VALUES ($1,$2,$3,$4,$5,$6,true,$7,
                CASE WHEN NOT EXISTS (SELECT FROM pages WHERE workspace_id=$1 AND id=$2)
                    THEN now() + interval '24 hours' END)
            ON CONFLICT DO NOTHING RETURNING id)
         SELECT EXISTS (SELECT FROM new) OR EXISTS (SELECT FROM files f WHERE f.workspace_id=$1 AND f.id=$2
            AND f.created_by=$7 AND f.name=$3 AND (f.deleted_at IS NULL OR {EARLY}) AND f.data=$6)"
    ))
    .bind(who.workspace)
    .bind(page)
    .bind(&name)
    .bind(kind)
    .bind(body.len() as i32)
    .bind(body.as_ref())
    .bind(who.actor)
    .fetch_one(&mut *tx)
    .await
    .map_err(db)?;
    if !kept {
        return Err(Problem::new(
            ErrorCode::InvalidInput,
            "This page already has another file.",
        ));
    }
    tx.commit().await.map_err(db)?;
    Ok(json(200, "{}"))
}

async fn send(
    State(app): AppRef,
    Path(page): Path<Id>,
    request: Request,
) -> Result<Response, Problem> {
    let (parts, body) = crate::read(request).await?;
    let caller = auth::authenticate(&app, &parts, &body).await?;
    if !caller.reads() {
        return Err(ErrorCode::Forbidden.into());
    }
    let who = caller.principal;
    let mut tx = app.scoped(who.workspace, who.actor).await?;
    let viewer = Viewer::load(&mut tx, who).await?;
    let found: Option<(String, String, Vec<u8>)> = sqlx::query_as(&format!(
        "SELECT f.name,f.mime,f.data FROM files f
         JOIN pages p ON p.workspace_id=f.workspace_id AND p.id=f.id AND p.owner_id=f.created_by
         WHERE f.workspace_id=$1 AND f.id=$5 AND (f.deleted_at IS NULL OR {EARLY}) AND {}",
        open_sql("'page'", "p.id")
    ))
    .bind(viewer.workspace)
    .bind(viewer.actor)
    .bind(viewer.owner)
    .bind(viewer.delegated)
    .bind(page)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?;
    let (name, mime, data) = found.ok_or(ErrorCode::NotFound)?;
    let mut reply = Response::new(Body::from(data));
    let headers = reply.headers_mut();
    let value = |v: &str| HeaderValue::from_str(v).map_err(|_| ErrorCode::Unavailable);
    headers.insert(header::CONTENT_TYPE, value(&mime)?);
    // The file of a stranger must never act as a page of this server.
    headers.insert(
        header::CONTENT_DISPOSITION,
        value(&format!(
            "attachment; filename*=UTF-8''{}",
            original::escaped(&name)
        ))?,
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; sandbox"),
    );
    Ok(reply)
}
