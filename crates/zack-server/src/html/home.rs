//! The front page: sign-in, then what waits for this person, and one issue or page at a time.
//! Hidden and missing records give the same answer.
use super::{form::Why, lists::*, long::*, *};
use sqlx::postgres::PgRow;
use zack_core::access::{open_sql, standing_sql};
use zack_proto::{EventListInput, EventListOutput, Fact, FactListInput, List, Page};

/// Decisions on one page, and issues and pages below them.
const NEEDS: i64 = 15;
const RECENT: i64 = 5;
const COMMENTS: i64 = 10;
const FACTS: u32 = 8;
/// Bytes of markup for the comments of one page.
const TALK: usize = 5_500;
/// Bytes of markup for an issue and its comments together.
const ISSUE: usize = 12_500;

/// Collects whole pieces of markup up to a size in bytes, so no stored text can push a
/// page over its limit or cut it inside a tag.
pub(super) struct Bounded {
    pub html: String,
    left: usize,
    full: bool,
}
impl Bounded {
    pub fn new(left: usize) -> Self {
        Self {
            html: String::new(),
            left,
            full: false,
        }
    }
    /// Whether the piece fitted. Nothing is added after the first one that did not.
    pub fn push(&mut self, piece: &str) -> bool {
        self.full |= piece.len() > self.left;
        if !self.full {
            self.left -= piece.len();
            self.html.push_str(piece);
        }
        !self.full
    }
}

// Markdown

/// One line of a stored text can be as long as the text. A part of it never is.
const LINE: usize = 6_000;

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
/// The parts of a Markdown text that each fit on a page.
pub(super) fn leaves(text: &str) -> Vec<std::ops::Range<usize>> {
    parts(text, |piece| {
        // The tags of the longest block, for a line that opens one.
        inline(piece).len().max(exact(piece).len()) + 25
    })
}
/// One part of a longer text. It may begin inside a code block.
pub(super) fn markdown_part(text: &str, part: std::ops::Range<usize>) -> String {
    let mut fence = None;
    for line in text[..part.start].lines().map(str::trim) {
        match fence {
            Some(mark) if line.starts_with(mark) => fence = None,
            None => fence = FENCES.into_iter().find(|m| line.starts_with(m)),
            _ => {}
        }
    }
    let mut out = Bounded::new(2 * PART);
    blocks(&text[part], fence, &mut out);
    out.html
}
const FENCES: [&str; 2] = ["```", "~~~"];
/// The common part of Markdown. All text is escaped, so stored HTML stays text.
fn blocks(text: &str, mut fence: Option<&'static str>, out: &mut Bounded) {
    let mut w = Writer { out, open: None };
    if fence.is_some() {
        w.within(Block::Pre);
    }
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
                w.out.push(&format!("{}\n", esc(line)));
            }
            continue;
        }
        if let Some(mark) = FENCES.into_iter().find(|m| bare.starts_with(m)) {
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
            w.out.push(&format!("{}\n", esc(bare)));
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
fn inline(text: &str) -> String {
    let (mut out, mut rest) = (String::new(), text);
    while let Some(at) = rest.find(['`', '*', '[']) {
        out.push_str(&esc(&rest[..at]));
        rest = &rest[at..];
        let (html, used) = span(rest).unwrap_or_else(|| (rest[..1].into(), 1));
        out.push_str(&html);
        rest = &rest[used..];
    }
    out + &esc(rest)
}
/// The span that starts here, and how many bytes of the text it takes.
fn span(text: &str) -> Option<(String, usize)> {
    let between = |open: &str, close: &str| {
        let (inner, _) = text.strip_prefix(open)?.split_once(close)?;
        (!inner.is_empty()).then_some((inner, open.len() + inner.len() + close.len()))
    };
    if let Some((code, used)) = between("`", "`") {
        return Some((format!("<code>{}</code>", esc(code)), used));
    }
    if let Some((bold, used)) = between("**", "**") {
        return Some((format!("<b>{}</b>", esc(bold)), used));
    }
    if let Some((link, used)) = between("[[", "]]") {
        let (slug, label) = link.split_once('|').unwrap_or((link, link));
        let path = wiki_path(slug)?;
        return Some((format!("<a href=\"{path}\">{}</a>", esc(label)), used));
    }
    let (label, _) = between("[", "](")?;
    let (url, _) = text[label.len() + 3..].split_once(')')?;
    let web = url.starts_with("https://") || url.starts_with("http://");
    (web && !label.contains(['[', ']']) && !url.contains(char::is_whitespace)).then(|| {
        (
            format!("<a href=\"{}\">{}</a>", esc(url), esc(label)),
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
        form: None,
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

/// A page for somebody signed in. Everybody else signs in at the same address first.
pub(super) async fn signed(
    app: &App,
    request: Request,
    path: &str,
    show: impl AsyncFnOnce(Caller, Look) -> Result<Response, ErrorCode>,
) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        match person(app, &parts).await? {
            Some(caller) => {
                settle(app, &caller).await;
                show(caller, Look::of(&parts)).await
            }
            None => Ok(front(path).show(app, &parts, 200, None)),
        }
    };
    run.await.unwrap_or_else(unread)
}
pub(super) async fn home(State(app): AppRef, request: Request) -> Response {
    signed(&app, request, "/", async |caller, look| {
        overview(&app, &caller, &look).await
    })
    .await
}
pub(super) async fn home_post(State(app): AppRef, request: Request) -> Response {
    enter(&app, "/", request).await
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

async fn overview(app: &App, caller: &Caller, look: &Look) -> Result<Response, ErrorCode> {
    let p = caller.principal;
    let after = look.moment();
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let viewer = Viewer::load(&mut tx, p).await?;
    let needs = find_needs(&mut tx, &viewer, after, NEEDS).await?;
    let mut main = format!(
        "<section class=\"card\"><h1>Needs you{}</h1>",
        count(needs.total)
    );
    if needs.rows.is_empty() {
        main.push_str(match after {
            None => "<p>All clear. Nothing waiting on you.</p><p class=\"next\"><a href=\"/notifications\">Get told when something does</a></p>",
            Some(_) => "<p>That was the last one.</p>",
        });
    } else {
        let all = &needs.rows[..needs.rows.len().min(NEEDS as usize)];
        let (list, shown) = rows(all, 6_500, need_item);
        main.push_str(&list);
        main.push_str(&onward(needs.rows.len(), shown, || {
            let last = &all[shown - 1];
            let (at, id): (i64, Id) = (last.get("micros"), last.get("id"));
            format!("/?after={at}.{id}")
        }));
    }
    main.push_str("</section>");
    if after.is_none() {
        let issues = find_issues(&mut tx, &viewer, Show::Open, None, None, RECENT).await?;
        let pages = find_pages(&mut tx, &viewer, None, RECENT).await?;
        let mut card = |name, found: Found, none, all, item: fn(&PgRow) -> Item| {
            let _ = write!(main, "<section class=\"card\"><h2>{name}</h2>");
            if found.rows.is_empty() {
                let _ = write!(main, "<p>{none}</p>");
            } else {
                let few = &found.rows[..found.rows.len().min(RECENT as usize)];
                main.push_str(&rows(few, 2_200, item).0);
            }
            let _ = write!(main, "<p class=\"next\">{all}</p></section>");
        };
        let all = match issues.total {
            0 => "<a href=\"/issues/new\">Write the first one</a>".into(),
            1 => "<a href=\"/issues\">All issues</a>".into(),
            n => format!("<a href=\"/issues\">All {n} open issues</a>"),
        };
        card("Open issues", issues, "No open issues.", all, issue_item);
        let all = match pages.total {
            0 | 1 => "<a href=\"/wiki\">Open the wiki</a>".into(),
            n => format!("<a href=\"/wiki\">All {n} pages</a>"),
        };
        card("Wiki", pages, "No pages yet.", all, page_item);
    }
    drop(tx);
    let _ = write!(
        main,
        "<div class=\"bar foot\"><p>Signed in as <b>{}</b></p><form method=\"post\" action=\"/logout\"><input type=\"hidden\" name=\"csrf\" value=\"{}\"><button>Sign out</button></form></div><p class=\"more\"><a href=\"/notifications\">Notifications</a><a href=\"/slack\">Slack</a><a href=\"/keys\">Add a key</a></p>{GET_ZACK}",
        fit(&caller.name, 160),
        csrf(app, &holder(caller), "/logout")
    );
    Ok(shell(200, "Inbox", Tab::Inbox, &main))
}
/// How many decisions wait for this person.
pub(super) async fn waiting(app: &App, caller: &Caller) -> Result<i64, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let viewer = Viewer::load(&mut tx, p).await?;
    Ok(find_needs(&mut tx, &viewer, None, 1).await?.total)
}
/// What waits next, after a decision was made.
pub(super) async fn next(
    app: &App,
    caller: &Caller,
) -> Result<Option<(String, String, i64)>, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let viewer = Viewer::load(&mut tx, p).await?;
    let found = find_needs(&mut tx, &viewer, None, 1).await?;
    Ok(found.rows.first().map(|row| {
        let item = need_item(row);
        (item.href, item.title, found.total)
    }))
}
pub(super) fn joined(parts: &[Option<String>]) -> String {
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
pub(super) async fn find_needs(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    after: Option<(i64, Id)>,
    limit: i64,
) -> Result<Found, ErrorCode> {
    let rows = sqlx::query(&format!(
        "SELECT * FROM (SELECT *,count(*) OVER () AS total,-(extract(epoch FROM at)*1000000)::bigint AS micros FROM (
           SELECT r.id,r.kind,r.created_at AS at,who.name AS requester,worker.name AS receiver,i.number,
                  coalesce(jsonb_array_length(b.refs),0) AS keys,
                  CASE r.kind WHEN 'ask' THEN r.body->>'question' WHEN 'takeover' THEN r.body->>'instruction' END AS title,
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
             AND CASE r.kind
               WHEN 'handoff' THEN r.state='pending_release' AND coalesce(r.deadline>now(),true)
                 AND $2 IN (worker.id,worker.owner_id)
               WHEN 'ask' THEN r.target_id=$2 AND (r.state='fallback' OR r.state='pending'
                 AND (coalesce(r.deadline>now(),true) OR r.body->>'fallback' IS NOT NULL))
               WHEN 'takeover' THEN r.target_id=$2 AND r.state='pending' AND EXISTS(SELECT FROM requests p
                 WHERE p.workspace_id=$1 AND p.id=r.parent_id AND p.state='released' AND p.deadline>now())
               ELSE r.target_id=$2 AND r.state='pending' AND coalesce(r.deadline>now(),true) END
             AND NOT (r.kind='key' AND EXISTS(SELECT FROM requests h WHERE h.workspace_id=$1
               AND h.key_batch_id=r.id AND h.id<>r.id AND h.kind='handoff' AND h.state IN ('open','pending_release')))
           UNION ALL
           SELECT p.id,p.op,p.created_at,who.name,NULL,i.number,0,
                  CASE p.op WHEN 'issue.create' THEN p.frozen_input->'fields'->>'title'
                    WHEN 'issue.update' THEN i.title WHEN 'page.save' THEN p.frozen_input->>'title' END,NULL
           FROM proposals p
           JOIN actors who ON who.workspace_id=p.workspace_id AND who.id=p.author_id
           LEFT JOIN issues i ON i.workspace_id=p.workspace_id AND i.id=p.target_id AND p.op='issue.update' AND {known}
             WHERE p.workspace_id=$1 AND p.reviewer_id=$2 AND p.archived_at IS NULL
             AND p.state='pending' AND p.expires_at>now()
         ) one) waiting WHERE $6::bigint IS NULL OR (micros,id)>($6,$7) ORDER BY micros,id LIMIT $5",
        // What was asked about an issue outlives it. Only an issue that is not for them closes it.
        known = format!("{}<2", standing_sql("'issue'", "i.id"))
    ))
    .bind(viewer.workspace)
    .bind(viewer.actor)
    .bind(viewer.owner)
    .bind(viewer.delegated)
    .bind(limit + 1)
    .bind(after.map(|a| a.0))
    .bind(after.map(|a| a.1))
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let total = rows.first().map_or(0, |r| r.get("total"));
    Ok(Found { rows, total })
}
/// What kind of decision it is, the question, and who asks about what.
pub(super) fn need_words(row: &PgRow) -> (&'static str, String, String) {
    let text = |name: &str| row.get::<Option<String>, _>(name);
    let receiver = text("receiver").unwrap_or_default();
    let title = text("title").unwrap_or_default();
    let keys = usize::try_from(row.get::<i32, _>("keys")).unwrap_or_default();
    let (chip, title) = match row.get("kind") {
        "key" => ("Key", key_question(&receiver, keys)),
        "handoff" => ("Handoff", release_question(&receiver)),
        "ask" => ("Question", title),
        "takeover" => ("Takeover", title),
        "approval" => ("Approval", APPROVAL_QUESTION.into()),
        op => ("Proposal", proposal_question(op, &title)),
    };
    let number = row.get::<Option<i64>, _>("number");
    let detail = joined(&[
        text("requester").map(|name| format!("From {name}")),
        number.map(|n| format!("Z-{n}")),
        text("detail"),
    ]);
    (chip, title, detail)
}
fn need_item(row: &PgRow) -> Item {
    let (chip, title, detail) = need_words(row);
    Item {
        href: format!("/approve/{}", row.get::<Id, _>("id")),
        title: fit(&title, 400),
        detail: fit(&detail, 240),
        chip: chip.into(),
        tone: "",
    }
}

// Issues and pages

/// The same words for a record that is hidden, archived or was never there.
pub(super) fn missing() -> Response {
    page(
        404,
        "Not found",
        &format!(
            "<h1>Nothing to see here</h1><p>The link is wrong, or you have no access to what it names.</p>{BACK}"
        ),
    )
}
pub(super) fn issue_path(id: &str) -> Option<String> {
    let id: Id = id.parse().ok()?;
    Some(format!("/issues/{id}"))
}
/// Only for what can be the name of a page, so the path is safe in a header and a link.
pub(super) fn wiki_path(slug: &str) -> Option<String> {
    let name: Ref = format!("wiki:{slug}").parse().ok()?;
    matches!(name, Ref::Wiki(_)).then(|| format!("/wiki/{slug}"))
}
pub(super) async fn issue_post(
    State(app): AppRef,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    match issue_path(&id) {
        Some(path) => enter(&app, &path, request).await,
        None => missing(),
    }
}
pub(super) async fn wiki_post(
    State(app): AppRef,
    Path(slug): Path<String>,
    request: Request,
) -> Response {
    match wiki_path(&slug) {
        Some(path) => enter(&app, &path, request).await,
        None => missing(),
    }
}

pub(super) async fn issue(
    State(app): AppRef,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    let Some(path) = issue_path(&id) else {
        return missing();
    };
    signed(&app, request, &path, async |caller, look| {
        let id = id.parse().map_err(|_| ErrorCode::NotFound)?;
        issue_page(&app, &caller, id, &look, Written::default()).await
    })
    .await
}
pub(super) async fn wiki(
    State(app): AppRef,
    Path(slug): Path<String>,
    request: Request,
) -> Response {
    let Some(path) = wiki_path(&slug) else {
        return missing();
    };
    signed(&app, request, &path, async |caller, look| {
        wiki_page(&app, &caller, slug, &path, &look).await
    })
    .await
}
/// One comment that is too long for the page of its issue, or was found by the search.
pub(super) async fn comment(
    State(app): AppRef,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    let Ok(id) = id.parse::<Id>() else {
        return missing();
    };
    signed(&app, request, "/", async |caller, look| {
        let p = caller.principal;
        let mut tx = app.scoped(p.workspace, p.actor).await?;
        let viewer = Viewer::load(&mut tx, p).await?;
        let row = sqlx::query(&format!(
            "SELECT c.body,c.created_at,a.name,i.id,i.number,i.title FROM comments c
             JOIN issues i ON i.workspace_id=c.workspace_id AND i.id=c.issue_id
             JOIN actors a ON a.workspace_id=c.workspace_id AND a.id=c.author_id
             WHERE c.workspace_id=$1 AND c.id=$5 AND c.archived_at IS NULL AND i.archived_at IS NULL AND {open}",
            open = open_sql("'comment'", "c.id")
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
        drop(tx);
        let body: &str = row.get("body");
        let leaves = leaves(body);
        let (number, part) = pick(&leaves, &look.part);
        let main = format!(
            "<div class=\"bar\"><p><a href=\"/issues/{}\">← Z-{}</a></p></div><article class=\"card\"><h1>{}</h1><p class=\"fine\"><b>{}</b> · {}</p>{}{}</article>",
            row.get::<Id, _>("id"),
            row.get::<i64, _>("number"),
            fit(row.get("title"), 400),
            fit(row.get("name"), 160),
            row.get::<Time, _>("created_at").format("%b %-d, %Y, %H:%M UTC"),
            markdown_part(body, part),
            turn(&format!("/comments/{id}"), number, leaves.len())
        );
        Ok(shell(200, "Comment", Tab::Issues, &main))
    })
    .await
}
pub(super) fn unread(code: ErrorCode) -> Response {
    match code {
        ErrorCode::NotFound => missing(),
        code => failed(code),
    }
}

/// What a form on the page of an issue came back with.
#[derive(Default)]
pub(super) struct Written<'a> {
    pub why: Option<Why>,
    /// A comment that did not arrive, and the id of that write.
    pub text: Option<(&'a str, Option<&'a str>)>,
}
/// The status before an issue was closed, as its history tells it.
async fn closed_from(app: &App, caller: &Caller, id: Id) -> Option<String> {
    let input = EventListInput {
        subject: Some(Ref::Object {
            kind: "issue".into(),
            id,
        }),
        limit: Some(20),
        cursor: None,
    };
    let events = fetch(app, caller, Input::EventList(Box::new(input))).await;
    let events: EventListOutput = serde_json::from_value(events.ok()?).ok()?;
    let mut changes = events.items.into_iter().flat_map(|e| e.changes);
    let last = changes.find(|c| c.field == "status")?;
    let before = last.before?.as_str()?.to_owned();
    (!matches!(before.as_str(), "done" | "canceled")).then_some(before)
}
pub(super) async fn issue_page(
    app: &App,
    caller: &Caller,
    id: Id,
    look: &Look,
    written: Written<'_>,
) -> Result<Response, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let viewer = Viewer::load(&mut tx, p).await?;
    let issue = sqlx::query(&format!(
        "SELECT i.number,i.rev,i.title,i.body,i.status,i.priority,i.scope,i.stand,i.due_on,p.name AS project,a.name AS assignee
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
    let after = look.moment();
    // The issue was just found visible, and its comments share its audience.
    let comments = sqlx::query(
        "SELECT * FROM (SELECT c.id,c.body,c.created_at,a.name,count(*) OVER () AS total,
           -(extract(epoch FROM c.created_at)*1000000)::bigint AS micros FROM comments c
         JOIN actors a ON a.workspace_id=c.workspace_id AND a.id=c.author_id
         WHERE c.workspace_id=$1 AND c.issue_id=$2 AND c.archived_at IS NULL) said
         WHERE $4::bigint IS NULL OR (micros,id)>($4,$5) ORDER BY micros,id LIMIT $3",
    )
    .bind(viewer.workspace)
    .bind(id)
    .bind(COMMENTS + 1)
    .bind(after.map(|a| a.0))
    .bind(after.map(|a| a.1))
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    drop(tx);

    let number: i64 = issue.get("number");
    let path = format!("/issues/{id}");
    let status: &str = issue.get("status");
    let open = !matches!(status, "done" | "canceled");
    let body = issue.get::<Option<String>, _>("body").unwrap_or_default();
    let leaves = leaves(&body);
    let (part, range) = pick(&leaves, &look.part);
    let mut main = written.why.as_ref().map_or(String::new(), Why::note);
    // The first page shows everything. Later ones go on with the text or the comments.
    let first = part == 1 && after.is_none();
    let _ = write!(
        main,
        "<div class=\"bar\"><p><a href=\"{}</a></p><a href=\"{path}/edit\">Edit</a></div><article class=\"card\"><div class=\"top\"><b>Z-{number}</b><span class=\"chip {}\">{}</span>{}</div><h1>{}</h1>",
        if first {
            "/issues\">← Issues".into()
        } else {
            format!("{path}\">← Z-{number}")
        },
        tone(status),
        words(status),
        if issue.get::<&str, _>("scope") == "private" {
            "<span class=\"chip\">Private</span>"
        } else {
            ""
        },
        fit(issue.get("title"), 400)
    );
    if first {
        let _ = write!(main, "<dl>{}</dl>", facts(&issue));
    }
    if after.is_none() {
        main.push_str(&markdown_part(&body, range));
        main.push_str(&turn(&path, part, leaves.len()));
    }
    if first {
        let before = if open {
            None
        } else {
            closed_from(app, caller, id).await
        };
        main.push_str(&write::steps(
            app,
            caller,
            id,
            (status, issue.get("rev")),
            before.as_deref(),
        ));
    }
    main.push_str("</article>");
    if part == 1 {
        let form = if after.is_none() {
            write::comment_form(app, caller, id, written.text)
        } else {
            String::new()
        };
        // What was typed comes back whole, whatever it weighs.
        let came = written.text.map_or(0, |(text, _)| typed(text).len());
        let taken = main.len() + form.len() - came;
        let room = ISSUE.saturating_sub(taken).clamp(600, TALK);
        main.push_str(&talk(&path, &form, &comments, room, look.said.parse().ok()));
    }
    let title = format!("Z-{number}");
    Ok(shell(
        written.why.map_or(200, |why| why.status),
        &title,
        Tab::Issues,
        &main,
    ))
}
/// What is known about an issue besides its text.
fn facts(issue: &PgRow) -> String {
    let mut out = String::new();
    let mut fact = |label: &str, text: &str| {
        if !text.is_empty() {
            let _ = write!(out, "<dt>{label}</dt><dd>{}</dd>", fit(text, 600));
        }
    };
    let or = |name: &str, none: &str| {
        issue
            .get::<Option<String>, _>(name)
            .unwrap_or_else(|| none.into())
    };
    fact("Assignee", &or("assignee", "Nobody"));
    fact("Project", &or("project", ""));
    let priority: &str = issue.get("priority");
    if priority != "none" {
        fact("Priority", &words(priority));
    }
    if let Some(due) = issue.get::<Option<chrono::NaiveDate>, _>("due_on") {
        fact("Due", &due.format("%b %-d, %Y").to_string());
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
    out
}
/// The comments, newest first, below the field for a new one. They get `room` bytes of markup.
/// `said` was sent just now, and the browser stops at it.
fn talk(path: &str, form: &str, comments: &[PgRow], mut room: usize, said: Option<Id>) -> String {
    let mut out = format!(
        "<section class=\"card\" id=\"comments\"><h2>Comments{}</h2>{form}",
        count(comments.first().map_or(0, |c| c.get("total")))
    );
    let mut shown = 0_usize;
    for comment in comments.iter().take(COMMENTS as usize) {
        let id: Id = comment.get("id");
        let body: &str = comment.get("body");
        let leaves = leaves(body);
        let whole = format!("/comments/{id}");
        let mut text = markdown_part(body, leaves[0].clone());
        text.push_str(&turn(&whole, 1, leaves.len()));
        if text.len() > room {
            // The first one is always there, so every page leads further.
            if shown > 0 {
                break;
            }
            text = format!(
                "<p>{}</p><p class=\"turn\"><a href=\"{whole}\">Read on →</a></p>",
                fit(body, room)
            );
        }
        let said = format!(
            "<div class=\"say\"{}><p class=\"fine\"><b>{}</b> · {}{}</p>{text}</div>",
            if said == Some(id) {
                " id=\"saved\""
            } else {
                ""
            },
            fit(comment.get("name"), 160),
            comment
                .get::<Time, _>("created_at")
                .format("%b %-d, %Y, %H:%M UTC"),
            if said == Some(id) {
                " · <span class=\"ok\" role=\"status\">Sent</span>"
            } else {
                ""
            }
        );
        room = room.saturating_sub(said.len());
        out.push_str(&said);
        shown += 1;
    }
    if let Some(last) = shown.checked_sub(1).map(|n| &comments[n]) {
        out.push_str(&onward(comments.len(), shown, || {
            let (at, id): (i64, Id) = (last.get("micros"), last.get("id"));
            format!("{path}?after={at}.{id}#comments")
        }));
    }
    out + "</section>"
}

/// One fact in full. Core lists only those whose source this person may see.
pub(super) async fn fact(State(app): AppRef, Path(id): Path<String>, request: Request) -> Response {
    let Ok(id) = id.parse::<Id>() else {
        return missing();
    };
    signed(&app, request, "/", async |caller, look| {
        let p = caller.principal;
        let mut tx = app.scoped(p.workspace, p.actor).await?;
        let home: Option<Id> =
            sqlx::query_scalar("SELECT page_id FROM memory_facts WHERE workspace_id=$1 AND id=$2")
                .bind(p.workspace)
                .bind(id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(db)?;
        drop(tx);
        let home = home.ok_or(ErrorCode::NotFound)?;
        let mut cursor = None;
        let mut left = 50;
        let fact = loop {
            // More than anybody keeps on one page. Do not read on forever.
            left -= 1;
            if left < 0 {
                return Err(ErrorCode::NotFound);
            }
            let input = FactListInput {
                page: home,
                as_of: None,
                history: Some(true),
                limit: Some(100),
                cursor,
            };
            let known = fetch(&app, &caller, Input::FactList(Box::new(input))).await?;
            let known: List<Fact> =
                serde_json::from_value(known).map_err(|_| ErrorCode::Unavailable)?;
            if let Some(fact) = known.items.into_iter().find(|f| f.id == id) {
                break fact;
            }
            cursor = Some(known.cursor.ok_or(ErrorCode::NotFound)?);
        };
        let kind = serde_json::to_value(fact.kind).map_err(|_| ErrorCode::Unavailable)?;
        let leaves = leaves(&fact.text);
        let (number, part) = pick(&leaves, &look.part);
        let main = format!(
            "<div class=\"bar\"><p><a href=\"/wiki/{home}\">← Its page</a></p></div><article class=\"card\"><div class=\"top\"><span class=\"chip\">{}</span><span>Since {}{}</span></div>{}{}</article>",
            words(kind.as_str().unwrap_or_default()),
            fact.valid_from.format("%b %-d, %Y"),
            fact.valid_until.map_or(String::new(), |until| {
                format!(", until {}", until.format("%b %-d, %Y"))
            }),
            markdown_part(&fact.text, part),
            turn(&format!("/facts/{id}"), number, leaves.len())
        );
        Ok(shell(200, "Fact", Tab::Wiki, &main))
    })
    .await
}

/// Core reads the page and its facts. A fact also needs access to all it was taken from.
async fn wiki_page(
    app: &App,
    caller: &Caller,
    slug: String,
    path: &str,
    look: &Look,
) -> Result<Response, ErrorCode> {
    let input = PageGetInput {
        r#ref: Ref::Wiki(slug),
        version: None,
    };
    let page = fetch(app, caller, Input::PageGet(Box::new(input))).await?;
    let page: Page = serde_json::from_value(page).map_err(|_| ErrorCode::Unavailable)?;
    let more = !look.after.is_empty();
    let input = FactListInput {
        page: page.id,
        as_of: None,
        history: None,
        limit: Some(FACTS),
        cursor: more.then(|| look.after.clone()),
    };
    let known = fetch(app, caller, Input::FactList(Box::new(input))).await?;
    let known: List<Fact> = serde_json::from_value(known).map_err(|_| ErrorCode::Unavailable)?;

    let leaves = leaves(&page.markdown);
    let (part, range) = pick(&leaves, &look.part);
    let edit = wiki::part_at(&page.markdown, range.start);
    let mut main = format!(
        "<div class=\"bar\"><p><a href=\"{}</a></p><a href=\"/pages/{}/edit{}\">Edit</a></div><article class=\"card\"><div class=\"top\"><code>{}</code><span>Updated {}</span></div><h1>{}</h1>",
        if more {
            format!("{path}\">← Back to the page")
        } else {
            "/wiki\">← Wiki".into()
        },
        page.id,
        if edit > 1 {
            format!("?part={edit}")
        } else {
            String::new()
        },
        fit(&page.slug, 200),
        page.updated_at.format("%b %-d, %Y"),
        fit(&page.title, 400)
    );
    if !more {
        // After an edit, the place that was changed.
        let at = look.at.parse::<usize>().ok();
        let at = at.filter(|at| range.contains(at) && page.markdown.is_char_boundary(*at));
        if let Some(at) = at {
            main.push_str(&markdown_part(&page.markdown, range.start..at));
            main.push_str("<p class=\"ok\" id=\"saved\" role=\"status\">Saved</p>");
        }
        let rest = at.unwrap_or(range.start)..range.end;
        main.push_str(&markdown_part(&page.markdown, rest));
        main.push_str(&turn(path, part, leaves.len()));
    }
    main.push_str("</article>");
    let now: Vec<_> = known
        .items
        .iter()
        .filter(|f| f.valid_until.is_none())
        .collect();
    if part == 1 && !now.is_empty() {
        main.push_str(
            "<section class=\"card\" id=\"facts\"><h2>Known facts</h2><ul class=\"rows\">",
        );
        for fact in now {
            let kind = serde_json::to_value(fact.kind).map_err(|_| ErrorCode::Unavailable)?;
            let _ = write!(
                main,
                "<li><div><span>{}<small>Since {}{}</small></span><span class=\"chip\">{}</span></div></li>",
                fit(&fact.text, 500),
                fact.valid_from.format("%b %-d, %Y"),
                if fits(&fact.text, 500) {
                    String::new()
                } else {
                    format!(" · <a href=\"/facts/{}\">Read all of it</a>", fact.id)
                },
                words(kind.as_str().unwrap_or_default())
            );
        }
        main.push_str("</ul>");
        main.push_str(&known.cursor.map_or(String::new(), |cursor| {
            onward(1, 0, || format!("{path}?after={}#facts", encode(&cursor)))
        }));
        main.push_str("</section>");
    }
    Ok(shell(200, &page.title, Tab::Wiki, &main))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(text: &str, limit: usize) -> Bounded {
        let mut out = Bounded::new(limit);
        blocks(text, None, &mut out);
        out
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
