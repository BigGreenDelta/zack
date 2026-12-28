//! What a person writes on a phone: a new issue, its fields, its status and a comment.
//!
//! A field is only written when it was changed here, so an agent that works on the same issue
//! is not overwritten and does not get in the way. What holds for all forms is in `form`.
use super::{form::*, home::*, lists::*, long::*, *};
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
async fn people(tx: &mut Tx<'_>, viewer: &Viewer, chosen: &[Id]) -> Result<Vec<Choice>, ErrorCode> {
    let rows: Vec<(Id, String, Option<String>)> = sqlx::query_as(
        "SELECT a.id,a.name,o.name FROM actors a
         LEFT JOIN actors o ON o.workspace_id=a.workspace_id AND o.id=a.owner_id AND a.kind='agent'
         WHERE a.workspace_id=$1 AND (a.enabled AND a.archived_at IS NULL OR a.id=ANY($3))
         ORDER BY a.id=ANY($3) DESC,a.id=$2 DESC,coalesce(a.owner_id=$2,false) DESC,a.kind='agent',lower(a.name),a.id LIMIT 100",
    )
    .bind(viewer.workspace)
    .bind(viewer.actor)
    .bind(chosen)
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
    chosen: &[Id],
) -> Result<Vec<Choice>, ErrorCode> {
    let rows: Vec<(Id, String)> = sqlx::query_as(
        "SELECT p.id,p.name FROM projects p WHERE p.workspace_id=$1 AND (p.archived_at IS NULL OR p.id=ANY($2))
         ORDER BY p.id=ANY($2) DESC,
           (SELECT max(i.updated_at) FROM issues i WHERE i.workspace_id=$1 AND i.project_id=p.id AND i.scope='workspace') DESC NULLS LAST,
           lower(p.name),p.id LIMIT 100",
    )
    .bind(viewer.workspace)
    .bind(chosen)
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
    fn base(&self) -> String {
        self.digests().join(".")
    }
    /// Without a title the first line of the details is the title.
    fn named(mut self) -> Self {
        let marks = |c: char| c.is_whitespace() || "#*->".contains(c);
        let text = self.text.trim_start();
        let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
        let first = first.trim_start_matches(marks).trim_end();
        if !self.title.is_empty() || first.is_empty() {
            return self;
        }
        if first.chars().count() <= TITLE {
            self.title = first.into();
            self.text = rest.trim_start_matches('\n').into();
        } else {
            // It goes on in the details, so nothing is lost.
            let start = runs(first, TITLE - 1).next().unwrap_or_default();
            self.title = format!("{}…", start.trim_end());
        }
        self
    }
    /// Why Core would refuse this.
    fn wrong(&self) -> Option<String> {
        if self.title.is_empty() {
            Some("Give the issue a title.".into())
        } else {
            too_long("title", &self.title, TITLE).or_else(|| too_long("text", &self.text, TEXT))
        }
    }
}
/// Nothing is cut silently. Whoever wrote too much gets all of it back and the numbers.
pub(super) fn too_long(name: &str, text: &str, limit: usize) -> Option<String> {
    let count = text.trim_end().chars().count();
    let digits = |n: usize| match (n / 1_000, n % 1_000) {
        (0, n) => n.to_string(),
        (thousands, rest) => format!("{thousands},{rest:03}"),
    };
    (count > limit).then(|| {
        format!(
            "The {name} is too long. It can have {} characters and has {}. Nothing was saved.",
            digits(limit),
            digits(count)
        )
    })
}
const NAMES: [&str; 5] = ["title", "details", "project", "assignee", "priority"];

/// The form for an issue. Without an `issue` it makes a new one.
struct Sheet<'a> {
    issue: Option<(Id, i64)>,
    values: &'a Values,
    /// Digests of what the person had in front of them.
    seen: String,
    /// The form that came back, and why.
    back: Option<(&'a Entry, Why)>,
    /// What is stored now, and the names of the fields where that is something else.
    theirs: Option<(&'a Values, Vec<&'static str>)>,
}
impl Sheet<'_> {
    async fn show(self, app: &App, caller: &Caller) -> Result<Response, ErrorCode> {
        let values = self.values;
        let stored = self.theirs.as_ref().map(|(stored, _)| *stored);
        let ids = |field: fn(&Values) -> &String| {
            let both = [Some(values), stored].into_iter().flatten();
            both.filter_map(|v| field(v).parse().ok())
                .collect::<Vec<Id>>()
        };
        let p = caller.principal;
        let mut tx = app.scoped(p.workspace, p.actor).await?;
        let viewer = Viewer::load(&mut tx, p).await?;
        let people = people(&mut tx, &viewer, &ids(|v| &v.assignee)).await?;
        let projects = projects(&mut tx, &viewer, &ids(|v| &v.project)).await?;
        drop(tx);
        let path = match self.issue {
            Some((id, _)) => format!("/issues/{id}/edit"),
            None => "/issues/new".into(),
        };
        let mut main = String::new();
        if let Some((_, why)) = &self.back {
            main.push_str(&why.note());
        }
        if let Some((id, number)) = self.issue {
            let _ = write!(
                main,
                "<div class=\"bar\"><p><a href=\"/issues/{id}\">← Z-{number}</a></p></div>"
            );
        }
        let _ = write!(
            main,
            "<article class=\"card\"><h1>{}</h1>",
            match self.issue {
                Some((_, number)) => format!("Edit Z-{number}"),
                None => "New issue".into(),
            }
        );
        // Both sides first, the button that decides between them after that.
        if let Some((stored, names)) = &self.theirs {
            let named = |all: &[Choice], id: &str| {
                let one = all.iter().find(|one| one.id == id);
                one.map_or("Nothing".into(), |one| fit(&one.name, 200))
            };
            main.push_str("<h2>Stored now</h2><dl>");
            for name in names {
                let value = match *name {
                    "title" => esc(&stored.title),
                    "details" if stored.text.trim().is_empty() => "Nothing".into(),
                    "details" => esc(&stored.text),
                    "project" => named(&projects, &stored.project),
                    "assignee" => named(&people, &stored.assignee),
                    _ => words(&stored.priority),
                };
                let _ = write!(
                    main,
                    "<dt>{}</dt><dd class=\"wrap\">{value}</dd>",
                    words(name)
                );
            }
            main.push_str("</dl><h2>Yours</h2>");
        }
        let why = self.back.as_ref();
        let _ = write!(
            main,
            "<form method=\"post\" action=\"{path}\" autocomplete=\"off\" data-keep=\"issue\"{}>{}",
            if why.is_some() { " data-sent" } else { "" },
            opening(
                app,
                caller,
                &path,
                why.and_then(|(entry, why)| why.once(entry))
            )
        );
        if self.issue.is_some() {
            main.push_str(&hidden("seen", &self.seen));
        }
        // A long text leaves less room for names. The chosen ones are always there.
        let room = 11_000_usize.saturating_sub(main.len() + typed(&values.text).len());
        let priority = PRIORITIES.map(|(code, name)| {
            let on = if code == values.priority {
                " selected"
            } else {
                ""
            };
            format!("<option value=\"{code}\"{on}>{name}</option>")
        });
        let more = format!(
            "<label class=\"f\">Project<select class=\"t\" name=\"project\">{}</select></label><label class=\"f\">Priority<select class=\"t\" name=\"priority\">{}</select></label>",
            options(
                &projects,
                &values.project,
                "No project",
                (room * 2 / 5).clamp(500, 3_000)
            ),
            priority.concat()
        );
        let new = self.issue.is_none();
        let _ = write!(
            main,
            "<label class=\"f\">Title<small>{}</small><input class=\"t\" type=\"text\" name=\"title\" value=\"{}\" enterkeyhint=\"next\"{}></label><label class=\"f\">Details<small>Up to 4,000 characters</small><textarea class=\"t\" name=\"text\" rows=\"4\">\n{}</textarea></label><label class=\"f\">Assignee<select class=\"t\" name=\"assignee\">{}</select></label>",
            if new {
                "Up to 180 characters. If empty, the first line of the details"
            } else {
                "Up to 180 characters"
            },
            exact(&values.title),
            if new && why.is_none() {
                " autofocus"
            } else {
                ""
            },
            typed(&values.text),
            options(
                &people,
                &values.assignee,
                "Nobody",
                (room * 3 / 5).clamp(500, 3_500)
            )
        );
        let sent = why.is_some_and(|(_, why)| why.sent);
        if let Some((id, _)) = self.issue {
            let _ = write!(
                main,
                "{more}<button class=\"p\">{}</button>",
                match (&self.theirs, sent) {
                    (_, true) => "Send as another one",
                    (Some(_), _) => "Replace theirs",
                    _ => "Save changes",
                }
            );
            if self.theirs.is_some() {
                let _ = write!(
                    main,
                    "<p class=\"more\"><a href=\"/issues/{id}\" data-drop>Keep what is stored</a></p>"
                );
            }
        } else {
            let _ = write!(
                main,
                "<details><summary>Project, priority, private</summary>{more}<label class=\"c\"><input type=\"checkbox\" name=\"private\" value=\"1\"{}><span>Private: only you and the agents you allow can read it</span></label></details><button class=\"p\">{}</button>",
                if values.private { " checked" } else { "" },
                if sent {
                    "Send as another one"
                } else {
                    "Create issue"
                }
            );
        }
        main.push_str("</form></article>");
        let (title, tab) = match self.issue {
            Some(_) => ("Edit issue", Tab::Issues),
            None => ("New issue", Tab::New),
        };
        let status = self.back.map_or(200, |(_, why)| why.status);
        Ok(shell(status, title, tab, &main))
    }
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
        let sheet = Sheet {
            issue: None,
            values: &values,
            seen: String::new(),
            back: None,
            theirs: None,
        };
        sheet.show(&app, &caller).await
    })
    .await
}
async fn create(State(app): AppRef, request: Request) -> Response {
    let path = "/issues/new";
    taken(&app, request, path, path, async |caller, entry| {
        let typed = Values::of(entry);
        let again = async |why| {
            let sheet = Sheet {
                issue: None,
                values: &typed,
                seen: String::new(),
                back: Some((entry, why)),
                theirs: None,
            };
            sheet.show(&app, caller).await
        };
        if let Some(why) = late(&app, caller, path, entry) {
            return again(why).await;
        }
        let values = typed.clone().named();
        if let Some(wrong) = values.wrong() {
            return again(Why::new(400, wrong)).await;
        }
        let (id, key) = (entry.born(caller, path), entry.key(caller, path));
        let first = before(&app, caller, &key).await?;
        // Within one sign-in Core gives the same answer to the same words.
        if first.is_none_or(|first| first.here) {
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
            match send(&app, caller, Input::IssueCreate(Box::new(input)), key).await {
                Ok(reply) if reply.staged() => return Ok(waits()),
                Ok(_) => return Ok(redirect(&format!("/issues/{id}#saved"))),
                Err(ErrorCode::IdempotencyConflict | ErrorCode::StaleRevision) => {}
                Err(code) => {
                    let why = Why::new(code.http_status(), refusal(code, values.private));
                    return again(why).await;
                }
            }
        }
        // Sent before. The first one is there, and it may have been changed since.
        let why = match stored(&app, caller, id).await {
            Ok(row) => {
                let now = Values::stored(&row);
                if now.digests() == values.digests() && now.private == values.private {
                    return Ok(redirect(&format!("/issues/{id}#saved")));
                }
                Why::sent(format!("/issues/{id}"), "Open the first one")
            }
            Err(ErrorCode::NotFound) => Why::sent("/issues".into(), "Open the issues"),
            Err(code) => return Err(code),
        };
        again(why).await
    })
    .await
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
        let sheet = Sheet {
            issue: Some((id, row.get("number"))),
            values: &values,
            seen: values.base(),
            back: None,
            theirs: None,
        };
        sheet.show(&app, &caller).await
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
    let (Some(issue), Ok(id)) = (issue_path(&id), id.parse::<Id>()) else {
        return missing();
    };
    let path = format!("{issue}/edit");
    taken(&app, request, &path, &path, async |caller, entry| {
        let typed = Values::of(entry);
        let key = entry.key(caller, &path);
        // An agent may write between the read and the write. Then look again.
        for _ in 0..3 {
            let row = stored(&app, caller, id).await?;
            let now = Values::stored(&row);
            let number = row.get("number");
            // As it was sent, and still compared with what the person saw first.
            let again = async |why| {
                let sheet = Sheet {
                    issue: Some((id, number)),
                    values: &typed,
                    seen: entry.seen.clone(),
                    back: Some((entry, why)),
                    theirs: None,
                };
                sheet.show(&app, caller).await
            };
            if let Some(why) = late(&app, caller, &path, entry) {
                return again(why).await;
            }
            let mut values = typed.clone();
            let (mine, both) = changed(&mut values, &entry.seen, &now);
            if let Some(wrong) = values.wrong() {
                return again(Why::new(400, wrong)).await;
            }
            let first = before(&app, caller, &key).await?;
            // The same words, or no change at all. What waits for somebody else gets its first
            // answer from Core again.
            if mine.is_empty() {
                return Ok(redirect(&format!("{issue}#saved")));
            }
            // Now the difference is on the page, so the next answer is about what is stored now.
            let differs = async |why, names| {
                let sheet = Sheet {
                    issue: Some((id, number)),
                    values: &values,
                    seen: now.base(),
                    back: Some((entry, why)),
                    theirs: Some((&now, names)),
                };
                sheet.show(&app, caller).await
            };
            if first.is_some_and(|first| !(first.here && first.staged)) {
                return differs(Why::sent(issue.clone(), "Open the issue"), mine).await;
            }
            if !both.is_empty() {
                let message = format!(
                    "Somebody else changed the {} while you were writing. Nothing was saved. Compare both, then decide.",
                    both.join(" and the ")
                );
                return differs(Why::new(409, message), both).await;
            }
            let has = |name| mine.contains(&name);
            let text = Some(values.text.trim_end().to_owned()).filter(|t| !t.trim().is_empty());
            let patch = Patch {
                title: has("title").then(|| values.title.clone()),
                body: has("details").then_some(text),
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
            let input = IssueUpdateInput {
                id,
                expected: Rev::new(row.get("rev"))?,
                patch,
                evidence: None,
            };
            match send(&app, caller, Input::IssueUpdate(Box::new(input)), key.clone()).await {
                Ok(reply) if reply.staged() => return Ok(waits()),
                Ok(_) => return Ok(redirect(&format!("{issue}#saved"))),
                Err(ErrorCode::IdempotencyConflict) => {
                    return differs(Why::sent(issue.clone(), "Open the issue"), mine).await;
                }
                Err(ErrorCode::StaleRevision) => {}
                Err(code) => {
                    let why = Why::new(code.http_status(), refusal(code, now.private));
                    return again(why).await;
                }
            }
        }
        Err(ErrorCode::Unavailable)
    })
    .await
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
/// The buttons below an issue. Closing it is one tap, and so is taking that back. `before` is
/// the status a closed one had.
pub(super) fn steps(
    app: &App,
    caller: &Caller,
    id: Id,
    (status, rev): (&str, i64),
    before: Option<&str>,
) -> String {
    let path = format!("/issues/{id}/status");
    let mut out = format!(
        "<form method=\"post\" action=\"{path}\" autocomplete=\"off\">{}{}",
        opening(app, caller, &path, None),
        hidden("rev", &rev.to_string())
    );
    if matches!(status, "done" | "canceled") {
        let to = before.unwrap_or("todo");
        let _ = write!(
            out,
            "<button name=\"status\" value=\"{}\">Open it again<small>Back to {}</small></button>",
            esc(to),
            words(to).to_lowercase()
        );
        return out + "</form>";
    }
    out.push_str("<button class=\"p\" name=\"status\" value=\"done\">Mark as done</button><details><summary>Move to another status</summary><div class=\"moves\">");
    for (code, name) in STEPS {
        if code != status && code != "done" {
            let _ = write!(
                out,
                "<button name=\"status\" value=\"{code}\">{name}</button>"
            );
        }
    }
    out + "</div></details></form>"
}
async fn step(State(app): AppRef, Path(id): Path<String>, request: Request) -> Response {
    let (Some(issue), Ok(id)) = (issue_path(&id), id.parse::<Id>()) else {
        return missing();
    };
    let path = format!("{issue}/status");
    taken(&app, request, &issue, &path, async |caller, entry| {
        let again = async |status, message: &str| {
            let written = Written {
                why: Some(Why::new(status, message)),
                ..Written::default()
            };
            issue_page(&app, caller, id, &Look::default(), written).await
        };
        if let Some(why) = late(&app, caller, &path, entry) {
            return again(
                why.status,
                "Nothing was changed yet. This is how the issue is now, tap again.",
            )
            .await;
        }
        let row = stored(&app, caller, id).await?;
        let (now, rev): (&str, i64) = (row.get("status"), row.get("rev"));
        let key = entry.key(caller, &path);
        let first = before(&app, caller, &key).await?;
        // The second tap, or somebody else was faster.
        if now == entry.status {
            return Ok(redirect(&issue));
        }
        if first.is_some() {
            return again(
                409,
                "You already sent this, and the issue changed after that. This is how it is now, your tap changed nothing.",
            )
            .await;
        }
        let moved = "The issue changed while this page was open. This is how it is now, your tap changed nothing.";
        if entry.rev != rev.to_string() {
            return again(409, moved).await;
        }
        let Some(to) = code::<Status>(&entry.status) else {
            return again(400, "Pick a status.").await;
        };
        // A closed one opens as Todo. It goes on from there to where it was.
        let closed = matches!(now, "done" | "canceled");
        let open = !matches!(to, Status::Done | Status::Canceled);
        let mut ways = vec![to];
        if closed && open && to != Status::Todo {
            ways.insert(0, Status::Todo);
        }
        let mut expected = Rev::new(rev)?;
        for (n, status) in ways.into_iter().enumerate() {
            let input = IssueTransitionInput {
                id,
                expected,
                status,
                evidence: None,
            };
            let key = if n == 0 {
                key.clone()
            } else {
                format!("{key}/{n}")
            };
            let reply = send(&app, caller, Input::IssueTransition(Box::new(input)), key).await;
            match reply {
                Ok(api::Reply {
                    data: Output::Public(saved),
                    ..
                }) => {
                    expected = serde_json::from_value(saved["rev"].clone())
                        .map_err(|_| ErrorCode::Unavailable)?;
                }
                Ok(_) => return Err(ErrorCode::Unavailable),
                Err(ErrorCode::StaleRevision | ErrorCode::IdempotencyConflict) => {
                    return again(409, moved).await;
                }
                Err(ErrorCode::InvalidTransition) => {
                    return again(409, match status {
                        Status::Done => "This issue needs a review first. Move it to In review, then mark it as done.",
                        Status::InProgress if n > 0 => "The issue is open again as Todo. Another open issue blocks it, so it cannot be in progress.",
                        Status::InProgress => "Another open issue blocks this one. Close that one first.",
                        _ => "An issue cannot go from here to that status. This is how it is now.",
                    })
                    .await;
                }
                Err(code) => {
                    return again(
                        code.http_status(),
                        "Zack could not save this. This is how the issue is now, tap again.",
                    )
                    .await;
                }
            }
        }
        Ok(redirect(&issue))
    })
    .await
}

// A comment

/// `came` is a comment that did not arrive, and the id of that write.
pub(super) fn comment_form(
    app: &App,
    caller: &Caller,
    id: Id,
    came: Option<(&str, Option<&str>)>,
) -> String {
    let path = format!("/issues/{id}/comments");
    let (text, once) = came.unwrap_or_default();
    let again = came.is_some() && once.is_none();
    format!(
        "<form method=\"post\" action=\"{path}\" autocomplete=\"off\" data-keep=\"comment\"{}>{}<label class=\"f\">Your comment<small>Up to 4,000 characters</small><textarea class=\"t\" name=\"text\" rows=\"2\" required>\n{}</textarea></label><button>{}</button></form>",
        if came.is_some() { " data-sent" } else { "" },
        opening(app, caller, &path, once),
        typed(text),
        if again {
            "Send as another one"
        } else {
            "Send comment"
        }
    )
}
/// The words of a comment this person may read.
async fn said(app: &App, caller: &Caller, id: Id) -> Result<Option<String>, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let viewer = Viewer::load(&mut tx, p).await?;
    sqlx::query_scalar(&format!(
        "SELECT c.body FROM comments c WHERE c.workspace_id=$1 AND c.id=$5 AND c.archived_at IS NULL AND {open}",
        open = open_sql("'comment'", "c.id")
    ))
    .bind(viewer.workspace)
    .bind(viewer.actor)
    .bind(viewer.owner)
    .bind(viewer.delegated)
    .bind(id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)
}
async fn remark(State(app): AppRef, Path(id): Path<String>, request: Request) -> Response {
    let (Some(issue), Ok(id)) = (issue_path(&id), id.parse::<Id>()) else {
        return missing();
    };
    let path = format!("{issue}/comments");
    taken(&app, request, &issue, &path, async |caller, entry| {
        let text = tidy(&entry.text);
        let again = async |why: Why| {
            let once = why.once(entry);
            let written = Written {
                text: Some((&text, once)),
                why: Some(why),
            };
            issue_page(&app, caller, id, &Look::default(), written).await
        };
        if let Some(why) = late(&app, caller, &path, entry) {
            return again(why).await;
        }
        let body = text.trim();
        if body.is_empty() {
            return again(Why::new(400, "Write a comment first.")).await;
        }
        if let Some(wrong) = too_long("comment", body, TEXT) {
            return again(Why::new(400, wrong)).await;
        }
        let (new, key) = (entry.born(caller, &path), entry.key(caller, &path));
        let there = format!("{issue}?said={new}#saved");
        let first = before(&app, caller, &key).await?;
        if first.is_none_or(|first| first.here) {
            let input = IssueCommentInput {
                id: new,
                issue: id,
                body: body.into(),
                evidence: None,
                link_pr: None,
            };
            match send(&app, caller, Input::IssueComment(Box::new(input)), key).await {
                Ok(_) => return Ok(redirect(&there)),
                Err(ErrorCode::IdempotencyConflict | ErrorCode::StaleRevision) => {}
                Err(ErrorCode::NotFound) => return Err(ErrorCode::NotFound),
                Err(code) => return again(Why::new(code.http_status(), LOST)).await,
            }
        }
        match said(&app, caller, new).await? {
            Some(said) if said == body => Ok(redirect(&there)),
            Some(_) => again(Why::sent(format!("/comments/{new}"), "Open the first one")).await,
            None => again(Why::sent(issue.clone(), "Open the issue")).await,
        }
    })
    .await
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
        let seen = shown.base();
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
            (vec!["details"], vec!["details"])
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
    fn the_first_line_becomes_the_title() {
        let named = |title: &str, text: &str| {
            let values = Values {
                title: title.into(),
                text: text.into(),
                ..Values::default()
            };
            let Values { title, text, .. } = values.named();
            (title, text)
        };
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(named("One", "a\nb"), pair("One", "a\nb"));
        assert_eq!(
            named("", "\n # Buy ink \n\n- a\n"),
            pair("Buy ink", "- a\n")
        );
        assert_eq!(named("", "Buy ink"), pair("Buy ink", ""));
        assert_eq!(named("", " \n"), pair("", " \n"));
        // A long one stays in the details as a whole.
        let long = "word ".repeat(60);
        let (title, text) = named("", &long);
        assert!(title.ends_with("word…") && title.chars().count() <= TITLE);
        assert_eq!(text, long);
        assert_eq!(
            too_long("text", &"é".repeat(4_001), TEXT).unwrap(),
            "The text is too long. It can have 4,000 characters and has 4,001. Nothing was saved."
        );
        assert_eq!(too_long("title", &"é".repeat(180), TITLE), None);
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
