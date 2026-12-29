//! Where a person lets a computer start work by itself. Only this page switches it on, and only for
//! a person in their browser: an operation would let an agent do it. See docs/RUNNER.md.
use super::*;

const PATH: &str = "/runner";
/// The installations of this person's own agents. The binds are workspace and person.
const MINE: &str = "FROM connections c JOIN actors a ON a.workspace_id=c.workspace_id AND a.id=c.actor_id
     WHERE c.workspace_id=$1 AND a.owner_id=$2 AND a.kind='agent' AND a.enabled AND a.archived_at IS NULL
       AND c.revoked_at IS NULL AND c.archived_at IS NULL";

fn sign_in(parts: &Parts) -> SignIn<'_> {
    SignIn {
        path: parts.uri.path_and_query().map_or(PATH, |p| p.as_str()),
        intro: Words(|| format!("<h1>{}</h1>", t!("html.sign_in_to_decide"))),
        front: false,
        kept: String::new(),
    }
}
/// What `zack runner on` asks for. It is in the address, so the sign-in keeps it.
#[derive(Deserialize)]
struct Asked {
    connection: Id,
    project: Id,
    folder: String,
}
/// A full path of which a person sees everything.
fn readable(folder: &str) -> bool {
    folder.starts_with('/')
        && (2..=1024).contains(&folder.len())
        && !folder.split('/').any(|part| part == "..")
        && crate::spelled(folder) == folder
        && !folder.chars().any(char::is_control)
}
/// `text` stands before the button.
fn button(token: &str, text: &str, fields: &[(&str, &str)], button: &str) -> String {
    let mut form = format!(
        "<form class=\"bar\" method=\"post\" action=\"{PATH}\">{text}<input type=\"hidden\" name=\"csrf\" value=\"{token}\">"
    );
    for (name, value) in fields {
        let value = tagless(value);
        let _ = write!(
            form,
            "<input type=\"hidden\" name=\"{name}\" value=\"{value}\">"
        );
    }
    form + "<button name=\"action\" " + button + "</button></form>"
}
fn switch(token: &str, text: &str, field: (&str, &str), on: bool) -> String {
    let press = match on {
        false => format!("value=\"on\">{}", t!("push.turn_on")),
        true => format!("value=\"off\">{}", t!("push.turn_off")),
    };
    let form = button(token, text, &[field], &press);
    format!("<li>{form}</li>")
}

pub(super) async fn show(State(app): AppRef, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        match person(&app, &parts).await? {
            Some(caller) => {
                let asked = axum::extract::Query::<Asked>::try_from_uri(&parts.uri).ok();
                page(&app, &caller, asked.as_deref()).await
            }
            None => Ok(sign_in(&parts).show(&app, &parts, 200, None)),
        }
    };
    run.await.unwrap_or_else(failed)
}

async fn page(app: &App, caller: &Caller, asked: Option<&Asked>) -> Result<Response, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let token = csrf(app, &holder(caller), PATH);
    let mut main = format!(
        "<div class=\"bar\"><p><a href=\"/\">{}</a></p></div>",
        t!("agents.back_to_home")
    );
    if let Some(asked) = asked.filter(|a| readable(&a.folder)) {
        let row = sqlx::query(&format!(
            "SELECT m.*,q.name AS project FROM (SELECT a.name AS agent,a.policy->>'work_from'='anyone' AS open,coalesce(c.host,c.device_label) AS computer {MINE} AND c.id=$3) m
             JOIN projects q ON q.workspace_id=$1 AND q.id=$4 AND q.archived_at IS NULL"
        ))
        .bind(p.workspace)
        .bind(p.actor)
        .bind(asked.connection)
        .bind(asked.project)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db)?
        .ok_or(ErrorCode::NotFound)?;
        let agent = cut(row.get("agent"), 80);
        let open = row.get::<Option<bool>, _>("open") == Some(true);
        let starts = match open {
            true => t!("runner.starts_for_anybody", agent = agent),
            false => t!("runner.starts_for_you", agent = agent),
        };
        let ids = [asked.connection.to_string(), asked.project.to_string()];
        let fields = [
            ("connection", &*ids[0]),
            ("project", &ids[1]),
            ("folder", &asked.folder),
        ];
        let project = format!("<b>{}</b>", cut(row.get("project"), 180));
        let logo = mark::one(row.get("agent"));
        let place = mark::known(row.get("computer"));
        let computer = format!("<b>{place}{}</b>", cut(row.get("computer"), 80));
        let allow = format!("class=\"p\" value=\"allow\">{}", t!("runner.allow"));
        let _ = write!(
            main,
            "<section class=\"card\"><h1>{logo}{w0}</h1><p>{w1}</p><p><code>{}</code></p><p>{starts} {w2}</p><p>{w3}</p><p>{w4}</p>{}</section>",
            tagless(&asked.folder),
            button(&token, "", &fields, &allow),
            w0 = t!("runner.let_start_work", agent = agent),
            w1 = t!("runner.on", project = project, computer = computer),
            w2 = t!("runner.works_in_its_own_copy", agent = agent),
            w3 = t!("runner.this_turns_the_project_on"),
            w4 = t!("runner.conversation_stays")
        );
    }
    let rows = sqlx::query(&format!(
        "SELECT m.*,f.folder,q.id AS project_id,q.name AS project,q.starts_work AS project_on
         FROM (SELECT c.id,c.starts_work,c.passes_on,a.name AS agent,coalesce(c.host,c.device_label) AS computer {MINE}) m
         JOIN work_folders f ON f.workspace_id=$1 AND f.connection_id=m.id
         JOIN projects q ON q.workspace_id=$1 AND q.id=f.project_id AND q.archived_at IS NULL
         ORDER BY m.agent,m.computer,m.id,q.name,q.id LIMIT 100"
    ))
    .bind(p.workspace)
    .bind(p.actor)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    let mut list = Bounded::new(24_000);
    let mut last = None;
    for row in &rows {
        let id: Id = row.get("id");
        if last.replace(id) != Some(id) {
            let (connection, on) = (id.to_string(), row.get("starts_work"));
            let logo = mark::one(row.get("agent"));
            let title = t!(
                "runner.on",
                project = cut(row.get("agent"), 80),
                computer = format!(
                    "{}{}",
                    mark::known(row.get("computer")),
                    cut(row.get("computer"), 80)
                )
            );
            let title = format!("<p><b>{logo}{title}</b></p>");
            list.push(&switch(&token, &title, ("connection", &connection), on));
            if on {
                let passes: bool = row.get("passes_on");
                let text = match passes {
                    true => t!("resume.another_goes_on"),
                    false => t!("resume.it_waits"),
                };
                let ways = [
                    format!("value=\"pass\">{}", t!("resume.let_another_go_on")),
                    format!("value=\"wait\">{}", t!("resume.let_it_wait")),
                ];
                let text = format!("<p><small>{text}</small></p>");
                let fields = [("connection", &*connection)];
                let form = button(&token, &text, &fields, &ways[usize::from(passes)]);
                list.push(&format!("<li>{form}</li>"));
            }
        }
        let project = row.get::<Id, _>("project_id").to_string();
        let name = format!(
            "<p>{}<small>{} · {}</small></p>",
            cut(row.get("project"), 120),
            tagless(row.get("folder")),
            t!("runner.for_everybody")
        );
        let on = row.get("project_on");
        list.push(&switch(&token, &name, ("project", &project), on));
    }
    // Everybody can stop a project, also one that runs only on the computers of others.
    let others = sqlx::query(&format!(
        "SELECT q.id,q.name FROM projects q WHERE q.workspace_id=$1 AND q.starts_work AND q.archived_at IS NULL
         AND EXISTS(SELECT 1 FROM work_folders f WHERE f.workspace_id=$1 AND f.project_id=q.id)
         AND NOT EXISTS(SELECT 1 FROM work_folders f JOIN (SELECT c.id {MINE}) m ON m.id=f.connection_id
             WHERE f.workspace_id=$1 AND f.project_id=q.id)
         ORDER BY q.name,q.id LIMIT 100"
    ))
    .bind(p.workspace)
    .bind(p.actor)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    for row in &others {
        let project = row.get::<Id, _>("id").to_string();
        let name = format!(
            "<p>{}<small>{} · {}</small></p>",
            cut(row.get("name"), 120),
            t!("runner.on_a_computer_of_somebody"),
            t!("runner.for_everybody")
        );
        list.push(&switch(&token, &name, ("project", &project), true));
    }
    let list = match rows.is_empty() && others.is_empty() {
        true => format!("<p>{}</p>", t!("runner.run_in_the_folder")),
        false => format!(
            "<ul class=\"rows\">{}</ul><p>{}</p>",
            list.html,
            t!("runner.conversation_stays")
        ),
    };
    let _ = write!(
        main,
        "<section class=\"card\"><h2>{}</h2>{list}</section>",
        t!("runner.work_that_starts_by_itself")
    );
    Ok(layout(
        200,
        t!("runner.automatic_start"),
        " class=\"wide\"",
        &main,
    ))
}

pub(super) async fn save(State(app): AppRef, request: Request) -> Response {
    let run = async {
        let (parts, form) = submitted(&app, request).await?;
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(sign_in(&parts).post(&app, &parts, &form).await);
        };
        if !csrf_valid(&app, &holder(&caller), PATH, &form.csrf) {
            return Err(ErrorCode::Forbidden);
        }
        let passes = matches!(form.action.as_str(), "pass" | "wait");
        let (allow, on) = match form.action.as_str() {
            "allow" => (true, true),
            "on" | "pass" => (false, true),
            "off" | "wait" => (false, false),
            _ => return Err(ErrorCode::InvalidInput),
        };
        let project_id: Option<Id> = form.project.parse().ok();
        // This is about a computer and nothing else.
        if passes && (form.connection.is_none() || project_id.is_some()) {
            return Err(ErrorCode::InvalidInput);
        }
        if allow && (form.connection.is_none() || project_id.is_none() || !readable(&form.folder)) {
            return Err(ErrorCode::InvalidInput);
        }
        let p = caller.principal;
        let mut tx = app.scoped(p.workspace, p.actor).await?;
        // Workspace first, the lock order every write uses.
        sqlx::query("SELECT id FROM workspaces WHERE id=$1 FOR UPDATE")
            .bind(p.workspace)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        let mut subjects = vec![];
        // Everybody decides about a project, and only the person of its agent about a computer.
        let column = if passes { "passes_on" } else { "starts_work" };
        let computer = format!(
            "UPDATE connections SET {column}=$4 WHERE workspace_id=$1 AND id=(SELECT c.id {MINE} AND c.id=$3)"
        );
        let project = "UPDATE projects SET starts_work=$4 WHERE workspace_id=$1 AND $2::uuid IS NOT NULL AND id=$3 AND archived_at IS NULL";
        for (kind, id, sql) in [
            ("connection", form.connection, &*computer),
            ("project", project_id, project),
        ] {
            let Some(id) = id else { continue };
            let done = sqlx::query(sql)
                .bind(p.workspace)
                .bind(p.actor)
                .bind(id)
                .bind(on)
                .execute(&mut *tx)
                .await
                .map_err(db)?;
            if done.rows_affected() != 1 {
                return Err(ErrorCode::NotFound);
            }
            subjects.push((kind, id));
        }
        if allow {
            sqlx::query(
                "INSERT INTO work_folders(workspace_id,connection_id,project_id,creator_id,folder) VALUES($1,$2,$3,$4,$5)
                 ON CONFLICT (workspace_id,connection_id,project_id) DO UPDATE SET folder=$5,creator_id=$4,created_at=now()",
            )
            .bind(p.workspace)
            .bind(form.connection)
            .bind(project_id)
            .bind(p.actor)
            .bind(&form.folder)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        }
        let op = match (passes, on) {
            (true, true) => "runner.passes",
            (true, false) => "runner.waits",
            (false, true) => "runner.on",
            (false, false) => "runner.off",
        };
        let by = Some(p.connection);
        let hint = oauth::record(&mut tx, p.workspace, p.actor, by, op, &subjects).await?;
        tx.commit().await.map_err(db)?;
        app.core.publish_hint(hint);
        Ok(redirect(PATH))
    };
    run.await.unwrap_or_else(failed)
}
