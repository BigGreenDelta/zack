//! The front page: sign-in, then what waits for this person. Issues and pages of the wiki.
//! Hidden and missing records give the same answer.
use super::*;
use sqlx::postgres::PgRow;
use zack_core::access::{open_sql, standing_sql};
use zack_core::rights;
use zack_proto::{Fact, FactListInput, List, Page, Vouched, VouchedBy};

/// Rows per list.
const ROWS: i64 = 30;
const COMMENTS: i64 = 30;

// Markdown

/// One line of a stored text can be as long as the text.
const LINE: usize = 4_000;

#[derive(Clone, Copy, PartialEq)]
enum Block {
    Text,
    Quote,
    Bullets,
    Numbers,
    Pre,
}
impl Block {
    fn tag(self) -> &'static str {
        match self {
            Self::Text => "p",
            Self::Quote => "blockquote",
            Self::Bullets => "ul",
            Self::Numbers => "ol",
            Self::Pre => "pre",
        }
    }
}
struct Writer<'a> {
    out: &'a mut Bounded,
    open: Option<Block>,
}
impl Writer<'_> {
    fn close(&mut self) {
        if let Some(block) = self.open.take() {
            // Past the limit too. The few bytes are part of the reserve of every page.
            let _ = write!(self.out.html, "</{}>", block.tag());
        }
    }
    fn within(&mut self, block: Block) {
        if self.open != Some(block) {
            self.close();
            if self.out.push(&format!("<{}>", block.tag())) {
                self.open = Some(block);
            }
        }
    }
}
/// The common part of Markdown. All text is escaped, so stored HTML stays text.
fn markdown(text: &str, out: &mut Bounded) {
    linked_markdown(text, out, &saved::Links::default());
}
fn linked_markdown(text: &str, out: &mut Bounded, links: &saved::Links) {
    let inline = |s: &str| inline(s, links);
    let mut w = Writer { out, open: None };
    let mut fence = None;
    for line in text.lines() {
        if w.out.full {
            break;
        }
        let short: String;
        let line = match line.char_indices().nth(LINE) {
            Some((at, _)) => {
                short = format!("{}…", &line[..at]);
                &short
            }
            None => line,
        };
        let bare = line.trim();
        if let Some(mark) = fence {
            if bare.starts_with(mark) {
                fence = None;
                w.close();
            } else {
                w.out.push(&format!("{}\n", prose(line)));
            }
            continue;
        }
        if let Some(mark) = ["```", "~~~"].into_iter().find(|m| bare.starts_with(m)) {
            fence = Some(mark);
            w.close();
            w.within(Block::Pre);
        } else if bare.is_empty() {
            w.close();
        } else if let Some((level, title)) = heading(bare) {
            w.close();
            let tag = if level < 3 { "h2" } else { "h3" };
            w.out.push(&format!("<{tag}>{}</{tag}>", inline(title)));
        } else if bare.len() >= 3
            && ["-", "*", "_"]
                .iter()
                .any(|c| bare.replace(c, "").is_empty())
        {
            w.close();
            w.out.push("<hr>");
        } else if bare.starts_with('|') {
            // A table keeps its columns in a fixed-width block.
            w.within(Block::Pre);
            w.out.push(&format!("{}\n", prose(bare)));
        } else if let Some(item) = ["- ", "* ", "+ "].iter().find_map(|m| bare.strip_prefix(m)) {
            w.within(Block::Bullets);
            w.out.push(&format!("<li>{}", inline(item)));
        } else if let Some((number, item)) = numbered(bare) {
            w.within(Block::Numbers);
            w.out
                .push(&format!("<li value=\"{number}\">{}", inline(item)));
        } else if let Some(quote) = bare.strip_prefix('>') {
            w.within(Block::Quote);
            w.out.push(&format!("{}\n", inline(quote.trim())));
        } else {
            // A plain line goes on with the paragraph or the list item above it.
            if matches!(w.open, None | Some(Block::Pre)) {
                w.within(Block::Text);
            }
            w.out.push(&format!("{}\n", inline(bare)));
        }
    }
    w.close();
}
/// Escaped, for a text that somebody only reads. Nothing is marked in it.
fn prose(text: &str) -> String {
    tagless(&zack_proto::card::cleaned(text))
}
fn heading(line: &str) -> Option<(usize, &str)> {
    let title = line.trim_start_matches('#');
    let level = line.len() - title.len();
    ((1..=6).contains(&level) && title.starts_with(' ')).then(|| (level, title.trim()))
}
fn numbered(line: &str) -> Option<(u32, &str)> {
    let (number, item) = line.split_once(". ")?;
    let digits = number.len() <= 9 && number.bytes().all(|b| b.is_ascii_digit());
    Some((number.parse().ok().filter(|_| digits)?, item))
}
fn inline(text: &str, links: &saved::Links) -> String {
    let (mut out, mut rest) = (String::new(), text);
    while let Some(at) = rest.find(['`', '*', '[', '{', '!']) {
        out.push_str(&links.prose(prose(&rest[..at])));
        rest = &rest[at..];
        let (html, used) = span(rest, links).unwrap_or_else(|| (rest[..1].into(), 1));
        out.push_str(&html);
        rest = &rest[used..];
    }
    out + &links.prose(prose(rest))
}
/// The span that starts here, and how many bytes of the text it takes.
fn span(text: &str, links: &saved::Links) -> Option<(String, usize)> {
    let between = |open: &str, close: &str| {
        let (inner, _) = text.strip_prefix(open)?.split_once(close)?;
        (!inner.is_empty()).then_some((inner, open.len() + inner.len() + close.len()))
    };
    if let Some((code, used)) = between("`", "`") {
        return Some((format!("<code>{}</code>", prose(code)), used));
    }
    if let Some((bold, used)) = between("**", "**") {
        return Some((format!("<b>{}</b>", prose(bold)), used));
    }
    if let Some((link, used)) = between("[[", "]]") {
        let (slug, label) = link.split_once('|').unwrap_or((link, link));
        let path = if let Some(path) = links.path(slug) {
            path
        } else if Ref::is_issue_key(slug) {
            issue_path(slug)?
        } else {
            wiki_path(slug)?
        };
        return Some((format!("<a href=\"{path}\">{}</a>", prose(label)), used));
    }
    if let Some((key, used)) = between("{", "}")
        && Ref::is_issue_key(key)
    {
        return Some((format!("<a href=\"/issues/{key}\">{key}</a>"), used));
    }
    // Only the local file route may load a picture. An external image
    // would tell a third party who opened this page.
    let image = text.starts_with("![");
    if let Some((label, rest)) = text
        .strip_prefix(if image { "![" } else { "[" })?
        .split_once("](")
        && (image || !label.is_empty())
        && !label.contains(['[', ']'])
        && let Some((target, tail)) = rest.split_once(')')
        && target.starts_with("/api/v1/files/")
    {
        // v1 stores a picture width in the Markdown title, for example "=480".
        let (url, width) = match target.split_once(" \"=") {
            Some((url, size)) if image => {
                let size = size.strip_suffix('"')?;
                if !(2..=4).contains(&size.len()) || !size.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                (url, format!(r#" width="{size}""#))
            }
            _ => (target, String::new()),
        };
        let raw = url.strip_prefix("/api/v1/files/")?;
        if raw != raw.parse::<Id>().ok()?.to_string() {
            return None;
        }
        let label = prose(label);
        let inside = if image {
            format!(r#"<img loading="lazy" src="{url}" alt="{label}"{width}>"#)
        } else {
            label
        };
        return Some((
            format!(r#"<a href="{url}">{inside}</a>"#),
            text.len() - tail.len(),
        ));
    }
    let (label, _) = between("[", "](")?;
    let (url, _) = text[label.len() + 3..].split_once(')')?;
    if !label.contains(['[', ']'])
        && let Some(path) = links.path(url)
    {
        return Some((
            format!(r#"<a href="{path}">{}</a>"#, prose(label)),
            label.len() + url.len() + 4,
        ));
    }
    let web = url.starts_with("https://") || url.starts_with("http://");
    (web && !label.contains(['[', ']']) && !url.contains(char::is_whitespace)).then(|| {
        (
            format!("<a href=\"{}\">{}</a>", prose(url), prose(label)),
            label.len() + url.len() + 4,
        )
    })
}

// Sign-in

const INTRO: &str = "<h1>Sign in to Zack</h1><p>We mail you a code. There is no password.</p>";

/// Below the sign-in and at the end of the home page.
pub(super) const GET_ZACK: &str = "<p class=\"more\"><a href=\"/download\">Get the Zack app</a><a href=\"/connect\">Enter a code</a></p>";
pub(super) fn front(path: &str) -> SignIn<'_> {
    SignIn {
        path,
        intro: INTRO,
        front: true,
        kept: String::new(),
    }
}
/// The two sign-in steps on a page that takes no other form.
pub(super) async fn enter(app: &Arc<App>, path: &str, request: Request) -> Response {
    let run = async {
        let (parts, form) = submitted(app, request).await?;
        Ok(match person(app, &parts).await? {
            Some(_) => redirect(path),
            None => front(path).post(app, &parts, &form).await,
        })
    };
    run.await.unwrap_or_else(failed)
}

pub(super) async fn home(State(app): AppRef, request: Request) -> Response {
    if let Some(key) = request
        .uri()
        .query()
        .into_iter()
        .flat_map(|query| query.split('&'))
        .find_map(|pair| pair.strip_prefix("t="))
        .and_then(|s| {
            s.parse::<u32>()
                .ok()
                .filter(|n| *n > 0)
                .map(Ref::Issue)
                .or_else(|| Ref::typed_key(s))
        })
    {
        return issue(State(app), Path(key.to_string()), request).await;
    }
    let (parts, _) = request.into_parts();
    let run = async {
        match person(&app, &parts).await? {
            Some(caller) if parts.uri.query() == Some(ALL) => {
                let mut tx = app
                    .scoped(caller.principal.workspace, caller.principal.actor)
                    .await?;
                let list = computers(&app, &mut tx, &caller, 28_000).await?;
                let body = format!("<h1>Signed in as you</h1>{list}{BACK}");
                Ok(page(200, "Signed in as you", &body))
            }
            Some(caller) => overview(&app, &caller).await,
            None if crate::people::waiting(&app).await? => Ok(people::nobody_yet()),
            None => Ok(front("/").show(&app, &parts, 200, None)),
        }
    };
    run.await.unwrap_or_else(failed)
}
pub(super) async fn home_post(State(app): AppRef, request: Request) -> Response {
    let run = async {
        let (parts, form) = submitted(&app, request).await?;
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(front("/").post(&app, &parts, &form).await);
        };
        let Some(id) = form.action.strip_prefix("end:") else {
            return Ok(redirect("/"));
        };
        if !csrf_valid(&app, &holder(&caller), "/logout", &form.csrf) {
            return Err(ErrorCode::Forbidden);
        }
        let id = id.parse().map_err(|_| ErrorCode::NotFound)?;
        oauth::end_own(&app, &caller, id).await?;
        Ok(redirect("/#computers"))
    };
    run.await.unwrap_or_else(failed)
}
pub(super) async fn logout(State(app): AppRef, request: Request) -> Response {
    let run = async {
        let (parts, form) = submitted(&app, request).await?;
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(signed_out(&app, "/"));
        };
        if !csrf_valid(&app, &holder(&caller), "/logout", &form.csrf) {
            return Err(ErrorCode::Forbidden);
        }
        Ok(sign_out(&app, &caller, "/").await)
    };
    run.await.unwrap_or_else(failed)
}

// Home

async fn overview(app: &App, caller: &Caller) -> Result<Response, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let viewer = Viewer::load(&mut tx, p).await?;
    let needs = needs_you(&mut tx, &viewer).await?;
    let computers = computers(app, &mut tx, caller, 5_000).await?;
    drop(tx);
    let main = format!(
        "<section class=\"card\"><h1>Needs you</h1>{needs}</section>
<div class=\"bar\"><p>Signed in as <b>{}</b></p><a href=\"/notifications\">Notifications</a><a href=\"/people\">People</a><a href=\"/agents\">Agents</a><a href=\"/slack\">{}Slack</a><form method=\"post\" action=\"/logout\"><input type=\"hidden\" name=\"csrf\" value=\"{}\"><button>Sign out</button></form></div>
<section class=\"card\" id=\"computers\"><h2>Signed in as you</h2>{computers}</section>
{GET_ZACK}",
        cut(&caller.name, 80),
        mark::one("slack"),
        csrf(app, &holder(caller), "/logout")
    );
    Ok(phone::shell(200, "Inbox", "/", 0, &main))
}
/// The query that shows every computer.
const ALL: &str = "computers=all";

/// The computers, browsers and agents of this person, each with the button that signs it out.
async fn computers(
    app: &App,
    tx: &mut Tx<'_>,
    caller: &Caller,
    limit: usize,
) -> Result<String, ErrorCode> {
    let p = caller.principal;
    let rows = sqlx::query(
        "SELECT *,count(*) OVER () AS total FROM (
           SELECT c.id,a.id=$2 AS me,a.name,coalesce(c.host,c.device_label) AS place,c.client_id='zack-web' AS web,
                  coalesce(t.last_used_at,c.last_used_at) AS used,c.created_at
           FROM connections c JOIN actors a ON a.workspace_id=c.workspace_id AND a.id=c.actor_id
           LEFT JOIN token_families f ON f.workspace_id=c.workspace_id AND f.connection_id=c.id
           LEFT JOIN api_tokens t ON t.workspace_id=c.workspace_id AND t.id=c.id
           WHERE c.workspace_id=$1 AND $2 IN (a.id,a.owner_id) AND c.revoked_at IS NULL AND c.archived_at IS NULL
             AND a.enabled AND a.archived_at IS NULL
             AND (f.revoked_at IS NULL AND f.expires_at>now() OR t.id IS NOT NULL AND t.revoked_at IS NULL)
           UNION ALL
           SELECT t.id,a.id=$2,a.name,t.name,false,t.last_used_at,t.created_at
           FROM api_tokens t JOIN actors a ON a.workspace_id=t.workspace_id AND a.id=t.actor_id
           WHERE t.workspace_id=$1 AND $2 IN (a.id,a.owner_id) AND t.revoked_at IS NULL
             AND a.enabled AND a.archived_at IS NULL
             AND NOT EXISTS(SELECT FROM connections c WHERE c.workspace_id=t.workspace_id AND c.id=t.id)
         ) signed_in ORDER BY id=$3 DESC,coalesce(used,created_at) DESC,id LIMIT 200",
    )
    .bind(p.workspace)
    .bind(p.actor)
    .bind(p.connection)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let mut out = Bounded::new(limit);
    let mut shown = 0;
    for row in &rows {
        let (id, me): (Id, bool) = (row.get("id"), row.get("me"));
        let (name, place): (&str, &str) = (row.get("name"), row.get("place"));
        let title = match (row.get("web"), me) {
            (true, _) => cut(place, 80),
            (_, true) => format!("You on {}", cut(place, 80)),
            (_, false) => format!("{} on {}", cut(name, 80), cut(place, 80)),
        };
        let used = match row.get::<Option<Time>, _>("used") {
            Some(at) => format!("Last used {}", ago(at)),
            None => format!("Signed in {}", ago(row.get("created_at"))),
        };
        let end = if id == p.connection {
            "<span class=\"chip\">This browser</span>".into()
        } else {
            format!("<button name=\"action\" value=\"end:{id}\">Sign out</button>")
        };
        let whose = if me { "" } else { "Your agent · " };
        let piece = format!(
            "<li><div><span><b>{title}</b><small>{whose}{used}</small></span>{end}</div></li>"
        );
        if !out.push(&piece) {
            break;
        }
        shown += 1;
    }
    let total = rows.first().map_or(0, |r| r.get::<i64, _>("total"));
    let more = if total > shown {
        format!(
            "<p class=\"fine\">{} more. <a href=\"/?{ALL}\">Show all</a></p>",
            total - shown
        )
    } else {
        String::new()
    };
    Ok(format!(
        "<form method=\"post\" action=\"/\"><input type=\"hidden\" name=\"csrf\" value=\"{}\"><ul class=\"rows ends\">{}</ul></form>{more}",
        csrf(app, &holder(caller), "/logout"),
        out.html
    ))
}
pub(super) fn ago(at: Time) -> String {
    let minutes = (Utc::now() - at).num_minutes();
    let (n, unit) = match minutes {
        ..=0 => return "just now".into(),
        1..=59 => (minutes, "minute"),
        60..=1439 => (minutes / 60, "hour"),
        _ => (minutes / 1440, "day"),
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}
/// A list of links within `limit` bytes. `more` says what follows it, with `#` for the number of
/// rows that are left.
pub(super) fn list<T>(
    rows: &[T],
    total: i64,
    limit: usize,
    empty: &str,
    more: &str,
    item: impl Fn(&T) -> Item,
) -> String {
    if rows.is_empty() {
        return format!("<p>{empty}</p>");
    }
    let mut out = Bounded::new(limit);
    let mut shown = 0;
    for row in rows {
        let Item {
            href,
            title,
            detail,
            from_agent,
            chip,
        } = item(row);
        let piece = format!(
            "<li><a href=\"{}\"><span><b>{}</b><small>{}{}</small></span><span class=\"chip\">{}</span></a></li>",
            esc(&href),
            cut(&title, 180),
            logo(from_agent.as_deref()),
            cut(&detail, 160),
            esc(&chip)
        );
        if !out.push(&piece) {
            break;
        }
        shown += 1;
    }
    let more = if total > shown {
        let more = more.replace('#', &(total - shown).to_string());
        format!("<p class=\"more\">{more}</p>")
    } else {
        String::new()
    };
    format!("<ul class=\"rows\">{}</ul>{more}", out.html)
}
/// The rows after `from`, and the way to those after them. Every row carries the `total`.
fn paged(rows: &[PgRow], show: &str, from: i64, item: impl Fn(&PgRow) -> Item) -> String {
    let total = rows.first().map_or(0, |row| row.get::<i64, _>("total")) - from;
    let next = from + ROWS.min(rows.len() as i64);
    let more = format!("<a href=\"/find?show={show}&amp;from={next}\">Show more</a>");
    list(rows, total, 30_000, "Nothing here.", &more, item)
}
pub(super) struct Item {
    pub href: String,
    pub title: String,
    pub detail: String,
    /// For an agent the detail names first: the word its logo, which leads the line, goes by.
    pub from_agent: Option<String>,
    pub chip: String,
}
fn joined(parts: &[Option<String>]) -> String {
    let parts: Vec<&str> = parts.iter().flatten().map(String::as_str).collect();
    parts.join(" · ")
}
/// `in_progress` as people read it.
pub(super) fn words(code: &str) -> String {
    let mut text = code.replace('_', " ");
    if let Some(first) = text.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    text
}

/// Everything `/approve/{id}` would let this person decide now, by the rules of
/// `decision` and of the inbox in Core. A request on an issue that is hidden from them
/// cannot be decided there, so it is left out. Whoever approves keys still sees those,
/// without the issue.
pub(super) async fn needs(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    limit: i64,
) -> Result<Vec<PgRow>, ErrorCode> {
    sqlx::query(&format!(
        "SELECT *,count(*) OVER () AS total FROM (
           SELECT r.id,r.kind,r.created_at AS at,who.name AS requester,worker.name AS receiver,zack_issue_key(i) AS key,
                  CASE WHEN who.kind='agent' THEN coalesce(who.policy->>'client',who.name) END AS tool,
                  coalesce(jsonb_array_length(b.refs),0) AS keys,
                  CASE r.kind WHEN 'ask' THEN r.body->>'question' END AS title,
                  CASE r.kind WHEN 'handoff' THEN r.body->>'need' END AS detail
           FROM requests r
           JOIN actors who ON who.workspace_id=r.workspace_id AND who.id=r.requester_id
           LEFT JOIN key_batches b ON b.workspace_id=r.workspace_id AND b.id=r.id
           LEFT JOIN actors worker ON worker.workspace_id=r.workspace_id
             AND worker.id=coalesce(b.target_actor_id,r.claimed_by,r.target_id)
           LEFT JOIN issues i ON i.workspace_id=r.workspace_id AND i.id=r.issue_id AND {known}
             WHERE r.workspace_id=$1 AND r.archived_at IS NULL
             AND (r.snoozed_until IS NULL OR r.snoozed_until<=now())
             AND (r.kind='key' OR r.issue_id IS NULL OR i.id IS NOT NULL)
             AND {DECIDES}
             AND CASE r.kind
               WHEN 'handoff' THEN r.state='pending_release' AND coalesce(r.deadline>now(),true)
               WHEN 'ask' THEN r.state='fallback' OR r.state='pending'
                 AND (coalesce(r.deadline>now(),true) OR r.body->>'fallback' IS NOT NULL)
               WHEN 'takeover' THEN false
               ELSE r.state='pending' AND coalesce(r.deadline>now(),true) END
           UNION ALL
           SELECT p.id,p.op,p.created_at,who.name,NULL,zack_issue_key(i),CASE WHEN who.kind='agent' THEN coalesce(who.policy->>'client',who.name) END,0,
                  CASE p.op WHEN 'issue.create' THEN p.frozen_input->'fields'->>'title'
                    WHEN 'page.save' THEN p.frozen_input->>'title'
                    WHEN 'project.save' THEN p.frozen_input->>'name'
                    WHEN 'label.save' THEN p.frozen_input->>'name'
                    WHEN 'issue.transition' THEN p.frozen_input->>'status' END,NULL
           FROM proposals p
           JOIN actors who ON who.workspace_id=p.workspace_id AND who.id=p.author_id
           LEFT JOIN issues i ON i.workspace_id=p.workspace_id AND i.id=p.target_id AND p.op IN ('issue.update','issue.transition') AND {known}
             WHERE p.workspace_id=$1 AND p.reviewer_id=$2 AND p.archived_at IS NULL
             AND p.state='pending' AND (p.expires_at IS NULL OR p.expires_at>now())
         ) waiting ORDER BY at DESC,id LIMIT $5",
        // What was asked about an issue outlives it. Only an issue that is not for them closes it.
        known = format!("{}<2", standing_sql("'issue'", "i.id"))
    ))
    .bind(viewer.workspace)
    .bind(viewer.actor)
    .bind(viewer.owner)
    .bind(viewer.delegated)
    .bind(limit)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)
}
/// What a row of `needs` is, in one word.
pub(super) fn chip(kind: &str) -> &'static str {
    match kind {
        "key" => "Key",
        "handoff" => "Handoff",
        "ask" => "Question",
        "approval" => "Approval",
        _ => "Proposal",
    }
}
async fn needs_you(tx: &mut Tx<'_>, viewer: &Viewer) -> Result<String, ErrorCode> {
    let rows = needs(tx, viewer, ROWS).await?;
    let empty = "All clear. Nothing waiting on you.";
    let total = rows.first().map_or(0, |row| row.get("total"));
    let more = "And # more in the Zack app.";
    Ok(list(&rows, total, 8_000, empty, more, |row| {
        let text = |name: &str| row.get::<Option<String>, _>(name);
        let receiver = text("receiver").unwrap_or_default();
        let title = text("title").unwrap_or_default();
        let keys = usize::try_from(row.get::<i32, _>("keys")).unwrap_or_default();
        let kind = row.get("kind");
        let title = match kind {
            "key" => key_question(&receiver, keys),
            "handoff" => release_question(&receiver),
            "ask" => title,
            "approval" => APPROVAL_QUESTION.into(),
            op => proposal_question(op, &title, Some(&title)),
        };
        let key = row.get::<Option<String>, _>("key");
        Item {
            href: format!("/approve/{}", row.get::<Id, _>("id")),
            title,
            detail: joined(&[
                text("requester").map(|name| format!("From {name}")),
                key,
                text("detail"),
            ]),
            from_agent: row.get("tool"),
            chip: chip(kind).into(),
        }
    }))
}
pub(super) async fn issues(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    show: &str,
    from: i64,
) -> Result<String, ErrorCode> {
    let which = match show {
        "mine" => "i.status NOT IN ('done','canceled') AND i.assignee_id=$2",
        "triage" => "i.status='triage'",
        "closed" => "i.status IN ('done','canceled')",
        _ => "i.status NOT IN ('done','canceled')",
    };
    let rows = sqlx::query(&format!(
        "SELECT i.id,zack_issue_key(i) AS key,i.title,i.status,p.name AS project,count(*) OVER () AS total FROM issues i
         LEFT JOIN projects p ON p.workspace_id=i.workspace_id AND p.id=i.project_id
         WHERE i.workspace_id=$1 AND {which} AND i.archived_at IS NULL AND {open}
         ORDER BY array_position(ARRAY['in_progress','in_review','todo','triage','backlog'],i.status),
           i.updated_at DESC,i.number DESC LIMIT $5 OFFSET $6",
        open = open_sql("'issue'", "i.id")
    ))
    .bind(viewer.workspace)
    .bind(viewer.actor)
    .bind(viewer.owner)
    .bind(viewer.delegated)
    .bind(ROWS)
    .bind(from)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    Ok(paged(&rows, show, from, |row| Item {
        href: format!("/issues/{}", row.get::<Id, _>("id")),
        title: row.get("title"),
        detail: joined(&[Some(row.get("key")), row.get("project")]),
        from_agent: None,
        chip: words(row.get("status")),
    }))
}
pub(super) async fn pages(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    show: &str,
    from: i64,
) -> Result<String, ErrorCode> {
    // A shared name wins over a private one, so a private page behind it needs its id.
    let rows = sqlx::query(&format!(
        "SELECT p.id,p.slug,p.title,p.scope,count(*) OVER () AS total,
                CASE WHEN p.scope='private' AND EXISTS(SELECT FROM page_aliases a WHERE a.workspace_id=$1
                  AND a.slug=p.slug AND a.scope='workspace' AND a.page_id<>p.id) THEN p.id::text ELSE p.slug END AS name
         FROM pages p WHERE p.workspace_id=$1 AND p.archived_at IS NULL AND {open}
           AND (NOT $7 OR p.review->>'due'='true')
         ORDER BY p.updated_at DESC,p.id LIMIT $5 OFFSET $6",
        open = open_sql("'page'", "p.id")
    ))
    .bind(viewer.workspace)
    .bind(viewer.actor)
    .bind(viewer.owner)
    .bind(viewer.delegated)
    .bind(ROWS)
    .bind(from)
    .bind(show == "review")
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let pages = paged(&rows, show, from, |row| Item {
        href: match row.get::<&str, _>("name") {
            slug if saved::address(slug).is_some() => format!("/wiki/{}", row.get::<Id, _>("id")),
            slug => format!("/wiki/{slug}"),
        },
        title: row.get("title"),
        detail: row.get("slug"),
        from_agent: None,
        chip: match row.get("scope") {
            "private" => "Private".into(),
            _ => "Shared".into(),
        },
    });
    Ok(format!(r#"<a href="/wiki/saved">Saved chats</a>{pages}"#))
}

// Issues and pages

/// The same words for a record that is hidden, archived or was never there.
fn missing() -> Response {
    page(
        404,
        "Not found",
        &format!(
            "<h1>Nothing to see here</h1><p>The link is wrong, or you have no access to what it names.</p>{BACK}"
        ),
    )
}
pub(super) fn issue_path(id: &str) -> Option<String> {
    if let Some(key) = Ref::typed_key(id) {
        return Some(format!("/issues/{key}"));
    }
    let id: Id = id.parse().ok()?;
    Some(format!("/issues/{id}"))
}
/// Only for what can be the name of a page, so the path is safe in a header and a link.
fn wiki_path(slug: &str) -> Option<String> {
    let name: Ref = format!("wiki:{slug}").parse().ok()?;
    matches!(name, Ref::Wiki(_)).then(|| format!("/wiki/{slug}"))
}
pub(super) async fn wiki_post(
    State(app): AppRef,
    Path(slug): Path<String>,
    request: Request,
) -> Response {
    let run = async {
        let path = wiki_path(&slug).ok_or(ErrorCode::NotFound)?;
        let (parts, form) = submitted(&app, request).await?;
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(front(&path).post(&app, &parts, &form).await);
        };
        if form.action.is_empty() {
            return Ok(redirect(&path));
        }
        if !csrf_valid(&app, &holder(&caller), &path, &form.csrf) {
            return Err(ErrorCode::Forbidden);
        }
        let input = zack_proto::PageReviewInput {
            id: slug.parse().map_err(|_| ErrorCode::NotFound)?,
            expected: form.rev.ok_or(ErrorCode::InvalidInput)?,
            action: zack_core::access::unwire(&form.action).map_err(|_| ErrorCode::InvalidInput)?,
        };
        match phone::write(&app, &caller, &form, Input::PageReview(Box::new(input))).await {
            Ok(_) => Ok(redirect(&path)),
            Err(ErrorCode::StaleRevision) => Ok(notice(
                409,
                "This page changed",
                "Read the latest version before reviewing it. Nothing was changed.",
            )),
            Err(code) => Err(code),
        }
    };
    run.await.unwrap_or_else(unread)
}

// A draft has no live issue number. Its old number still names the proposal
// after approval, when the new issue may have a different number and audience.
async fn draft_bookmark(tx: &mut Tx<'_>, viewer: &Viewer, key: Ref) -> Result<Response, ErrorCode> {
    let (table, name) = match key {
        Ref::Issue(n) => ("task#number", n.to_string()),
        Ref::IssueKey(name) => ("task#key", name),
        _ => return Err(ErrorCode::NotFound),
    };
    let row: Option<(Id, Id, bool)> = sqlx::query_as(
        "SELECT p.id,p.target_id,p.state='accepted' FROM migration_map m
         JOIN proposals p ON p.workspace_id=m.workspace_id AND m.target_ref='proposal:'||p.id
         WHERE m.workspace_id=$1 AND m.source_table=$2 AND m.source_id=$3
           AND p.kind='draft' AND p.op='issue.create' AND p.archived_at IS NULL
           AND (p.state='accepted' OR (p.state='pending' AND p.reviewer_id=$4
                AND (p.expires_at IS NULL OR p.expires_at>now())))",
    )
    .bind(viewer.workspace)
    .bind(table)
    .bind(name)
    .bind(viewer.actor)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let (proposal, issue, accepted) = row.ok_or(ErrorCode::NotFound)?;
    if !accepted {
        return Ok(redirect(&format!("/approve/{proposal}")));
    }
    if !zack_core::access::visible(tx, viewer, "issue", issue).await? {
        return Err(ErrorCode::NotFound);
    }
    Ok(redirect(&format!("/issues/{issue}")))
}

pub(super) async fn issue(
    State(app): AppRef,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        let path = issue_path(&id).ok_or(ErrorCode::NotFound)?;
        match person(&app, &parts).await? {
            Some(caller) => {
                if let Some(key) = Ref::typed_key(&id) {
                    let p = caller.principal;
                    let mut tx = app.scoped(p.workspace, p.actor).await?;
                    let viewer = Viewer::load(&mut tx, p).await?;
                    return match zack_core::access::resolve(&mut tx, &viewer, &key).await {
                        Ok((_, id)) => Ok(redirect(&format!("/issues/{id}"))),
                        Err(ErrorCode::NotFound) => draft_bookmark(&mut tx, &viewer, key).await,
                        Err(code) => Err(code),
                    };
                }
                let id = id.parse().map_err(|_| ErrorCode::NotFound)?;
                issue_page(&app, &caller, id, all(&parts), 200, None, "").await
            }
            None => Ok(front(&path).show(&app, &parts, 200, None)),
        }
    };
    run.await.unwrap_or_else(unread)
}
pub(super) async fn wiki(
    State(app): AppRef,
    Path(slug): Path<String>,
    request: Request,
) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        let path = wiki_path(&slug).ok_or(ErrorCode::NotFound)?;
        match person(&app, &parts).await? {
            Some(caller) => {
                if let Some(address) = saved::address(&slug) {
                    match saved::show(&app, &caller, address, &parts).await {
                        Err(ErrorCode::NotFound) => (),
                        result => return result,
                    }
                }
                wiki_page(&app, &caller, slug, all(&parts)).await
            }
            None => Ok(front(&path).show(&app, &parts, 200, None)),
        }
    };
    run.await.unwrap_or_else(unread)
}
pub(super) fn unread(code: ErrorCode) -> Response {
    match code {
        ErrorCode::NotFound => missing(),
        code => failed(code),
    }
}
/// Whose word a proof is, and what they cite. An agent stays an agent, whoever it cites.
fn whose(proof: &Vouched, name: Option<&str>) -> String {
    let cites = proof.cites.as_deref().map(|c| format!(", citing {c}"));
    match (proof.by, name) {
        (VouchedBy::PullRequest, _) => "The pull request was merged".into(),
        (_, Some(name)) => format!("{name}{}", cites.unwrap_or_default()),
        (VouchedBy::Person, None) => "A person".into(),
        (VouchedBy::Agent, None) => "An agent".into(),
    }
}
/// Somebody asked for all of a long text.
fn all(parts: &Parts) -> bool {
    parts.uri.query() == Some("all=1")
}
fn part(full: bool) -> &'static str {
    if full {
        "<p class=\"fine\">This is not all of it. Open it in the Zack app.</p>"
    } else {
        "<p class=\"more\"><a href=\"?all=1\">This is not all of it. Show all</a></p>"
    }
}

/// `typed` is a comment that was not taken.
pub(super) async fn issue_page(
    app: &App,
    caller: &Caller,
    id: Id,
    full: bool,
    status: u16,
    message: Option<&str>,
    typed: &str,
) -> Result<Response, ErrorCode> {
    let room = |short| if full { WHOLE } else { short };
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let viewer = Viewer::load(&mut tx, p).await?;
    let issue = sqlx::query(&format!(
        "SELECT i.rev,zack_issue_key(i) AS key,i.title,i.body,i.status,i.priority,i.scope,i.stand,i.planned_on,i.due_on,i.project_id,i.assignee_id,p.name AS project,a.name AS assignee
         FROM issues i
         LEFT JOIN projects p ON p.workspace_id=i.workspace_id AND p.id=i.project_id
         LEFT JOIN actors a ON a.workspace_id=i.workspace_id AND a.id=i.assignee_id
         WHERE i.workspace_id=$1 AND i.id=$5 AND i.archived_at IS NULL AND {open}",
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
    .ok_or(ErrorCode::NotFound)?;
    // The issue was just found visible, and its comments share its audience.
    let comments = sqlx::query(
        "SELECT c.id,c.author_id,c.rev,c.body,c.created_at,c.updated_at,a.name,count(*) OVER () AS total FROM comments c
         JOIN actors a ON a.workspace_id=c.workspace_id AND a.id=c.author_id
         WHERE c.workspace_id=$1 AND c.issue_id=$2 AND c.archived_at IS NULL
         ORDER BY c.created_at DESC,c.id DESC LIMIT $3",
    )
    .bind(viewer.workspace)
    .bind(id)
    .bind(if full { 500 } else { COMMENTS })
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    // It is none if this person may not read what it rests on.
    let proof = rights::vouched(&mut tx, &viewer, id).await?;
    let (mut cited, mut who) = (None, None);
    if let Some(proof) = &proof {
        cited = rights::cited(&mut tx, &viewer, Some(id), &proof.source_ref).await?;
        if let Some(actor) = proof.who {
            who = Some(super::actor(&mut tx, viewer.workspace, actor).await?.0);
        }
    }
    let within = (&mut tx, &viewer);
    let [moves, write] = phone::forms(app, caller, within, id, &issue, typed).await?;
    drop(tx);

    let key: String = issue.get("key");
    let mut facts = Bounded::new(room(9_000));
    let mut fact = |label: &str, text: &str| {
        if !text.is_empty() {
            facts.push(&format!(
                "<dt>{label}</dt><dd>{}</dd>",
                cut(text, room(800))
            ));
        }
    };
    let or = |name: &str, none: &str| {
        issue
            .get::<Option<String>, _>(name)
            .unwrap_or_else(|| none.into())
    };
    fact("Priority", &words(issue.get("priority")));
    fact("Project", &or("project", "None"));
    fact("Assignee", &or("assignee", "Nobody"));
    for (field, label) in [("planned_on", "Planned for"), ("due_on", "Due date")] {
        if let Some(day) = issue.get::<Option<zack_proto::Date>, _>(field) {
            fact(label, &day.to_string());
        }
    }
    let stand: Option<Value> = issue.get("stand");
    for (label, name) in [
        ("Goal", "goal"),
        ("Done", "done"),
        ("Next", "next"),
        ("Where", "where"),
        ("Open", "open"),
    ] {
        let text = stand.as_ref().and_then(|s| s[name].as_str());
        fact(label, text.unwrap_or_default());
    }
    if let Some(proof) = proof {
        let canceled = issue.get::<&str, _>("status") == "canceled";
        fact(if canceled { "Reason" } else { "Proof" }, &proof.note);
        fact("Whose word", &whose(&proof, who.as_deref()));
        fact("Quote", proof.quote.as_deref().unwrap_or_default());
    }
    if let Some(source) = cited {
        let text = cut(&source.text, 200);
        facts.push(&match source.path {
            Some(link) => format!(
                "<dt>Source</dt><dd><a href=\"{}\">{text}</a></dd>",
                esc(&link)
            ),
            None => format!("<dt>Source</dt><dd>{text}</dd>"),
        });
    }
    let mut body = Bounded::new(room(10_000));
    markdown(&or("body", ""), &mut body);
    let private = if issue.get::<&str, _>("scope") == "private" {
        "<span class=\"chip\">Private</span>"
    } else {
        ""
    };
    let mut main = format!(
        "<article class=\"card\">{}<div class=\"top\"><b>{key}</b><span class=\"chip\">{}</span>{private}</div><h1>{}</h1><p><a href=\"/issues/{id}/details\">Edit title and details</a> · <a href=\"/issues/{id}/edit\">Edit handover and links</a></p><dl>{}</dl>{}{}{moves}</article><section class=\"card\" id=\"comments\"><h2>Comments</h2>{write}",
        note(message),
        words(issue.get("status")),
        cut(issue.get("title"), 180),
        facts.html,
        body.html,
        if body.full || facts.full {
            part(full)
        } else {
            ""
        }
    );
    if let Some(first) = comments.first() {
        let left = room(CARD.saturating_sub(main.len()));
        let mut out = Bounded::new(left);
        let mut shown = 0;
        for comment in &comments {
            let at: Time = comment.get("created_at");
            let mut details = at.format("%b %-d, %Y, %H:%M UTC").to_string();
            if comment.get::<i64, _>("rev") > 1 {
                let edited: Time = comment.get("updated_at");
                let _ = write!(
                    details,
                    " · Edited {}",
                    edited.format("%b %-d, %Y, %H:%M UTC")
                );
            }
            if comment.get::<Id, _>("author_id") == p.actor {
                let key: Id = comment.get("id");
                let _ = write!(
                    details,
                    " · <a href=\"/issues/{id}/comments/{key}\">Edit</a>"
                );
            }
            let mut piece = Bounded::new(room(left.saturating_sub(700).min(6_000)));
            markdown(comment.get("body"), &mut piece);
            let fits = out.push(&format!(
                "<div class=\"say\"><p class=\"fine\"><b>{}</b> · {}</p>{}{}</div>",
                cut(comment.get("name"), 80),
                details,
                piece.html,
                if piece.full { part(full) } else { "" }
            ));
            if !fits {
                break;
            }
            shown += 1;
        }
        let total: i64 = first.get("total");
        let older = if total > shown {
            let older = total - shown;
            if full {
                format!("<p class=\"fine\">{older} older in the Zack app.</p>")
            } else {
                format!("<p class=\"more\"><a href=\"?all=1\">Show {older} older</a></p>")
            }
        } else {
            String::new()
        };
        let _ = write!(main, "{}{older}", out.html);
    }
    main.push_str("</section>");
    let extra = 6 * typed.len() + if full { 4 * WHOLE } else { 0 };
    Ok(phone::shell(status, &key, "", extra, &main))
}

/// Only server paths are links. A supplied label or quote is always plain text.
fn citation(
    fact: &Fact,
    links: &saved::Links,
    parents: &std::collections::HashMap<String, Id>,
    fallback: &str,
    full: bool,
) -> String {
    let reference = fact.source_ref.to_string();
    let label = cut(fact.source.as_deref().unwrap_or(fallback), 400);
    let legacy = fact.source.as_deref().and_then(|s| links.path(s.trim()));
    let path = match &fact.source_ref {
        Ref::Object { kind, id } if kind == "saved" => Some(format!("/wiki/saved/{id}")),
        _ if legacy.is_some() => legacy,
        Ref::Object { kind, id }
            if kind == "page" && *id == fact.page && label.starts_with("Saved chat, ") =>
        {
            None
        }
        Ref::Object { kind, id } if kind == "page" => Some(format!("/wiki/{id}")),
        Ref::Object { kind, id } if kind == "issue" => Some(format!("/issues/{id}")),
        Ref::Object { kind, id } if kind == "actor" => Some(format!("/people/{id}")),
        Ref::Object { kind, .. } if kind == "comment" => parents
            .get(&reference)
            .map(|id| format!("/issues/{id}#comments")),
        Ref::Object { kind, .. } if kind == "fact" => {
            parents.get(&reference).map(|id| format!("/wiki/{id}"))
        }
        _ => None,
    };
    let source = match path {
        Some(path) => format!("<a href=\"{path}\">{label}</a>"),
        None => label,
    };
    let quote = fact
        .quote
        .as_ref()
        .map(|q| format!(" · “{}”", cut(q, if full { 4000 } else { 320 })));
    format!("{source}{}", quote.unwrap_or_default())
}

/// Comments open on their issue and facts on their page. Check each source again
/// in this transaction before exposing the id of its parent.
async fn parents(
    app: &App,
    caller: &Caller,
    facts: &[Fact],
) -> Result<std::collections::HashMap<String, Id>, ErrorCode> {
    let refs: Vec<_> = facts
        .iter()
        .filter_map(|f| match &f.source_ref {
            Ref::Object { kind, .. } if matches!(kind.as_str(), "comment" | "fact") => {
                Some(f.source_ref.to_string())
            }
            _ => None,
        })
        .collect();
    if refs.is_empty() {
        return Ok(Default::default());
    }
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let viewer = Viewer::load(&mut tx, p).await?;
    let rows: Vec<(String, Id)> = sqlx::query_as(&format!(
        "SELECT r.ref,coalesce(c.issue_id,f.page_id) FROM
         (SELECT ref,split_part(ref,':',1) AS kind,split_part(ref,':',2)::uuid AS id FROM unnest($5::text[]) ref) r
         LEFT JOIN comments c ON r.kind='comment' AND c.workspace_id=$1 AND c.id=r.id
         LEFT JOIN memory_facts f ON r.kind='fact' AND f.workspace_id=$1 AND f.id=r.id
         WHERE {}", open_sql("r.kind", "r.id")))
        .bind(viewer.workspace).bind(viewer.actor).bind(viewer.owner).bind(viewer.delegated)
        .bind(refs).fetch_all(&mut *tx).await.map_err(db)?;
    Ok(rows.into_iter().collect())
}

/// Core reads the page and its facts. A fact also needs access to all it was taken from.
async fn wiki_page(
    app: &App,
    caller: &Caller,
    slug: String,
    full: bool,
) -> Result<Response, ErrorCode> {
    let room = |short| if full { WHOLE } else { short };
    let input = PageGetInput {
        r#ref: Ref::Wiki(slug),
        version: None,
    };
    let page = fetch(app, caller, Input::PageGet(Box::new(input))).await?;
    let page: Page = serde_json::from_value(page).map_err(|_| ErrorCode::Unavailable)?;
    let input = FactListInput {
        page: page.id,
        as_of: None,
        history: None,
        limit: Some(50),
        cursor: None,
    };
    let known = fetch(app, caller, Input::FactList(Box::new(input))).await?;
    let known: List<Fact> = serde_json::from_value(known).map_err(|_| ErrorCode::Unavailable)?;

    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let (name, tool) = actor(&mut tx, p.workspace, page.author).await?;
    let links = saved::Links::load(&mut tx, caller, &page.markdown, &known.items).await?;
    drop(tx);
    let mut text = Bounded::new(room(18_000));
    linked_markdown(&page.markdown, &mut text, &links);
    let mut main = format!(
        "<article class=\"card\"><div class=\"top\"><code>{}</code><span>Updated {} by {}{}{}</span></div><h1>{}</h1>{}{}</article>",
        cut(&page.slug, 120),
        page.updated_at.format("%b %-d, %Y"),
        logo(tool.as_deref()),
        cut(&name, 80),
        if tool.is_some() { " (agent)" } else { "" },
        cut(&page.title, 180),
        text.html,
        if text.full { part(full) } else { "" }
    );
    let review = page.review.as_ref();
    let checked = review
        .and_then(|r| r.checked_at)
        .map(|at| format!("Last checked {}", at.format("%b %-d, %Y")))
        .unwrap_or_else(|| "Not checked".into());
    let (fixed, toggle, label) = if review.is_some_and(|r| r.fixed) {
        let status = if page.scope == zack_proto::Scope::Private {
            " · Fixed · Only people can edit this private page"
        } else {
            " · Fixed · Agents can only suggest edits"
        };
        (status, "unfix", "Unfix")
    } else {
        ("", "fix", "Fix page")
    };
    let (due, request) = if review.is_some_and(|r| r.due) {
        (" · Due for review", "")
    } else {
        (
            "",
            "<button name=\"action\" value=\"due\">Request review</button>",
        )
    };
    let open = phone::opening(app, caller, &format!("/wiki/{}", page.id));
    let _ = write!(
        main,
        "<section class=\"card\"><p>{checked}{due}{fixed}</p>{open}<input type=\"hidden\" name=\"rev\" value=\"{}\"><div class=\"moves\"><button name=\"action\" value=\"check\">Mark checked</button>{request}<button name=\"action\" value=\"{toggle}\">{label}</button></div></form></section>",
        page.rev
    );
    let mut facts = Bounded::new(room(10_000));
    let parents = parents(app, caller, &known.items).await?;
    let authors = known
        .items
        .iter()
        .filter(|f| f.source.is_none())
        .map(|f| f.author.to_string())
        .collect();
    let authors = names(app, caller, authors).await?;
    let mut shortened = false;
    for fact in &known.items {
        let fallback = match &fact.source_ref {
            Ref::Object { kind, id } if kind == "page" && *id == page.id => page.title.as_str(),
            _ => authors
                .iter()
                .find(|a| a.kind == "actor" && a.id == fact.author.to_string())
                .map_or("Source", |a| a.name.as_str()),
        };
        shortened |= !full && fact.quote.as_ref().is_some_and(|q| q.chars().count() > 320);
        let kind = serde_json::to_value(fact.kind).map_err(|_| ErrorCode::Unavailable)?;
        facts.push(&format!(
            "<li><div><span>{}<small>Since {} · {}</small></span><span class=\"chip\">{}</span></div></li>",
            links.prose(cut(&fact.text, 800)),
            fact.valid_from.format("%b %-d, %Y"),
            citation(fact, &links, &parents, fallback, full),
            words(kind.as_str().unwrap_or_default())
        ));
    }
    if !facts.html.is_empty() {
        let more = if facts.full || shortened || known.cursor.is_some() {
            part(full)
        } else {
            ""
        };
        let _ = write!(
            main,
            "<section class=\"card\"><h2>Known facts</h2><ul class=\"rows\">{}</ul>{more}</section>",
            facts.html
        );
    }
    let extra = if full { 2 * WHOLE } else { 0 };
    Ok(phone::shell(200, &page.title, "", extra, &main))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(text: &str, limit: usize) -> Bounded {
        let mut out = Bounded::new(limit);
        markdown(text, &mut out);
        out
    }

    #[test]
    fn citations_link_only_to_the_record() {
        let id = Id::new_v4();
        let fact: Fact = serde_json::from_value(serde_json::json!({
            "id":id,"rev":"1","page":id,"kind":"decision","text":"Open",
            "source_ref":format!("page:{id}"),"source":"<b>Notes</b>","quote":"A & B",
            "author":id,"valid_from":"2026-01-01T00:00:00Z"
        }))
        .unwrap();
        let html = citation(
            &fact,
            &Default::default(),
            &Default::default(),
            "Guide",
            false,
        );
        assert!(html.contains(&format!("href=\"/wiki/{id}\"")));
        assert!(html.contains("&lt;b&gt;Notes&lt;/b&gt;"));
        assert!(html.contains("A &amp; B"));
    }

    #[test]
    fn markdown_becomes_plain_blocks() {
        let text = "# Top\nOne\ntwo\n\n### Low\n- a `x<y`\n- **b**\n  more\n3. three\n> said\n---\n```sh\n# no <b>\n```\n| a | b |\n[[ops/deploy|Deploy]] [site](https://x.test/?a=1&b=2)";
        let html = render(text, 5_000).html.replace('\n', "");
        assert_eq!(
            html,
            "<h2>Top</h2><p>Onetwo</p><h3>Low</h3><ul><li>a <code>x&lt;y</code><li><b>b</b>more</ul>\
             <ol><li value=\"3\">three</ol><blockquote>said</blockquote><hr><pre># no &lt;b&gt;</pre>\
             <pre>| a | b |</pre><p><a href=\"/wiki/ops/deploy\">Deploy</a> \
             <a href=\"https://x.test/?a=1&amp;b=2\">site</a></p>"
        );
    }
    #[test]
    fn markdown_shows_v1_picture_width_and_allows_empty_captions() {
        let url = "/api/v1/files/00000000-0000-4000-8000-000000000001";
        let inline = |s: &str| inline(s, &Default::default());
        let html = inline(&format!(r#"![a]({url} "=480") ![]({url}) end"#));
        assert_eq!(
            html,
            format!(
                r#"<a href="{url}"><img loading="lazy" src="{url}" alt="a" width="480"></a> <a href="{url}"><img loading="lazy" src="{url}" alt=""></a> end"#
            )
        );
        for bad in [
            format!(r#"![]({url} "=480" onerror="bad")"#),
            format!(r#"![]({url} "=-1")"#),
            format!(r#"![](https://example.test{url} "=480")"#),
        ] {
            assert!(!inline(&bad).contains("<img"), "{bad}");
        }
    }
    #[test]
    fn markdown_injects_nothing() {
        for text in [
            "<script>alert(1)</script>",
            "[x](javascript:alert(1))",
            "[x](https://a\"onclick=b)",
            "[[\"><script>]]",
            "`<script>` **<img src=x>**",
            "- <script>\n1. <script>\n> <script>\n| <script>\n# <script>",
            "```\n</pre><script>",
        ] {
            let html = render(text, 5_000).html;
            for bad in ["<script", "<img", "href=\"javascript", "\"onclick"] {
                assert!(!html.contains(bad), "{text}: {html}");
            }
        }
    }
    #[test]
    fn markdown_stays_within_its_size() {
        for text in [
            "'".repeat(200_000),
            "a line of text\n".repeat(20_000),
            "- item\n".repeat(20_000),
            format!("```\n{}", "x\n".repeat(20_000)),
            "[".repeat(200_000),
        ] {
            let out = render(&text, 3_000);
            // At most one closing tag goes past the limit.
            assert!(out.full && out.html.len() <= 3_020, "{}", out.html.len());
            assert_eq!(
                out.html.matches("<ul>").count(),
                out.html.matches("</ul>").count()
            );
        }
        assert!(render("é", 100).html.contains('é'));
        assert!(!render("short", 100).full);
    }
    #[test]
    fn paths_are_safe() {
        assert_eq!(wiki_path("ops/a_b-1").as_deref(), Some("/wiki/ops/a_b-1"));
        for bad in [
            "",
            "Ops",
            "a b",
            "é",
            "a\r\nx",
            "a\"",
            "/a",
            &"a".repeat(121),
        ] {
            assert_eq!(wiki_path(bad), None, "{bad}");
        }
        assert_eq!(issue_path("nope"), None);
        assert_eq!(words("in_progress"), "In progress");
    }
}
