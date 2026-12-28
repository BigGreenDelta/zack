//! Plain forms for existing text. On a conflict show both versions before another save.
use super::*;
use zack_proto::CommentEditInput;

pub(super) fn routes() -> Router<Arc<App>> {
    Router::new().route(
        "/issues/{id}/comments/{comment}",
        routing::get(comment).post(comment),
    )
}

async fn comment(
    State(app): AppRef,
    Path((issue, id)): Path<(Id, Id)>,
    request: Request,
) -> Response {
    let run = async {
        let path = format!("/issues/{issue}/comments/{id}");
        let back = format!("/issues/{issue}#comments");
        let post = request.method() == axum::http::Method::POST;
        let (mut parts, form) = if post {
            submitted(&app, request).await?
        } else {
            (request.into_parts().0, Form::default())
        };
        let text = form.text.replace("\r\n", "\n");
        let draw = async |caller: &Caller, status, message: &str| {
            let p = caller.principal;
            let mut tx = app.scoped(p.workspace, p.actor).await?;
            let viewer = Viewer::load(&mut tx, p).await?;
            let (body, rev): (String, i64) = sqlx::query_as(&format!(
                "SELECT c.body,c.rev FROM comments c WHERE c.workspace_id=$1 AND c.author_id=$2
                 AND c.issue_id=$5 AND c.id=$6 AND c.archived_at IS NULL AND {}",
                open_sql("'issue'", "c.issue_id")
            ))
            .bind(p.workspace)
            .bind(p.actor)
            .bind(viewer.owner)
            .bind(viewer.delegated)
            .bind(issue)
            .bind(id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db)?
            .ok_or(ErrorCode::NotFound)?;
            let draft = if post { &text } else { &body };
            let current = if post && draft != &body {
                format!("<h2>Current comment</h2><pre>{}</pre>", tagless(&body))
            } else {
                String::new()
            };
            let main = format!(
                r#"<article class="card">{}<h1>Edit comment</h1>{current}{}<input type="hidden" name="rev" value="{rev}"><label class="f">Your text<textarea class="t" rows="6" name="text" required>
{}</textarea></label><button class="p">Save comment</button> <a href="{back}">Cancel</a></form></article>"#,
                note((!message.is_empty()).then_some(message)),
                opening(&app, caller, &path),
                tagless(draft)
            );
            Ok(shell(
                status,
                "Edit comment",
                "",
                current.len() + 6 * draft.len(),
                &main,
            ))
        };
        let Some(caller) = person(&app, &parts).await? else {
            let door = SignIn {
                kept: form.kept(),
                ..front(&path)
            };
            let again = async |caller: &Caller, message: &str| draw(caller, 200, message).await;
            return back_in(&app, &mut parts, &form, door, again).await;
        };
        if !post {
            return draw(&caller, 200, "").await;
        }
        if !csrf_valid(&app, &holder(&caller), &path, &form.csrf) {
            return draw(&caller, 403, OLD).await;
        }
        let body = text.trim();
        if body.is_empty() {
            return draw(&caller, 400, "Write a comment first.").await;
        }
        if let Some(wrong) = too_long(body, TEXT) {
            return draw(&caller, 413, &wrong).await;
        }
        let input = Input::CommentEdit(Box::new(CommentEditInput {
            id,
            expected: form.rev.ok_or(ErrorCode::InvalidInput)?,
            body: body.into(),
        }));
        match write(&app, &caller, &form, input).await {
            Ok(_) => Ok(redirect(&back)),
            Err(ErrorCode::NotFound | ErrorCode::Forbidden) => Err(ErrorCode::NotFound),
            Err(ErrorCode::InvalidInput) => draw(&caller, 400, "Change the text first.").await,
            Err(code) => draw(&caller, code.http_status(), refused(code)).await,
        }
    };
    run.await.unwrap_or_else(unread)
}
