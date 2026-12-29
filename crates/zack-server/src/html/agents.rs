//! What a person's own agents may do alone. Only this page writes it, and only for the signed-in
//! owner: an operation would let an agent widen its own rights through its owner's token.
use super::*;
use zack_core::rights;

const PATH: &str = "/agents";

pub(super) async fn show(State(app): AppRef, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let start = parts
        .uri
        .query()
        .and_then(|q| q.strip_prefix("start="))
        .and_then(|n| n.parse::<u32>().ok())
        .unwrap_or_default();
    let run = async {
        match person(&app, &parts).await? {
            Some(caller) => list(&app, &caller, start, 200, None).await,
            None => Ok(home::front(PATH).show(&app, &parts, 200, None)),
        }
    };
    run.await.unwrap_or_else(failed)
}

async fn list(
    app: &App,
    caller: &Caller,
    start: u32,
    status: u16,
    message: Option<&str>,
) -> Result<Response, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let agents = sqlx::query(
        "SELECT id,name,policy FROM actors
         WHERE workspace_id=$1 AND owner_id=$2 AND kind='agent' AND enabled AND archived_at IS NULL
         ORDER BY name,id LIMIT 101 OFFSET $3",
    )
    .bind(p.workspace)
    .bind(p.actor)
    .bind(i64::from(start))
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    drop(tx);
    let token = csrf(app, &holder(caller), PATH);
    let mut rows = Bounded::new(CARD - 1_000);
    let mut shown = 0;
    for agent in agents.iter().take(100) {
        let policy = agent.get("policy");
        let (creates, finishes) = (
            rights::allows(&policy, rights::ACT),
            rights::allows(&policy, rights::FINISH),
        );
        // An operator can set one word without the other. The page says what is really the case.
        let now = match (creates, finishes) {
            (true, true) => "Creates and finishes issues",
            (true, false) => "Creates issues · You finish",
            (false, true) => "Suggests its changes to you · Finishes its own issues",
            (false, false) => "Suggests its changes to you · You finish",
        };
        let button = |action: &str, label: &str| {
            format!("<button name=\"action\" value=\"{action}\">{label}</button>")
        };
        // From a state in between both ways are open, the tighter one as well.
        let mut ways = String::new();
        if creates || finishes {
            ways += &button("ask", "Require my approval");
        }
        if !(creates && finishes) {
            ways += &button("alone", "Allow creating and finishing");
        }
        if policy["pages"] == true {
            ways += &button("suggest", "Require review for wiki pages");
        } else {
            ways += &button("pages", "Allow changing wiki pages");
        }
        if !rows.push(&format!(
            "<li><form class=\"bar\" method=\"post\"><p><b>{}{}</b><small>{now}</small></p><input type=\"hidden\" name=\"csrf\" value=\"{token}\"><input type=\"hidden\" name=\"agent\" value=\"{}\">{ways}</form></li>",
            super::mark::one(policy["client"].as_str().unwrap_or(agent.get("name"))),
            cut(agent.get("name"), 80),
            agent.get::<Id, _>("id")
        )) {
            break;
        }
        shown += 1;
    }
    let more = if rows.full || agents.len() > 100 {
        let next = start.saturating_add(shown);
        format!("<p class=\"more\"><a href=\"?start={next}\">More agents</a></p>")
    } else {
        String::new()
    };
    let rows = if rows.html.is_empty() {
        "<p>No agent is connected for you yet.</p>".into()
    } else {
        format!("<ul class=\"rows\">{}</ul>", rows.html)
    };
    let main = format!(
        "<div class=\"bar\"><p><a href=\"/\">← Back to home</a></p></div>
<section class=\"card\">{}<h1>Your agents</h1><p>An allowed agent creates issues, changes what is yours or its own, and finishes what is assigned to it, with proof. You can undo that, or reopen the issue once Slack has told somebody about it.</p><p>If you require your approval, it only comments, asks, starts its own issues and hands them in for review. It suggests every other change to you, or leaves it to you.</p><p>Allow an agent to save new pages and edit yours without review. A private page or fact also needs private access. Requiring your approval pauses this permission.</p>{rows}{more}</section>",
        note(message)
    );
    Ok(layout(status, "Your agents", " class=\"wide\"", &main))
}

pub(super) async fn save(State(app): AppRef, request: Request) -> Response {
    let run = async {
        let (parts, form) = submitted(&app, request).await?;
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(home::front(PATH).post(&app, &parts, &form).await);
        };
        if !csrf_valid(&app, &holder(&caller), PATH, &form.csrf) {
            let message = "This page was open too long. Decide again.";
            return list(&app, &caller, 0, 403, Some(message)).await;
        }
        let agent = form.agent.ok_or(ErrorCode::InvalidInput)?;
        // Working alone is the default, so allowing it clears what restricted it.
        let issues = &["commit", "complete"][..];
        let pages = &["pages"][..];
        let (op, clear, policy) = match form.action.as_str() {
            "ask" => (
                "agent.restrict",
                issues,
                serde_json::json!({ "commit": false }),
            ),
            "alone" => ("agent.allow", issues, serde_json::json!({})),
            "pages" => ("agent.allow", pages, serde_json::json!({ "pages": true })),
            "suggest" => ("agent.restrict", pages, serde_json::json!({})),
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
            "UPDATE actors SET policy=(policy-$5::text[])||$4,rev=rev+1,updated_at=clock_timestamp()
             WHERE workspace_id=$1 AND id=$2 AND owner_id=$3 AND kind='agent' AND enabled AND archived_at IS NULL",
        )
        .bind(p.workspace)
        .bind(agent)
        .bind(p.actor)
        .bind(policy)
        .bind(clear)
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
        tracing::info!(target: "security", workspace = %p.workspace, actor = %p.actor, %agent, op, "agent rights");
        Ok(redirect(PATH))
    };
    run.await.unwrap_or_else(failed)
}
