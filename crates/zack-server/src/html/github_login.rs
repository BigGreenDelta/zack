//! An optional way into the usual sign-in and device approval pages.
use super::*;
use crate::github::login;
use axum::extract::Query;

const PATH: &str = "/login/github";

pub(super) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route(PATH, routing::get(settings).post(change))
        .route(login::CALLBACK, routing::get(back))
}

pub(super) async fn link(app: &App, tx: &mut Tx<'_>, caller: &Caller) -> Result<String, ErrorCode> {
    if !login::configured(app) {
        return Ok(String::new());
    }
    let p = caller.principal;
    let visible: bool = sqlx::query_scalar(
        "SELECT role='owner' OR EXISTS(SELECT FROM github_organizations WHERE workspace_id=$1)
        FROM actors WHERE workspace_id=$1 AND id=$2",
    )
    .bind(p.workspace)
    .bind(p.actor)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    if !visible {
        return Ok(String::new());
    }
    Ok(format!(
        r#"<a href="{PATH}">{}</a>"#,
        t!("github_login.sign_in")
    ))
}

impl SignIn<'_> {
    pub(super) async fn offer(&self, app: &App, parts: &Parts) -> Response {
        let github = login::enabled(app).await.unwrap_or(false);
        self.show_with(app, parts, 200, None, github)
    }
}

pub(super) async fn start(
    app: &App,
    parts: &Parts,
    browser: &str,
    caller: Option<&Caller>,
    path: &str,
) -> Response {
    match login::begin(app, parts, browser, caller, path).await {
        Ok(url) => tools::onward("GitHub", &url),
        Err(code) => failed(code),
    }
}

fn trouble(code: ErrorCode) -> Response {
    let words = match code {
        ErrorCode::Forbidden => t!("github_login.members_only"),
        ErrorCode::Expired => t!("github.spent_body"),
        ErrorCode::TargetMismatch => t!("github_login.use_settings"),
        ErrorCode::InvalidTransition => t!("github_login.invitation_expired"),
        ErrorCode::InvalidInput => t!("github_login.organization_unknown"),
        ErrorCode::Unavailable => t!("github_login.unreachable"),
        _ => return failed(code),
    };
    notice(code.http_status(), t!("github_login.sign_in"), words)
}

#[derive(Deserialize)]
struct Back {
    state: Option<String>,
    code: Option<String>,
}
async fn back(State(app): AppRef, Query(back): Query<Back>, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        let caller = person(&app, &parts).await?;
        let session = caller.as_ref().map(holder);
        let browser = session
            .as_deref()
            .or_else(|| pre_cookie(&app, &parts))
            .ok_or(ErrorCode::Expired)?;
        let state = back.state.as_deref().ok_or(ErrorCode::Expired)?;
        let (path, cookie) = login::finish(
            &app,
            &parts,
            browser,
            caller.as_ref(),
            state,
            back.code.as_deref(),
        )
        .await?;
        let mut response = redirect(&path);
        if let Some(cookie) = cookie {
            response.headers_mut().insert(header::SET_COOKIE, cookie);
        }
        Ok(response)
    };
    run.await.unwrap_or_else(|code| {
        if zack_core::access::why().is_some() {
            failed(code)
        } else {
            trouble(code)
        }
    })
}

#[derive(Deserialize)]
struct List {
    after: Option<Id>,
}

async fn settings(State(app): AppRef, Query(list): Query<List>, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(redirect("/"));
        };
        let p = caller.principal;
        let mut tx = app.scoped(p.workspace, p.actor).await?;
        let (owner, email): (bool, bool) = sqlx::query_as(
            "SELECT role='owner',verified_email IS NOT NULL
             FROM actors WHERE workspace_id=$1 AND id=$2",
        )
        .bind(p.workspace)
        .bind(p.actor)
        .fetch_one(&mut *tx)
        .await
        .map_err(db)?;
        let org: Option<String> =
            sqlx::query_scalar("SELECT login FROM github_organizations WHERE workspace_id=$1")
                .bind(p.workspace)
                .fetch_optional(&mut *tx)
                .await
                .map_err(db)?;
        let mine: Option<(String, bool, bool)> = sqlx::query_as(
            "SELECT login,created_actor,status='unavailable' FROM github_sign_ins
            WHERE workspace_id=$1 AND actor_id=$2 AND envelope IS NOT NULL",
        )
        .bind(p.workspace)
        .bind(p.actor)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db)?;
        let title = t!("github_login.sign_in");
        let token = csrf(&app, &holder(&caller), PATH);
        let mut body = format!(
            r#"<h1>{title}</h1><form method="post" action="{PATH}"><input type="hidden" name="csrf" value="{token}">"#
        );
        let connect = org.is_some() && login::configured(&app);
        let retry = mine.as_ref().is_some_and(|(_, _, unavailable)| *unavailable);
        if let Some((name, created, _)) = &mine {
            let _ = write!(body, "<p>@{}</p>", esc(name));
            if email && !*created {
                let warning = if crate::mail::ready(&app) {
                    t!("github_login.mail_after")
                } else {
                    t!("github_login.link_after")
                };
                let _ = write!(
                    body,
                    r#"<details><summary>{}</summary><p>{warning}</p><button class="q" name="action" value="disconnect">{}</button></details>"#,
                    t!("github.ask"),
                    t!("github.disconnect")
                );
            } else {
                let _ = write!(body, "<p>{}</p>", t!("github_login.only_way"));
            }
        } else if !connect && !owner {
            return Err(ErrorCode::NotFound);
        }
        if connect && (mine.is_none() || retry) {
            if retry {
                let _ = write!(body, "<p>{}</p>", t!("github_login.reconnect"));
            }
            let _ = write!(
                body,
                r#"<button class="p" name="action" value="connect">{}</button>"#,
                t!("github.connect")
            );
        }
        body.push_str("</form>");
        if owner {
            let _ = write!(
                body,
                r#"<form method="post" action="{PATH}"><input type="hidden" name="csrf" value="{token}"><label class="f">{}<input class="t" name="name" value="{}" maxlength="39"></label><p class="fine">{}</p><button class="p" name="action" value="set">{}</button></form>"#,
                t!("github_login.organization"),
                esc(org.as_deref().unwrap_or_default()),
                t!("github_login.organization_note"),
                t!("github.save")
            );
            let rows = sqlx::query(
                "SELECT a.name,g.id,g.actor_id,g.login,g.status,g.checked_at,g.created_actor FROM github_sign_ins g
                JOIN actors a ON a.workspace_id=g.workspace_id AND a.id=g.actor_id
                WHERE g.workspace_id=$1
                AND g.actor_id>$2 ORDER BY g.actor_id LIMIT 21",
            )
            .bind(p.workspace)
            .bind(list.after.unwrap_or_default())
            .fetch_all(&mut *tx)
            .await
            .map_err(db)?;
            if !rows.is_empty() {
                let _ = write!(body, "<h2>{}</h2>", t!("github_login.last_check"));
            }
            for row in rows.iter().take(20) {
                let state = row.get::<&str, _>("status");
                let status = match state {
                    "removed" => t!("github_login.removed"),
                    "disconnected" => t!("github_login.disconnected"),
                    "active" => t!("github_login.active_member"),
                    "refused" => t!("github_login.refused"),
                    _ => t!("github_login.unreachable"),
                };
                let _ = write!(
                    body,
                    "<p>{} (@{})<br>{status} {}</p>",
                    cut(row.get("name"), 60),
                    esc(row.get("login")),
                    home::clock(row.get("checked_at"))
                );
                if state == "disconnected"
                    || row.get::<Id, _>("actor_id") == p.actor
                        && (state != "refused" || row.get::<bool, _>("created_actor"))
                {
                    continue;
                }
                let (action, warning) = if state == "removed" {
                    ("release", t!("github_login.release_note"))
                } else {
                    ("disconnect", t!("github_login.disconnect_note"))
                };
                let _ = write!(
                    body,
                    r#"<form method="post" action="{PATH}"><input type="hidden" name="csrf" value="{token}"><input type="hidden" name="connection" value="{}"><details><summary>{}</summary><p>{warning}</p><button class="q" name="action" value="{action}">{}</button></details></form>"#,
                    row.get::<Id, _>("id"),
                    t!("github.ask"),
                    t!("github.disconnect")
                );
            }
            if rows.len() > 20 {
                let _ = write!(
                    body,
                    r#"<a href="{PATH}?after={}">{}</a>"#,
                    rows[19].get::<Id, _>("actor_id"),
                    t!("github_login.more_people")
                );
            }
        }
        body.push_str(&BACK.to_string());
        Ok(page(200, title, &body))
    };
    run.await.unwrap_or_else(failed)
}

async fn change(State(app): AppRef, request: Request) -> Response {
    let run = async {
        let (parts, form) = submitted(&app, request).await?;
        let caller = person(&app, &parts).await?.ok_or(ErrorCode::Forbidden)?;
        let browser = holder(&caller);
        if !csrf_valid(&app, &browser, PATH, &form.csrf) {
            return Err(ErrorCode::Forbidden);
        }
        match form.action.as_str() {
            "connect" => return Ok(start(&app, &parts, &browser, Some(&caller), PATH).await),
            "disconnect" => login::disconnect(&app, &caller, form.connection).await?,
            "release" => {
                login::release(
                    &app,
                    &caller,
                    form.connection.ok_or(ErrorCode::InvalidInput)?,
                )
                .await?
            }
            "set" => {
                if let Err(code) = login::set(&app, &caller, &form.name).await {
                    return Ok(if code == ErrorCode::Forbidden {
                        failed(code)
                    } else {
                        trouble(code)
                    });
                }
            }
            _ => return Err(ErrorCode::InvalidInput),
        }
        Ok(redirect(PATH))
    };
    run.await.unwrap_or_else(failed)
}
