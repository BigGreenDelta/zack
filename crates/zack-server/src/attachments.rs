//! Files on issues and questions. These are routes and no operations: a file is no JSON. Agents find
//! them named in `issue.get` and `request.list`.
use crate::{App, AppRef, Problem, auth, json, open_body, read};
use axum::{
    Router,
    body::Body,
    extract::{Path, Query, Request, State},
    http::{HeaderValue, header},
    response::Response,
    routing,
};
use serde::Deserialize;
use std::{fmt::Write, sync::Arc, time::Duration};
use zack_core::attachments::{self, MOST, New, Subject};
use zack_core::old_files;
use zack_proto::{ErrorCode, Id};

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route(
            "/attachments/{file}",
            routing::get(send).put(keep).delete(remove),
        )
        .route("/api/v1/files/{file}", routing::get(send_old))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct On {
    subject: String,
    id: Id,
    name: String,
}

/// Writing about an issue is what a comment is, so the same grant is enough.
fn writes(caller: &auth::Caller) -> bool {
    zack_proto::operation("issue.comment").is_some_and(|op| caller.permits(op))
}

async fn keep(
    State(app): AppRef,
    Path(file): Path<Id>,
    request: Request,
) -> Result<Response, Problem> {
    // The signature covers the body, so it can only be checked afterwards. A stranger is turned away
    // before the server holds 25 MB for them.
    let bearer = request.headers().get(header::AUTHORIZATION);
    let token = bearer.and_then(|v| v.to_str().ok()?.split_once(' '));
    if token.is_none_or(|(_, t)| auth::open_access(&app, t.trim()).is_none()) {
        return Err(ErrorCode::Unauthenticated.into());
    }
    let Query(on) = Query::<On>::try_from_uri(request.uri()).map_err(|_| {
        let wants = "Use ?subject=issue|request&id=<id>&name=<file name>.";
        Problem::new(ErrorCode::InvalidInput, wants)
    })?;
    let subject = Subject::parse(&on.subject, on.id).ok_or_else(|| {
        Problem::new(
            ErrorCode::InvalidInput,
            "A file hangs on an issue or a request.",
        )
    })?;
    if !attachments::is_name(&on.name) || attachments::kind(&on.name).is_none() {
        return Err(Problem::new(
            ErrorCode::InvalidInput,
            "Zack keeps no files of this name or kind.",
        ));
    }
    let (parts, body) = open_body(request, MOST, Duration::from_secs(120))
        .await?
        .ok_or_else(|| Problem::new(ErrorCode::TooLarge, "The file is larger than 25 MB."))?;
    let caller = auth::authenticate(&app, &parts, &body).await?;
    if !writes(&caller) {
        return Err(ErrorCode::Forbidden.into());
    }
    if body.is_empty() {
        return Err(Problem::new(ErrorCode::InvalidInput, "The file is empty."));
    }
    let new = New {
        id: file,
        on: subject,
        name: &on.name,
        data: &body,
    };
    let saved = attachments::add(&app.core, caller.principal, new)
        .await
        .map_err(|code| match code {
            ErrorCode::TooLarge => Problem::new(code, "There is no room for more files here."),
            code => code.into(),
        })?;
    let saved = serde_json::to_vec(&saved).map_err(|_| ErrorCode::Unavailable)?;
    Ok(json(200, saved))
}

async fn send(
    State(app): AppRef,
    Path(file): Path<Id>,
    request: Request,
) -> Result<Response, Problem> {
    let (parts, body) = read(request).await?;
    let caller = auth::authenticate(&app, &parts, &body).await?;
    if !caller.reads() {
        return Err(ErrorCode::Forbidden.into());
    }
    let (name, mime, data) = attachments::read(&app.core, caller.principal, file).await?;
    let sandbox = "default-src 'none'; sandbox";
    answer(&name, &mime, data, "attachment", sandbox)
}

/// A file from version 1, at the address that texts of then link to. A browser shows pictures and PDF,
/// as v1 did, and saves everything else.
async fn send_old(
    State(app): AppRef,
    Path(file): Path<String>,
    request: Request,
) -> Result<Response, Problem> {
    let (parts, body) = read(request).await?;
    let caller = auth::authenticate(&app, &parts, &body).await?;
    if !caller.reads() {
        return Err(ErrorCode::Forbidden.into());
    }
    let file = file.parse().map_err(|_| ErrorCode::NotFound)?;
    let (name, mime, data) = old_files::read(&app.core, caller.principal, file).await?;
    let kind = mime.split(';').next().unwrap_or_default().trim();
    let kind = kind.to_ascii_lowercase();
    let (how, policy) = match &*kind {
        "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/avif" => {
            ("inline", "default-src 'none'; sandbox")
        }
        // Browsers do not show a PDF in a sandbox. Their reader is no page of this server.
        "application/pdf" => (
            "inline",
            "default-src 'none'; object-src 'self'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'",
        ),
        _ => ("attachment", "default-src 'none'; sandbox"),
    };
    let mime = match HeaderValue::from_str(&mime) {
        Ok(_) if kind.contains('/') => &*mime,
        _ => "application/octet-stream",
    };
    answer(&name, mime, data, how, policy)
}

fn answer(
    name: &str,
    mime: &str,
    data: Vec<u8>,
    how: &str,
    policy: &'static str,
) -> Result<Response, Problem> {
    let mut reply = Response::new(Body::from(data));
    let headers = reply.headers_mut();
    let value = |v: &str| HeaderValue::from_str(v).map_err(|_| ErrorCode::Unavailable);
    headers.insert(header::CONTENT_TYPE, value(mime)?);
    let mut escaped = String::new();
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            escaped.push(b.into());
        } else {
            let _ = write!(escaped, "%{b:02X}");
        }
    }
    // A file never acts as a page of this server.
    let how = format!("{how}; filename*=UTF-8''{escaped}");
    headers.insert(header::CONTENT_DISPOSITION, value(&how)?);
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(policy),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    Ok(reply)
}

async fn remove(
    State(app): AppRef,
    Path(file): Path<Id>,
    request: Request,
) -> Result<Response, Problem> {
    let (parts, body) = read(request).await?;
    let caller = auth::authenticate(&app, &parts, &body).await?;
    if !writes(&caller) {
        return Err(ErrorCode::Forbidden.into());
    }
    attachments::remove(&app.core, caller.principal, file).await?;
    Ok(json(200, "{}"))
}
