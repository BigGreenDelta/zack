//! The customers on the way: contacts, companies, deals and tasks, one record with a call in one
//! tap, what was said and what comes next, in one form. Every read and write is an operation, so
//! rights, the off switch and history are the ones of everywhere else.
use super::{
    home::*,
    phone::{back_in, shell_with, too_long},
    *,
};
use axum::extract::Query;
use chrono::{Days, NaiveDate, NaiveDateTime, NaiveTime};
use serde::de::DeserializeOwned;
use serde_json::{Map, json};
use std::{cell::Cell, collections::HashMap};
use zack_core::{crm::query::Setup, issue_live};
use zack_proto::{
    CompanyDetail, ContactDetail, ContactNote, CrmKind, CrmSetupOutput, Date, Deal, DealListOutput,
    DealStage, Field, Issue as Task, List, NoteKind, Pipeline, StageKind,
    crm_fields::{self, Holds, Known, Points},
    parts::Part,
};

pub(super) const CSS: &str = include_str!("crm.css");
const HOME: &str = "/crm";
/// Records on a page of a list.
const ROWS: u32 = 25;
/// Entries of a history before "older".
const PAST: u32 = 10;
const TEXT: usize = 4_000;
const TITLE: usize = 180;

pub(super) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route(HOME, routing::get(lists).post(lists_post))
        .route("/crm/{kind}/{id}", routing::get(record).post(record_post))
}

tokio::task_local! {
    static SHOWN: Cell<bool>;
}
/// Keeps what [`learn`] found for the bar at the bottom of this request.
pub(super) async fn remember(request: Request, next: axum::middleware::Next) -> Response {
    SHOWN.scope(Cell::new(false), next.run(request)).await
}
/// Called where a person is signed in: a team that switched the customers off sees no way to them.
pub(super) async fn learn(app: &App, caller: &Caller) {
    let off = api::hidden(app, caller).await;
    let on = off.is_ok_and(|off| !off.contains(&Part::Contacts));
    let _ = SHOWN.try_with(|shown| shown.set(on));
}
pub(super) fn tab() -> Option<(&'static str, &'static str)> {
    let on = SHOWN.try_with(Cell::get).unwrap_or(false);
    on.then(|| (HOME, t!("crm_phone.crm")))
}

// Reading and writing through the operations

/// An operation as a browser would send it, with what it answers.
async fn call<T: DeserializeOwned>(
    app: &App,
    caller: &Caller,
    name: &str,
    input: Value,
) -> Result<T, ErrorCode> {
    let value = fetch(app, caller, decode(name, &input)?).await?;
    serde_json::from_value(value).map_err(|_| ErrorCode::Unavailable)
}
fn decode(name: &str, input: &Value) -> Result<Input, ErrorCode> {
    let op = operation(name).ok_or(ErrorCode::Unavailable)?;
    let bytes = serde_json::to_vec(input).map_err(|_| ErrorCode::Unavailable)?;
    op.parse(&bytes, false)
}
/// A write of a form. The same form is the same write, `part` tells the ones of one form apart.
async fn save(
    app: &App,
    caller: &Caller,
    form: &Typed,
    part: &str,
    name: &str,
    input: Value,
) -> Result<api::Reply, ErrorCode> {
    let op = operation(name).ok_or(ErrorCode::Unavailable)?;
    let input = decode(name, &input)?;
    let key = format!("page:{}:{part}", hex::encode(sha256(form.csrf.as_bytes())));
    let deadline = Deadline::now() + DEADLINE;
    let source = api::Source::Rest(None);
    api::run(app, caller, op, input, Some(key), deadline, source).await
}
/// The id of what this form creates.
fn born(form: &Typed, part: &str) -> Id {
    let digest = sha256(format!("{part} {}", form.csrf).as_bytes());
    uuid::Builder::from_random_bytes(digest[..16].try_into().expect("32 bytes")).into_uuid()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Of {
    Contact,
    Company,
    Deal,
}
impl Of {
    fn parse(name: &str) -> Option<Self> {
        match name {
            "contact" => Some(Self::Contact),
            "company" => Some(Self::Company),
            "deal" => Some(Self::Deal),
            _ => None,
        }
    }
    /// In paths, in `about` of an issue and in the input of an operation.
    fn name(self) -> &'static str {
        match self {
            Self::Contact => "contact",
            Self::Company => "company",
            Self::Deal => "deal",
        }
    }
    fn many(self) -> &'static str {
        match self {
            Self::Contact => "contacts",
            Self::Company => "companies",
            Self::Deal => "deals",
        }
    }
    fn kind(self) -> CrmKind {
        match self {
            Self::Contact => CrmKind::Contact,
            Self::Company => CrmKind::Company,
            Self::Deal => CrmKind::Deal,
        }
    }
    fn title(self) -> &'static str {
        match self {
            Self::Contact => t!("crm_app.contacts"),
            Self::Company => t!("crm_app.companies"),
            Self::Deal => t!("crm_app.deals"),
        }
    }
}
fn path(of: Of, id: Id) -> String {
    format!("{HOME}/{}/{id}", of.name())
}

/// The name of a record that somebody points at, and how to ring it.
struct Peek {
    name: String,
    phone: Option<String>,
}
/// Names of the records, only of those this person may open. No operation reads several by id.
async fn peek(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    of: Of,
    ids: &[Id],
) -> Result<HashMap<Id, Peek>, ErrorCode> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let (table, phone) = match of {
        Of::Contact => ("contacts", "coalesce(nullif(r.phone,''),r.mobile)"),
        Of::Company => ("companies", "r.phone"),
        Of::Deal => ("deals", "NULL::text"),
    };
    let rows = sqlx::query(&format!(
        "SELECT r.id,r.name,{phone} AS phone FROM {table} r
         WHERE r.workspace_id=$1 AND r.id=ANY($5) AND r.archived_at IS NULL AND {}",
        open_sql(&format!("'{}'", of.name()), "r.id")
    ))
    .bind(viewer.workspace)
    .bind(viewer.actor)
    .bind(viewer.owner)
    .bind(viewer.delegated)
    .bind(ids)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let peek = |r: &sqlx::postgres::PgRow| {
        let peek = Peek {
            name: r.get("name"),
            phone: r.get("phone"),
        };
        (r.get("id"), peek)
    };
    Ok(rows.iter().map(peek).collect())
}
async fn members(tx: &mut Tx<'_>, workspace: Id) -> Result<Vec<(Id, String)>, ErrorCode> {
    sqlx::query_as(
        "SELECT id,name FROM actors WHERE workspace_id=$1 AND kind='human' AND archived_at IS NULL
         ORDER BY lower(name),id LIMIT 100",
    )
    .bind(workspace)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)
}

/// When it is for this person: their day, and moments on their clock.
struct Clock {
    zone: String,
    today: NaiveDate,
}
impl Clock {
    async fn load(tx: &mut Tx<'_>, viewer: &Viewer) -> Result<Self, ErrorCode> {
        let setup = Setup::load(tx, viewer).await?;
        let today = sqlx::query_scalar("SELECT ($1::timestamptz AT TIME ZONE $2)::date")
            .bind(setup.now)
            .bind(&setup.zone)
            .fetch_one(&mut **tx)
            .await
            .map_err(db)?;
        Ok(Self {
            zone: setup.zone,
            today,
        })
    }
    async fn local(
        &self,
        tx: &mut Tx<'_>,
        moments: &[Time],
    ) -> Result<Vec<NaiveDateTime>, ErrorCode> {
        sqlx::query_scalar(
            "SELECT at AT TIME ZONE $2 FROM unnest($1::timestamptz[]) WITH ORDINALITY o(at,place)
             ORDER BY place",
        )
        .bind(moments)
        .bind(&self.zone)
        .fetch_all(&mut **tx)
        .await
        .map_err(db)
    }
    /// "Today", "Tomorrow", "Dec 29" or, in another year, "Dec 29 2025".
    fn day(&self, day: NaiveDate) -> String {
        match (day - self.today).num_days() {
            0 => t!("contacts.today").into(),
            1 => t!("lists.tomorrow").into(),
            -1 => t!("contacts.yesterday").into(),
            _ => {
                let shape = if day.format("%Y").to_string() == self.today.format("%Y").to_string() {
                    "%b %-d"
                } else {
                    "%b %-d %Y"
                };
                let english = day.format(shape).to_string();
                zack_i18n::worded(&english).into_owned()
            }
        }
    }
}
/// "1,234.50 EUR", in German "1.234,50 EUR".
fn money(cents: i64, currency: &str) -> String {
    let (thousands, point) = match zack_i18n::now() {
        0 => (',', '.'),
        _ => ('.', ','),
    };
    let whole = (cents / 100).unsigned_abs().to_string();
    let mut text = String::from(if cents < 0 { "-" } else { "" });
    for (n, c) in whole.chars().enumerate() {
        if n > 0 && (whole.len() - n).is_multiple_of(3) {
            text.push(thousands);
        }
        text.push(c);
    }
    match cents % 100 {
        0 => format!("{text} {}", tagless(currency)),
        rest => format!("{text}{point}{:02} {}", rest.abs(), tagless(currency)),
    }
}
/// What somebody typed as an amount, in cents. The last dot or comma with one or two digits behind
/// it is the decimal one.
fn cents(text: &str) -> Option<i64> {
    let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let (whole, rest) = match text.rfind(['.', ',']) {
        Some(at) if (1..=2).contains(&(text.len() - at - 1)) => (&text[..at], &text[at + 1..]),
        _ => (&*text, ""),
    };
    let digits: String = whole.chars().filter(|c| !matches!(c, '.' | ',')).collect();
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let part: i64 = match rest.len() {
        0 => 0,
        1 => rest.parse::<i64>().ok()? * 10,
        _ => rest.parse().ok()?,
    };
    digits
        .parse::<i64>()
        .ok()?
        .checked_mul(100)?
        .checked_add(part)
}
/// What a phone dials: the digits and the plus of a number as somebody wrote it.
fn dial(phone: &str) -> Option<String> {
    let keep = |c: &char| c.is_ascii_digit() || matches!(c, '+' | '*' | '#');
    let number: String = phone.chars().filter(keep).take(40).collect();
    number.bytes().any(|b| b.is_ascii_digit()).then_some(number)
}
/// The link that writes to an address. Whatever is no address gets none.
fn mailto(address: &str) -> Option<String> {
    let address = address.trim();
    let fine = |b: u8| b.is_ascii_alphanumeric() || b"._+-@".contains(&b);
    if !address.contains('@') || address.len() > 254 {
        return None;
    }
    let mut out = String::from("mailto:");
    for b in address.bytes() {
        match fine(b) {
            true => out.push(b.into()),
            false => {
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    Some(out)
}
/// A round button that rings, where there is a number.
fn ring(phone: Option<&str>, name: &str) -> String {
    let Some(number) = phone.and_then(dial) else {
        return String::new();
    };
    format!(
        "<a class=\"act\" href=\"tel:{number}\" aria-label=\"{}\">{}</a>",
        cut(&t!("crm_phone.call_name", name = name), 90),
        t!("crm_app.call_them")
    )
}
/// One row of a list: where it leads, two lines, and what stands at its end.
fn row(href: &str, title: &str, detail: &str, end: &str) -> String {
    let detail = match detail.is_empty() {
        true => String::new(),
        false => format!("<small>{detail}</small>"),
    };
    format!(
        "<li><a class=\"m\" href=\"{href}\"><b>{}</b>{detail}</a>{end}</li>",
        cut(title, 120)
    )
}
/// The words and markup of a row, joined by a dot. Each is escaped already.
fn dotted(parts: impl IntoIterator<Item = String>) -> String {
    let parts: Vec<String> = parts.into_iter().filter(|p| !p.is_empty()).collect();
    parts.join(" · ")
}
fn some(text: Option<&str>, max: usize) -> String {
    text.map(|t| cut(t, max)).unwrap_or_default()
}

// Lists

#[derive(Deserialize, Default)]
#[serde(default)]
struct Look {
    show: String,
    q: String,
    who: String,
    from: String,
    ok: String,
}
async fn lists(State(app): AppRef, Query(look): Query<Look>, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(front(HOME).show(&app, &parts, 200, None));
        };
        if tab().is_none() {
            return Ok(switched_off());
        }
        list_page(&app, &caller, &look, 200, None).await
    };
    run.await.unwrap_or_else(failed)
}
fn switched_off() -> Response {
    let body = format!(
        "<h1>{}</h1><p>{}</p>{BACK}",
        t!("crm_phone.switched_off"),
        t!("crm_phone.switched_off_next")
    );
    page(403, t!("crm_phone.switched_off"), &body)
}
fn done_note(ok: &str) -> String {
    let text = match ok {
        "saved" => t!("crm_phone.saved"),
        "moved" => t!("crm_phone.moved"),
        "done" => t!("crm_phone.task_done"),
        _ => return String::new(),
    };
    format!("<div class=\"note ok\" role=\"status\">{text}</div>")
}
async fn list_page(
    app: &App,
    caller: &Caller,
    look: &Look,
    status: u16,
    message: Option<&str>,
) -> Result<Response, ErrorCode> {
    let show = ["companies", "deals", "tasks"]
        .into_iter()
        .find(|s| *s == look.show)
        .unwrap_or("contacts");
    let q: String = look.q.trim().chars().take(200).collect();
    let who = ["mine", "won", "lost"]
        .into_iter()
        .find(|w| *w == look.who && (show == "deals" || *w == "mine"))
        .filter(|_| show != "tasks")
        .unwrap_or("");
    let (search, found, filters) = match show {
        "companies" => {
            let found = companies(app, caller, &q, who, &look.from).await?;
            (t!("crm_phone.search_companies"), found, &["", "mine"][..])
        }
        "deals" => {
            let found = deals(app, caller, &q, who, &look.from).await?;
            let filters = &["", "mine", "won", "lost"][..];
            (t!("crm_phone.search_deals"), found, filters)
        }
        "tasks" => {
            let found = tasks(app, caller, &q).await?;
            (t!("crm_phone.search_tasks"), found, &[][..])
        }
        _ => {
            let found = contacts(app, caller, &q, who, &look.from).await?;
            (t!("crm_phone.search_contacts"), found, &["", "mine"][..])
        }
    };
    let tabs = [
        ("contacts", t!("crm_app.contacts")),
        ("companies", t!("crm_app.companies")),
        ("deals", t!("crm_app.deals")),
        ("tasks", t!("crm_app.tasks")),
    ];
    let tabs: String = tabs
        .into_iter()
        .map(|(name, label)| {
            let on = if name == show {
                " aria-current=\"page\""
            } else {
                ""
            };
            format!("<a href=\"{HOME}?show={name}\"{on}>{label}</a>")
        })
        .collect();
    let filters: String = filters
        .iter()
        .map(|w| {
            let label = match *w {
                "mine" => t!("phone.mine"),
                "won" => t!("crm_rules.state_won"),
                "lost" => t!("crm_rules.state_lost"),
                _ if show == "deals" => t!("crm_rules.state_open"),
                _ => t!("crm_app.all"),
            };
            let on = if *w == who {
                " aria-current=\"page\""
            } else {
                ""
            };
            let asked = match q.is_empty() {
                true => String::new(),
                false => format!("&amp;q={}", encode(&q)),
            };
            format!("<a href=\"{HOME}?show={show}&amp;who={w}{asked}\"{on}>{label}</a>")
        })
        .collect();
    let filters = match filters.is_empty() {
        true => String::new(),
        false => format!("<div class=\"sub\">{filters}</div>"),
    };
    let hidden = match who.is_empty() {
        true => String::new(),
        false => format!("<input type=\"hidden\" name=\"who\" value=\"{who}\">"),
    };
    let form = match show {
        // The buttons of the rows are one form.
        "tasks" => {
            let opening = opening(app, caller, HOME);
            format!("{opening}{}</form>", found.html)
        }
        _ => found.html,
    };
    let main = format!(
        "{}{}<div class=\"lists\">{tabs}</div><form class=\"find\" action=\"{HOME}\" role=\"search\"><input type=\"hidden\" name=\"show\" value=\"{show}\">{hidden}<input class=\"t\" type=\"search\" name=\"q\" value=\"{}\" placeholder=\"{search}\" aria-label=\"{search}\" enterkeyhint=\"search\"></form>{filters}<section class=\"card crm\">{form}</section>",
        note(message),
        done_note(&look.ok),
        tagless(&q),
    );
    let head = format!("<style>{CSS}</style>");
    Ok(shell_with(
        status,
        t!("crm_phone.crm"),
        HOME,
        0,
        &head,
        &main,
    ))
}
/// Markup of the rows of a list.
struct Rows {
    html: String,
}
/// What a path can carry of a search.
fn encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        match b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            true => out.push(b.into()),
            false => {
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    out
}
/// The rows within the size of a page, and the way to the next ones.
fn drawn(
    rows: impl IntoIterator<Item = String>,
    empty: &str,
    next: Option<String>,
    before: String,
) -> Rows {
    let mut out = Bounded::new(24_000);
    let mut any = false;
    for row in rows {
        any = true;
        if !out.push(&row) {
            break;
        }
    }
    if !any {
        return Rows {
            html: format!("{before}<p>{empty}</p>"),
        };
    }
    let more = next.map_or(String::new(), |href| {
        format!(
            "<p class=\"more\"><a href=\"{href}\">{}</a></p>",
            t!("home.show_more")
        )
    });
    Rows {
        html: format!("{before}<ul class=\"cl\">{}</ul>{more}", out.html),
    }
}
fn further(show: &str, q: &str, who: &str, cursor: Option<&str>) -> Option<String> {
    let cursor = cursor?;
    let mut href = format!("{HOME}?show={show}&amp;from={}", encode(cursor));
    for (name, value) in [("q", q), ("who", who)] {
        if !value.is_empty() {
            let _ = write!(href, "&amp;{name}={}", encode(value));
        }
    }
    Some(href)
}
/// The input of a list, with what somebody asked for.
fn asked(q: &str, who: &str, me: Id, from: &str) -> Map<String, Value> {
    let mut input = Map::new();
    input.insert("limit".into(), ROWS.into());
    if !q.is_empty() {
        input.insert("text".into(), q.into());
    }
    if who == "mine" {
        input.insert("owner".into(), json!(me));
    }
    if !from.is_empty() {
        input.insert("cursor".into(), from.into());
    }
    input
}
fn nothing(q: &str) -> &'static str {
    match q.is_empty() {
        true => t!("crm_app.nothing_yet"),
        false => t!("phone.nothing_found"),
    }
}
async fn contacts(
    app: &App,
    caller: &Caller,
    q: &str,
    who: &str,
    from: &str,
) -> Result<Rows, ErrorCode> {
    let input = asked(q, who, caller.principal.actor, from);
    let found: List<ContactDetail> = call(app, caller, "contact.list", input.into()).await?;
    let rows = found.items.iter().map(|found| {
        let c = &found.contact;
        let detail = dotted([some(c.company.as_deref(), 60), some(c.role.as_deref(), 60)]);
        let detail = match detail.is_empty() {
            true => some(c.email.as_deref(), 60),
            false => detail,
        };
        let phone = c.phone.as_deref().or(c.mobile.as_deref());
        let end = ring(phone, &c.name);
        row(&path(Of::Contact, c.id), &c.name, &detail, &end)
    });
    let next = further("contacts", q, who, found.cursor.as_deref());
    Ok(drawn(rows, nothing(q), next, String::new()))
}
async fn companies(
    app: &App,
    caller: &Caller,
    q: &str,
    who: &str,
    from: &str,
) -> Result<Rows, ErrorCode> {
    let input = asked(q, who, caller.principal.actor, from);
    let found: List<CompanyDetail> = call(app, caller, "company.list", input.into()).await?;
    let rows = found.items.iter().map(|found| {
        let c = &found.company;
        let people = match found.contacts {
            0 => String::new(),
            n => tn!("crm_phone.contacts", n).into(),
        };
        let open = found.open.first();
        let worth = open.map_or(String::new(), |m| money(m.cents, &m.currency));
        let place = c.city.as_deref().or(c.domain.as_deref());
        let detail = dotted([some(place, 60), people, worth]);
        let end = ring(c.phone.as_deref(), &c.name);
        row(&path(Of::Company, c.id), &c.name, &detail, &end)
    });
    let next = further("companies", q, who, found.cursor.as_deref());
    Ok(drawn(rows, nothing(q), next, String::new()))
}
/// A deal in a list: what it is worth, where it stands and when it should close.
fn deal_row(deal: &Deal, stage: &str, company: Option<&str>, clock: &Clock, open: bool) -> String {
    let day = deal.close_on.map(|day| {
        let late = open && day < clock.today;
        let class = if late { " class=\"late\"" } else { "" };
        format!("<span{class}>{}</span>", clock.day(day))
    });
    let detail = dotted([some(company, 60), cut(stage, 40), day.unwrap_or_default()]);
    let end = deal.cents.map_or(String::new(), |c| {
        format!("<span class=\"amt\">{}</span>", money(c, &deal.currency))
    });
    row(&path(Of::Deal, deal.id), &deal.name, &detail, &end)
}
fn stage_of<'a>(pipelines: &'a [Pipeline], id: Id) -> Option<&'a DealStage> {
    pipelines
        .iter()
        .flat_map(|p| &p.stages)
        .find(|s| s.id == id)
}
async fn deals(
    app: &App,
    caller: &Caller,
    q: &str,
    who: &str,
    from: &str,
) -> Result<Rows, ErrorCode> {
    let mut input = asked(q, who, caller.principal.actor, from);
    let state = match who {
        "won" => "won",
        "lost" => "lost",
        _ => "open",
    };
    input.insert("state".into(), state.into());
    let found: DealListOutput = call(app, caller, "deal.list", input.into()).await?;
    let setup: CrmSetupOutput = call(app, caller, "crm.setup", json!({"of":"deal"})).await?;
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let viewer = Viewer::load(&mut tx, p).await?;
    let clock = Clock::load(&mut tx, &viewer).await?;
    let companies: Vec<Id> = found
        .items
        .iter()
        .filter_map(|d| d.companies.as_ref()?.first().copied())
        .collect();
    let companies = peek(&mut tx, &viewer, Of::Company, &companies).await?;
    let rows = found.items.iter().map(|deal| {
        let stage = stage_of(&setup.pipelines, deal.stage);
        let company = deal.companies.as_ref().and_then(|c| c.first());
        let company = company.and_then(|id| companies.get(id));
        deal_row(
            deal,
            stage.map_or("", |s| &s.name),
            company.map(|c| c.name.as_str()),
            &clock,
            state == "open",
        )
    });
    // What all of them are worth, one sum for each currency.
    let mut sums: Vec<(&str, i64)> = vec![];
    for sum in &found.sums {
        match sums.iter_mut().find(|(c, _)| *c == sum.currency) {
            Some((_, cents)) => *cents += sum.cents,
            None => sums.push((&sum.currency, sum.cents)),
        }
    }
    let total = tn!("crm_phone.deals", found.total_count);
    let sums = sums.into_iter().filter(|(_, cents)| *cents != 0);
    let head = dotted(
        [total.to_string()]
            .into_iter()
            .chain(sums.map(|(currency, cents)| money(cents, currency))),
    );
    let head = match found.total_count {
        0 => String::new(),
        _ => format!("<p class=\"fine sum\">{head}</p>"),
    };
    let next = further("deals", q, who, found.cursor.as_deref());
    Ok(drawn(rows, nothing(q), next, head))
}

/// Open issues of this person that are about a customer: their tasks.
async fn mine(app: &App, caller: &Caller) -> Result<(Vec<Task>, bool), ErrorCode> {
    let me = caller.principal.actor;
    let open = ["triage", "backlog", "todo", "in_progress", "in_review"];
    let mut found = vec![];
    let mut cursor: Option<String> = None;
    for _ in 0..3 {
        let mut input = Map::new();
        input.insert("limit".into(), 100.into());
        input.insert("filter".into(), json!({"assignee":me,"status":open}));
        if let Some(cursor) = cursor.take() {
            input.insert("cursor".into(), cursor.into());
        }
        let page: List<Task> = call(app, caller, "issue.list", input.into()).await?;
        let task = |i: &Task| i.task.is_some() || i.about.as_ref().is_some_and(|a| !a.is_empty());
        found.extend(page.items.into_iter().filter(task));
        cursor = page.cursor;
        if cursor.is_none() {
            break;
        }
    }
    found.sort_by_key(|i| {
        let due = (i.due_on.is_none(), i.due_on, i.due_time.is_none());
        (due, i.due_time.clone(), i.number)
    });
    Ok((found, cursor.is_some()))
}
/// The first record a task is about, contacts first.
fn about(task: &Task) -> Option<(Of, Id)> {
    let about = task.about.as_ref()?;
    let first = |of, ids: &[Id]| ids.first().map(|id| (of, *id));
    first(Of::Contact, about.contacts())
        .or_else(|| first(Of::Deal, about.deals()))
        .or_else(|| first(Of::Company, about.companies()))
}
fn done_button(id: Id, rev: Rev, title: &str) -> String {
    format!(
        "<button class=\"act\" name=\"action\" value=\"done:{id}:{rev}\" aria-label=\"{}\">{}</button>",
        cut(&t!("crm_app.finish", name = title), 90),
        t!("model.done")
    )
}
/// When a task is due, red if that day is over.
fn due(clock: &Clock, day: Option<Date>, time: Option<&str>) -> String {
    let Some(day) = day else {
        return String::new();
    };
    let class = if day < clock.today {
        " class=\"late\""
    } else {
        ""
    };
    let time = time.map_or(String::new(), |t| format!(" {}", cut(t, 5)));
    format!("<span{class}>{}{time}</span>", clock.day(day))
}
async fn tasks(app: &App, caller: &Caller, q: &str) -> Result<Rows, ErrorCode> {
    let (all, more) = mine(app, caller).await?;
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let viewer = Viewer::load(&mut tx, p).await?;
    let clock = Clock::load(&mut tx, &viewer).await?;
    let mut names = HashMap::new();
    for of in [Of::Contact, Of::Deal, Of::Company] {
        let ids: Vec<Id> = all
            .iter()
            .filter_map(about)
            .filter_map(|(k, id)| (k == of).then_some(id))
            .collect();
        for (id, peek) in peek(&mut tx, &viewer, of, &ids).await? {
            names.insert(id, (of, peek));
        }
    }
    let needle = q.to_lowercase();
    let fits = |task: &&Task| {
        let name = about(task).and_then(|(_, id)| names.get(&id));
        needle.is_empty()
            || task.title.to_lowercase().contains(&needle)
            || name.is_some_and(|(_, p)| p.name.to_lowercase().contains(&needle))
    };
    let shown: Vec<&Task> = all.iter().filter(fits).collect();
    let group = |task: &Task| match task.due_on {
        Some(day) if day < clock.today => t!("lists.overdue"),
        Some(day) if day == clock.today => t!("contacts.today"),
        Some(_) => t!("crm_phone.upcoming"),
        None => t!("state.no_date"),
    };
    let mut out = Bounded::new(24_000);
    let mut last = "";
    let mut count = 0;
    for task in &shown {
        let found = about(task).and_then(|(of, id)| Some((of, id, names.get(&id)?)));
        let (who, call) = match &found {
            Some((of, id, (_, peek))) => {
                let link = format!("<a href=\"{}\">{}</a>", path(*of, *id), cut(&peek.name, 60));
                let call = (task.task == Some(zack_proto::TaskKind::Call))
                    .then(|| ring(peek.phone.as_deref(), &peek.name));
                (link, call.unwrap_or_default())
            }
            None => (String::new(), String::new()),
        };
        let when = due(&clock, task.due_on, task.due_time.as_deref());
        let detail = dotted([when, who]);
        let detail = match detail.is_empty() {
            true => String::new(),
            false => format!("<small>{detail}</small>"),
        };
        let heading = group(task);
        let heading = match heading == last {
            true => String::new(),
            false => {
                last = heading;
                format!("<li class=\"h\"><h2>{heading}</h2></li>")
            }
        };
        let piece = format!(
            "{heading}<li><div class=\"m\"><a href=\"/issues/{}\"><b>{}</b></a>{detail}</div>{call}{}</li>",
            task.id,
            cut(&task.title, 120),
            done_button(task.id, task.rev, &task.title)
        );
        if !out.push(&piece) {
            break;
        }
        count += 1;
    }
    if count == 0 {
        return Ok(Rows {
            html: format!("<p>{}</p>", nothing(q)),
        });
    }
    let more = match more || count < shown.len() {
        true => format!("<p class=\"fine\">{}</p>", t!("crm_phone.more_tasks")),
        false => String::new(),
    };
    Ok(Rows {
        html: format!("<ul class=\"cl\">{}</ul>{more}", out.html),
    })
}

// A record

/// What a record page is drawn from.
struct Subject {
    of: Of,
    id: Id,
    name: String,
    private: bool,
    /// As the operations answer it, for its fields.
    data: Value,
    phones: Vec<String>,
    mail: Option<String>,
    no_mail: bool,
    contacts: Vec<Id>,
    companies: Vec<Id>,
    deals: Vec<Id>,
    deal: Option<Deal>,
}
async fn subject(app: &App, caller: &Caller, of: Of, id: Id) -> Result<Subject, ErrorCode> {
    let op = format!("{}.list", of.name());
    let found: Value = call(app, caller, &op, json!({"id":id,"limit":1})).await?;
    let first = found["items"].get(0).ok_or(ErrorCode::NotFound)?.clone();
    let data = match of {
        Of::Contact => first["contact"].clone(),
        Of::Company => first["company"].clone(),
        Of::Deal => first,
    };
    let text = |name: &str| {
        let v = data[name].as_str().filter(|v| !v.trim().is_empty());
        v.map(str::to_owned)
    };
    let ids = |name: &str| -> Vec<Id> {
        let all = data[name].as_array().into_iter().flatten();
        all.filter_map(|v| v.as_str()?.parse().ok()).collect()
    };
    let mut phones: Vec<String> = [text("phone"), text("mobile")]
        .into_iter()
        .flatten()
        .collect();
    phones.dedup();
    let deal = match of {
        Of::Deal => Some(serde_json::from_value(data.clone()).map_err(|_| ErrorCode::Unavailable)?),
        _ => None,
    };
    let (contacts, companies, deals) = match of {
        Of::Contact => (vec![id], ids("companies"), vec![]),
        Of::Company => (vec![], vec![id], vec![]),
        Of::Deal => (ids("contacts"), ids("companies"), vec![id]),
    };
    Ok(Subject {
        of,
        id,
        name: text("name").or_else(|| text("email")).unwrap_or_default(),
        private: data["scope"] == "private",
        mail: text("email"),
        no_mail: data["no_mail"] == true,
        phones,
        contacts,
        companies,
        deals,
        deal,
        data,
    })
}
/// The open tasks about a record, those due first. No operation lists them by record.
async fn open_tasks(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    of: Of,
    id: Id,
) -> Result<Vec<sqlx::postgres::PgRow>, ErrorCode> {
    sqlx::query(&format!(
        "SELECT i.id,i.rev,i.title,i.due_on,i.due_time FROM issues i
         WHERE i.workspace_id=$1 AND i.about_{many}<>'{{}}' AND i.about_{many} @> ARRAY[$5::uuid]
           AND i.status NOT IN ('done','canceled') AND {live} AND {open}
         ORDER BY i.due_on NULLS LAST,i.due_time NULLS LAST,i.number LIMIT 10",
        many = of.many(),
        live = issue_live!(),
        open = open_sql("'issue'", "i.id")
    ))
    .bind(viewer.workspace)
    .bind(viewer.actor)
    .bind(viewer.owner)
    .bind(viewer.delegated)
    .bind(id)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)
}

/// What a form of a record page or of the task list sends.
#[derive(Deserialize, Default)]
#[serde(default)]
struct Typed {
    csrf: String,
    action: String,
    by: String,
    email: String,
    challenge: Option<Id>,
    otp: String,
    magic: String,
    rev: Option<Rev>,
    kind: String,
    outcome: String,
    text: String,
    then: String,
    due: String,
    day: String,
    time: String,
    stage: String,
    reason: String,
    /// `need_` fields of a stage, and `done` boxes.
    #[serde(flatten)]
    more: HashMap<String, String>,
}
impl Typed {
    /// For the sign-in below a form that somebody filled in.
    fn login(&self) -> Form {
        Form {
            csrf: self.csrf.clone(),
            action: self.action.clone(),
            email: self.email.clone(),
            challenge: self.challenge,
            otp: self.otp.clone(),
            magic: self.magic.clone(),
            by: self.by.clone(),
            text: [&*self.text, &*self.then].concat(),
            ..Form::default()
        }
    }
    fn kept(&self) -> String {
        let fields = [
            ("kind", &self.kind),
            ("outcome", &self.outcome),
            ("text", &self.text),
            ("then", &self.then),
            ("due", &self.due),
            ("day", &self.day),
            ("time", &self.time),
            ("by", &self.by),
        ];
        let fields = fields.into_iter().filter(|(_, v)| !v.is_empty());
        fields.fold(String::new(), |out, (name, value)| {
            out + &format!(
                "<input type=\"hidden\" name=\"{name}\" value=\"{}\">",
                tagless(value)
            )
        })
    }
}
fn opening(app: &App, caller: &Caller, path: &str) -> String {
    format!(
        "<form method=\"post\" action=\"{path}\" autocomplete=\"off\"><input type=\"hidden\" name=\"csrf\" value=\"{}\"><input type=\"hidden\" name=\"by\" value=\"{}\">",
        csrf(app, &holder(caller), path),
        caller.principal.actor
    )
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Seen {
    before: String,
    ok: String,
}
async fn record(
    State(app): AppRef,
    Path((kind, id)): Path<(String, String)>,
    Query(seen): Query<Seen>,
    request: Request,
) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        let (of, id) = named(&kind, &id)?;
        let at = path(of, id);
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(front(&at).show(&app, &parts, 200, None));
        };
        if tab().is_none() {
            return Ok(switched_off());
        }
        let subject = subject(&app, &caller, of, id).await?;
        let view = View {
            before: seen.before,
            ok: seen.ok,
            ..View::default()
        };
        record_page(&app, &caller, &subject, view).await
    };
    run.await.unwrap_or_else(unread)
}
fn named(kind: &str, id: &str) -> Result<(Of, Id), ErrorCode> {
    let of = Of::parse(kind).ok_or(ErrorCode::NotFound)?;
    Ok((of, id.parse().map_err(|_| ErrorCode::NotFound)?))
}

/// How a record page is drawn.
#[derive(Default)]
struct View<'a> {
    status: Option<u16>,
    message: Option<String>,
    /// What is in the address: older entries, and what was just done.
    before: String,
    ok: String,
    /// What somebody typed, for a form that comes back.
    typed: Option<&'a Typed>,
    /// The stage that asked for fields, and which.
    asks: Option<Asked>,
}
type Asked = (Id, Vec<String>);

/// A field of a record as a person reads it, or nothing for what is empty.
fn shown(
    field: &Known,
    data: &Value,
    clock: &Clock,
    currency: &str,
    people: &[(Id, String)],
) -> String {
    let name = field.name();
    let value = match name.strip_prefix("fields.") {
        Some(key) => &data["fields"][key],
        None => &data[&*name],
    };
    let text = value.as_str().unwrap_or_default();
    let option = |key: &str| match field {
        Known::Builtin(b) => word(&format!("{}_{key}", b.word)).to_owned(),
        Known::Own(f) => {
            let all = f.options.iter().flatten();
            let found = all.into_iter().find(|o| &*o.key == key);
            found.map_or_else(|| key.to_owned(), |o| o.name.to_string())
        }
    };
    let day = |text: &str| {
        let day = text.get(..10).and_then(|d| d.parse::<NaiveDate>().ok());
        day.map(|d| clock.day(d)).unwrap_or_default()
    };
    match field.holds() {
        _ if value.is_null() => String::new(),
        Holds::Text | Holds::Long | Holds::Mail | Holds::Phone | Holds::Link => cut(text, 600),
        Holds::Texts => {
            let all = value.as_array().into_iter().flatten();
            let all: Vec<&str> = all.filter_map(Value::as_str).collect();
            cut(&all.join(", "), 300)
        }
        Holds::Number => cut(&value.to_string(), 30),
        Holds::Money => value.as_i64().map_or(String::new(), |c| money(c, currency)),
        Holds::Percent => format!("{} %", cut(&value.to_string(), 10)),
        Holds::Date | Holds::Moment => day(text),
        Holds::Yesno => match value.as_bool() {
            Some(true) => t!("crm_app.yes").into(),
            _ => String::new(),
        },
        Holds::Choice => cut(&option(text), 120),
        Holds::Choices => {
            let all = value.as_array().into_iter().flatten();
            let all: Vec<String> = all.filter_map(Value::as_str).map(option).collect();
            cut(&all.join(", "), 300)
        }
        Holds::One(Points::Person) => {
            let id = text.parse::<Id>().ok();
            let name = id.and_then(|id| people.iter().find(|(p, _)| *p == id));
            name.map_or(String::new(), |(_, n)| cut(n, 80))
        }
        _ => String::new(),
    }
}
/// The name of a field in the language of the person.
fn field_name(field: &Known) -> String {
    match field {
        Known::Builtin(b) => word(b.word).to_owned(),
        Known::Own(f) => cut(&f.name, 60),
    }
}
/// The words of a key that is known only while the program runs.
fn word(key: &str) -> &'static str {
    match zack_i18n::KEYS.binary_search(&key) {
        Ok(_) => zack_i18n::I18N.text_in(
            zack_i18n::now(),
            zack_i18n::Key::named(zack_i18n::KEYS, key),
        ),
        Err(_) => "",
    }
}
/// The fields of a record: what somebody needs before a call first, the rest behind one tap.
fn facts(
    subject: &Subject,
    setup: &CrmSetupOutput,
    clock: &Clock,
    people: &[(Id, String)],
) -> String {
    // Said above already, or nothing to read.
    const ABOVE: [&str; 8] = [
        "name",
        "company",
        "companies",
        "contacts",
        "cents",
        "stage",
        "close_on",
        "currency",
    ];
    const FIRST: [&str; 6] = [
        "owner",
        "lifecycle",
        "lead",
        "next_step",
        "next_on",
        "email",
    ];
    let currency = subject
        .deal
        .as_ref()
        .map_or(&*setup.settings.currency, |d| &d.currency);
    let all = crm_fields::all(subject.of.kind(), &setup.fields);
    let (mut first, mut rest) = (Bounded::new(3_000), Bounded::new(5_000));
    for field in all {
        let name = field.name();
        let meta = ["source", "created", "creator", "labels", "scope", "number"];
        if field.computed() || ABOVE.contains(&&*name) || meta.contains(&&*name) {
            continue;
        }
        let value = shown(&field, &subject.data, clock, currency, people);
        if value.is_empty() {
            continue;
        }
        let line = format!("<dt>{}</dt><dd>{value}</dd>", field_name(&field));
        match FIRST.contains(&&*name) {
            true => first.push(&line),
            false => rest.push(&line),
        };
    }
    let mut out = String::new();
    if !first.html.is_empty() {
        let _ = write!(out, "<dl>{}</dl>", first.html);
    }
    if !rest.html.is_empty() {
        let _ = write!(
            out,
            "<details><summary>{}</summary><dl>{}</dl></details>",
            t!("crm_app.details"),
            rest.html
        );
    }
    out
}
/// What a form holds when it is drawn again.
fn held<'a>(typed: Option<&'a Typed>, get: fn(&'a Typed) -> &'a str) -> &'a str {
    typed.map_or("", get)
}
fn radio(name: &str, value: &str, label: &str, on: bool) -> String {
    let on = if on { " checked" } else { "" };
    format!(
        "<label><input type=\"radio\" name=\"{name}\" value=\"{value}\"{on}><span>{label}</span></label>"
    )
}
/// What was said, and what comes next. One button saves both.
fn log_form(
    open: &str,
    subject: &Subject,
    typed: Option<&Typed>,
    tasks: &[(Id, Rev, String)],
) -> String {
    let kind = held(typed, |t| &t.kind);
    let kind = match kind {
        "note" | "call" | "email" | "meeting" => kind,
        _ if subject.phones.is_empty() => "note",
        _ => "call",
    };
    let kinds = [
        ("call", t!("crm_app.call")),
        ("note", t!("contacts.note")),
        ("email", t!("crm_app.mail")),
        ("meeting", t!("crm_app.meeting")),
    ];
    let kinds: String = kinds
        .iter()
        .map(|(v, label)| radio("kind", v, label, *v == kind))
        .collect();
    let outcome = held(typed, |t| &t.outcome);
    let outcomes = [
        ("connected", t!("crm_app.outcome_connected")),
        ("no_answer", t!("crm_app.outcome_no_answer")),
        ("busy", t!("crm_app.outcome_busy")),
        ("voicemail", t!("crm_app.outcome_voicemail")),
        ("wrong_number", t!("crm_app.outcome_wrong_number")),
    ];
    let outcomes: String = outcomes
        .iter()
        .map(|(v, label)| radio("outcome", v, label, *v == outcome))
        .collect();
    let due = held(typed, |t| &t.due);
    let days = [
        ("", t!("state.no_date")),
        ("0", t!("contacts.today")),
        ("1", t!("lists.tomorrow")),
        ("3", t!("crm_phone.in_3_days")),
        ("7", t!("crm_phone.in_a_week")),
    ];
    let days: String = days
        .iter()
        .map(|(v, label)| radio("due", v, label, *v == due))
        .collect();
    let done: String = tasks
        .iter()
        .take(3)
        .enumerate()
        .map(|(n, (id, rev, title))| {
            format!(
                "<label class=\"c\"><input type=\"checkbox\" name=\"done{n}\" value=\"{id}:{rev}\">{}</label>",
                cut(&t!("crm_phone.also_done", title = title), 140)
            )
        })
        .collect();
    format!(
        "{open}<h2>{w0}</h2><div class=\"seg four\" role=\"radiogroup\" aria-label=\"{w0}\">{kinds}</div><fieldset class=\"outcome\"><legend>{w1}</legend><div class=\"chips\">{outcomes}</div></fieldset><label class=\"f\">{w2}<textarea class=\"t\" name=\"text\" rows=\"3\">\n{}</textarea></label><fieldset><legend>{w3}</legend><input class=\"t\" name=\"then\" value=\"{}\" placeholder=\"{w4}\" aria-label=\"{w3}\"><div class=\"chips\">{days}</div><div class=\"when\"><label class=\"f\">{w5}<input class=\"t\" type=\"date\" name=\"day\" value=\"{}\"></label><label class=\"f\">{w6}<input class=\"t\" type=\"time\" name=\"time\" value=\"{}\"></label></div></fieldset>{done}<button class=\"p\" name=\"action\" value=\"log\">{w7}</button></form>",
        tagless(held(typed, |t| &t.text)),
        tagless(held(typed, |t| &t.then)),
        tagless(held(typed, |t| &t.day)),
        tagless(held(typed, |t| &t.time)),
        w0 = t!("crm_phone.log"),
        w1 = t!("crm_app.field_outcome"),
        w2 = t!("contacts.what_was_said"),
        w3 = t!("crm_rules.next_step"),
        w4 = t!("crm_phone.next_hint"),
        w5 = t!("crm_phone.day"),
        w6 = t!("crm_rules.due_time"),
        w7 = t!("phone.save"),
    )
}
fn kind_word(kind: NoteKind) -> &'static str {
    match kind {
        NoteKind::Note => t!("contacts.note"),
        NoteKind::Call => t!("crm_app.call"),
        NoteKind::Email => t!("crm_app.mail"),
        NoteKind::Meeting => t!("crm_app.meeting"),
    }
}
fn outcome_word(outcome: &str) -> &'static str {
    match outcome {
        "connected" => t!("crm_app.outcome_connected"),
        "no_answer" => t!("crm_app.outcome_no_answer"),
        "busy" => t!("crm_app.outcome_busy"),
        "voicemail" => t!("crm_app.outcome_voicemail"),
        "wrong_number" => t!("crm_app.outcome_wrong_number"),
        "planned" => t!("crm_app.outcome_planned"),
        "done" => t!("crm_app.outcome_done"),
        "moved" => t!("crm_app.outcome_moved"),
        "no_show" => t!("crm_app.outcome_no_show"),
        "canceled" => t!("crm_app.outcome_canceled"),
        _ => "",
    }
}
/// What happened, newest first.
fn past(
    notes: &List<ContactNote>,
    at: &[NaiveDateTime],
    clock: &Clock,
    people: &[(Id, String)],
    here: &str,
) -> String {
    if notes.items.is_empty() {
        return format!("<p>{}</p>", t!("crm_app.nothing_yet"));
    }
    let mut out = Bounded::new(12_000);
    for (note, at) in notes.items.iter().zip(at) {
        let outcome = note
            .outcome
            .as_deref()
            .map(outcome_word)
            .unwrap_or_default();
        let author = people.iter().find(|(id, _)| *id == note.author);
        let when = format!("{} {}", clock.day(at.date()), at.format("%H:%M"));
        let meta = dotted([when, author.map_or(String::new(), |(_, n)| cut(n, 60))]);
        // The word of its kind alone says nothing the line above does not.
        let title = note.title.as_deref();
        let title = title.filter(|t| *t != kind_word(note.kind));
        let title = title.map_or(String::new(), |t| format!("<b>{}</b>", cut(t, 140)));
        let (text, _) = fit(&note.text, 1_800);
        let body = match text.trim().is_empty() {
            true => String::new(),
            false => format!("<p class=\"said\">{text}</p>"),
        };
        let piece = format!(
            "<li><small><b>{}</b>{} · {meta}</small>{title}{body}</li>",
            kind_word(note.kind),
            match outcome.is_empty() {
                true => String::new(),
                false => format!(" · {outcome}"),
            }
        );
        if !out.push(&piece) {
            break;
        }
    }
    let older = notes.cursor.as_deref().map_or(String::new(), |c| {
        format!(
            "<p class=\"more\"><a href=\"{here}?before={}#history\">{}</a></p>",
            encode(c),
            t!("crm_app.show_older")
        )
    });
    format!("<ul class=\"past\">{}</ul>{older}", out.html)
}

/// The inputs for what a stage asks of a deal, where they can be asked here.
fn need_input(
    need: &str,
    fields: &[Field],
    currency: &str,
    people: &[(Id, String)],
    typed: Option<&Typed>,
) -> Option<String> {
    let field = crm_fields::find(CrmKind::Deal, need, fields)?;
    let key = format!("need_{}", need.strip_prefix("fields.").unwrap_or(need));
    let value = typed
        .and_then(|t| t.more.get(&key))
        .map_or("", String::as_str);
    let value = tagless(value);
    let label = match need {
        "cents" => t!("crm_phone.amount_in", currency = currency),
        _ => field_name(&field),
    };
    let key = tagless(&key);
    let input = |kind: &str| {
        format!("<input class=\"t\" type=\"{kind}\" name=\"{key}\" value=\"{value}\" required>")
    };
    let pick = |options: Vec<(String, String)>| {
        let mut out = String::from("<option value=\"\"></option>");
        for (id, name) in options.into_iter().take(100) {
            let on = if tagless(&id) == value {
                " selected"
            } else {
                ""
            };
            let _ = write!(
                out,
                "<option value=\"{}\"{on}>{}</option>",
                tagless(&id),
                cut(&name, 80)
            );
        }
        format!("<select class=\"t\" name=\"{key}\" required>{out}</select>")
    };
    let control = match field.holds() {
        Holds::Money | Holds::Number | Holds::Percent => {
            format!(
                "<input class=\"t\" inputmode=\"decimal\" name=\"{key}\" value=\"{value}\" required>"
            )
        }
        Holds::Date => input("date"),
        Holds::Text | Holds::Mail | Holds::Phone | Holds::Link => input("text"),
        Holds::Long => {
            format!("<textarea class=\"t\" name=\"{key}\" rows=\"2\" required>\n{value}</textarea>")
        }
        Holds::One(Points::Person) => pick(
            people
                .iter()
                .map(|(id, n)| (id.to_string(), n.clone()))
                .collect(),
        ),
        Holds::Choice => pick(match field {
            Known::Own(f) => f
                .options
                .iter()
                .flatten()
                .map(|o| (o.key.to_string(), o.name.to_string()))
                .collect(),
            Known::Builtin(b) => b
                .options
                .iter()
                .map(|o| (o.to_string(), word(&format!("{}_{o}", b.word)).to_owned()))
                .collect(),
        }),
        Holds::Yesno => pick(vec![
            ("yes".into(), t!("crm_app.yes").into()),
            ("no".into(), t!("crm_app.no").into()),
        ]),
        _ => return None,
    };
    Some(format!("<label class=\"f\">{label}{control}</label>"))
}
/// Where the deal stands, and the way to another stage.
fn move_form(
    open: &str,
    deal: &Deal,
    setup: &CrmSetupOutput,
    people: &[(Id, String)],
    view: &View,
) -> String {
    let Some(pipeline) = setup.pipelines.iter().find(|p| p.id == deal.pipeline) else {
        return String::new();
    };
    let asks = view.asks.as_ref();
    let chosen = asks.map_or(deal.stage, |(stage, _)| *stage);
    let options: String = pipeline
        .stages
        .iter()
        .map(|s| {
            let on = if s.id == chosen { " selected" } else { "" };
            let end = if s.kind == StageKind::Open {
                ""
            } else {
                " class=\"end\""
            };
            format!(
                "<option value=\"{}\"{end}{on}>{}</option>",
                s.id,
                cut(&s.name, 60)
            )
        })
        .collect();
    let needs: String = asks
        .map(|(_, needs)| {
            let inputs = needs.iter().map(|need| {
                need_input(need, &setup.fields, &deal.currency, people, view.typed).unwrap_or_else(
                    || {
                        let name = crm_fields::find(CrmKind::Deal, need, &setup.fields)
                            .map_or_else(|| cut(need, 60), |f| field_name(&f));
                        format!("<p>{}</p>", t!("crm_phone.set_in_app", name = name))
                    },
                )
            });
            format!(
                "<div class=\"need\"><p>{}</p>{}</div>",
                t!("crm_app.stage_needs"),
                inputs.collect::<String>()
            )
        })
        .unwrap_or_default();
    let reason = view.typed.map_or("", |t| &t.reason);
    format!(
        "{open}<input type=\"hidden\" name=\"rev\" value=\"{}\"><label class=\"f\">{}<select class=\"t\" name=\"stage\">{options}</select></label><label class=\"f why\">{}<input class=\"t\" name=\"reason\" value=\"{}\"></label>{needs}<button name=\"action\" value=\"move\">{}</button></form>",
        deal.rev,
        t!("crm_rules.stage"),
        t!("crm_phone.reason"),
        tagless(reason),
        t!("crm_phone.move")
    )
}
async fn record_page(
    app: &App,
    caller: &Caller,
    subject: &Subject,
    view: View<'_>,
) -> Result<Response, ErrorCode> {
    let p = caller.principal;
    let (of, id) = (subject.of, subject.id);
    let here = path(of, id);
    let setup: CrmSetupOutput = call(app, caller, "crm.setup", json!({"of":of.name()})).await?;
    let mut ask = Map::new();
    ask.insert(of.name().into(), json!(id));
    ask.insert("limit".into(), PAST.into());
    if !view.before.is_empty() {
        ask.insert("cursor".into(), view.before.clone().into());
    }
    let notes: List<ContactNote> = call(app, caller, "note.list", ask.into()).await?;
    let linked: Option<DealListOutput> = match of {
        Of::Deal => None,
        _ => {
            let mut input = Map::new();
            input.insert(of.name().into(), json!(id));
            input.insert("limit".into(), 10.into());
            Some(call(app, caller, "deal.list", input.into()).await?)
        }
    };
    let staff: Option<List<ContactDetail>> = match of {
        Of::Company => Some(
            call(
                app,
                caller,
                "contact.list",
                json!({"company":id,"limit":10}),
            )
            .await?,
        ),
        _ => None,
    };
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let viewer = Viewer::load(&mut tx, p).await?;
    let clock = Clock::load(&mut tx, &viewer).await?;
    let people = members(&mut tx, p.workspace).await?;
    let tasks = open_tasks(&mut tx, &viewer, of, id).await?;
    let companies = match of {
        Of::Company => HashMap::new(),
        _ => peek(&mut tx, &viewer, Of::Company, &subject.companies).await?,
    };
    let others = match of {
        Of::Deal => peek(&mut tx, &viewer, Of::Contact, &subject.contacts).await?,
        _ => HashMap::new(),
    };
    let ats: Vec<Time> = notes.items.iter().map(|n| n.at).collect();
    let at = clock.local(&mut tx, &ats).await?;
    drop(tx);

    // Who it is, and the way to reach them.
    let company_links: Vec<String> = subject
        .companies
        .iter()
        .filter_map(|c| {
            let peek = companies.get(c)?;
            Some(format!(
                "<a href=\"{}\">{}</a>",
                path(Of::Company, *c),
                cut(&peek.name, 80)
            ))
        })
        .take(3)
        .collect();
    let role = some(subject.data["role"].as_str(), 80);
    let place = match of {
        Of::Company => some(subject.data["city"].as_str(), 60),
        _ => String::new(),
    };
    let under = dotted([role, company_links.join(", "), place]);
    let under = match under.is_empty() {
        true => String::new(),
        false => format!("<p class=\"under\">{under}</p>"),
    };
    let mut reach = String::new();
    for (n, phone) in subject.phones.iter().take(2).enumerate() {
        if let Some(number) = dial(phone) {
            let primary = if n == 0 { " p" } else { "" };
            let _ = write!(
                reach,
                "<a class=\"b{primary}\" href=\"tel:{number}\">{} <span>{}</span></a>",
                t!("crm_app.call_them"),
                cut(phone, 24)
            );
        }
    }
    if let Some(link) = subject.mail.as_deref().and_then(mailto)
        && !subject.no_mail
    {
        let _ = write!(
            reach,
            "<a class=\"b\" href=\"{link}\">{}</a>",
            t!("crm_app.write_mail")
        );
    }
    if subject.no_mail {
        let _ = write!(reach, "<p class=\"fine\">{}</p>", t!("crm_rules.no_mail"));
    }
    let (mut amount, mut stands) = (String::new(), String::new());
    let mut move_form_html = String::new();
    if let Some(deal) = &subject.deal {
        let stage = stage_of(&setup.pipelines, deal.stage);
        if let Some(cents) = deal.cents {
            amount = format!("<p class=\"big\">{}</p>", money(cents, &deal.currency));
        }
        let open = stage.is_some_and(|s| s.kind == StageKind::Open);
        let day = deal.close_on.map(|day| {
            let class = if open && day < clock.today {
                " class=\"late\""
            } else {
                ""
            };
            format!(
                "<span{class}>{} {}</span>",
                t!("crm_rules.close_on"),
                clock.day(day)
            )
        });
        stands = format!(
            "<p class=\"under\">{}</p>",
            dotted([some(stage.map(|s| &*s.name), 60), day.unwrap_or_default()])
        );
        move_form_html = move_form(&opening(app, caller, &here), deal, &setup, &people, &view);
    }
    let head = format!(
        "<article class=\"card crm\"><h1>{}</h1>{under}{amount}{stands}<div class=\"reach\">{reach}</div>{move_form_html}{}</article>",
        cut(&subject.name, 180),
        facts(subject, &setup, &clock, &people)
    );

    let open_list: Vec<(Id, Rev, String)> = tasks
        .iter()
        .map(|r| {
            let rev: i64 = r.get("rev");
            let rev = Rev::new(rev).unwrap_or(Rev::ZERO);
            (r.get("id"), rev, r.get("title"))
        })
        .collect();
    let log = format!(
        "<article class=\"card crm log\" id=\"log\">{}</article>",
        log_form(
            &opening(app, caller, &here),
            subject,
            view.typed,
            &open_list
        )
    );
    let mut todo = String::new();
    if !tasks.is_empty() {
        let mut rows = Bounded::new(4_000);
        for (row, (task, rev, title)) in tasks.iter().zip(&open_list) {
            let day: Option<Date> = row.get("due_on");
            let time: Option<String> = row.get("due_time");
            let when = due(&clock, day, time.as_deref());
            let when = match when.is_empty() {
                true => when,
                false => format!("<small>{when}</small>"),
            };
            rows.push(&format!(
                "<li><div class=\"m\"><a href=\"/issues/{task}\"><b>{}</b></a>{when}</div>{}</li>",
                cut(title, 120),
                done_button(*task, *rev, title)
            ));
        }
        todo = format!(
            "<article class=\"card crm\"><h2>{}</h2>{}<ul class=\"cl\">{}</ul></form></article>",
            t!("crm_phone.open_tasks"),
            opening(app, caller, &here),
            rows.html
        );
    }
    let history = format!(
        "<article class=\"card crm\" id=\"history\"><h2>{}</h2>{}</article>",
        t!("crm_app.history"),
        past(&notes, &at, &clock, &people, &here)
    );
    let mut related = String::new();
    if let Some(staff) = staff.as_ref().filter(|s| !s.items.is_empty()) {
        let rows: String = staff
            .items
            .iter()
            .map(|d| {
                let c = &d.contact;
                let phone = c.phone.as_deref().or(c.mobile.as_deref());
                row(
                    &path(Of::Contact, c.id),
                    &c.name,
                    &some(c.role.as_deref(), 60),
                    &ring(phone, &c.name),
                )
            })
            .collect();
        let _ = write!(
            related,
            "<article class=\"card crm\"><h2>{}</h2><ul class=\"cl\">{rows}</ul></article>",
            t!("crm_app.contacts")
        );
    }
    if of == Of::Deal {
        let mut rows = String::new();
        for c in subject.contacts.iter().take(10) {
            if let Some(peek) = others.get(c) {
                rows += &row(
                    &path(Of::Contact, *c),
                    &peek.name,
                    "",
                    &ring(peek.phone.as_deref(), &peek.name),
                );
            }
        }
        if !rows.is_empty() {
            let _ = write!(
                related,
                "<article class=\"card crm\"><h2>{}</h2><ul class=\"cl\">{rows}</ul></article>",
                t!("crm_app.contacts")
            );
        }
    }
    if let Some(deals) = linked.as_ref().filter(|d| !d.items.is_empty()) {
        let rows: String = deals
            .items
            .iter()
            .map(|deal| {
                let stage = stage_of(&setup.pipelines, deal.stage);
                let open = stage.is_some_and(|s| s.kind == StageKind::Open);
                deal_row(deal, stage.map_or("", |s| &s.name), None, &clock, open)
            })
            .collect();
        let _ = write!(
            related,
            "<article class=\"card crm\"><h2>{}</h2><ul class=\"cl\">{rows}</ul></article>",
            t!("crm_app.deals")
        );
    }
    let back = format!(
        "<div class=\"bar\"><p><a href=\"{HOME}?show={}\">‹ {}</a></p></div>",
        of.many(),
        of.title()
    );
    let main = format!(
        "{back}{}{}{head}{log}{todo}{history}{related}",
        note(view.message.as_deref()),
        done_note(&view.ok),
    );
    let extra = view.typed.map_or(0, |t| 6 * (t.text.len() + t.then.len()));
    let style = format!("<style>{CSS}</style>");
    Ok(shell_with(
        view.status.unwrap_or(200),
        &subject.name,
        HOME,
        extra,
        &style,
        &main,
    ))
}

// Writing

fn refused(code: ErrorCode) -> &'static str {
    match code {
        ErrorCode::StaleRevision | ErrorCode::IdempotencyConflict => t!("crm_phone.changed"),
        ErrorCode::InvalidTransition => t!("crm_phone.not_now"),
        ErrorCode::InvalidInput => t!("crm_phone.invalid"),
        ErrorCode::Forbidden => t!("phone.you_may_not_do_this"),
        ErrorCode::RateLimited => t!("phone.too_many_changes_wait_a"),
        _ => t!("phone.zack_could_not_save_this"),
    }
}
/// Finishes a task that a button named as `id:rev`.
async fn finish(app: &App, caller: &Caller, form: &Typed, named: &str) -> Result<(), ErrorCode> {
    let (id, rev) = named.split_once(':').ok_or(ErrorCode::InvalidInput)?;
    let id: Id = id.parse().map_err(|_| ErrorCode::InvalidInput)?;
    let rev: Rev = rev.parse()?;
    let input = json!({"id":id,"expected":rev,"status":"done"});
    let part = format!("done:{id}");
    let reply = save(app, caller, form, &part, "issue.transition", input).await?;
    match reply.staged() {
        true => Err(ErrorCode::Forbidden),
        false => Ok(()),
    }
}
async fn lists_post(State(app): AppRef, Query(look): Query<Look>, request: Request) -> Response {
    let run = async {
        let (parts, form) = submitted_as::<Typed>(&app, request).await?;
        let Some(caller) = person(&app, &parts).await? else {
            let door = front(HOME);
            return Ok(door.post(&app, &parts, &form.login()).await);
        };
        if tab().is_none() {
            return Ok(switched_off());
        }
        let look = Look {
            show: "tasks".into(),
            ..look
        };
        if !csrf_valid(&app, &holder(&caller), HOME, &form.csrf) {
            let message = t!("phone.this_page_was_open_too");
            return list_page(&app, &caller, &look, 403, Some(message)).await;
        }
        let named = form
            .action
            .strip_prefix("done:")
            .ok_or(ErrorCode::InvalidInput)?;
        match finish(&app, &caller, &form, named).await {
            Ok(()) => Ok(redirect(&format!("{HOME}?show=tasks&ok=done"))),
            Err(ErrorCode::NotFound) => Err(ErrorCode::NotFound),
            Err(code) => {
                list_page(
                    &app,
                    &caller,
                    &look,
                    code.http_status(),
                    Some(refused(code)),
                )
                .await
            }
        }
    };
    run.await.unwrap_or_else(unread)
}

/// What the form asks to remember: a note, a task or both.
struct Plan {
    note: Option<Value>,
    task: Option<Value>,
}
/// Turns the form into the operations it stands for, or says what is wrong with it.
async fn plan(
    app: &App,
    caller: &Caller,
    subject: &Subject,
    form: &Typed,
) -> Result<Result<Plan, (u16, String)>, ErrorCode> {
    let p = caller.principal;
    let text = form.text.replace("\r\n", "\n");
    let text = text.trim();
    let then = form.then.trim();
    let wrong = |status, words: &str| Ok(Err((status, words.to_owned())));
    if let Some(words) = too_long(text, TEXT).or_else(|| too_long(then, TITLE)) {
        return wrong(413, &words);
    }
    let kind = match &*form.kind {
        "call" | "email" | "meeting" => &*form.kind,
        _ => "note",
    };
    let outcome = match kind {
        "call" => &*form.outcome,
        _ => "",
    };
    if !outcome.is_empty() && outcome_word(outcome).is_empty() {
        return wrong(400, t!("crm_phone.invalid"));
    }
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let viewer = Viewer::load(&mut tx, p).await?;
    let clock = Clock::load(&mut tx, &viewer).await?;
    drop(tx);

    // The day: typed, chosen, or said in the line.
    let mut title = then.to_owned();
    let mut day: Option<NaiveDate> = None;
    if !form.day.is_empty() {
        match form.day.parse() {
            Ok(d) => day = Some(d),
            Err(_) => return wrong(400, t!("crm_phone.no_day")),
        }
    } else if !form.due.is_empty() {
        let ahead = ["0", "1", "3", "7"].into_iter().find(|d| *d == form.due);
        let Some(ahead) = ahead.and_then(|d| d.parse().ok()) else {
            return wrong(400, t!("crm_phone.no_day"));
        };
        day = clock.today.checked_add_days(Days::new(ahead));
    } else if let Some(found) = zack_proto::when::find(then, clock.today)
        && found.rest.chars().any(char::is_alphanumeric)
    {
        let mut rest = found.rest.trim().chars();
        let first = rest.next().into_iter().flat_map(char::to_uppercase);
        title = first.chain(rest).collect();
        day = Some(found.day);
    }
    let time = match form.time.as_str() {
        "" => None,
        time => match NaiveTime::parse_from_str(time.get(..5).unwrap_or(time), "%H:%M") {
            Ok(time) => Some(time),
            Err(_) => return wrong(400, t!("crm_phone.no_day")),
        },
    };
    let day = day.or(time.map(|_| clock.today));
    let said = !text.is_empty() || !outcome.is_empty();
    let planned = !title.is_empty() || day.is_some();
    if !said && !planned {
        return wrong(400, t!("crm_phone.nothing_to_save"));
    }
    let note = said.then(|| {
        let mut note = json!({"id":born(form,"note"),"expected":Rev::ZERO,"kind":kind});
        match subject.of {
            Of::Contact => note["contact"] = json!(subject.id),
            Of::Company => note["about"] = json!({"companies":[subject.id]}),
            Of::Deal => {
                note["about"] = json!({
                    "deals":[subject.id],
                    "contacts":subject.contacts,
                    "companies":subject.companies,
                })
            }
        }
        if !text.is_empty() {
            note["text"] = text.into();
        } else {
            note["title"] = kind_word(match kind {
                "call" => NoteKind::Call,
                "email" => NoteKind::Email,
                "meeting" => NoteKind::Meeting,
                _ => NoteKind::Note,
            })
            .into();
        }
        if !outcome.is_empty() {
            note["outcome"] = outcome.into();
        }
        if matches!(kind, "call" | "email") {
            note["direction"] = "out".into();
        }
        note
    });
    let task = match planned {
        false => None,
        true => {
            let title = match title.is_empty() {
                false => title,
                true => match kind {
                    "call" => t!("crm_phone.call_name", name = &subject.name),
                    _ => t!("crm_phone.follow_up", name = &subject.name),
                },
            };
            let title: String = title.chars().take(TITLE).collect();
            let about = concerns(app, caller, subject).await?;
            let mut fields = json!({
                "title": title,
                "assignee": p.actor,
                "about": about,
                "task": if kind == "call" && form.then.trim().is_empty() { "call" } else { "todo" },
            });
            if subject.private {
                fields["scope"] = "private".into();
            }
            if let Some(day) = day {
                fields["due_on"] = json!(day);
            }
            if let Some(time) = time {
                fields["due_time"] = time.format("%H:%M").to_string().into();
            }
            Some(json!({"id":born(form,"task"),"mode":"commit","fields":fields}))
        }
    };
    Ok(Ok(Plan { note, task }))
}
/// What a task about this record is about as well, as the app has it: with a person also their main
/// company and their open deals.
async fn concerns(app: &App, caller: &Caller, subject: &Subject) -> Result<Value, ErrorCode> {
    let mut contacts = subject.contacts.clone();
    let mut companies = subject.companies.clone();
    let mut deals = subject.deals.clone();
    if subject.of == Of::Contact {
        companies.truncate(1);
        let open: DealListOutput = call(
            app,
            caller,
            "deal.list",
            json!({"contact":subject.id,"state":"open","limit":20}),
        )
        .await?;
        // What a shared task names, everybody has to see.
        let fits = open
            .items
            .iter()
            .filter(|d| subject.private || d.scope == zack_proto::Scope::Workspace);
        deals = fits.map(|d| d.id).collect();
    }
    contacts.truncate(50);
    companies.truncate(50);
    deals.truncate(50);
    let mut about = Map::new();
    for (name, ids) in [
        ("contacts", contacts),
        ("companies", companies),
        ("deals", deals),
    ] {
        if !ids.is_empty() {
            about.insert(name.into(), json!(ids));
        }
    }
    Ok(about.into())
}

/// Moves the deal of this page, or says what the stage still wants.
async fn move_deal(
    app: &App,
    caller: &Caller,
    subject: &Subject,
    form: &Typed,
) -> Result<Result<(), Asked>, ErrorCode> {
    let deal = subject.deal.as_ref().ok_or(ErrorCode::NotFound)?;
    let stage: Id = form.stage.parse().map_err(|_| ErrorCode::InvalidInput)?;
    let setup: CrmSetupOutput = call(app, caller, "crm.setup", json!({"of":"deal"})).await?;
    let pipeline = setup.pipelines.iter().find(|p| p.id == deal.pipeline);
    let target = pipeline.and_then(|p| p.stages.iter().find(|s| s.id == stage));
    let Some(target) = target else {
        return Err(ErrorCode::InvalidInput);
    };
    if target.id == deal.stage {
        return Ok(Ok(()));
    }
    let rev = form.rev.ok_or(ErrorCode::InvalidInput)?;
    let mut input = json!({"id":subject.id,"expected":rev,"stage":stage});
    let mut missing: Vec<String> = vec![];
    for need in target.needs.iter().flatten() {
        let need: &str = need;
        let key = need.strip_prefix("fields.");
        let has = match key {
            Some(key) => &subject.data["fields"][key],
            None => &subject.data[need],
        };
        let empty = has.is_null()
            || has.as_str().is_some_and(|s| s.trim().is_empty())
            || has.as_array().is_some_and(Vec::is_empty);
        let typed = form.more.get(&format!("need_{}", key.unwrap_or(need)));
        let typed = typed.map(|v| v.trim()).filter(|v| !v.is_empty());
        let reason = need == "reason" && !form.reason.trim().is_empty();
        match typed {
            Some(typed) => {
                let field = crm_fields::find(CrmKind::Deal, need, &setup.fields);
                let holds = field.map(|f| f.holds());
                let value = match holds {
                    Some(Holds::Money) => cents(typed).map(Value::from),
                    Some(Holds::Number | Holds::Percent) => {
                        let n = typed.replace(',', ".");
                        match need {
                            "probability" => n.parse::<u8>().ok().map(Value::from),
                            _ => n.parse::<f64>().ok().map(Value::from),
                        }
                    }
                    Some(Holds::Yesno) => Some(Value::from(typed == "yes")),
                    _ => Some(Value::from(typed)),
                };
                let Some(value) = value else {
                    missing.push(need.into());
                    continue;
                };
                match key {
                    Some(key) => input["fields"][key] = value,
                    None => input[need] = value,
                }
            }
            None if empty && !reason => missing.push(need.into()),
            None => {}
        }
    }
    let reason = form.reason.trim();
    if target.kind != StageKind::Open && !reason.is_empty() {
        input["reason"] = reason.into();
    }
    if !missing.is_empty() {
        return Ok(Err((stage, missing)));
    }
    let reply = save(app, caller, form, "move", "deal.save", input).await;
    match reply {
        Ok(reply) if reply.staged() => Err(ErrorCode::Forbidden),
        Ok(_) => Ok(Ok(())),
        Err(code) => Err(code),
    }
}

async fn record_post(
    State(app): AppRef,
    Path((kind, id)): Path<(String, String)>,
    request: Request,
) -> Response {
    let run = async {
        let (of, id) = named(&kind, &id)?;
        let here = path(of, id);
        let (mut parts, form) = submitted_as::<Typed>(&app, request).await?;
        let again = async |caller: &Caller, status: u16, message: String, asks| {
            let subject = subject(&app, caller, of, id).await?;
            let view = View {
                status: Some(status),
                message: (!message.is_empty()).then_some(message),
                typed: Some(&form),
                asks,
                ..View::default()
            };
            record_page(&app, caller, &subject, view).await
        };
        let Some(caller) = person(&app, &parts).await? else {
            let door = SignIn {
                kept: form.kept(),
                ..front(&here)
            };
            let draw = async |caller: &Caller, message: &str| {
                again(caller, 200, message.to_owned(), None).await
            };
            return back_in(&app, &mut parts, &form.login(), door, draw).await;
        };
        if tab().is_none() {
            return Ok(switched_off());
        }
        // The record first: what is hidden from somebody stays the same answer for every press.
        let subject = subject(&app, &caller, of, id).await?;
        if !csrf_valid(&app, &holder(&caller), &here, &form.csrf) {
            let message = t!("phone.this_page_was_open_too").to_owned();
            return again(&caller, 403, message, None).await;
        }
        if let Some(named) = form.action.strip_prefix("done:") {
            return match finish(&app, &caller, &form, named).await {
                Ok(()) => Ok(redirect(&format!("{here}?ok=done"))),
                Err(ErrorCode::NotFound) => Err(ErrorCode::NotFound),
                Err(code) => again(&caller, code.http_status(), refused(code).into(), None).await,
            };
        }
        if form.action == "move" {
            return match move_deal(&app, &caller, &subject, &form).await {
                Ok(Ok(())) => Ok(redirect(&format!("{here}?ok=moved"))),
                Ok(Err(asks)) => again(&caller, 200, String::new(), Some(asks)).await,
                Err(ErrorCode::NotFound) => Err(ErrorCode::NotFound),
                Err(code) => again(&caller, code.http_status(), refused(code).into(), None).await,
            };
        }
        if form.action != "log" {
            return Err(ErrorCode::InvalidInput);
        }
        let plan = match plan(&app, &caller, &subject, &form).await? {
            Ok(plan) => plan,
            Err((status, message)) => return again(&caller, status, message, None).await,
        };
        let noted = plan.note.is_some();
        if let Some(note) = plan.note {
            match save(&app, &caller, &form, "note", "note.save", note).await {
                Ok(reply) if reply.staged() => {
                    let message = t!("phone.you_may_not_do_this").to_owned();
                    return again(&caller, 403, message, None).await;
                }
                Ok(_) => {}
                Err(ErrorCode::NotFound) => return Err(ErrorCode::NotFound),
                Err(code) => {
                    return again(&caller, code.http_status(), refused(code).into(), None).await;
                }
            }
        }
        let mut failed = None;
        if let Some(task) = plan.task {
            match save(&app, &caller, &form, "task", "issue.create", task).await {
                Ok(reply) if reply.staged() => failed = Some(ErrorCode::Forbidden),
                Ok(_) => {}
                Err(code) => failed = Some(code),
            }
        }
        if let Some(code) = failed {
            let message = match noted {
                true => t!("crm_phone.half_saved", why = refused(code)),
                false => refused(code).into(),
            };
            return again(&caller, code.http_status(), message, None).await;
        }
        for n in 0..3 {
            if let Some(named) = form.more.get(&format!("done{n}")) {
                // Somebody else may have finished it meanwhile. What was written stays saved.
                if let Err(code) = finish(&app, &caller, &form, named).await {
                    let message = t!("crm_phone.saved_task_open", why = refused(code));
                    return again(&caller, code.http_status(), message, None).await;
                }
            }
        }
        Ok(redirect(&format!("{here}?ok=saved")))
    };
    run.await.unwrap_or_else(unread)
}
