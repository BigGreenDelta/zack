//! Where a person lets a computer start work by itself. Only this page switches it on, and only for
//! a person in their browser: an operation would let an agent do it. See docs/RUNNER.md.
use super::*;

const PATH: &str = "/runner";
const INTRO: &str =
    "<h1>Sign in to decide this</h1><p>Only you can let a computer start work by itself.</p>";

fn sign_in(path: &str) -> SignIn<'_> {
    SignIn {
        path,
        intro: INTRO,
        front: false,
    }
}
/// What `zack runner on` asks for. It is in the address, so the sign-in keeps it.
#[derive(Deserialize)]
struct Asked {
    connection: Id,
    project: Id,
    folder: String,
}
/// A full path that a person can read. Nothing in it may hide a part of it.
fn readable(folder: &str) -> bool {
    folder.starts_with('/')
        && (2..=1024).contains(&folder.len())
        && !folder.split('/').any(|part| part == "..")
        && crate::spelled(folder) == folder
        && !folder.chars().any(char::is_control)
}

pub(super) async fn show(State(app): AppRef, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let path = parts.uri.path_and_query().map_or(PATH, |p| p.as_str());
    let run = async {
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(sign_in(path).show(&app, &parts, 200, None));
        };
        let asked = axum::extract::Query::<Asked>::try_from_uri(&parts.uri).ok();
        page(&app, &caller, asked.as_deref(), 200, None).await
    };
    run.await.unwrap_or_else(failed)
}

/// The installations of this person's own agents. The binds are workspace and person.
const MINE: &str = "FROM connections c JOIN actors a ON a.workspace_id=c.workspace_id AND a.id=c.actor_id
     WHERE c.workspace_id=$1 AND a.owner_id=$2 AND a.kind='agent' AND a.enabled AND a.archived_at IS NULL
       AND c.revoked_at IS NULL AND c.archived_at IS NULL";

async fn page(
    app: &App,
    caller: &Caller,
    asked: Option<&Asked>,
    status: u16,
    message: Option<&str>,
) -> Result<Response, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let token = csrf(app, &holder(caller), PATH);
    let form = |fields: &[(&str, &str)], action: &str, label: &str| {
        let hidden = fields.iter().fold(String::new(), |mut all, (name, value)| {
            let _ = write!(
                all,
                "<input type=\"hidden\" name=\"{name}\" value=\"{}\">",
                tagless(value)
            );
            all
        });
        format!(
            "<form class=\"bar\" method=\"post\" action=\"{PATH}\"><input type=\"hidden\" name=\"csrf\" value=\"{token}\">{hidden}<button name=\"action\" value=\"{action}\">{label}</button></form>"
        )
    };

    let mut main = "<div class=\"bar\"><p><a href=\"/\">← Back to home</a></p></div>".to_owned();
    if let Some(asked) = asked {
        let row = sqlx::query(&format!(
            "SELECT a.name,coalesce(c.host,c.device_label) AS computer,
               (SELECT q.name FROM projects q WHERE q.workspace_id=$1 AND q.id=$4 AND q.archived_at IS NULL) AS project
             {MINE} AND c.id=$3"
        ))
        .bind(p.workspace)
        .bind(p.actor)
        .bind(asked.connection)
        .bind(asked.project)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db)?;
        let project = row
            .as_ref()
            .and_then(|r| r.get::<Option<&str>, _>("project"));
        let card = match (&row, project) {
            (Some(row), Some(project)) if readable(&asked.folder) => {
                let (agent, computer) = (cut(row.get("name"), 80), cut(row.get("computer"), 80));
                let (connection, id) = (asked.connection.to_string(), asked.project.to_string());
                let fields = [
                    ("connection", &*connection),
                    ("project", &*id),
                    ("folder", &*asked.folder),
                ];
                format!(
                    "<h1>Let {agent} start work by itself?</h1><p>On <b>{computer}</b>, for the project <b>{}</b>, in this folder:</p><p><code>{}</code></p><p>When you assign an issue of this project to {agent} and move it to Todo, it starts there without another question, one issue at a time. It works in a copy of the repository beside yours, runs as you on that computer and hands in for you to look at. It does not merge or release.</p>{}<p class=\"fine\">You can turn it off here at any time, or with zack runner stop on that computer.</p>",
                    cut(project, 180),
                    tagless(&asked.folder),
                    form(&fields, "allow", "Allow")
                )
            }
            _ => "<h1>This cannot be allowed</h1><p>The computer is signed out, belongs to somebody else, or the project is gone. Run zack runner on again on your computer.</p>".into(),
        };
        let _ = write!(main, "<section class=\"card\">{card}</section>");
    }

    let rows = sqlx::query(&format!(
        "SELECT c.id,c.starts_work,a.name,coalesce(c.host,c.device_label) AS computer {MINE}
           AND (c.starts_work OR EXISTS(SELECT FROM work_folders f WHERE f.workspace_id=$1 AND f.connection_id=c.id))
         ORDER BY computer,a.name,c.id LIMIT 50"
    ))
    .bind(p.workspace)
    .bind(p.actor)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    let mut computers = Bounded::new(12_000);
    for row in &rows {
        let id: Id = row.get("id");
        let connection = id.to_string();
        let (state, action, label) = match row.get("starts_work") {
            true => ("On", "computer_off", "Turn off"),
            false => ("Off", "computer_on", "Turn on"),
        };
        let mut piece = format!(
            "<li><div><span><b>{} on {}</b><small>{state}</small></span>{}</div></li>",
            cut(row.get("name"), 80),
            cut(row.get("computer"), 80),
            form(&[("connection", &connection)], action, label)
        );
        let folders = sqlx::query(
            "SELECT f.project_id,f.folder,p.name FROM work_folders f
             JOIN projects p ON p.workspace_id=f.workspace_id AND p.id=f.project_id
             WHERE f.workspace_id=$1 AND f.connection_id=$2 ORDER BY p.name,p.id LIMIT 50",
        )
        .bind(p.workspace)
        .bind(id)
        .fetch_all(&mut *tx)
        .await
        .map_err(db)?;
        for folder in &folders {
            let project = folder.get::<Id, _>("project_id").to_string();
            let fields = [("connection", &*connection), ("project", &*project)];
            let _ = write!(
                piece,
                "<li><div><span>{}<small>{}</small></span>{}</div></li>",
                cut(folder.get("name"), 120),
                tagless(folder.get("folder")),
                form(&fields, "forget", "Remove")
            );
        }
        if !computers.push(&piece) {
            break;
        }
    }
    let computers = match rows.is_empty() {
        true => "<p>No computer starts work by itself. To set one up, run <code>zack runner on</code> in the folder of a project there.</p>".into(),
        false => format!("<ul class=\"rows\">{}</ul>", computers.html),
    };
    let _ = write!(
        main,
        "<section class=\"card\">{}<h2>Computers that start work by themselves</h2>{computers}</section>",
        if asked.is_none() {
            note(message)
        } else {
            String::new()
        }
    );

    let rows = sqlx::query(
        "SELECT p.id,p.name,p.starts_work FROM projects p WHERE p.workspace_id=$1 AND p.archived_at IS NULL
           AND (p.starts_work OR EXISTS(SELECT FROM work_folders f WHERE f.workspace_id=$1 AND f.project_id=p.id))
         ORDER BY p.name,p.id LIMIT 50",
    )
    .bind(p.workspace)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    drop(tx);
    if !rows.is_empty() {
        let mut projects = Bounded::new(12_000);
        for row in &rows {
            let id = row.get::<Id, _>("id").to_string();
            let (state, action, label) = match row.get("starts_work") {
                true => ("On", "project_off", "Turn off"),
                false => ("Off", "project_on", "Turn on"),
            };
            let piece = format!(
                "<li><div><span><b>{}</b><small>{state}</small></span>{}</div></li>",
                cut(row.get("name"), 120),
                form(&[("project", &id)], action, label)
            );
            if !projects.push(&piece) {
                break;
            }
        }
        let _ = write!(
            main,
            "<section class=\"card\"><h2>Projects</h2><p>This counts for everybody. When a project is off, nothing starts in it on any computer, and what runs is stopped.</p><ul class=\"rows\">{}</ul></section>",
            projects.html
        );
    }
    Ok(layout(
        status,
        "Work that starts by itself",
        " class=\"wide\"",
        &main,
    ))
}

pub(super) async fn save(State(app): AppRef, request: Request) -> Response {
    let run = async {
        let (parts, form) = submitted(&app, request).await?;
        let Some(caller) = person(&app, &parts).await? else {
            let path = parts.uri.path_and_query().map_or(PATH, |p| p.as_str());
            return Ok(sign_in(path).post(&app, &parts, &form).await);
        };
        if !csrf_valid(&app, &holder(&caller), PATH, &form.csrf) {
            let message = "This page was open too long. Decide again.";
            return page(&app, &caller, None, 403, Some(message)).await;
        }
        let p = caller.principal;
        let mut tx = app.scoped(p.workspace, p.actor).await?;
        // Workspace first, the lock order every write uses.
        sqlx::query("SELECT id FROM workspaces WHERE id=$1 FOR UPDATE")
            .bind(p.workspace)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        let connection = || form.connection.ok_or(ErrorCode::InvalidInput);
        let project = || form.project.ok_or(ErrorCode::InvalidInput);
        let (op, subjects) = match form.action.as_str() {
            "allow" => {
                let (connection, project) = (connection()?, project()?);
                if !readable(&form.folder) {
                    return Err(ErrorCode::InvalidInput);
                }
                computer(&mut tx, &caller, connection, true).await?;
                switch(&mut tx, &caller, project, true).await?;
                sqlx::query(
                    "INSERT INTO work_folders(workspace_id,connection_id,project_id,creator_id,folder) VALUES($1,$2,$3,$4,$5)
                     ON CONFLICT (workspace_id,connection_id,project_id)
                     DO UPDATE SET folder=EXCLUDED.folder,creator_id=EXCLUDED.creator_id,created_at=now()",
                )
                .bind(p.workspace)
                .bind(connection)
                .bind(project)
                .bind(p.actor)
                .bind(&form.folder)
                .execute(&mut *tx)
                .await
                .map_err(db)?;
                let subjects = vec![("connection", connection), ("project", project)];
                ("runner.allow", subjects)
            }
            "forget" => {
                let (connection, project) = (connection()?, project()?);
                owned(&mut tx, &caller, connection).await?;
                sqlx::query("DELETE FROM work_folders WHERE workspace_id=$1 AND connection_id=$2 AND project_id=$3")
                    .bind(p.workspace)
                    .bind(connection)
                    .bind(project)
                    .execute(&mut *tx)
                    .await
                    .map_err(db)?;
                let subjects = vec![("connection", connection), ("project", project)];
                ("runner.forget", subjects)
            }
            action @ ("computer_on" | "computer_off") => {
                let (on, id) = (action == "computer_on", connection()?);
                computer(&mut tx, &caller, id, on).await?;
                let op = if on { "runner.on" } else { "runner.off" };
                (op, vec![("connection", id)])
            }
            action @ ("project_on" | "project_off") => {
                let (on, id) = (action == "project_on", project()?);
                switch(&mut tx, &caller, id, on).await?;
                let op = if on { "runner.on" } else { "runner.off" };
                (op, vec![("project", id)])
            }
            _ => return Err(ErrorCode::InvalidInput),
        };
        let by = Some(p.connection);
        let hint = oauth::record(&mut tx, p.workspace, p.actor, by, op, &subjects).await?;
        tx.commit().await.map_err(db)?;
        app.core.publish_hint(hint);
        tracing::info!(target: "security", workspace = %p.workspace, actor = %p.actor, op, "work that starts by itself");
        Ok(redirect(PATH))
    };
    run.await.unwrap_or_else(failed)
}
/// Whether this is an installation of one of the caller's own agents.
async fn owned(tx: &mut Tx<'_>, caller: &Caller, connection: Id) -> Result<(), ErrorCode> {
    let p = caller.principal;
    let mine: bool = sqlx::query_scalar(&format!("SELECT EXISTS(SELECT {MINE} AND c.id=$3)"))
        .bind(p.workspace)
        .bind(p.actor)
        .bind(connection)
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?;
    mine.then_some(()).ok_or(ErrorCode::NotFound)
}
async fn computer(tx: &mut Tx<'_>, caller: &Caller, id: Id, on: bool) -> Result<(), ErrorCode> {
    owned(tx, caller, id).await?;
    sqlx::query("UPDATE connections SET starts_work=$3 WHERE workspace_id=$1 AND id=$2")
        .bind(caller.principal.workspace)
        .bind(id)
        .bind(on)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    Ok(())
}
/// Every person of the workspace may do this, as with everything else about a project.
async fn switch(tx: &mut Tx<'_>, caller: &Caller, id: Id, on: bool) -> Result<(), ErrorCode> {
    let changed = sqlx::query(
        "UPDATE projects SET starts_work=$3 WHERE workspace_id=$1 AND id=$2 AND archived_at IS NULL",
    )
    .bind(caller.principal.workspace)
    .bind(id)
    .bind(on)
    .execute(&mut **tx)
    .await
    .map_err(db)?
    .rows_affected();
    (changed == 1).then_some(()).ok_or(ErrorCode::NotFound)
}
