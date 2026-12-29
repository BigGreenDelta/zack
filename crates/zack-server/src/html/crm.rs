//! The customers on the way: a list of contacts, companies and deals with a search, and the page of
//! a record to call, to mail, to write down what was said and what comes next. What comes next is an
//! ordinary issue. Every read and write is an operation, so rights, the off switch and history are the
//! ones of everywhere else.
use super::{
    home::*,
    phone::{back_in, shell_with, too_long},
    *,
};
use axum::extract::Query;
use chrono::{Days, NaiveDate, NaiveDateTime};
use serde::de::DeserializeOwned;
use serde_json::{Map, json};
use std::collections::HashMap;
use zack_core::{crm::query::Setup, issue_live};
use zack_proto::{
    CompanyDetail, ContactDetail, ContactNote, CrmSetupOutput, Date, Deal, DealListOutput,
    DealStage, List, NoteKind, Pipeline, StageKind, parts::Part,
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
        .route(HOME, routing::get(lists))
        .route("/crm/{kind}/{id}", routing::get(record).post(record_post))
}

/// Whether this team has its customers in Zack.
async fn on(app: &App, caller: &Caller) -> bool {
    let off = api::hidden(app, caller).await;
    off.is_ok_and(|off| !off.contains(&Part::Contacts))
}
/// The one way to the customers, a line of the start page.
pub(super) async fn entry(app: &App, caller: &Caller) -> String {
    if !on(app, caller).await {
        return String::new();
    }
    format!(
        "<div class=\"card you\"><a href=\"{HOME}\">{}</a></div>",
        t!("crm_phone.customers")
    )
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
        _ => ("companies", "r.phone"),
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
        0 => format!("{text}\u{a0}{}", tagless(currency)),
        rest => format!("{text}{point}{:02}\u{a0}{}", rest.abs(), tagless(currency)),
    }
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
    from: String,
}
async fn lists(State(app): AppRef, Query(look): Query<Look>, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(front(HOME).show(&app, &parts, 200, None));
        };
        if !on(&app, &caller).await {
            return Ok(switched_off());
        }
        list_page(&app, &caller, &look).await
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
async fn list_page(app: &App, caller: &Caller, look: &Look) -> Result<Response, ErrorCode> {
    let show = ["companies", "deals"]
        .into_iter()
        .find(|s| *s == look.show)
        .unwrap_or("contacts");
    let q: String = look.q.trim().chars().take(200).collect();
    let (search, rows) = match show {
        "companies" => (
            t!("crm_phone.search_companies"),
            companies(app, caller, &q, &look.from).await?,
        ),
        "deals" => (
            t!("crm_phone.search_deals"),
            deals(app, caller, &q, &look.from).await?,
        ),
        _ => (
            t!("crm_phone.search_contacts"),
            contacts(app, caller, &q, &look.from).await?,
        ),
    };
    let tabs = [
        ("contacts", t!("crm_app.contacts")),
        ("companies", t!("crm_app.companies")),
        ("deals", t!("crm_app.deals")),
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
    let main = format!(
        "<div class=\"lists\">{tabs}</div><form class=\"find\" action=\"{HOME}\" role=\"search\"><input type=\"hidden\" name=\"show\" value=\"{show}\"><input class=\"t\" type=\"search\" name=\"q\" value=\"{}\" placeholder=\"{search}\" aria-label=\"{search}\" enterkeyhint=\"search\"></form><section class=\"card crm\">{rows}</section>",
        tagless(&q),
    );
    let head = format!("<style>{CSS}</style>");
    let title = t!("crm_phone.customers");
    Ok(shell_with(200, title, HOME, 0, &head, &main))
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
fn drawn(rows: impl IntoIterator<Item = String>, q: &str, next: Option<String>) -> String {
    let mut out = Bounded::new(24_000);
    let mut any = false;
    for row in rows {
        any = true;
        if !out.push(&row) {
            break;
        }
    }
    if !any {
        let empty = match q.is_empty() {
            true => t!("crm_app.nothing_yet"),
            false => t!("phone.nothing_found"),
        };
        return format!("<p>{empty}</p>");
    }
    let more = next.map_or(String::new(), |href| {
        format!(
            "<p class=\"more\"><a href=\"{href}\">{}</a></p>",
            t!("home.show_more")
        )
    });
    format!("<ul class=\"cl\">{}</ul>{more}", out.html)
}
fn further(show: &str, q: &str, cursor: Option<&str>) -> Option<String> {
    let cursor = cursor?;
    let mut href = format!("{HOME}?show={show}&amp;from={}", encode(cursor));
    if !q.is_empty() {
        let _ = write!(href, "&amp;q={}", encode(q));
    }
    Some(href)
}
/// The input of a list, with what somebody asked for.
fn asked(q: &str, from: &str) -> Value {
    let mut input = Map::new();
    input.insert("limit".into(), ROWS.into());
    if !q.is_empty() {
        input.insert("text".into(), q.into());
    }
    if !from.is_empty() {
        input.insert("cursor".into(), from.into());
    }
    input.into()
}
async fn contacts(app: &App, caller: &Caller, q: &str, from: &str) -> Result<String, ErrorCode> {
    let found: List<ContactDetail> = call(app, caller, "contact.list", asked(q, from)).await?;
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
    let next = further("contacts", q, found.cursor.as_deref());
    Ok(drawn(rows, q, next))
}
async fn companies(app: &App, caller: &Caller, q: &str, from: &str) -> Result<String, ErrorCode> {
    let found: List<CompanyDetail> = call(app, caller, "company.list", asked(q, from)).await?;
    let rows = found.items.iter().map(|found| {
        let c = &found.company;
        let place = some(c.city.as_deref().or(c.domain.as_deref()), 60);
        let end = ring(c.phone.as_deref(), &c.name);
        row(&path(Of::Company, c.id), &c.name, &place, &end)
    });
    let next = further("companies", q, found.cursor.as_deref());
    Ok(drawn(rows, q, next))
}
/// A deal in a list: what it is worth, where it stands and when it should close.
fn deal_row(
    deal: &Deal,
    stage: Option<&DealStage>,
    company: Option<&str>,
    clock: &Clock,
) -> String {
    let open = stage.is_some_and(|s| s.kind == StageKind::Open);
    let day = deal.close_on.map(|day| {
        let late = open && day < clock.today;
        let class = if late { " class=\"late\"" } else { "" };
        format!("<span{class}>{}</span>", clock.day(day))
    });
    let stage = some(stage.map(|s| &*s.name), 40);
    let detail = dotted([some(company, 60), stage, day.unwrap_or_default()]);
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
async fn deals(app: &App, caller: &Caller, q: &str, from: &str) -> Result<String, ErrorCode> {
    let found: DealListOutput = call(app, caller, "deal.list", asked(q, from)).await?;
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
        deal_row(deal, stage, company.map(|c| c.name.as_str()), &clock)
    });
    let next = further("deals", q, found.cursor.as_deref());
    Ok(drawn(rows, q, next))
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
// A record

/// What a record page is drawn from.
struct Subject {
    of: Of,
    id: Id,
    name: String,
    private: bool,
    /// As the operations answer it.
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
/// The open issues about a record, those due first. No operation lists them by record.
async fn coming(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    of: Of,
    id: Id,
) -> Result<Vec<sqlx::postgres::PgRow>, ErrorCode> {
    sqlx::query(&format!(
        "SELECT i.id,i.title,i.due_on,i.due_time FROM issues i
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

/// What the form of a record page sends.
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
    kind: String,
    outcome: String,
    text: String,
    then: String,
    due: String,
    day: String,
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
        if !on(&app, &caller).await {
            return Ok(switched_off());
        }
        let subject = subject(&app, &caller, of, id).await?;
        let view = View {
            before: seen.before,
            saved: seen.ok == "saved",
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
    /// What is in the address: older entries, and whether something was just saved.
    before: String,
    saved: bool,
    /// What somebody typed, for a form that comes back.
    typed: Option<&'a Typed>,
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
fn log_form(open: &str, rings: bool, typed: Option<&Typed>) -> String {
    let kind = match held(typed, |t| &t.kind) {
        kind @ ("note" | "call") => kind,
        _ if rings => "call",
        _ => "note",
    };
    let kinds: String = [("call", t!("crm_app.call")), ("note", t!("contacts.note"))]
        .iter()
        .map(|(v, label)| radio("kind", v, label, *v == kind))
        .collect();
    let outcome = held(typed, |t| &t.outcome);
    let outcomes: String = [
        ("connected", t!("crm_app.outcome_connected")),
        ("no_answer", t!("crm_app.outcome_no_answer")),
    ]
    .iter()
    .map(|(v, label)| radio("outcome", v, label, *v == outcome))
    .collect();
    let due = held(typed, |t| &t.due);
    let days: String = [
        ("0", t!("contacts.today")),
        ("1", t!("lists.tomorrow")),
        ("7", t!("crm_phone.in_a_week")),
    ]
    .iter()
    .map(|(v, label)| radio("due", v, label, *v == due))
    .collect();
    format!(
        "{open}<div class=\"seg two\" role=\"radiogroup\">{kinds}</div><div class=\"chips outcome\" role=\"radiogroup\" aria-label=\"{w1}\">{outcomes}</div><label class=\"f\">{w2}<textarea class=\"t\" name=\"text\" rows=\"3\">\n{}</textarea></label><label class=\"f\">{w3}<input class=\"t\" name=\"then\" value=\"{}\" placeholder=\"{w4}\"></label><div class=\"chips\">{days}</div><label class=\"f\">{w5}<input class=\"t\" type=\"date\" name=\"day\" value=\"{}\"></label><button class=\"p\" name=\"action\" value=\"log\">{w6}</button></form>",
        tagless(held(typed, |t| &t.text)),
        tagless(held(typed, |t| &t.then)),
        tagless(held(typed, |t| &t.day)),
        w1 = t!("crm_app.field_outcome"),
        w2 = t!("contacts.what_was_said"),
        w3 = t!("crm_rules.next_step"),
        w4 = t!("crm_phone.next_hint"),
        w5 = t!("crm_phone.day"),
        w6 = t!("phone.save"),
    )
}
fn kind_key(kind: NoteKind) -> zack_i18n::Key {
    macro_rules! key {
        ($name:literal) => {
            const { zack_i18n::Key::named(zack_i18n::KEYS, $name) }
        };
    }
    match kind {
        NoteKind::Note => key!("contacts.note"),
        NoteKind::Call => key!("crm_app.call"),
        NoteKind::Email => key!("crm_app.mail"),
        NoteKind::Meeting => key!("crm_app.meeting"),
    }
}
fn kind_word(kind: NoteKind) -> &'static str {
    zack_i18n::I18N.text_in(zack_i18n::now(), kind_key(kind))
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
        // Whoever wrote it may read another language than whoever looks.
        let word = |locale| zack_i18n::I18N.text_in(locale, kind_key(note.kind));
        let title = title.filter(|t| (0..2).all(|locale| *t != word(locale)));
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

async fn record_page(
    app: &App,
    caller: &Caller,
    subject: &Subject,
    view: View<'_>,
) -> Result<Response, ErrorCode> {
    let p = caller.principal;
    let (of, id) = (subject.of, subject.id);
    let here = path(of, id);
    let mut ask = Map::new();
    ask.insert(of.name().into(), json!(id));
    ask.insert("limit".into(), PAST.into());
    if !view.before.is_empty() {
        ask.insert("cursor".into(), view.before.clone().into());
    }
    let notes: List<ContactNote> = call(app, caller, "note.list", ask.into()).await?;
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
    let setup: Option<CrmSetupOutput> = match of {
        Of::Deal => Some(call(app, caller, "crm.setup", json!({"of":"deal"})).await?),
        _ => None,
    };
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let viewer = Viewer::load(&mut tx, p).await?;
    let clock = Clock::load(&mut tx, &viewer).await?;
    let people = members(&mut tx, p.workspace).await?;
    let next = coming(&mut tx, &viewer, of, id).await?;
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
    let mut worth = String::new();
    if let Some(deal) = &subject.deal {
        let stage = setup
            .as_ref()
            .and_then(|s| stage_of(&s.pipelines, deal.stage));
        if let Some(cents) = deal.cents {
            worth = format!("<p class=\"big\">{}</p>", money(cents, &deal.currency));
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
        let stands = dotted([some(stage.map(|s| &*s.name), 60), day.unwrap_or_default()]);
        let _ = write!(worth, "<p class=\"under\">{stands}</p>");
    }
    let head = format!(
        "<article class=\"card crm\"><h1>{}</h1>{under}{worth}<div class=\"reach\">{reach}</div></article>",
        cut(&subject.name, 180),
    );

    // The people of a company or a deal, each ready to ring.
    let mut rings = !subject.phones.is_empty();
    let mut rows = String::new();
    for d in staff.iter().flat_map(|s| &s.items) {
        let c = &d.contact;
        let phone = c.phone.as_deref().or(c.mobile.as_deref());
        rings |= phone.and_then(dial).is_some();
        rows += &row(
            &path(Of::Contact, c.id),
            &c.name,
            &some(c.role.as_deref(), 60),
            &ring(phone, &c.name),
        );
    }
    for c in subject.contacts.iter().take(10) {
        if let Some(peek) = others.get(c) {
            rings |= peek.phone.as_deref().and_then(dial).is_some();
            rows += &row(
                &path(Of::Contact, *c),
                &peek.name,
                "",
                &ring(peek.phone.as_deref(), &peek.name),
            );
        }
    }
    if !rows.is_empty() {
        rows = format!(
            "<article class=\"card crm\"><h2>{}</h2><ul class=\"cl\">{rows}</ul></article>",
            t!("crm_app.contacts")
        );
    }
    // Where the record has no number of its own, its people come first.
    let (first, last) = match subject.phones.is_empty() {
        true => (rows, String::new()),
        false => (String::new(), rows),
    };
    let log = format!(
        "<article class=\"card crm log\">{}</article>",
        log_form(&opening(app, caller, &here), rings, view.typed)
    );
    let mut todo = String::new();
    if !next.is_empty() {
        let mut list = Bounded::new(4_000);
        for issue in &next {
            let task: Id = issue.get("id");
            let title: String = issue.get("title");
            let day: Option<Date> = issue.get("due_on");
            let time: Option<String> = issue.get("due_time");
            let when = due(&clock, day, time.as_deref());
            list.push(&row(&format!("/issues/{task}"), &title, &when, ""));
        }
        todo = format!(
            "<article class=\"card crm\"><h2>{}</h2><ul class=\"cl\">{}</ul></article>",
            t!("crm_phone.coming"),
            list.html
        );
    }
    let history = format!(
        "<article class=\"card crm\" id=\"history\"><h2>{}</h2>{}</article>",
        t!("crm_app.history"),
        past(&notes, &at, &clock, &people, &here)
    );
    let back = format!(
        "<div class=\"bar\"><p><a href=\"{HOME}?show={}\">‹ {}</a></p></div>",
        of.many(),
        of.title()
    );
    let saved = match view.saved {
        true => format!(
            "<div class=\"note ok\" role=\"status\">{}</div>",
            t!("crm_phone.saved")
        ),
        false => String::new(),
    };
    let main = format!(
        "{back}{}{saved}{head}{first}{log}{todo}{history}{last}",
        note(view.message.as_deref()),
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
        "call" => "call",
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
        let ahead = ["0", "1", "7"].into_iter().find(|d| *d == form.due);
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
                _ => NoteKind::Note,
            })
            .into();
        }
        if !outcome.is_empty() {
            note["outcome"] = outcome.into();
        }
        if kind == "call" {
            note["direction"] = "out".into();
        }
        note
    });
    let task = match planned {
        false => None,
        true => {
            let person = match subject.of {
                Of::Deal if kind == "call" && title.is_empty() => {
                    let mut tx = app.scoped(p.workspace, p.actor).await?;
                    let viewer = Viewer::load(&mut tx, p).await?;
                    let found = peek(&mut tx, &viewer, Of::Contact, &subject.contacts).await?;
                    let mut ids = subject.contacts.iter();
                    ids.find_map(|c| found.get(c).map(|c| c.name.clone()))
                }
                _ => None,
            };
            let title = match title.is_empty() {
                false => title,
                true => match kind {
                    "call" => t!(
                        "crm_phone.call_name",
                        name = person.as_ref().unwrap_or(&subject.name)
                    ),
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

async fn record_post(
    State(app): AppRef,
    Path((kind, id)): Path<(String, String)>,
    request: Request,
) -> Response {
    let run = async {
        let (of, id) = named(&kind, &id)?;
        let here = path(of, id);
        let (mut parts, form) = submitted_as::<Typed>(&app, request).await?;
        let again = async |caller: &Caller, status: u16, message: String| {
            let subject = subject(&app, caller, of, id).await?;
            let view = View {
                status: Some(status),
                message: (!message.is_empty()).then_some(message),
                typed: Some(&form),
                ..View::default()
            };
            record_page(&app, caller, &subject, view).await
        };
        let Some(caller) = person(&app, &parts).await? else {
            let door = SignIn {
                kept: form.kept(),
                ..front(&here)
            };
            let draw =
                async |caller: &Caller, message: &str| again(caller, 200, message.to_owned()).await;
            return back_in(&app, &mut parts, &form.login(), door, draw).await;
        };
        if !on(&app, &caller).await {
            return Ok(switched_off());
        }
        // The record first: what is hidden from somebody stays the same answer for every press.
        let subject = subject(&app, &caller, of, id).await?;
        if !csrf_valid(&app, &holder(&caller), &here, &form.csrf) {
            let message = t!("phone.this_page_was_open_too").to_owned();
            return again(&caller, 403, message).await;
        }
        if form.action != "log" {
            return Err(ErrorCode::InvalidInput);
        }
        let plan = match plan(&app, &caller, &subject, &form).await? {
            Ok(plan) => plan,
            Err((status, message)) => return again(&caller, status, message).await,
        };
        let noted = plan.note.is_some();
        if let Some(note) = plan.note {
            match save(&app, &caller, &form, "note", "note.save", note).await {
                Ok(reply) if reply.staged() => {
                    let message = t!("phone.you_may_not_do_this").to_owned();
                    return again(&caller, 403, message).await;
                }
                Ok(_) => {}
                Err(ErrorCode::NotFound) => return Err(ErrorCode::NotFound),
                Err(code) => {
                    return again(&caller, code.http_status(), refused(code).into()).await;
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
            return again(&caller, code.http_status(), message).await;
        }
        Ok(redirect(&format!("{here}?ok=saved")))
    };
    run.await.unwrap_or_else(unread)
}
