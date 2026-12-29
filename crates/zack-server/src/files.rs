//! The address in Markdown. The browser gets the same parts as file.get,
//! with no database connection held while it waits for the next one.
use crate::{App, AppRef, Problem, api, auth};
use axum::{
    body::Body,
    extract::{Path, Request, State},
    http::header,
    response::Response,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::stream;
use zack_core::{Deadline, Output};
use zack_proto::{ErrorCode, FileGetInput, FileGetOutput, Id, Input, operation};

async fn part(
    app: &App,
    caller: &auth::Caller,
    id: Id,
    offset: u32,
) -> Result<FileGetOutput, ErrorCode> {
    let input = Input::FileGet(Box::new(FileGetInput {
        id,
        offset: Some(offset),
        limit: None,
    }));
    let op = operation(input.name()).ok_or(ErrorCode::Unavailable)?;
    let reply = api::run(
        app,
        caller,
        op,
        input,
        None,
        Deadline::now() + api::DEADLINE,
        api::Source::Rest(None),
    )
    .await?;
    let Output::Public(value) = reply.data else {
        return Err(ErrorCode::Unavailable);
    };
    serde_json::from_value(value).map_err(|_| ErrorCode::Unavailable)
}

pub(crate) async fn download(
    State(app): AppRef,
    Path(id): Path<Id>,
    request: Request,
) -> Result<Response, Problem> {
    let (parts, _) = request.into_parts();
    let caller = auth::authenticate(&app, &parts, &[]).await?;
    let first = part(&app, &caller, id, 0).await?;
    let disposition = if first.mime.starts_with("image/") {
        "inline"
    } else {
        "attachment"
    };
    // Even an imported name never contributes a path or header syntax.
    let name: String = first
        .name
        .replace(['/', '\\'], "_")
        .bytes()
        .map(|b| format!("%{b:02X}"))
        .collect();
    let response = Response::builder()
        .header(header::CONTENT_TYPE, &first.mime)
        .header(header::CONTENT_LENGTH, first.size)
        .header(
            header::CONTENT_DISPOSITION,
            format!("{disposition}; filename*=UTF-8''{name}"),
        )
        .header(header::CACHE_CONTROL, "private, no-store")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; sandbox",
        )
        .header("cross-origin-resource-policy", "same-origin");
    let body = stream::try_unfold((Some(first), Some(0)), move |(first, next)| {
        let app = app.clone();
        let caller = caller.clone();
        async move {
            let Some(offset) = next else {
                return Ok::<_, std::io::Error>(None);
            };
            let closed = |_| std::io::Error::other("File is no longer available");
            let piece = match first {
                Some(piece) => piece,
                None => {
                    let fresh = auth::recheck(&app, &caller).await.map_err(closed)?;
                    part(&app, &fresh, id, offset).await.map_err(closed)?
                }
            };
            let bytes = STANDARD.decode(piece.data).map_err(std::io::Error::other)?;
            Ok(Some((bytes, (None, piece.next))))
        }
    });
    response
        .body(Body::from_stream(body))
        .map_err(|_| ErrorCode::Unavailable.into())
}
