//! What a person's own agents may do alone. Only this page writes it, and only for the signed-in
//! owner: an operation would let an agent widen its own rights through its owner's token.
use super::*;
use crate::web::Shown;
use zack_core::rights;

const PATH: &str = "/agents";

pub(super) async fn show(State(app): AppRef, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        match person(&app, &parts).await? {
            Some(caller) => list(&app, &caller, 200, None).await,
            None => Ok(home::front(PATH).show(&app, &parts, 200, None)),
        }
    };
    run.await.unwrap_or_else(failed)
}

async fn list(
    app: &App,
    caller: &Caller,
    status: u16,
    message: Option<&str>,
) -> Result<Response, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let agents = sqlx::query(
        "SELECT id,name,policy FROM actors
         WHERE workspace_id=$1 AND owner_id=$2 AND kind='agent' AND enabled AND archived_at IS NULL
         ORDER BY name,id LIMIT 101",
    )
    .bind(p.workspace)
    .bind(p.actor)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    drop(tx);
    let token = csrf(app, &holder(caller), PATH);
    let browsers = browsers(app, caller, &token).await?;
    let mut rows = String::new();
    for agent in agents.iter().take(100) {
        let policy = agent.get("policy");
        let (creates, finishes) = (
            rights::allows(&policy, rights::ACT),
            rights::allows(&policy, rights::FINISH),
        );
        // An operator can set one word without the other. The page says what is really the case.
        let now = match (creates, finishes) {
            (true, true) => t!("agents.creates_and_finishes_issues"),
            (true, false) => t!("agents.creates_issues_you_finish"),
            (false, true) => t!("agents.suggests_its_changes_to_you_2"),
            (false, false) => t!("agents.suggests_its_changes_to_you"),
        };
        let button = |action: &str, label: &str| {
            format!("<button name=\"action\" value=\"{action}\">{label}</button>")
        };
        // From a state in between both ways are open, the tighter one as well.
        let mut ways = String::new();
        if creates || finishes {
            ways += &button("ask", t!("agents.require_my_approval"));
        }
        if !(creates && finishes) {
            ways += &button("alone", t!("agents.allow_creating_and_finishing"));
        }
        // One short form for each, so a hundred of them stay below the page limit.
        let _ = write!(
            rows,
            "<li><form class=\"bar\" method=\"post\"><p><b>{}{}</b><small>{now}</small></p><input type=\"hidden\" name=\"csrf\" value=\"{token}\"><input type=\"hidden\" name=\"agent\" value=\"{}\">{ways}</form></li>",
            super::mark::one(policy["client"].as_str().unwrap_or(agent.get("name"))),
            cut(agent.get("name"), 80),
            agent.get::<Id, _>("id")
        );
    }
    let rows = if rows.is_empty() {
        format!("<p>{w0}</p>", w0 = t!("agents.no_agent_is_connected_for"))
    } else {
        format!("<ul class=\"rows\">{rows}</ul>")
    };
    let more = if agents.len() > 100 {
        &format!(
            "<p class=\"fine\">{w0}</p>",
            w0 = t!("agents.only_the_first_100_are")
        )
    } else {
        ""
    };
    let main = format!(
        "<div class=\"bar\"><p><a href=\"/\">{w0}</a></p></div>
{browsers}<section class=\"card\">{}<h1>{w1}</h1>{rows}{more}<details><summary>{w4}</summary><p>{w2}</p><p>{w3}</p></details></section>",
        note(message),
        w0 = t!("html.back_to_inbox"),
        w1 = t!("agents.your_agents"),
        w2 = t!("agents.an_allowed_agent_creates_issues"),
        w3 = t!("agents.if_you_require_your_approval"),
        w4 = t!("calm.what_agents_may")
    );
    Ok(layout(
        status,
        t!("agents.your_agents"),
        " class=\"wide\"",
        &main,
    ))
}

/// The browsers this person may watch and stop, with the name of who uses each: their own agents
/// and they themselves. Also of an agent that is switched off by now.
async fn watched(app: &App, caller: &Caller) -> Result<Vec<(Shown, String)>, ErrorCode> {
    let p = caller.principal;
    let browsers = app.web.as_ref().and_then(|web| web.browsers.as_ref());
    let open = browsers.map_or_else(Vec::new, |all| all.shown(p.workspace));
    if open.is_empty() {
        return Ok(Vec::new());
    }
    let actors: Vec<Id> = open.iter().map(|b| b.actor).collect();
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let names: Vec<(Id, String)> = sqlx::query_as(
        "SELECT id,name FROM actors WHERE workspace_id=$1 AND (owner_id=$2 OR id=$2) AND id=ANY($3)",
    )
    .bind(p.workspace)
    .bind(p.actor)
    .bind(actors)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    let named = open.into_iter().filter_map(|b| {
        let name = names.iter().find(|(id, _)| *id == b.actor)?.1.clone();
        Some((b, name))
    });
    Ok(named.collect())
}
/// A line for each open browser, with its last picture behind it.
async fn browsers(app: &App, caller: &Caller, token: &str) -> Result<String, ErrorCode> {
    let mut rows = String::new();
    for (browser, name) in watched(app, caller).await? {
        let who = t!("web.browser_of", name = cut(&name, 80));
        let (id, host) = (browser.id, cut(&browser.host, 120));
        let picture = match browser.picture {
            true => format!(
                "<details><summary>{w0}</summary><img src=\"{PATH}/browser/{id}\" alt=\"{w0}\" loading=\"lazy\"></details>",
                w0 = t!("web.last_picture")
            ),
            false => format!("<small>{}</small>", t!("web.no_picture_yet")),
        };
        let _ = write!(
            rows,
            "<li><form class=\"bar\" method=\"post\"><p><b>{who}</b><small>{host}</small></p><input type=\"hidden\" name=\"csrf\" value=\"{token}\"><input type=\"hidden\" name=\"browser\" value=\"{id}\"><button name=\"action\" value=\"stop\">{w0}</button></form>{picture}</li>",
            w0 = t!("web.stop")
        );
    }
    if rows.is_empty() {
        return Ok(rows);
    }
    Ok(format!(
        "<section class=\"card\"><h1>{w0}</h1><p>{w1}</p><ul class=\"rows\">{rows}</ul></section>",
        w0 = t!("web.open_browsers"),
        w1 = t!("web.what_these_browsers_are")
    ))
}
/// What the browser showed last, only for whom it is listed. It never comes from its own address.
pub(super) async fn picture(State(app): AppRef, Path(id): Path<Id>, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        let caller = person(&app, &parts).await?.ok_or(ErrorCode::NotFound)?;
        let theirs = watched(&app, &caller).await?;
        theirs
            .iter()
            .find(|(b, _)| b.id == id)
            .ok_or(ErrorCode::NotFound)?;
        let all = app.web.as_ref().and_then(|web| web.browsers.as_ref());
        let png = all.and_then(|all| all.picture(caller.principal.workspace, id));
        let headers = [
            (header::CONTENT_TYPE, "image/png"),
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ];
        Ok((headers, png.ok_or(ErrorCode::NotFound)?.to_vec()).into_response())
    };
    run.await.unwrap_or_else(failed)
}

pub(super) async fn save(State(app): AppRef, request: Request) -> Response {
    let run = async {
        let (parts, form) = submitted(&app, request).await?;
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(home::front(PATH).post(&app, &parts, &form).await);
        };
        if !csrf_valid(&app, &holder(&caller), PATH, &form.csrf) {
            let message = t!("html.this_page_was_open_too_2");
            return list(&app, &caller, 403, Some(message)).await;
        }
        if form.action == "stop" {
            let id = form.browser.ok_or(ErrorCode::InvalidInput)?;
            let p = caller.principal;
            let theirs = watched(&app, &caller).await?;
            let agent = theirs
                .into_iter()
                .find(|(b, _)| b.id == id)
                .map(|(b, _)| b.actor);
            // One that is over already is what this person wanted.
            if let (Some(agent), Some(web)) = (agent, app.web.clone()) {
                web.stop(p.workspace, id).await;
                tracing::info!(target: "security", workspace = %p.workspace, actor = %p.actor, %agent, "browser stopped");
            }
            return Ok(redirect(PATH));
        }
        let agent = form.agent.ok_or(ErrorCode::InvalidInput)?;
        // Working alone is the default, so allowing it clears what restricted it.
        let (op, policy) = match form.action.as_str() {
            "ask" => ("agent.restrict", serde_json::json!({ "commit": false })),
            "alone" => ("agent.allow", serde_json::json!({})),
            _ => return Err(ErrorCode::InvalidInput),
        };
        let p = caller.principal;
        let mut tx = app.scoped(p.workspace, p.actor).await?;
        // Workspace first, the lock order every write uses.
        sqlx::query("SELECT id FROM workspaces WHERE id=$1 FOR UPDATE")
            .bind(p.workspace)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        let changed = sqlx::query(
            "UPDATE actors SET policy=policy-'commit'-'complete'||$4,rev=rev+1,updated_at=clock_timestamp()
             WHERE workspace_id=$1 AND id=$2 AND owner_id=$3 AND kind='agent' AND enabled AND archived_at IS NULL",
        )
        .bind(p.workspace)
        .bind(agent)
        .bind(p.actor)
        .bind(policy)
        .execute(&mut *tx)
        .await
        .map_err(db)?
        .rows_affected();
        if changed != 1 {
            return Err(ErrorCode::NotFound);
        }
        let connection = Some(p.connection);
        let subjects = [("actor", agent)];
        let hint = oauth::record(&mut tx, p.workspace, p.actor, connection, op, &subjects).await?;
        tx.commit().await.map_err(db)?;
        app.core.publish_hint(hint);
        // What it does there nobody could approve.
        if form.action == "ask"
            && let Some(web) = &app.web
        {
            web.end_of(agent);
        }
        tracing::info!(target: "security", workspace = %p.workspace, actor = %p.actor, %agent, op, "agent rights");
        Ok(redirect(PATH))
    };
    run.await.unwrap_or_else(failed)
}
