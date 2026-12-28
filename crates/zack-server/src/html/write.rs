//! What a person writes on a phone: a new issue, its fields, its status and a comment.
//!
//! A form is sent once however often it is tapped, because its token names the write. What
//! somebody typed always comes back with an error. A field is only written when it was
//! changed here, so an agent that works on the same issue is not overwritten and does not
//! get in the way.
use super::{home::*, lists::*, long::*, *};
use sqlx::postgres::PgRow;
use zack_core::access::open_sql;
use zack_proto::{
    Fields, IssueCommentInput, IssueCreateInput, IssueTransitionInput, IssueUpdateInput, Mode,
    Patch, Priority, Scope, Status,
};

pub(super) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/issues/new", routing::get(blank).post(create))
        .route("/issues/{id}/edit", routing::get(edit).post(save))
        .route("/issues/{id}/status", routing::get(back).post(step))
        .route("/issues/{id}/comments", routing::get(back).post(remark))
}
/// The address of a form that was sent, opened again.
async fn back(Path(id): Path<String>) -> Response {
    issue_path(&id).map_or_else(missing, |path| redirect(&path))
}

const TITLE: usize = 180;
/// What Core takes for the text of an issue and of a comment.
const TEXT: usize = 4_000;

#[derive(Deserialize, Default)]
#[serde(default)]
pub(super) struct Entry {
    pub csrf: String,
    pub title: String,
    pub text: String,
    project: String,
    assignee: String,
    priority: String,
    private: String,
    status: String,
    /// The status the page showed.
    was: String,
    /// Digests of the fields as the page showed them.
    seen: String,
    // For a wiki page.
    pub rev: String,
    pub part: String,
}
/// A form of ours: who sent it, or the answer for somebody who is not signed in. `keep`
/// picks what must not get lost then.
pub(super) async fn entry(
    app: &Arc<App>,
    request: Request,
    path: &str,
    keep: impl Fn(&Entry) -> String,
) -> Result<Result<(Caller, Entry), Response>, ErrorCode> {
    let (parts, body) = posted(app, request).await?;
    if let Some(caller) = person(app, &parts).await? {
        return Ok(Ok((caller, fields(&parts.headers, &body).await?)));
    }
    let form: Form = fields(&parts.headers, &body).await?;
    if matches!(form.action.as_str(), "email" | "verify") {
        return Ok(Err(front(path).post(app, &parts, &form).await));
    }
    let entry: Entry = fields(&parts.headers, &body).await?;
    Ok(Err(asleep(app, &parts, path, &keep(&entry))))
}
/// The key of a write. The same form gives the same one.
pub(super) fn once(csrf: &str, step: &str) -> String {
    let digest = sha256(format!("{step}\n{csrf}").as_bytes());
    format!("page:{}", hex::encode(digest))
}
/// The id of what a form creates. The same form gives the same one.
fn born(app: &App, csrf: &str) -> Id {
    let tag = app.keys.mac("born", &[csrf.as_bytes()]);
    uuid::Builder::from_random_bytes(tag[..16].try_into().expect("a 32 byte tag")).into_uuid()
}
pub(super) async fn send(
    app: &App,
    caller: &Caller,
    input: Input,
    key: String,
) -> Result<api::Reply, ErrorCode> {
    let op = operation(input.name()).ok_or(ErrorCode::Unavailable)?;
    let deadline = Deadline::now() + DEADLINE;
    api::run(
        app,
        caller,
        op,
        input,
        Some(key),
        deadline,
        api::Source::Rest(None),
    )
    .await
}
pub(super) const STALE_FORM: &str =
    "This page was open too long. Your text is still here, send it again.";
pub(super) const LOST: &str = "Zack could not save this. Your text is still here, send it again.";
/// Somebody else decides about their agent.
fn waits() -> Response {
    let main = format!(
        "<article class=\"card\"><h1>Sent for approval</h1><p role=\"status\">This agent works for somebody else. That person decides whether it takes the work. Until then nothing changes.</p><a class=\"p\" href=\"/issues\">Open the issues</a>{BACK}</article>"
    );
    shell(200, "Sent for approval", Tab::Issues, &main)
}

// Choices

struct Choice {
    id: String,
    name: String,
}
/// As many options as a page has room for. The chosen one is always among them.
fn options(all: &[Choice], chosen: &str, none: &str, limit: usize) -> String {
    let mut out = format!("<option value=\"\">{none}</option>");
    for one in all {
        let on = one.id == chosen;
        let piece = format!(
            "<option value=\"{}\"{}>{}</option>",
            esc(&one.id),
            if on { " selected" } else { "" },
            fit(&one.name, 80)
        );
        if on || out.len() + piece.len() <= limit {
            out.push_str(&piece);
        }
    }
    out
}
/// Who can take an issue: this person, their agents, then everybody else and their agents.
async fn people(tx: &mut Tx<'_>, viewer: &Viewer, chosen: &str) -> Result<Vec<Choice>, ErrorCode> {
    let rows: Vec<(Id, String, Option<String>)> = sqlx::query_as(
        "SELECT a.id,a.name,o.name FROM actors a
         LEFT JOIN actors o ON o.workspace_id=a.workspace_id AND o.id=a.owner_id AND a.kind='agent'
         WHERE a.workspace_id=$1 AND (a.enabled AND a.archived_at IS NULL OR a.id=$3)
         ORDER BY a.id=$3 DESC NULLS LAST,a.id=$2 DESC,coalesce(a.owner_id=$2,false) DESC,a.kind='agent',lower(a.name),a.id LIMIT 100",
    )
    .bind(viewer.workspace)
    .bind(viewer.actor)
    .bind(chosen.parse::<Id>().ok())
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let name = |id: Id, name: String, owner: Option<String>| match owner {
        _ if id == viewer.actor => format!("{name} (you)"),
        Some(owner) => format!("{name}, agent of {owner}"),
        None => name,
    };
    Ok(rows
        .into_iter()
        .map(|(id, own, owner)| Choice {
            id: id.to_string(),
            name: name(id, own, owner),
        })
        .collect())
}
/// Projects by their latest work.
async fn projects(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    chosen: &str,
) -> Result<Vec<Choice>, ErrorCode> {
    let rows: Vec<(Id, String)> = sqlx::query_as(
        "SELECT p.id,p.name FROM projects p WHERE p.workspace_id=$1 AND (p.archived_at IS NULL OR p.id=$2)
         ORDER BY p.id=$2 DESC NULLS LAST,
           (SELECT max(i.updated_at) FROM issues i WHERE i.workspace_id=$1 AND i.project_id=p.id AND i.scope='workspace') DESC NULLS LAST,
           lower(p.name),p.id LIMIT 100",
    )
    .bind(viewer.workspace)
    .bind(chosen.parse::<Id>().ok())
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    Ok(rows
        .into_iter()
        .map(|(id, name)| Choice {
            id: id.to_string(),
            name,
        })
        .collect())
}
const PRIORITIES: [(&str, &str); 5] = [
    ("none", "None"),
    ("urgent", "Urgent"),
    ("high", "High"),
    ("medium", "Medium"),
    ("low", "Low"),
];

/// The fields of an issue, as text of a form.
#[derive(Default, Clone)]
struct Values {
    title: String,
    text: String,
    project: String,
    assignee: String,
    priority: String,
    private: bool,
}
impl Values {
    fn of(entry: &Entry) -> Self {
        Self {
            title: tidy(&entry.title).replace('\n', " ").trim().into(),
            text: tidy(&entry.text),
            project: entry.project.clone(),
            assignee: entry.assignee.clone(),
            priority: entry.priority.clone(),
            private: !entry.private.is_empty(),
        }
    }
    fn stored(row: &PgRow) -> Self {
        let id = |name: &str| {
            row.get::<Option<Id>, _>(name)
                .map_or(String::new(), |id| id.to_string())
        };
        Self {
            title: row.get("title"),
            text: tidy(&row.get::<Option<String>, _>("body").unwrap_or_default()),
            project: id("project_id"),
            assignee: id("assignee_id"),
            priority: row.get("priority"),
            private: row.get::<&str, _>("scope") == "private",
        }
    }
    fn each(&self) -> [&str; 5] {
        [
            &self.title,
            &self.text,
            &self.project,
            &self.assignee,
            &self.priority,
        ]
    }
    fn each_mut(&mut self) -> [&mut String; 5] {
        [
            &mut self.title,
            &mut self.text,
            &mut self.project,
            &mut self.assignee,
            &mut self.priority,
        ]
    }
    /// A short digest per field, to tell later which ones a person changed.
    fn digests(&self) -> [String; 5] {
        self.each()
            .map(|text| hex::encode(&sha256(text.trim().as_bytes())[..6]))
    }
    /// Why Core would refuse this.
    fn wrong(&self) -> Option<&'static str> {
        if self.title.is_empty() {
            Some("Give the issue a title.")
        } else if self.title.chars().count() > TITLE {
            Some("The title is too long. It can have 180 characters.")
        } else if self.text.chars().count() > TEXT {
            Some("The text is too long. It can have 4,000 characters.")
        } else {
            None
        }
    }
}
const NAMES: [&str; 5] = ["title", "text", "project", "assignee", "priority"];

/// The fields for title, text, assignee, project and priority. With an `issue` they change it.
async fn sheet(
    app: &App,
    caller: &Caller,
    issue: Option<(Id, i64, &Values)>,
    values: &Values,
    status: u16,
    message: Option<&str>,
) -> Result<Response, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let viewer = Viewer::load(&mut tx, p).await?;
    let people = people(&mut tx, &viewer, &values.assignee).await?;
    let projects = projects(&mut tx, &viewer, &values.project).await?;
    drop(tx);
    let path = match issue {
        Some((id, ..)) => format!("/issues/{id}/edit"),
        None => "/issues/new".into(),
    };
    let priority = PRIORITIES.map(|(code, name)| {
        let on = if code == values.priority {
            " selected"
        } else {
            ""
        };
        format!("<option value=\"{code}\"{on}>{name}</option>")
    });
    let mut main = note(message);
    if let Some((id, number, _)) = issue {
        let _ = write!(
            main,
            "<div class=\"bar\"><p><a href=\"/issues/{id}\">← Z-{number}</a></p></div>"
        );
    }
    let _ = write!(
        main,
        "<article class=\"card\"><h1>{}</h1><form method=\"post\" action=\"{path}\" data-keep=\"issue\"><input type=\"hidden\" name=\"csrf\" value=\"{}\">",
        match issue {
            Some((_, number, _)) => format!("Edit Z-{number}"),
            None => "New issue".into(),
        },
        csrf(app, &holder(caller), &path)
    );
    if let Some((.., shown)) = issue {
        let _ = write!(
            main,
            "<input type=\"hidden\" name=\"seen\" value=\"{}\">",
            shown.digests().join(".")
        );
    }
    let more = format!(
        "<label class=\"f\">Project<select class=\"t\" name=\"project\">{}</select></label><label class=\"f\">Priority<select class=\"t\" name=\"priority\">{}</select></label>",
        options(&projects, &values.project, "No project", 3_000),
        priority.concat()
    );
    let _ = write!(
        main,
        "<label class=\"f\">Title<input class=\"t\" type=\"text\" name=\"title\" value=\"{}\" maxlength=\"{TITLE}\" required enterkeyhint=\"{}\"{}></label><label class=\"f\">Details<textarea class=\"t\" name=\"text\" rows=\"4\" maxlength=\"{TEXT}\">\n{}</textarea></label><label class=\"f\">Assignee<select class=\"t\" name=\"assignee\">{}</select></label>",
        exact(&values.title),
        if issue.is_some() { "next" } else { "go" },
        if issue.is_some() { "" } else { " autofocus" },
        exact(&values.text),
        options(&people, &values.assignee, "Nobody", 3_500)
    );
    if issue.is_some() {
        let _ = write!(main, "{more}<button class=\"p\">Save changes</button>");
    } else {
        let _ = write!(
            main,
            "<details><summary>Project, priority, private</summary>{more}<label class=\"c\"><input type=\"checkbox\" name=\"private\" value=\"1\"{}><span>Private: only you and the agents you allow can read it</span></label></details><button class=\"p\">Create issue</button>",
            if values.private { " checked" } else { "" }
        );
    }
    main.push_str("</form></article>");
    let (title, tab) = match issue {
        Some(_) => ("Edit issue", Tab::Issues),
        None => ("New issue", Tab::New),
    };
    Ok(shell(status, title, tab, &main))
}
fn code<T: serde::de::DeserializeOwned>(text: &str) -> Option<T> {
    serde_json::from_value(Value::String(text.into())).ok()
}

// A new issue

async fn blank(State(app): AppRef, request: Request) -> Response {
    signed(&app, request, "/issues/new", async |caller, look| {
        let values = Values {
            project: look.project,
            priority: "none".into(),
            ..Values::default()
        };
        sheet(&app, &caller, None, &values, 200, None).await
    })
    .await
}
async fn create(State(app): AppRef, request: Request) -> Response {
    let run = async {
        let path = "/issues/new";
        let keep = |e: &Entry| format!("{}\n\n{}", e.title, e.text);
        let (caller, entry) = match entry(&app, request, path, keep).await? {
            Ok(sent) => sent,
            Err(reply) => return Ok(reply),
        };
        let values = Values::of(&entry);
        let again = async |status, message| {
            sheet(&app, &caller, None, &values, status, Some(message)).await
        };
        if !csrf_valid(&app, &holder(&caller), path, &entry.csrf) {
            return again(403, STALE_FORM).await;
        }
        if let Some(wrong) = values.wrong() {
            return again(400, wrong).await;
        }
        let id = born(&app, &entry.csrf);
        let text = values.text.trim_end();
        let input = IssueCreateInput {
            id,
            fields: Fields {
                title: values.title.clone(),
                body: Some(text.to_owned()).filter(|t| !t.trim().is_empty()),
                project: values.project.parse().ok(),
                side: None,
                priority: code::<Priority>(&values.priority),
                assignee: values.assignee.parse().ok(),
                parent: None,
                labels: None,
                milestone: None,
                cycle: None,
                scope: values.private.then_some(Scope::Private),
                stand: None,
                due_on: None,
                planned_on: None,
            },
            mode: Mode::Commit,
            evidence: None,
        };
        let key = once(&entry.csrf, "create");
        match send(&app, &caller, Input::IssueCreate(Box::new(input)), key).await {
            Ok(reply) if reply.staged() => Ok(waits()),
            Ok(_) => Ok(redirect(&format!("/issues/{id}#saved"))),
            // Sent before, then changed with the back button. The first one is there.
            Err(ErrorCode::IdempotencyConflict | ErrorCode::StaleRevision) => {
                again(
                    409,
                    "This issue was already created. Send it again to create another one.",
                )
                .await
            }
            Err(code) => again(code.http_status(), refusal(code, values.private)).await,
        }
    };
    run.await.unwrap_or_else(unread)
}
fn refusal(code: ErrorCode, private: bool) -> &'static str {
    match code {
        ErrorCode::Forbidden if private => {
            "A private issue can only go to you or to your own agents. Nothing was saved."
        }
        ErrorCode::Forbidden => "You may not change this. Nothing was saved.",
        ErrorCode::NotFound | ErrorCode::InvalidInput => {
            "Zack did not accept this. Check the project and the assignee. Nothing was saved."
        }
        ErrorCode::RateLimited => {
            "Too many changes in a short time. Wait a moment, then send it again."
        }
        _ => LOST,
    }
}

// Its fields

async fn stored(app: &App, caller: &Caller, id: Id) -> Result<PgRow, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let viewer = Viewer::load(&mut tx, p).await?;
    sqlx::query(&format!(
        "SELECT i.number,i.rev,i.title,i.body,i.status,i.priority,i.scope,i.project_id,i.assignee_id
         FROM issues i WHERE i.workspace_id=$1 AND i.id=$5 AND i.archived_at IS NULL AND {open}",
        open = open_sql("'issue'", "i.id")
    ))
    .bind(viewer.workspace)
    .bind(viewer.actor)
    .bind(viewer.owner)
    .bind(viewer.delegated)
    .bind(id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?
    .ok_or(ErrorCode::NotFound)
}
async fn edit(State(app): AppRef, Path(id): Path<String>, request: Request) -> Response {
    let Some(path) = issue_path(&id) else {
        return missing();
    };
    signed(&app, request, &format!("{path}/edit"), async |caller, _| {
        let id = id.parse().map_err(|_| ErrorCode::NotFound)?;
        let row = stored(&app, &caller, id).await?;
        let values = Values::stored(&row);
        let issue = Some((id, row.get("number"), &values));
        sheet(&app, &caller, issue, &values, 200, None).await
    })
    .await
}
/// Which fields this form changes, given what its page showed and what is stored now.
/// Fields it leaves alone take the stored value. The second list holds those that somebody
/// else changed to something different in the meantime.
fn changed(entry: &mut Values, seen: &str, now: &Values) -> (Vec<&'static str>, Vec<&'static str>) {
    let seen: Vec<&str> = seen.split('.').collect();
    let (sent, current) = (entry.digests(), now.digests());
    let (mut mine, mut both) = (vec![], vec![]);
    for (n, field) in entry.each_mut().into_iter().enumerate() {
        let shown = seen.get(n).copied().unwrap_or_default();
        if sent[n] == shown || sent[n] == current[n] {
            field.clone_from(&now.each()[n].to_owned());
        } else {
            mine.push(NAMES[n]);
            if current[n] != shown {
                both.push(NAMES[n]);
            }
        }
    }
    (mine, both)
}
async fn save(State(app): AppRef, Path(id): Path<String>, request: Request) -> Response {
    let run = async {
        let issue = issue_path(&id).ok_or(ErrorCode::NotFound)?;
        let id: Id = id.parse().map_err(|_| ErrorCode::NotFound)?;
        let path = format!("{issue}/edit");
        let keep = |e: &Entry| format!("{}\n\n{}", e.title, e.text);
        let (caller, entry) = match entry(&app, request, &path, keep).await? {
            Ok(sent) => sent,
            Err(reply) => return Ok(reply),
        };
        // An agent may write between the read and the write. Then look again.
        for _ in 0..3 {
            let row = stored(&app, &caller, id).await?;
            let now = Values::stored(&row);
            let mut values = Values::of(&entry);
            let (mine, both) = changed(&mut values, &entry.seen, &now);
            let shown = Some((id, row.get("number"), &now));
            let again = async |status, message: &str| {
                sheet(&app, &caller, shown, &values, status, Some(message)).await
            };
            if !csrf_valid(&app, &holder(&caller), &path, &entry.csrf) {
                return again(403, STALE_FORM).await;
            }
            if let Some(wrong) = values.wrong() {
                return again(400, wrong).await;
            }
            if !both.is_empty() {
                let message = format!(
                    "Somebody else changed the {} while you were writing. Your version is below. Save again to replace theirs.",
                    both.join(" and the ")
                );
                return again(409, &message).await;
            }
            if mine.is_empty() {
                return Ok(redirect(&format!("{issue}#saved")));
            }
            let has = |name| mine.contains(&name);
            let text = Some(values.text.trim_end().to_owned()).filter(|t| !t.trim().is_empty());
            let patch = Patch {
                title: has("title").then(|| values.title.clone()),
                body: has("text").then_some(text),
                project: has("project").then(|| values.project.parse().ok()),
                side: None,
                priority: code::<Priority>(&values.priority).filter(|_| has("priority")),
                assignee: has("assignee").then(|| values.assignee.parse().ok()),
                parent: None,
                labels: None,
                milestone: None,
                cycle: None,
                scope: None,
                stand: None,
                due_on: None,
                planned_on: None,
                renew_backlog: None,
            };
            let rev: i64 = row.get("rev");
            let input = IssueUpdateInput {
                id,
                expected: Rev::new(rev)?,
                patch,
                evidence: None,
            };
            let key = once(&entry.csrf, &format!("edit {rev}"));
            match send(&app, &caller, Input::IssueUpdate(Box::new(input)), key).await {
                Ok(reply) if reply.staged() => return Ok(waits()),
                Ok(_) => return Ok(redirect(&format!("{issue}#saved"))),
                Err(ErrorCode::StaleRevision) => {}
                Err(code) => return again(code.http_status(), refusal(code, now.private)).await,
            }
        }
        Err(ErrorCode::Unavailable)
    };
    run.await.unwrap_or_else(unread)
}

// Its status

const STEPS: [(&str, &str); 6] = [
    ("backlog", "Backlog"),
    ("todo", "Todo"),
    ("in_progress", "In progress"),
    ("in_review", "In review"),
    ("done", "Done"),
    ("canceled", "Canceled"),
];
/// The buttons below an issue. Closing it is one tap, and so is taking that back.
pub(super) fn steps(app: &App, caller: &Caller, id: Id, status: &str, open: bool) -> String {
    let path = format!("/issues/{id}/status");
    let mut out = format!(
        "<form method=\"post\" action=\"{path}\"><input type=\"hidden\" name=\"csrf\" value=\"{}\"><input type=\"hidden\" name=\"was\" value=\"{}\">",
        csrf(app, &holder(caller), &path),
        esc(status)
    );
    if open {
        out.push_str("<button class=\"p\" name=\"status\" value=\"done\">Mark as done</button><details><summary>Move to another status</summary><div class=\"moves\">");
        for (code, name) in STEPS {
            if code != status && code != "done" {
                let _ = write!(
                    out,
                    "<button name=\"status\" value=\"{code}\">{name}</button>"
                );
            }
        }
        out.push_str("</div></details>");
    } else {
        out.push_str("<button name=\"status\" value=\"todo\">Open it again</button>");
    }
    out + "</form>"
}
async fn step(State(app): AppRef, Path(id): Path<String>, request: Request) -> Response {
    let run = async {
        let issue = issue_path(&id).ok_or(ErrorCode::NotFound)?;
        let id: Id = id.parse().map_err(|_| ErrorCode::NotFound)?;
        let path = format!("{issue}/status");
        let (caller, entry) = match entry(&app, request, &issue, |_| String::new()).await? {
            Ok(sent) => sent,
            Err(reply) => return Ok(reply),
        };
        let again = async |status, message| {
            let written = Written {
                status: Some(status),
                message: Some(message),
                ..Written::default()
            };
            issue_page(&app, &caller, id, &Look::default(), written).await
        };
        if !csrf_valid(&app, &holder(&caller), &path, &entry.csrf) {
            return again(
                403,
                "This page was open too long. Nothing was changed, tap again.",
            )
            .await;
        }
        let to: Status = code(&entry.status).ok_or(ErrorCode::InvalidInput)?;
        for _ in 0..3 {
            let row = stored(&app, &caller, id).await?;
            let (now, rev): (&str, i64) = (row.get("status"), row.get("rev"));
            // The second tap, or somebody else was faster.
            if now == entry.status {
                return Ok(redirect(&issue));
            }
            if now != entry.was {
                return again(409, "The status changed while this page was open. This is the current one, your tap changed nothing.").await;
            }
            let input = IssueTransitionInput {
                id,
                expected: Rev::new(rev)?,
                status: to,
                evidence: None,
            };
            let key = once(&entry.csrf, &format!("{} {rev}", entry.status));
            match send(&app, &caller, Input::IssueTransition(Box::new(input)), key).await {
                Ok(_) => return Ok(redirect(&issue)),
                Err(ErrorCode::StaleRevision) => {}
                Err(ErrorCode::InvalidTransition) => {
                    return again(409, match to {
                        Status::Done => "This issue needs a review first. Move it to In review, then mark it as done.",
                        Status::InProgress => "Another open issue blocks this one. Close that one first.",
                        _ => "An issue cannot go from here to that status. Nothing was changed.",
                    })
                    .await;
                }
                Err(code) => {
                    return again(
                        code.http_status(),
                        "Zack could not save this. Nothing was changed, tap again.",
                    )
                    .await;
                }
            }
        }
        Err(ErrorCode::Unavailable)
    };
    run.await.unwrap_or_else(unread)
}

// A comment

pub(super) fn comment_form(app: &App, caller: &Caller, id: Id, text: &str) -> String {
    let path = format!("/issues/{id}/comments");
    format!(
        "<form method=\"post\" action=\"{path}\" data-keep=\"comment\"><input type=\"hidden\" name=\"csrf\" value=\"{}\"><label class=\"f\">Your comment<textarea class=\"t\" name=\"text\" rows=\"2\" maxlength=\"{TEXT}\" required>\n{}</textarea></label><button>Send comment</button></form>",
        csrf(app, &holder(caller), &path),
        exact(text)
    )
}
async fn remark(State(app): AppRef, Path(id): Path<String>, request: Request) -> Response {
    let run = async {
        let issue = issue_path(&id).ok_or(ErrorCode::NotFound)?;
        let id: Id = id.parse().map_err(|_| ErrorCode::NotFound)?;
        let path = format!("{issue}/comments");
        let keep = |e: &Entry| e.text.clone();
        let (caller, entry) = match entry(&app, request, &issue, keep).await? {
            Ok(sent) => sent,
            Err(reply) => return Ok(reply),
        };
        let text = tidy(&entry.text);
        let again = async |status, message| {
            let written = Written {
                status: Some(status),
                message: Some(message),
                text: text.clone(),
            };
            issue_page(&app, &caller, id, &Look::default(), written).await
        };
        if !csrf_valid(&app, &holder(&caller), &path, &entry.csrf) {
            return again(403, STALE_FORM).await;
        }
        if text.trim().is_empty() {
            return again(400, "Write a comment first.").await;
        }
        if text.trim().chars().count() > TEXT {
            return again(
                400,
                "The comment is too long. It can have 4,000 characters.",
            )
            .await;
        }
        let input = IssueCommentInput {
            id: born(&app, &entry.csrf),
            issue: id,
            body: text.trim().into(),
            evidence: None,
            link_pr: None,
        };
        let key = once(&entry.csrf, "comment");
        match send(&app, &caller, Input::IssueComment(Box::new(input)), key).await {
            Ok(_) => Ok(redirect(&format!("{issue}#saved"))),
            Err(ErrorCode::NotFound) => Err(ErrorCode::NotFound),
            Err(ErrorCode::IdempotencyConflict) => {
                again(409, "Your first version of this comment was already sent. Send again to add this one too.").await
            }
            Err(code) => again(code.http_status(), LOST).await,
        }
    };
    run.await.unwrap_or_else(unread)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_was_changed_here_is_written() {
        let shown = Values {
            title: "One".into(),
            text: "Text".into(),
            priority: "none".into(),
            ..Values::default()
        };
        let seen = shown.digests().join(".");
        // An agent rewrote the text, this person only the title.
        let now = Values {
            text: "Text of the agent".into(),
            ..shown.clone()
        };
        let mut form = Values {
            title: "Two".into(),
            ..shown.clone()
        };
        assert_eq!(changed(&mut form, &seen, &now), (vec!["title"], vec![]));
        assert_eq!(form.text, "Text of the agent");
        // Both rewrote the text.
        let mut form = Values {
            text: "Mine".into(),
            ..shown.clone()
        };
        assert_eq!(
            changed(&mut form, &seen, &now),
            (vec!["text"], vec!["text"])
        );
        assert_eq!(form.text, "Mine");
        // Both wrote the same, and a space at the end is no change.
        let mut form = Values {
            text: "Text of the agent\n".into(),
            ..shown
        };
        assert_eq!(changed(&mut form, &seen, &now), (vec![], vec![]));
    }
    #[test]
    fn the_chosen_option_is_always_there() {
        let all: Vec<_> = (0..200)
            .map(|n| Choice {
                id: n.to_string(),
                name: format!("<{n}>"),
            })
            .collect();
        let html = options(&all, "199", "Nobody", 500);
        assert!(html.contains("<option value=\"199\" selected>&lt;199&gt;</option>"));
        assert!(html.len() < 600 && html.starts_with("<option value=\"\">Nobody"));
    }
}
