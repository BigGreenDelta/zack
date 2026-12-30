//! What somebody sees before they send a report about Zack: who gets it, and what goes along that
//! only the server knows. A route and no operation, so no agent has to learn about it. A server
//! without it is too old for `feedback.send`.
use crate::{App, AppRef, Problem, auth, json, read};
use axum::{
    Router,
    extract::{Request, State},
    response::Response,
    routing,
};
use std::sync::Arc;
use zack_core::requests::feedback;
use zack_proto::{ErrorCode, FeedbackAbout, Input, Surface};

pub fn routes() -> Router<Arc<App>> {
    Router::new().route(zack_proto::feedback::PATH, routing::get(show))
}
async fn show(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (parts, body) = read(request).await?;
    let caller = auth::authenticate(&app, &parts, &body).await?;
    if !caller.reads() {
        return Err(ErrorCode::Forbidden.into());
    }
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let info = feedback::info(&app.core, &mut tx, p).await?;
    let info = serde_json::to_vec(&info).map_err(|_| ErrorCode::Unavailable)?;
    Ok(json(200, info))
}
/// An agent that talks to this server directly says nothing about its program. The server knows the
/// name that it connected with.
pub(crate) fn over_mcp(input: &mut Input, client: Option<&'static str>) {
    if let Input::FeedbackSend(report) = input {
        report.about = Some(FeedbackAbout {
            surface: Surface::Mcp,
            version: None,
            commit: None,
            os: None,
            arch: None,
            client: client.map(Into::into),
            recent: None,
        });
    }
}
