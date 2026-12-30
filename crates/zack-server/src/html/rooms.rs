//! Asking somebody outside: the page that makes a link, the page where the host reads along, and the
//! list of everything that is open. Only the browser session of a person gets here, since a link lets
//! a stranger in. What the stranger sees is in `guest`. See docs/OUTSIDE.md.
use super::*;
use axum::extract::{DefaultBodyLimit, FromRequest, Multipart, Query};
use std::{collections::HashMap, sync::Mutex, time::Duration};
use zack_core::Principal;
use zack_core::rooms::{self, About, By, Grant, Message, New, Role, Room};
use zack_proto::{Fields, IssueCommentInput, IssueCreateInput, Mode};

mod guest;
mod plain;

pub(super) const PATH: &str = "/outside";
const SCRIPT: &str = include_str!("rooms/rooms.js");
/// How long somebody who waits for a message is kept.
const WAIT: Duration = Duration::from_secs(25);
/// How many may wait at the same time: over one link, from one address, and all together. Whoever
/// finds no seat gets the answer at once.
const SEATS: [u32; 3] = [4, 12, 200];
static SEATED: LazyLock<Mutex<HashMap<String, u32>>> = LazyLock::new(Mutex::default);
/// The most that the messages take on one page, in bytes. The page before shows the rest.
const TALK: usize = 200_000;
/// Days a question is open, and the page of a customer.
const QUESTION: [i32; 3] = [1, 7, 30];
const CUSTOMER: [i32; 3] = [30, 90, 365];

pub(super) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route(PATH, routing::get(list).post(list_post))
        .route(
            "/outside/issue/{id}",
            routing::get(new_issue).post(new_issue_post),
        )
        .route(
            "/outside/project/{id}",
            routing::get(new_project).post(new_project_post),
        )
        .route("/outside/{id}", routing::get(one).post(one_post))
        .route(
            "/outside/{id}/files",
            routing::post(upload).layer(DefaultBodyLimit::max(crate::BODY_LIMIT)),
        )
        .route(
            "/ask/{token}",
            routing::get(guest::show).post(guest::answer),
        )
        .route("/ask/{token}/files/{file}", routing::get(guest::file))
}

// Links

fn tags(app: &App, workspace: Id, link: Id) -> Vec<[u8; 32]> {
    app.keys
        .macs("ask", &[workspace.as_bytes(), link.as_bytes()])
}
/// The address of a link. It is made from the id with a key of this server, so the database never
/// holds it, and the host can copy it again.
fn address(app: &App, workspace: Id, link: Id) -> String {
    let tag = &tags(app, workspace, link)[0][..16];
    let token = b64(&[link.as_bytes().as_slice(), tag].concat());
    format!("{}/ask/{token}", app.core.public_origin)
}
fn opened(app: &App, workspace: Id, token: &str) -> Option<Id> {
    let bytes = crate::keys::unb64(token).filter(|b| b.len() == 32 && b64(b) == token)?;
    let (id, tag) = bytes.split_at(16);
    let id = Id::from_slice(id).ok()?;
    let good = |all: &[u8; 32]| crate::keys::same(&all[..16], tag);
    tags(app, workspace, id).iter().any(good).then_some(id)
}

// Both sides

/// Who waits for the next message in a room.
#[derive(Clone, Copy)]
enum Reader {
    /// The workspace and the link.
    Link(Id, Id),
    Host(Principal, Id),
}
impl Reader {
    fn seat(self) -> String {
        match self {
            Self::Link(_, id) => format!("link/{id}"),
            Self::Host(_, id) => format!("host/{id}"),
        }
    }
    /// The number of the last message, if this somebody still gets in. For the host the suggestions
    /// of their agent count too.
    async fn last(self, app: &App) -> Result<i32, ErrorCode> {
        Ok(match self {
            Self::Link(workspace, link) => {
                let mut tx = app.scoped(workspace, Id::nil()).await?;
                let found = rooms::enter(&mut tx, workspace, link).await?;
                found.ok_or(ErrorCode::NotFound)?.0.last
            }
            Self::Host(p, id) => {
                let mut tx = app.scoped(p.workspace, p.actor).await?;
                let viewer = Viewer::load(&mut tx, p).await?;
                pace(&rooms::mine(&mut tx, &viewer, id).await?)
            }
        })
    }
}
/// What grows with everything that the host has not seen.
fn pace(room: &Room) -> i32 {
    room.last + room.suggested
}
/// A place to wait in. It is free again when this is dropped.
struct Seat([String; 3]);
impl Seat {
    fn take(app: &App, parts: &Parts, reader: Reader) -> Option<Self> {
        let ip = auth::client_ip(app, parts).map_or_else(String::new, |ip| ip.to_string());
        let wanted = [reader.seat(), format!("ip/{ip}"), "all".into()];
        let mut seated = crate::lock(&SEATED);
        let taken = |name| seated.get(name).copied().unwrap_or_default();
        if wanted
            .iter()
            .zip(SEATS)
            .any(|(name, most)| taken(name) >= most)
        {
            return None;
        }
        for name in &wanted {
            *seated.entry(name.clone()).or_default() += 1;
        }
        Some(Self(wanted))
    }
}
impl Drop for Seat {
    fn drop(&mut self) {
        let mut seated = crate::lock(&SEATED);
        for name in &self.0 {
            if let Some(n) = seated.get_mut(name) {
                *n -= 1;
            }
        }
        seated.retain(|_, n| *n > 0);
    }
}
/// The number of the last message, as soon as it is above `seen` or the wait is over.
async fn news(app: &App, parts: &Parts, seen: i32, reader: Reader) -> Result<i32, ErrorCode> {
    let mut hints = app.core.subscribe_hints();
    let end = tokio::time::Instant::now() + WAIT;
    let seat = Seat::take(app, parts, reader);
    loop {
        let last = reader.last(app).await?;
        let now = tokio::time::Instant::now();
        let stopping = app
            .config
            .stopping
            .as_ref()
            .is_some_and(|stop| *stop.borrow());
        if last > seen || seat.is_none() || stopping || now >= end {
            return Ok(last);
        }
        // Another process of this server gives no hint, so it looks by itself as well.
        let next = end.min(now + Duration::from_secs(5));
        let _ = tokio::time::timeout_at(next, hints.recv()).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}
fn size(bytes: i32) -> String {
    match bytes {
        ..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{} KB", bytes / 1_000),
        _ => format!("{}.{} MB", bytes / 1_000_000, bytes % 1_000_000 / 100_000),
    }
}
fn day(at: Time) -> String {
    worded(&at.format("%b %-d, %Y").to_string()).into_owned()
}
/// The time in words for everybody. The script puts it into the clock of the reader.
fn moment(at: Time) -> String {
    format!(
        "<time datetime=\"{}\">{}, {}</time>",
        at.format("%Y-%m-%dT%H:%M:%SZ"),
        day(at),
        at.format("%H:%M UTC")
    )
}
/// What somebody outside sees of the room before anybody wrote. The host sees the same.
async fn shown(
    tx: &mut Tx<'_>,
    workspace: Id,
    room: &Room,
    files: &str,
    heading: &str,
) -> Result<String, ErrorCode> {
    let mut body = Bounded::new(60_000);
    home::markdown(&room.body, &mut body);
    // Whoever answers sees all of it. What does not fit with its format stands there as written.
    let whole = !body.full
        && room
            .body
            .lines()
            .all(|line| line.chars().count() <= home::LINE);
    let mut out = if whole {
        body.html
    } else {
        format!("<p class=\"exact\">{}</p>", esc(&room.body))
    };
    if let (true, About::Project(project)) = (room.progress, room.about) {
        let far = rooms::progress(tx, workspace, project).await?;
        let _ = write!(
            out,
            "<p><progress max=\"{}\" value=\"{}\"></progress> {} / {}</p>",
            far.all.max(1),
            far.done,
            far.done,
            far.all
        );
        let mut rows = String::new();
        for one in &far.milestones {
            let due = one.due.map(|d| d.format("%b %-d, %Y").to_string());
            let due = due.map(|d| worded(&d).into_owned());
            let _ = write!(
                rows,
                "<li><div><span><b>{}</b></span><span class=\"chip\">{}</span></div></li>",
                cut(&one.name, 180),
                if one.done {
                    "✓".into()
                } else {
                    due.unwrap_or_else(|| "·".into())
                }
            );
        }
        if !rows.is_empty() {
            let _ = write!(out, "<ul class=\"rows\">{rows}</ul>");
        }
    }
    let list = rooms::files(tx, workspace, room.id).await?;
    if !list.is_empty() && !files.is_empty() {
        let _ = write!(out, "<h2>{heading}</h2><ul class=\"files\">");
        for file in &list {
            let _ = write!(
                out,
                "<li><a href=\"{files}{}\" download>{} · {}</a></li>",
                file.id,
                cut(&file.name, 120),
                size(file.size)
            );
        }
        out += "</ul>";
    }
    Ok(out)
}
/// The newest messages that have room, and the way to those before and back. What somebody else
/// wrote stands there as it is: no link, no picture, no format.
fn talk(
    said: &[Message],
    path: &str,
    before: Option<i32>,
    head: impl Fn(&Message) -> (String, String),
) -> String {
    let (mut pieces, mut left, mut from) = (vec![], TALK, 1);
    for one in said.iter().rev() {
        let (who, more) = head(one);
        let piece = format!(
            "<div class=\"say\" id=\"m{}\"><p class=\"fine\">{who}</p><p class=\"exact\">{}</p>{more}</div>",
            one.n,
            esc(&one.text)
        );
        // One alone always has room.
        if piece.len() > left && !pieces.is_empty() {
            break;
        }
        left = left.saturating_sub(piece.len());
        from = one.n;
        pieces.push(piece);
    }
    let mut out = String::new();
    if from > 1 {
        let _ = write!(
            out,
            "<p class=\"fine\"><a href=\"{path}?before={from}\">{}</a></p>",
            t!("rooms.earlier")
        );
    }
    out.extend(pieces.into_iter().rev());
    if before.is_some() {
        let _ = write!(
            out,
            "<p class=\"fine\"><a href=\"{path}\">{}</a></p>",
            t!("rooms.newest")
        );
    }
    out
}
/// Where the script puts new messages. A page of old ones stays as it is.
fn said_here(before: Option<i32>) -> &'static str {
    if before.is_some() {
        "<div>"
    } else {
        "<div data-live=\"said\">"
    }
}
/// A page that notices new messages by itself. It may be as long as what was said.
fn live(status: u16, title: &str, attributes: &str, typed: &str, main: &str) -> Response {
    let limit = PAGE_LIMIT + 6 * typed.len() + main.len();
    let main = format!("{main}<script data-room=\"\">{SCRIPT}</script>");
    let mut reply = sized(limit + SCRIPT.len(), status, title, attributes, "", &main);
    let policy = policy_with(SCRIPT);
    let policy = policy.to_str().expect("policy characters");
    let policy = policy.replacen("; script-src ", "; connect-src 'self'; script-src ", 1);
    reply.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        policy.parse().expect("policy characters"),
    );
    reply
}

// The host: a new link

fn sign_in(path: &str) -> SignIn<'_> {
    SignIn {
        path,
        intro: Words(|| format!("<h1>{}</h1>", t!("rooms.sign_in"))),
        front: false,
        kept: String::new(),
    }
}
fn wide(status: u16, title: &str, back: (&str, &str), typed: &str, main: &str) -> Response {
    let main = format!(
        "<div class=\"bar\"><p><a href=\"{}\">{}</a></p></div>{main}",
        esc(back.0),
        back.1
    );
    live(status, title, " class=\"wide\"", typed, &main)
}
fn days(all: [i32; 3], chosen: i32) -> String {
    let mut out = format!(
        "<fieldset><legend>{w0}</legend><div class=\"seg three\">",
        w0 = t!("rooms.open_for")
    );
    for days in all {
        let on = if days == chosen { " checked" } else { "" };
        let name = match days {
            365 => t!("rooms.year").into(),
            days => tn!("rooms.days", days),
        };
        let _ = write!(
            out,
            "<label><input type=\"radio\" name=\"days\" value=\"{days}\"{on}><span>{name}</span></label>"
        );
    }
    out + "</div></fieldset>"
}
/// The page before a link exists. Everything that will get out stands in its fields.
async fn new_page(
    app: &App,
    caller: &Caller,
    about: About,
    form: Option<&Form>,
    status: u16,
    message: Option<&str>,
) -> Result<Response, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let viewer = Viewer::load(&mut tx, p).await?;
    let (kind, id) = match about {
        About::Issue(id) => ("issue", id),
        About::Project(id) => ("project", id),
    };
    if !zack_core::access::visible(&mut tx, &viewer, kind, id).await? {
        return Err(ErrorCode::NotFound);
    }
    let sql = match about {
        About::Issue(_) => {
            "SELECT title,body,project_id,status IN ('done','canceled') OR archived_at IS NOT NULL AS closed
             FROM issues WHERE workspace_id=$1 AND id=$2"
        }
        About::Project(_) => {
            "SELECT name AS title,goal AS body,id AS project_id,archived_at IS NOT NULL AS closed
             FROM projects WHERE workspace_id=$1 AND id=$2"
        }
    };
    let row = sqlx::query(sql)
        .bind(p.workspace)
        .bind(id)
        .fetch_one(&mut *tx)
        .await
        .map_err(db)?;
    let company: Option<String> = sqlx::query_scalar("SELECT company FROM workspaces WHERE id=$1")
        .bind(p.workspace)
        .fetch_one(&mut *tx)
        .await
        .map_err(db)?;
    // Whom this project talks to already.
    let known: Vec<(String, Option<String>)> = sqlx::query_as(&format!(
        "SELECT k.name,k.company FROM contacts k WHERE k.workspace_id=$1 AND k.project_id=$5
           AND k.archived_at IS NULL AND {} ORDER BY lower(k.name),k.id LIMIT 50",
        open_sql("'contact'", "k.id")
    ))
    .bind(viewer.workspace)
    .bind(viewer.actor)
    .bind(viewer.owner)
    .bind(viewer.delegated)
    .bind(row.get::<Option<Id>, _>("project_id"))
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    drop(tx);
    let path = format!("{PATH}/{kind}/{id}");
    let back = match about {
        About::Issue(id) => (format!("/issues/{id}"), t!("rooms.back_to_issue")),
        About::Project(_) => (PATH.into(), t!("rooms.back_to_open")),
    };
    let customer = matches!(about, About::Project(_));
    let title = if customer {
        t!("rooms.page_title")
    } else {
        t!("rooms.ask_title")
    };
    if row.get("closed") {
        let main = format!(
            "<article class=\"card\"><h1>{title}</h1><p>{w0}</p></article>",
            w0 = t!("rooms.closed")
        );
        return Ok(wide(409, title, (&back.0, back.1), "", &main));
    }
    let first = Form {
        // The issue is not the question. It stands above the field.
        title: match customer {
            true => row.get("title"),
            false => String::new(),
        },
        text: row.get::<Option<String>, _>("body").unwrap_or_default(),
        company: company.clone().unwrap_or_default(),
        days: Some(if customer { 90 } else { 7 }),
        told: customer.then(|| "on".into()),
        ..Form::default()
    };
    let form = form.unwrap_or(&first);
    let mut names = String::new();
    for (name, company) in &known {
        let full = match company.as_deref().filter(|c| !c.is_empty()) {
            Some(company) => format!("{name}, {company}"),
            None => name.clone(),
        };
        let _ = write!(names, "<option value=\"{}\">", cut(&short(&full, 79), 80));
    }
    let company_field = field(
        t!("rooms.your_company"),
        &form.company,
        "name=\"company\" autocomplete=\"organization\" required maxlength=\"80\"",
    );
    let company = match company {
        Some(company) if message.is_none() => format!(
            "<details><summary>{}</summary>{company_field}</details>",
            t!(
                "rooms.they_read",
                name = cut(&caller.name, 80),
                company = cut(&company, 80)
            )
        ),
        _ => company_field,
    };
    let field_of = |label: &str, name: &str, value: &str, more: &str| {
        format!(
            "<label class=\"f\">{label}<input class=\"t\" name=\"{name}\" value=\"{}\" autocomplete=\"off\" required {more}></label>",
            tagless(value)
        )
    };
    let about = match customer {
        true => String::new(),
        false => format!("<p><b>{}</b></p>", cut(row.get("title"), 180)),
    };
    let main = format!(
        "<article class=\"card\">{}<h1>{title}</h1>{about}<p>{}</p><form method=\"post\" action=\"{path}\" autocomplete=\"off\"><input type=\"hidden\" name=\"csrf\" value=\"{}\"><input type=\"hidden\" name=\"challenge\" value=\"{}\">{}<datalist id=\"known\">{names}</datalist>{}<label class=\"f\">{}<textarea class=\"t\" name=\"text\" rows=\"8\" maxlength=\"{}\">\n{}</textarea></label>{}{}{company}<button class=\"p\" name=\"action\" value=\"open\">{w0}</button></form></article>",
        note(message),
        if customer {
            t!("rooms.customer_sees")
        } else {
            t!("rooms.guest_sees")
        },
        csrf(app, &holder(caller), &path),
        form.challenge.unwrap_or_else(Id::new_v4),
        field_of(
            t!("rooms.who"),
            "name",
            &form.name,
            &format!(
                "maxlength=\"80\" list=\"known\" placeholder=\"{}\"",
                t!("rooms.name_or_company")
            )
        ),
        field_of(
            if customer {
                t!("rooms.title")
            } else {
                t!("rooms.question")
            },
            "title",
            &form.title,
            &match customer {
                true => "maxlength=\"180\"".to_owned(),
                false => format!(
                    "maxlength=\"180\" placeholder=\"{}\"",
                    t!("rooms.for_example")
                ),
            }
        ),
        if customer {
            t!("rooms.read_first")
        } else {
            t!("rooms.need_to_know")
        },
        rooms::TEXT,
        tagless(&form.text),
        if customer {
            format!(
                "<label class=\"c\"><input type=\"checkbox\" name=\"told\" value=\"on\"{}><span>{w0}</span></label>",
                if form.told.is_some() { " checked" } else { "" },
                w0 = t!("rooms.show_progress")
            )
        } else {
            String::new()
        },
        days(
            if customer { CUSTOMER } else { QUESTION },
            form.days.unwrap_or(7)
        ),
        w0 = t!("rooms.create_link")
    );
    let typed = [form.text.as_str(), &form.title].concat();
    Ok(wide(status, title, (&back.0, back.1), &typed, &main))
}
fn field(label: &str, value: &str, more: &str) -> String {
    let value = cut(value, 254);
    format!("<label class=\"f\">{label}<input class=\"t\" value=\"{value}\" {more}></label>")
}
async fn blank(app: &Arc<App>, about: About, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        match person(app, &parts).await? {
            None => Ok(sign_in(parts.uri.path()).show(app, &parts, 200, None)),
            Some(caller) => new_page(app, &caller, about, None, 200, None).await,
        }
    };
    run.await.unwrap_or_else(home::unread)
}
async fn new_issue(State(app): AppRef, Path(id): Path<Id>, request: Request) -> Response {
    blank(&app, About::Issue(id), request).await
}
async fn new_project(State(app): AppRef, Path(id): Path<Id>, request: Request) -> Response {
    blank(&app, About::Project(id), request).await
}
async fn make(app: &Arc<App>, about: About, request: Request) -> Response {
    let run = async {
        let path = request.uri().path().to_owned();
        let (parts, mut form) = submitted(app, request).await?;
        let Some(caller) = person(app, &parts).await? else {
            return Ok(sign_in(&path).post(app, &parts, &form).await);
        };
        form.text = form.text.replace("\r\n", "\n");
        let again = async |status, message| {
            new_page(app, &caller, about, Some(&form), status, Some(message)).await
        };
        if !csrf_valid(app, &holder(&caller), &path, &form.csrf) {
            return again(403, t!("rooms.old")).await;
        }
        // Somebody else reads the names, so nothing in them may be hidden.
        for (name, what) in [
            (&form.name, t!("rooms.enter_who")),
            (&form.company, t!("rooms.enter_company")),
        ] {
            let name = name.trim();
            if !(1..=80).contains(&name.chars().count()) || crate::deceives(name) {
                return again(400, what).await;
            }
        }
        if form.title.trim().is_empty() {
            return again(400, t!("rooms.enter_question")).await;
        }
        let id = form.challenge.ok_or(ErrorCode::InvalidInput)?;
        let new = New {
            id,
            about,
            company: &form.company,
            name: &form.name,
            title: &form.title,
            body: &form.text,
            progress: form.told.is_some(),
            days: form.days.ok_or(ErrorCode::InvalidInput)?,
        };
        match app.core.room_open(caller.principal, new).await {
            Ok(()) => Ok(redirect(&format!("{PATH}/{id}"))),
            Err(ErrorCode::InvalidInput) => again(400, t!("rooms.too_long_or_missing")).await,
            Err(ErrorCode::InvalidTransition) => again(409, t!("rooms.closed")).await,
            Err(code) => Err(code),
        }
    };
    run.await.unwrap_or_else(home::unread)
}
async fn new_issue_post(State(app): AppRef, Path(id): Path<Id>, request: Request) -> Response {
    make(&app, About::Issue(id), request).await
}
async fn new_project_post(State(app): AppRef, Path(id): Path<Id>, request: Request) -> Response {
    make(&app, About::Project(id), request).await
}

// The host: one room

async fn room_page(
    app: &App,
    caller: &Caller,
    id: Id,
    status: u16,
    message: Option<&str>,
    typed: &str,
    before: Option<i32>,
) -> Result<Response, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let viewer = Viewer::load(&mut tx, p).await?;
    let room = rooms::mine(&mut tx, &viewer, id).await?;
    let grants = rooms::grants(&mut tx, p.workspace, id).await?;
    let said = rooms::latest(&mut tx, p.workspace, id, before.unwrap_or(i32::MAX)).await?;
    let files = rooms::files(&mut tx, p.workspace, id).await?;
    let sees = shown(&mut tx, p.workspace, &room, "", "").await?;
    drop(tx);
    let path = format!("{PATH}/{id}");
    let token = csrf(app, &holder(caller), &path);
    let form = |inner: &str| {
        format!(
            "<form method=\"post\" action=\"{path}\" autocomplete=\"off\"><input type=\"hidden\" name=\"csrf\" value=\"{token}\">{inner}</form>"
        )
    };
    let end = |grant: &Grant, word: &str| {
        form(&format!(
            "<input type=\"hidden\" name=\"agent\" value=\"{}\"><button name=\"action\" value=\"uninvite\">{word}</button>",
            grant.id
        ))
    };
    let customer = matches!(room.about, About::Project(_));
    let outside: Vec<&Grant> = grants.iter().filter(|g| g.role.outside()).collect();
    let mut main = format!(
        "<article class=\"card\">{}<div class=\"top\"><b>{}</b></div><h1>{}</h1>",
        note(message),
        if customer {
            t!("rooms.page_for_a_customer")
        } else {
            t!("rooms.question_outside")
        },
        cut(&room.title, 180)
    );
    // Once somebody has answered, the link is not what the host comes for.
    let answered = said.iter().any(Message::outside);
    // What is rarely needed waits behind one word at the end of the page.
    let mut more = String::new();
    if room.open {
        let _ = write!(
            main,
            "<div class=\"fine state\">{}{}</div>",
            t!("rooms.open_until", day = day(room.until)),
            form(&format!(
                "<button class=\"q\" name=\"action\" value=\"end\">{}</button>",
                t!("rooms.end_now")
            ))
        );
        let mut links = String::new();
        let open: Vec<_> = outside.iter().filter(|g| g.open).collect();
        for grant in &open {
            let _ = write!(
                links,
                "<h3>{}</h3><pre class=\"link\" data-copy=\"{c0}\" data-done=\"{c1}\"{}>{}</pre>{}",
                cut(&grant.name, 80),
                if answered { "" } else { " data-look=\"p\"" },
                esc(&address(app, p.workspace, grant.id)),
                if open.len() > 1 {
                    end(grant, t!("rooms.end_link"))
                } else {
                    String::new()
                },
                c0 = t!("actions.copy_link"),
                c1 = t!("rooms.copied")
            );
        }
        let _ = if answered {
            write!(
                more,
                "<details><summary>{a0}</summary>{links}</details>",
                a0 = t!("rooms.link")
            )
        } else {
            write!(main, "<p>{w0}</p>{links}", w0 = t!("rooms.send_link"))
        };
        let _ = write!(
            more,
            "<details><summary>{w0}</summary><p>{w1}</p>{}</details>",
            form(&format!(
                "{}<button name=\"action\" value=\"invite\">{a0}</button>",
                field(
                    t!("rooms.name"),
                    "",
                    "name=\"name\" autocomplete=\"off\" required maxlength=\"80\""
                ),
                a0 = t!("rooms.create_link")
            )),
            w0 = t!("rooms.somebody_else"),
            w1 = t!("rooms.own_link")
        );
        let all = if customer { CUSTOMER } else { QUESTION };
        let _ = write!(
            more,
            "<details><summary>{w0}</summary>{}</details>",
            form(&format!(
                "{}<button name=\"action\" value=\"longer\">{a0}</button>",
                days(all, all[1]),
                a0 = t!("rooms.save")
            )),
            w0 = t!("rooms.open_longer")
        );
    } else {
        let _ = write!(
            main,
            "<p class=\"fine\">{}</p><p>{}</p>",
            t!("rooms.ended"),
            t!("rooms.over")
        );
        main += &delete(&form(&format!(
            "<button name=\"action\" value=\"delete\">{w0}</button>",
            w0 = t!("rooms.delete")
        )));
    }
    main += "</article>";
    let _ = write!(
        main,
        "<section class=\"card\" data-last=\"{}\"><h2>{w0}</h2>{}",
        pace(&room),
        said_here(before),
        w0 = t!("rooms.messages")
    );
    if said.is_empty() {
        main += &format!("<p>{w0}</p>", w0 = t!("rooms.nobody_yet"));
    }
    main += &talk(&said, &path, before, |one| {
        let who = cut(&one.who, 80);
        let (who, more) = match one.role {
            None if !one.program => (format!("<b>{}</b>", t!("rooms.you")), String::new()),
            None | Some(Role::Helper) => {
                (format!("<b>{}</b>", t!("rooms.your_agent")), String::new())
            }
            Some(_) => (
                format!(
                    "<b>{who}</b>, {}",
                    if one.program {
                        t!("rooms.outside_by_ai")
                    } else {
                        t!("rooms.outside_word")
                    }
                ),
                form(&format!(
                    "<input type=\"hidden\" name=\"rev\" value=\"{}\"><button class=\"q\" name=\"action\" value=\"keep\">{}</button>",
                    one.n,
                    if customer {
                        t!("rooms.make_issue")
                    } else {
                        t!("rooms.add_to_issue")
                    }
                )),
            ),
        };
        (format!("{who} · {}", moment(one.at)), more)
    });
    main += "</div>";
    if room.open {
        // What came back after a refusal stands here once, so nothing that is new takes its place.
        main += match typed.is_empty() {
            true => "<div data-live=\"suggested\">",
            false => "<div>",
        };
        let own = |more: &str, words: &str| {
            form(&format!(
                "<input type=\"hidden\" name=\"challenge\" value=\"{}\">{more}<textarea class=\"t\" name=\"text\" rows=\"4\" required maxlength=\"{}\" aria-label=\"{}\" placeholder=\"{}\">\n{}</textarea><button name=\"action\" value=\"say\">{}</button>",
                Id::new_v4(),
                rooms::TEXT,
                t!("rooms.message"),
                t!("rooms.write_to_them"),
                tagless(words),
                t!("rooms.send")
            ))
        };
        // One "Send" at a time: whoever has a suggestion in front of them decides about that first, and
        // their own words start from it.
        if let Some(suggestion) = &room.suggestion {
            let version = format!(
                "<input type=\"hidden\" name=\"rev\" value=\"{}\">",
                room.suggested
            );
            let _ = write!(
                main,
                "<div class=\"say\"><p class=\"fine\"><b>{}</b></p><p class=\"exact\">{}</p>{}</div><details{}><summary>{}</summary>{}</details>",
                t!("rooms.agent_suggests"),
                esc(suggestion),
                form(&format!(
                    "<input type=\"hidden\" name=\"challenge\" value=\"{}\">{version}<div class=\"two\"><button class=\"p\" name=\"action\" value=\"suggested\">{}</button><button name=\"action\" value=\"unsuggest\">{}</button></div>",
                    Id::new_v4(),
                    t!("rooms.send"),
                    t!("rooms.throw_away")
                )),
                if typed.is_empty() { "" } else { " open" },
                t!("rooms.write_yourself"),
                own(&version, if typed.is_empty() { suggestion } else { typed })
            );
        } else {
            main += &own("", typed);
        }
        main += "</div>";
    }
    main += "</section>";
    let _ = write!(
        main,
        "<details class=\"card you\"><summary>{}</summary>{more}",
        t!("contacts.more")
    );
    if room.open {
        let _ = write!(
            main,
            "<details><summary>{}</summary>",
            t!("rooms.your_agent")
        );
        match grants.iter().find(|g| g.open && g.role == Role::Helper) {
            None => {
                main += &format!("<p>{w0}</p>", w0 = t!("rooms.agent_can"));
                main += &form(&format!(
                    "<button name=\"action\" value=\"helper\">{w0}</button>",
                    w0 = t!("rooms.let_agent")
                ));
            }
            Some(helper) => {
                let line = t!(
                    "rooms.agent_line",
                    address = address(app, p.workspace, helper.id)
                );
                let _ = write!(
                    main,
                    "<p>{w0}</p><pre class=\"line\" data-copy=\"{c0}\" data-done=\"{c1}\">{}</pre>{}",
                    esc(&line),
                    end(helper, t!("rooms.stop_agent")),
                    c0 = t!("rooms.copy"),
                    c1 = t!("rooms.copied"),
                    w0 = t!("rooms.paste_new_chat")
                );
            }
        }
        main += "</details>";
    }
    let _ = write!(
        main,
        "<details><summary>{w0}</summary>{}",
        if sees.is_empty() {
            format!("<p>{w0}</p>", w0 = t!("rooms.only_title"))
        } else {
            sees
        },
        w0 = t!("rooms.what_they_see")
    );
    if room.open {
        let mut rows = String::new();
        for file in &files {
            let _ = write!(
                rows,
                "<li><div><span><b>{}</b><small>{}</small></span>{}</div></li>",
                cut(&file.name, 120),
                size(file.size),
                form(&format!(
                    "<input type=\"hidden\" name=\"agent\" value=\"{}\"><button name=\"action\" value=\"unfile\">{w0}</button>",
                    file.id,
                    w0 = t!("rooms.remove")
                ))
            );
        }
        if !rows.is_empty() {
            let _ = write!(main, "<ul class=\"rows ends\">{rows}</ul>");
        }
        let place = format!("{path}/files");
        let _ = write!(
            main,
            "<details><summary>{w0}</summary><form method=\"post\" action=\"{place}\" enctype=\"multipart/form-data\"><input type=\"hidden\" name=\"csrf\" value=\"{}\"><label class=\"f\">{w1}<input class=\"t\" type=\"file\" name=\"file\" required></label><button name=\"action\" value=\"file\">{a0}</button></form></details>",
            csrf(app, &holder(caller), &place),
            a0 = t!("rooms.add"),
            w0 = t!("rooms.add_file"),
            w1 = t!("rooms.file_note")
        );
    }
    main += "</details></details>";
    let back = match room.about {
        About::Issue(id) => (format!("/issues/{id}"), t!("rooms.back_to_issue")),
        About::Project(_) => (PATH.into(), t!("rooms.back_to_open")),
    };
    Ok(wide(
        status,
        &short(&room.title, 60),
        (&back.0, back.1),
        typed,
        &main,
    ))
}
async fn one(State(app): AppRef, Path(id): Path<Id>, request: Request) -> Response {
    #[derive(Deserialize)]
    struct Ask {
        news: Option<i32>,
        before: Option<i32>,
    }
    let (parts, _) = request.into_parts();
    let run = async {
        let caller = person(&app, &parts).await?;
        let Some(caller) = caller else {
            return Ok(sign_in(parts.uri.path()).show(&app, &parts, 200, None));
        };
        let ask = Query::<Ask>::try_from_uri(&parts.uri);
        let ask = ask.map_err(|_| ErrorCode::NotFound)?.0;
        let Some(seen) = ask.news else {
            let page = room_page(&app, &caller, id, 200, None, "", ask.before).await?;
            app.core.room_seen(caller.principal, id).await?;
            return Ok(page);
        };
        let reader = Reader::Host(caller.principal, id);
        let last = news(&app, &parts, seen, reader).await?;
        Ok(plain("text/plain; charset=utf-8", last.to_string()))
    };
    run.await.unwrap_or_else(home::unread)
}
/// Hands one message on to the agents here, by the hand of the host. It says whose words they are.
async fn keep(app: &App, caller: &Caller, form: &Form, id: Id) -> Result<Response, ErrorCode> {
    let n = form.rev.ok_or(ErrorCode::InvalidInput)?.get();
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let viewer = Viewer::load(&mut tx, p).await?;
    let room = rooms::mine(&mut tx, &viewer, id).await?;
    let n = i32::try_from(n).map_err(|_| ErrorCode::NotFound)?;
    let said = rooms::messages(&mut tx, p.workspace, id, n - 1).await?;
    drop(tx);
    let one = said.iter().find(|one| one.n == n && one.outside());
    let one = one.ok_or(ErrorCode::NotFound)?;
    // As a program outside would read it: every line marked, and nothing in it hidden.
    let (who, marked) = (plain::named(&one.who), crate::quoted(&one.text));
    let place = format!("{}{PATH}/{id}#m{n}", app.core.public_origin);
    let head = if one.program {
        t!("rooms.wrote_with_ai", name = who)
    } else {
        t!("rooms.wrote", name = who)
    };
    // A comment has room for 4,000 characters. Every line is marked, so none passes for the host's.
    let most = if matches!(room.about, About::Issue(_)) {
        3_000
    } else {
        12_000
    };
    let mut words = String::new();
    let mut left = most;
    let mut whole = true;
    for line in marked.lines() {
        let need = line.chars().count() + 1;
        if need > left {
            whole = false;
            let part: String = line.chars().take(left.saturating_sub(2)).collect();
            if part.len() > 2 {
                words += &format!("{part}…\n");
            }
            break;
        }
        left -= need;
        words += &format!("{line}\n");
    }
    let more = if whole {
        String::new()
    } else {
        format!("\n{}", t!("rooms.not_all"))
    };
    let text = format!("{head}\n\n{words}{more}\n{place}");
    let made = phone::born(form);
    let (input, to) = match room.about {
        About::Issue(issue) => (
            Input::IssueComment(Box::new(IssueCommentInput {
                id: made,
                issue,
                body: text,
                evidence: None,
                link_pr: None,
            })),
            format!("/issues/{issue}#comments"),
        ),
        About::Project(project) => (
            Input::IssueCreate(Box::new(IssueCreateInput {
                id: made,
                fields: Fields {
                    title: format!("{}: {}", short(&who, 40), short(first(&marked), 120)),
                    body: Some(text),
                    project: Some(Some(project)),
                    priority: None,
                    assignee: None,
                    side: None,
                    parent: None,
                    labels: None,
                    milestone: None,
                    cycle: None,
                    scope: None,
                    stand: None,
                    due_on: None,
                    planned_on: None,
                    about: None,
                    task: None,
                    due_time: None,
                },
                mode: Mode::Commit,
                evidence: None,
            })),
            format!("/issues/{made}"),
        ),
    };
    phone::write(app, caller, form, input).await?;
    Ok(redirect(&to))
}
/// The first marked line that says something.
fn first(marked: &str) -> &str {
    marked
        .lines()
        .map(|line| line.trim_start_matches('>').trim())
        .find(|line| !line.is_empty())
        .unwrap_or_default()
}
async fn one_post(State(app): AppRef, Path(id): Path<Id>, request: Request) -> Response {
    let run = async {
        let path = format!("{PATH}/{id}");
        let (parts, form) = submitted(&app, request).await?;
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(sign_in(&path).post(&app, &parts, &form).await);
        };
        let typed = form.text.replace("\r\n", "\n");
        let again = async |status, message| {
            room_page(&app, &caller, id, status, Some(message), &typed, None).await
        };
        if !csrf_valid(&app, &holder(&caller), &path, &form.csrf) {
            return again(403, t!("rooms.old")).await;
        }
        let (core, p) = (&app.core, caller.principal);
        let version = form.rev.and_then(|rev| i32::try_from(rev.get()).ok());
        let done = match form.action.as_str() {
            "say" => {
                let place = format!("{}{PATH}/", core.public_origin);
                let once = Some(form.challenge.ok_or(ErrorCode::InvalidInput)?);
                // With a number it is a suggestion that the host changed.
                let by = By::Host(p, id, version);
                core.room_say(p.workspace, by, &typed, once, false, &place)
                    .await
                    .map(|_| ())
            }
            "suggested" | "unsuggest" => {
                let version = version.ok_or(ErrorCode::InvalidInput)?;
                let place = format!("{}{PATH}/", core.public_origin);
                let done = if form.action == "suggested" {
                    let once = form.challenge.ok_or(ErrorCode::InvalidInput)?;
                    core.room_send(p, id, version, once, &place).await
                } else {
                    core.room_unsuggest(p, id, version).await
                };
                if done == Err(ErrorCode::NotFound) {
                    return again(409, t!("rooms.suggestion_gone")).await;
                }
                done
            }
            "keep" => match keep(&app, &caller, &form, id).await {
                // To what came of it, so nobody presses twice.
                Ok(there) => return Ok(there),
                Err(code) => Err(code),
            },
            "end" => core.room_end(p, id).await,
            "delete" => match core.room_delete(p, id).await {
                Ok(()) => return Ok(redirect(PATH)),
                Err(ErrorCode::InvalidTransition) => {
                    return again(409, t!("rooms.end_first")).await;
                }
                Err(code) => Err(code),
            },
            "longer" => {
                core.room_prolong(p, id, form.days.ok_or(ErrorCode::InvalidInput)?)
                    .await
            }
            "helper" => {
                core.room_invite(p, id, true, &format!("{}, agent", short(&caller.name, 60)))
                    .await
            }
            "invite" => {
                let name = form.name.trim();
                if crate::deceives(name) {
                    return again(400, t!("rooms.enter_name")).await;
                }
                core.room_invite(p, id, false, name).await
            }
            "uninvite" => {
                core.room_uninvite(p, id, form.agent.ok_or(ErrorCode::InvalidInput)?)
                    .await
            }
            "unfile" => {
                core.room_unfile(p, id, form.agent.ok_or(ErrorCode::InvalidInput)?)
                    .await
            }
            _ => return Err(ErrorCode::InvalidInput),
        };
        match done {
            Ok(()) => Ok(redirect(&path)),
            Err(ErrorCode::Expired) => again(410, t!("rooms.has_ended")).await,
            Err(ErrorCode::InvalidInput) => again(400, t!("rooms.missing")).await,
            Err(ErrorCode::TooLarge) => again(413, t!("rooms.too_much")).await,
            Err(ErrorCode::InvalidTransition) => again(409, t!("rooms.full")).await,
            Err(code) => Err(code),
        }
    };
    run.await.unwrap_or_else(home::unread)
}
/// The last part of a path, as some browsers send all of it, with everything visible.
fn file_name(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default().trim();
    let name = short(name, 100);
    if name.is_empty() || crate::deceives(&name) {
        "file".into()
    } else {
        name
    }
}
async fn upload(State(app): AppRef, Path(id): Path<Id>, request: Request) -> Response {
    let run = async {
        let (parts, body) = request.into_parts();
        let bad = |_| ErrorCode::InvalidInput;
        if !auth::same_origin(&app, &parts.headers) {
            return Err(ErrorCode::Forbidden);
        }
        // Who it is comes before anything is read.
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(redirect(&format!("{PATH}/{id}")));
        };
        let path = parts.uri.path().to_owned();
        let request = Request::from_parts(parts, body);
        let mut form = Multipart::from_request(request, &())
            .await
            .map_err(|_| ErrorCode::InvalidInput)?;
        let (mut token, mut found) = (String::new(), None);
        while let Some(field) = form.next_field().await.map_err(bad)? {
            match field.name() {
                Some("csrf") => token = field.text().await.map_err(bad)?,
                Some("file") => {
                    let name = file_name(field.file_name().unwrap_or_default());
                    // Too large for the route breaks off in the middle.
                    let bytes = field.bytes().await.map_err(|_| ErrorCode::TooLarge)?;
                    found = Some((name, bytes));
                }
                _ => {}
            }
            if found.is_some() {
                break;
            }
        }
        let again = async |status, message| {
            room_page(&app, &caller, id, status, Some(message), "", None).await
        };
        if !csrf_valid(&app, &holder(&caller), &path, &token) {
            return again(403, t!("rooms.old")).await;
        }
        let (name, bytes) = found.ok_or(ErrorCode::InvalidInput)?;
        match app
            .core
            .room_file(caller.principal, id, &name, &bytes)
            .await
        {
            Ok(()) => Ok(redirect(&format!("{PATH}/{id}"))),
            Err(ErrorCode::InvalidInput) => again(400, t!("rooms.file_empty")).await,
            Err(ErrorCode::TooLarge) => again(413, t!("rooms.file_limits")).await,
            Err(ErrorCode::Expired) => again(410, t!("rooms.has_ended")).await,
            Err(code) => Err(code),
        }
    };
    run.await.unwrap_or_else(|code| match code {
        ErrorCode::TooLarge => notice(413, t!("rooms.file_large"), t!("rooms.file_limit")),
        code => home::unread(code),
    })
}

// The host: everything that is open

/// The way to delete an ended room. Opening it says what goes, and the press inside does it.
fn delete(form: &str) -> String {
    format!(
        "<details><summary>{w0}</summary><p>{w1}</p>{form}</details>",
        w0 = t!("rooms.delete"),
        w1 = t!("rooms.delete_what")
    )
}
async fn list_page(app: &App, caller: &Caller) -> Result<Response, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let viewer = Viewer::load(&mut tx, p).await?;
    let all = rooms::list(&mut tx, &viewer).await?;
    let projects: Vec<(Id, String)> = sqlx::query_as(
        "SELECT id,name FROM projects WHERE workspace_id=$1 AND archived_at IS NULL ORDER BY lower(name),id LIMIT 100",
    )
    .bind(p.workspace)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    drop(tx);
    let token = csrf(app, &holder(caller), PATH);
    let (mut open, mut over) = (Bounded::new(16_000), Bounded::new(8_000));
    for one in &all {
        let who = short(&one.names.join(", "), 120);
        let when = if one.open {
            t!("rooms.until", day = day(one.until))
        } else {
            t!("rooms.ended").into()
        };
        let row = match &one.title {
            Some(title) => format!(
                "<li><a href=\"{PATH}/{}\"><span><b>{}</b><small>{} · {}</small></span><span class=\"chip\">{when}</span></a></li>",
                one.id,
                cut(title, 180),
                esc(&who),
                match one.last {
                    0 => t!("rooms.no_answer_yet").into(),
                    n => tn!("rooms.count", n),
                }
            ),
            // An owner or admin sees that it is there and can end and delete it, not what is said.
            None => {
                let (action, word) = if one.open {
                    ("end", t!("rooms.end"))
                } else {
                    ("delete", t!("rooms.delete"))
                };
                let press = format!(
                    "<form method=\"post\" action=\"{PATH}\"><input type=\"hidden\" name=\"csrf\" value=\"{token}\"><input type=\"hidden\" name=\"agent\" value=\"{}\"><button name=\"action\" value=\"{action}\">{word}</button></form>",
                    one.id
                );
                let about = format!(
                    "<span><b>{}</b><small>{} · {} · {when}</small></span>",
                    esc(&who),
                    if one.customer {
                        t!("rooms.page_for_a_customer")
                    } else {
                        t!("rooms.question")
                    },
                    t!("rooms.opened_by", name = cut(&one.host_name, 80))
                );
                if one.open {
                    format!("<li><div>{about}{press}</div></li>")
                } else {
                    format!("<li><div>{about}</div>{}</li>", delete(&press))
                }
            }
        };
        let list = if one.open { &mut open } else { &mut over };
        list.push(&row);
    }
    let mut main = format!(
        "<section class=\"card\"><h1>{}</h1>",
        t!("rooms.open_to_people_outside")
    );
    main += &if open.html.is_empty() {
        format!("<p>{w0}</p>", w0 = t!("rooms.nothing_open"))
    } else {
        format!("<ul class=\"rows ends\">{}</ul>", open.html)
    };
    main += "</section>";
    let mut rows = Bounded::new(9_000);
    for (id, name) in &projects {
        rows.push(&format!(
            "<li><a href=\"{PATH}/project/{id}\"><span><b>{}</b></span></a></li>",
            cut(name, 120)
        ));
    }
    if !rows.html.is_empty() {
        let _ = write!(
            main,
            "<section class=\"card\"><details><summary>{w0}</summary><p>{w1}</p><ul class=\"rows\">{}</ul></details></section>",
            rows.html,
            w0 = t!("rooms.make_page"),
            w1 = t!("rooms.page_about")
        );
    }
    if !over.html.is_empty() {
        let _ = write!(
            main,
            "<section class=\"card\"><details><summary>{a0}</summary><ul class=\"rows\">{}</ul></details></section>",
            over.html,
            a0 = t!("rooms.ended")
        );
    }
    Ok(wide(
        200,
        t!("rooms.open_to_people_outside"),
        ("/access", t!("tools.back_to_access")),
        "",
        &main,
    ))
}
async fn list(State(app): AppRef, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        match person(&app, &parts).await? {
            None => Ok(sign_in(PATH).show(&app, &parts, 200, None)),
            Some(caller) => list_page(&app, &caller).await,
        }
    };
    run.await.unwrap_or_else(failed)
}
async fn list_post(State(app): AppRef, request: Request) -> Response {
    let run = async {
        let (parts, form) = submitted(&app, request).await?;
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(sign_in(PATH).post(&app, &parts, &form).await);
        };
        if !csrf_valid(&app, &holder(&caller), PATH, &form.csrf) {
            return Err(ErrorCode::Forbidden);
        }
        let id = form.agent.ok_or(ErrorCode::InvalidInput)?;
        match form.action.as_str() {
            "end" => app.core.room_end(caller.principal, id).await?,
            "delete" => app.core.room_delete(caller.principal, id).await?,
            _ => return Err(ErrorCode::Forbidden),
        }
        Ok(redirect(PATH))
    };
    run.await.unwrap_or_else(failed)
}
/// The way there from an issue, and what this person has asked about it.
pub(super) async fn on_issue(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    issue: Id,
    closed: bool,
) -> Result<String, ErrorCode> {
    let rows = sqlx::query(
        "SELECT r.id,r.title,zack_room_open(r) AS open,
           (SELECT count(*) FROM room_messages m WHERE m.workspace_id=r.workspace_id AND m.room_id=r.id) AS said
         FROM rooms r WHERE r.workspace_id=$1 AND r.issue_id=$2 AND r.host_id=$3 ORDER BY open DESC,r.created_at DESC LIMIT 5",
    )
    .bind(viewer.workspace)
    .bind(issue)
    .bind(viewer.actor)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let mut out = String::new();
    for row in &rows {
        let said: i64 = row.get("said");
        let _ = write!(
            out,
            "<li><a href=\"{PATH}/{}\"><span><b>{}</b><small>{}</small></span><span class=\"chip\">{}</span></a></li>",
            row.get::<Id, _>("id"),
            cut(row.get("title"), 180),
            tn!("rooms.count", said),
            if row.get("open") {
                t!("rooms.open")
            } else {
                t!("rooms.ended")
            }
        );
    }
    if !out.is_empty() {
        out = format!(
            "<h2>{w0}</h2><ul class=\"rows\">{out}</ul>",
            w0 = t!("rooms.asked_outside")
        );
    }
    if !closed {
        let _ = write!(
            out,
            "<a class=\"b\" href=\"{PATH}/issue/{issue}\">{w0}</a>",
            w0 = t!("rooms.ask_outside")
        );
    }
    Ok(out)
}
