//! What a person signed in on a phone moves through: the bar with the five places, the lists
//! of issues and pages, and the search. Every list goes on to its last row.
use super::{home::*, long::*, *};
use axum::extract::Query;
use sqlx::postgres::PgRow;
use zack_core::access::open_sql;
use zack_proto::{EntityKind, Hit, List, SearchInput};

pub(super) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/issues", routing::get(issues).post(issues_post))
        .route("/wiki", routing::get(pages).post(pages_post))
        .route("/search", routing::get(search).post(search_post))
}

// The frame

/// The five places. The one a page belongs to is marked.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Tab {
    Inbox,
    Issues,
    New,
    Wiki,
    Search,
}
const TABS: [(Tab, &str, &str); 5] = [
    (Tab::Inbox, "/", "Inbox"),
    (Tab::Issues, "/issues", "Issues"),
    (Tab::New, "/issues/new", "New"),
    (Tab::Wiki, "/wiki", "Wiki"),
    (Tab::Search, "/search", "Search"),
];
/// A page of somebody who is signed in.
pub(super) fn shell(status: u16, title: &str, tab: Tab, main: &str) -> Response {
    let mut nav = String::from("<nav aria-label=\"Main\">");
    for (place, path, label) in TABS {
        let here = if place == tab {
            " aria-current=\"page\""
        } else {
            ""
        };
        let _ = write!(nav, "<a href=\"{path}\"{here}>{label}</a>");
    }
    nav.push_str("</nav>");
    frame(status, title, " class=\"wide app\"", &script(), &nav, main)
}
/// For pages with a text somebody may have typed at length.
pub(super) fn script() -> String {
    format!(
        "<script src=\"/assets/{}\" defer></script>",
        assets::script()
    )
}

/// What the address asks for. Anything unusable counts as absent.
#[derive(Deserialize, Default)]
#[serde(default)]
pub(super) struct Look {
    pub q: String,
    pub show: String,
    pub project: String,
    pub after: String,
    pub part: String,
}
impl Look {
    pub fn of(parts: &Parts) -> Self {
        Query::try_from_uri(&parts.uri).map_or_else(|_| Self::default(), |Query(look)| look)
    }
    /// Where the page before this one ended: a time and the row.
    pub fn moment(&self) -> Option<(i64, Id)> {
        let (at, id) = self.after.split_once('.')?;
        Some((at.parse().ok()?, id.parse().ok()?))
    }
    fn place(&self) -> Option<(i32, i64, i64)> {
        let mut numbers = self.after.split('.');
        Some((
            numbers.next()?.parse().ok()?,
            numbers.next()?.parse().ok()?,
            numbers.next()?.parse().ok()?,
        ))
    }
}

// Rows

pub(super) struct Item {
    pub href: String,
    /// Already escaped.
    pub title: String,
    pub detail: String,
    pub chip: String,
}
/// As many rows as fit into `limit` bytes, at least one, and how many that are.
pub(super) fn rows<T>(all: &[T], limit: usize, item: impl Fn(&T) -> Item) -> (String, usize) {
    let mut out = String::from("<ul class=\"rows\">");
    let mut shown = 0;
    for one in all {
        let Item {
            href,
            title,
            detail,
            chip,
        } = item(one);
        let chip = if chip.is_empty() {
            chip
        } else {
            format!("<span class=\"chip\">{}</span>", esc(&chip))
        };
        let piece = format!(
            "<li><a href=\"{}\"><span><b>{title}</b><small>{detail}</small></span>{chip}</a></li>",
            esc(&href)
        );
        if shown > 0 && out.len() + piece.len() > limit {
            break;
        }
        out.push_str(&piece);
        shown += 1;
    }
    out.push_str("</ul>");
    (out, shown)
}
/// The link to the rows after the last one shown, if there are any.
pub(super) fn onward(fetched: usize, shown: usize, href: impl FnOnce() -> String) -> String {
    if fetched <= shown {
        return String::new();
    }
    format!(
        "<p class=\"next\"><a href=\"{}\">Show more</a></p>",
        esc(&href())
    )
}
/// Sorting time of a row, in microseconds, as its cursor carries it.
fn moment_of(row: &PgRow) -> String {
    format!("{}.{}", row.get::<i64, _>("micros"), row.get::<Id, _>("id"))
}

const ROWS: i64 = 20;
const ROOM: usize = 9_500;

// Issues

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Show {
    Open,
    Mine,
    Closed,
}
impl Show {
    fn of(look: &Look) -> Self {
        match look.show.as_str() {
            "mine" => Self::Mine,
            "closed" => Self::Closed,
            _ => Self::Open,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Mine => "mine",
            Self::Closed => "closed",
        }
    }
}
pub(super) struct Found {
    pub rows: Vec<PgRow>,
    /// Of the whole list, not only from here on.
    pub total: i64,
}
/// One row more than `limit`, which says that the list goes on.
pub(super) async fn find_issues(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    show: Show,
    project: Option<Id>,
    after: Option<(i32, i64, i64)>,
    limit: i64,
) -> Result<Found, ErrorCode> {
    let rows = sqlx::query(&format!(
        "SELECT * FROM (
           SELECT i.id,i.number,i.title,i.status,p.name AS project,a.name AS assignee,count(*) OVER () AS total,
             CASE WHEN $6='closed' THEN 0 ELSE coalesce(array_position(ARRAY['in_progress','in_review','todo','triage','backlog'],i.status),9) END AS place,
             -(extract(epoch FROM i.updated_at)*1000000)::bigint AS micros,-i.number AS nth
           FROM issues i
           LEFT JOIN projects p ON p.workspace_id=i.workspace_id AND p.id=i.project_id
           LEFT JOIN actors a ON a.workspace_id=i.workspace_id AND a.id=i.assignee_id
           WHERE i.workspace_id=$1 AND i.archived_at IS NULL AND (i.status IN ('done','canceled'))=($6='closed')
             AND ($6<>'mine' OR i.assignee_id=$2) AND ($7::uuid IS NULL OR i.project_id=$7) AND {open}
         ) found WHERE $8::int IS NULL OR (place,micros,nth)>($8,$9,$10) ORDER BY place,micros,nth LIMIT $5",
        open = open_sql("'issue'", "i.id")
    ))
    .bind(viewer.workspace)
    .bind(viewer.actor)
    .bind(viewer.owner)
    .bind(viewer.delegated)
    .bind(limit + 1)
    .bind(show.name())
    .bind(project)
    .bind(after.map(|a| a.0))
    .bind(after.map(|a| a.1))
    .bind(after.map(|a| a.2))
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let total = rows.first().map_or(0, |r| r.get("total"));
    Ok(Found { rows, total })
}
pub(super) fn issue_item(row: &PgRow) -> Item {
    let assignee: Option<String> = row.get("assignee");
    Item {
        href: format!("/issues/{}", row.get::<Id, _>("id")),
        title: fit(row.get("title"), 400),
        detail: fit(
            &joined(&[
                Some(format!("Z-{}", row.get::<i64, _>("number"))),
                row.get("project"),
                assignee.map(|name| format!("with {name}")),
            ]),
            300,
        ),
        chip: words(row.get("status")),
    }
}
async fn issues(State(app): AppRef, request: Request) -> Response {
    signed(&app, request, "/issues", async |caller, look| {
        let p = caller.principal;
        let mut tx = app.scoped(p.workspace, p.actor).await?;
        let viewer = Viewer::load(&mut tx, p).await?;
        let show = Show::of(&look);
        let project: Option<Id> = look.project.parse().ok();
        let name: Option<String> = match project {
            Some(id) => {
                sqlx::query_scalar("SELECT name FROM projects WHERE workspace_id=$1 AND id=$2")
                    .bind(p.workspace)
                    .bind(id)
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(db)?
            }
            None => None,
        };
        let project = project.filter(|_| name.is_some());
        let found = find_issues(&mut tx, &viewer, show, project, look.place(), ROWS).await?;
        drop(tx);
        let within = project.map_or(String::new(), |id| format!("&project={id}"));
        let mut tabs = String::from("<p class=\"tabs\">");
        for (one, label) in [
            (Show::Open, "Open"),
            (Show::Mine, "Mine"),
            (Show::Closed, "Closed"),
        ] {
            let _ = write!(
                tabs,
                "<a href=\"/issues?show={}{}\"{}>{label}</a>",
                one.name(),
                esc(&within),
                if one == show {
                    " aria-current=\"true\""
                } else {
                    ""
                }
            );
        }
        tabs.push_str("</p>");
        let list = if found.rows.is_empty() {
            format!(
                "<p>{}</p>",
                match show {
                    _ if !look.after.is_empty() => "That was the last one.",
                    Show::Open => "No open issues.",
                    Show::Mine => "No open issue is assigned to you.",
                    Show::Closed => "No closed issues yet.",
                }
            )
        } else {
            let all = &found.rows[..found.rows.len().min(ROWS as usize)];
            let (list, shown) = rows(all, ROOM, issue_item);
            let last = &all[shown - 1];
            list + &onward(found.rows.len(), shown, || {
                format!(
                    "/issues?show={}{within}&after={}.{}.{}",
                    show.name(),
                    last.get::<i32, _>("place"),
                    last.get::<i64, _>("micros"),
                    last.get::<i64, _>("nth")
                )
            })
        };
        let title = name.map_or("Issues".into(), |name| fit(&name, 300));
        let main = format!(
            "<section class=\"card\"><h1>{title}{}</h1>{tabs}{list}</section>",
            count(found.total)
        );
        Ok(shell(200, "Issues", Tab::Issues, &main))
    })
    .await
}
/// How many there are, next to a heading.
pub(super) fn count(total: i64) -> String {
    match total {
        0 => String::new(),
        n => format!(" <span class=\"n\">{n}</span>"),
    }
}
async fn issues_post(State(app): AppRef, request: Request) -> Response {
    enter(&app, "/issues", request).await
}

// Pages

pub(super) async fn find_pages(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    after: Option<(i64, Id)>,
    limit: i64,
) -> Result<Found, ErrorCode> {
    // A shared name wins over a private one, so a private page behind it needs its id.
    let rows = sqlx::query(&format!(
        "SELECT * FROM (
           SELECT p.id,p.slug,p.title,p.scope,count(*) OVER () AS total,
             -(extract(epoch FROM p.updated_at)*1000000)::bigint AS micros,
             CASE WHEN p.scope='private' AND EXISTS(SELECT FROM page_aliases a WHERE a.workspace_id=$1
               AND a.slug=p.slug AND a.scope='workspace' AND a.page_id<>p.id) THEN p.id::text ELSE p.slug END AS name
           FROM pages p WHERE p.workspace_id=$1 AND p.archived_at IS NULL AND {open}
         ) found WHERE $6::bigint IS NULL OR (micros,id)>($6,$7) ORDER BY micros,id LIMIT $5",
        open = open_sql("'page'", "p.id")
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
pub(super) fn page_item(row: &PgRow) -> Item {
    Item {
        href: format!("/wiki/{}", row.get::<&str, _>("name")),
        title: fit(row.get("title"), 400),
        detail: fit(row.get("slug"), 200),
        chip: match row.get("scope") {
            "private" => "Private".into(),
            _ => String::new(),
        },
    }
}
async fn pages(State(app): AppRef, request: Request) -> Response {
    signed(&app, request, "/wiki", async |caller, look| {
        let p = caller.principal;
        let mut tx = app.scoped(p.workspace, p.actor).await?;
        let viewer = Viewer::load(&mut tx, p).await?;
        let found = find_pages(&mut tx, &viewer, look.moment(), ROWS).await?;
        drop(tx);
        let list = if found.rows.is_empty() {
            let nothing = if look.after.is_empty() {
                "No pages yet."
            } else {
                "That was the last one."
            };
            format!("<p>{nothing}</p>")
        } else {
            let all = &found.rows[..found.rows.len().min(ROWS as usize)];
            let (list, shown) = rows(all, ROOM, page_item);
            list + &onward(found.rows.len(), shown, || {
                format!("/wiki?after={}", moment_of(&all[shown - 1]))
            })
        };
        let main = format!(
            "<section class=\"card\"><h1>Wiki{}</h1>{list}</section>",
            count(found.total)
        );
        Ok(shell(200, "Wiki", Tab::Wiki, &main))
    })
    .await
}
async fn pages_post(State(app): AppRef, request: Request) -> Response {
    enter(&app, "/wiki", request).await
}

// Search

/// The passage around a match. Core marks the words with `**`.
fn passage(text: &str) -> String {
    let mut out = String::new();
    let mut left = 240;
    // A word that is bold in its own text carries the marks twice. Other signs of Markdown only
    // disturb here.
    let text = text.replace("****", "**");
    let text = text.replace("[[", "").replace("]]", "").replace('`', "");
    let words = text.split_whitespace();
    let words: Vec<_> = words
        .filter(|w| !matches!(w.trim_matches('#'), "" | "---"))
        .collect();
    let text = words.join(" ");
    for (n, piece) in text.split("**").enumerate() {
        if left < 12 {
            break;
        }
        let piece = fit(piece, left);
        left -= piece.len().min(left);
        if n % 2 == 1 {
            let _ = write!(out, "<mark>{piece}</mark>");
            left = left.saturating_sub(13);
        } else {
            out.push_str(&piece);
        }
    }
    out
}
async fn search(State(app): AppRef, request: Request) -> Response {
    signed(&app, request, "/search", async |caller, look| {
        let words = look.q.trim();
        let field = format!(
            "<form class=\"find\" method=\"get\" action=\"/search\" role=\"search\"><input class=\"t\" type=\"search\" name=\"q\" value=\"{}\" aria-label=\"Search issues and wiki\" placeholder=\"Words, or a number like Z-12\" autocapitalize=\"off\" enterkeyhint=\"search\" maxlength=\"200\" required{}><button class=\"p\">Search</button></form>",
            exact(&words.chars().take(200).collect::<String>()),
            if words.is_empty() { " autofocus" } else { "" }
        );
        let page = |status, below: &str| {
            let main = format!("<section class=\"card\"><h1>Search</h1>{field}{below}</section>");
            shell(status, "Search", Tab::Search, &main)
        };
        if words.is_empty() {
            return Ok(page(
                200,
                "<p>Finds issues, comments, wiki pages, facts and projects.</p>",
            ));
        }
        if let Some(id) = numbered(&app, &caller, words).await? {
            return Ok(redirect(&format!("/issues/{id}")));
        }
        let input = SearchInput {
            query: words.chars().take(200).collect(),
            project: None,
            kinds: Some(vec![
                EntityKind::Issue,
                EntityKind::Page,
                EntityKind::Comment,
                EntityKind::Fact,
                EntityKind::Project,
            ]),
            as_of: None,
            vector: None,
            limit: Some(12),
            cursor: Some(look.after.clone()).filter(|c| !c.is_empty()),
        };
        let found = match fetch(&app, &caller, Input::Search(Box::new(input))).await {
            Ok(found) => found,
            Err(ErrorCode::InvalidInput) => {
                return Ok(page(400, "<p>Zack cannot search for this. Try other words.</p>"));
            }
            Err(ErrorCode::CursorExpired) => {
                return Ok(page(410, "<p>These results are out of date. Search again.</p>"));
            }
            Err(code) => return Err(code),
        };
        let found: List<Hit> = serde_json::from_value(found).map_err(|_| ErrorCode::Unavailable)?;
        if found.items.is_empty() {
            return Ok(page(
                200,
                "<p role=\"status\">Nothing found. Try fewer or other words.</p>",
            ));
        }
        let (list, _) = rows(&found.items, usize::MAX, |hit| {
            let (kind, id) = object(&hit.source.r#ref);
            let (href, chip) = match kind {
                "issue" => (format!("/issues/{id}"), "Issue"),
                "project" => (format!("/issues?project={id}"), "Project"),
                "page" => (format!("/wiki/{id}"), "Wiki"),
                "comment" => (format!("/comments/{id}"), "Comment"),
                _ => (format!("/facts/{id}"), "Fact"),
            };
            Item {
                href,
                title: fit(&hit.title, 300),
                detail: passage(&hit.excerpt),
                chip: chip.into(),
            }
        });
        let more = found.cursor.map_or(String::new(), |cursor| {
            onward(1, 0, || {
                format!("/search?q={}&after={}", encode(words), encode(&cursor))
            })
        });
        Ok(page(200, &format!("{list}{more}")))
    })
    .await
}
fn object(source: &Ref) -> (&str, Id) {
    match source {
        Ref::Object { kind, id } => (kind, *id),
        _ => ("", Id::nil()),
    }
}
/// `Z-12` is a name, not a word to look for.
async fn numbered(app: &App, caller: &Caller, words: &str) -> Result<Option<Id>, ErrorCode> {
    let number = words
        .strip_prefix("Z-")
        .or(words.strip_prefix("z-"))
        .and_then(|n| n.parse::<i64>().ok());
    let Some(number) = number else {
        return Ok(None);
    };
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let viewer = Viewer::load(&mut tx, p).await?;
    sqlx::query_scalar(&format!(
        "SELECT i.id FROM issues i WHERE i.workspace_id=$1 AND i.number=$5 AND i.archived_at IS NULL AND {open}",
        open = open_sql("'issue'", "i.id")
    ))
    .bind(viewer.workspace)
    .bind(viewer.actor)
    .bind(viewer.owner)
    .bind(viewer.delegated)
    .bind(number)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)
}
async fn search_post(State(app): AppRef, request: Request) -> Response {
    enter(&app, "/search", request).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_passage_marks_words_and_stays_short() {
        assert_eq!(passage("a **<b>** c"), "a <mark>&lt;b&gt;</mark> c");
        assert_eq!(passage("open **end"), "open <mark>end</mark>");
        assert_eq!(
            passage("--- ## Step 1 then ****refund**** `it`, see [[pay]]"),
            "Step 1 then <mark>refund</mark> it, see pay"
        );
        let long = passage(&"**\"\"** ".repeat(500));
        assert!(long.len() < 1_500, "{}", long.len());
        assert_eq!(
            long.matches("<mark>").count(),
            long.matches("</mark>").count()
        );
    }
    #[test]
    fn unusable_places_count_as_absent() {
        let look = |query: &str| {
            let request = Request::get(format!("/issues?{query}"));
            Look::of(&request.body(()).unwrap().into_parts().0)
        };
        assert_eq!(look("after=1.-5.-9").place(), Some((1, -5, -9)));
        assert_eq!(look("after=1.2").place(), None);
        assert_eq!(look("after=").place(), None);
        let id = Id::nil();
        assert_eq!(look(&format!("after=-5.{id}")).moment(), Some((-5, id)));
        assert_eq!(look("after=x").moment(), None);
        assert_eq!(look("q=a%20b+c").q, "a b c");
        // A broken address opens the plain list.
        assert_eq!(look("q=1&q=2").q, "");
    }
}
