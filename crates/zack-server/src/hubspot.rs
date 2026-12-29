//! Brings customers over from HubSpot, and does the work of every import.
//!
//! An import is a run in the database (`zack_core::crm::import`). This worker does one step of each
//! run after the other, and what a step brings is kept together with where it stood, so a run goes on
//! after a restart. For HubSpot it reads the account page by page with a key from the vault. The key
//! is opened for one request at a time, as for `key.call`, and is in no log and no answer.
mod plain;

use crate::{App, outside};
use plain::plain;
use reqwest::{Method, StatusCode, Url, header};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
    time::Duration,
};
use tokio::{sync::watch, time::Instant};
use zack_core::crm::import::{self, Batch, Known, Next, Outside, Reading};
use zack_proto::{
    crm_columns::{self, Goes},
    scrub::Scrubber,
    *,
};
use zack_vault::calls::{Refusal, Wanted, answered, begin};

const HOST: &str = "api.hubapi.com";
const VERSION: &str = "2026-09";
/// Eight requests in a second. Every plan allows ten.
const GAP: Duration = Duration::from_millis(125);
/// How often it looks for something to do.
const LOOK: Duration = Duration::from_secs(2);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
const LARGEST: usize = 64 * 1024 * 1024;
/// So many pages of a hundred go into one step, or so much text.
const PAGES: usize = 10;
const TEXT: usize = 8 * 1024 * 1024;
/// An address longer than this does not get through everywhere.
const LONG: usize = 5000;
/// Which company another one belongs to. Zack has no place for it.
const PARENT: &str = "hs_parent_company_id";
/// Fields that HubSpot brings along and people fill in, without a place here.
const BY_HAND: [&str; 7] = [
    "lifecyclestage",
    "hs_lead_status",
    "dealtype",
    "hs_priority",
    "industry",
    "numberofemployees",
    "linkedin_company_page",
];

pub(crate) async fn run(app: Arc<App>, mut stop: watch::Receiver<bool>) {
    let http = outside::builder(app.config.outside.as_ref())
        .timeout(Duration::from_secs(60))
        .build()
        .expect("HTTP client");
    let mut later: HashMap<Id, (Instant, u32)> = HashMap::new();
    // When HubSpot was asked last, whichever step or run did it.
    let mut asked: Option<Instant> = None;
    let mut tidied: Option<Instant> = None;
    let mut busy = false;
    loop {
        let wait = if busy { Duration::ZERO } else { LOOK };
        tokio::select! {
            _ = stop.changed() => return,
            () = tokio::time::sleep(wait) => {}
        }
        busy = false;
        let Ok(Some(workspace)) = app.home().await else {
            continue;
        };
        if tidied.is_none_or(|at| at.elapsed() > DAY) {
            tidied = Some(Instant::now());
            if let Err(code) = import::tidy(&app.core, workspace).await {
                tracing::warn!(?code, "old imports were not cleared");
            }
        }
        let runs = match import::running(&app.core, workspace).await {
            Ok(runs) => runs,
            Err(code) => {
                tracing::warn!(?code, "nobody looked for imports");
                continue;
            }
        };
        later.retain(|id, _| runs.contains(id));
        for id in runs {
            if later.get(&id).is_some_and(|(at, _)| *at > Instant::now()) {
                continue;
            }
            let done = tokio::select! {
                _ = stop.changed() => return,
                done = step(&app, &http, &mut asked, workspace, id) => done,
            };
            match done {
                Ok(more) => {
                    busy |= more;
                    later.remove(&id);
                }
                Err(Trouble::Wait(wait)) => drop(later.insert(id, (Instant::now() + wait, 0))),
                Err(Trouble::Code(code)) => {
                    let tries = later.get(&id).map_or(0, |(_, tries)| *tries) + 1;
                    tracing::warn!(?code, %id, tries, "a step of an import failed");
                    if tries > 5 {
                        later.remove(&id);
                        if let Err(code) = import::broke(&app.core, workspace, id).await {
                            tracing::warn!(?code, %id, "an import does not stop");
                        }
                        continue;
                    }
                    let wait = Duration::from_secs(1 << tries);
                    later.insert(id, (Instant::now() + wait, tries));
                }
            }
        }
    }
}

enum Trouble {
    /// It said why, and goes on by itself or when a person says so.
    Wait(Duration),
    Code(ErrorCode),
}
impl From<ErrorCode> for Trouble {
    fn from(code: ErrorCode) -> Self {
        Self::Code(code)
    }
}

/// True if there is more to do right away.
async fn step(
    app: &Arc<App>,
    http: &reqwest::Client,
    asked: &mut Option<Instant>,
    workspace: Id,
    id: Id,
) -> Result<bool, Trouble> {
    match import::advance(&app.core, workspace, id).await? {
        Next::More => return Ok(true),
        Next::Rest => return Ok(false),
        Next::Read => {}
    }
    let Some(reading) = import::reading(&app.core, workspace, id).await? else {
        return Ok(true);
    };
    let from = reading.place.clone();
    let place = if from.is_null() {
        Place::default()
    } else {
        serde_json::from_value(from.clone()).unwrap_or_default()
    };
    let mut reader = Reader {
        app,
        http,
        reading,
        place,
        asked,
        out: Batch::default(),
    };
    match reader.read().await {
        Ok(()) => {
            let mut batch = reader.out;
            batch.from = from;
            batch.place =
                serde_json::to_value(&reader.place).map_err(|_| ErrorCode::Unavailable)?;
            import::take(&app.core, workspace, id, batch).await?;
            Ok(true)
        }
        Err(Stop::Code(code)) => Err(code.into()),
        Err(Stop::Denied) => Err(ErrorCode::Forbidden.into()),
        Err(Stop::Halt { why, again }) => {
            import::halt(&app.core, workspace, id, why, None, again.is_some()).await?;
            Err(Trouble::Wait(again.unwrap_or(LOOK)))
        }
    }
}

/// The kinds of records there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Companies,
    Contacts,
    Deals,
    Notes,
    Calls,
    Meetings,
    Tasks,
    Emails,
}
impl Kind {
    fn path(self) -> &'static str {
        match self {
            Self::Companies => "companies",
            Self::Contacts => "contacts",
            Self::Deals => "deals",
            Self::Notes => "notes",
            Self::Calls => "calls",
            Self::Meetings => "meetings",
            Self::Tasks => "tasks",
            Self::Emails => "emails",
        }
    }
    fn of(self) -> ImportKind {
        match self {
            Self::Companies => ImportKind::Company,
            Self::Contacts => ImportKind::Contact,
            Self::Deals => ImportKind::Deal,
            Self::Tasks => ImportKind::Task,
            _ => ImportKind::Note,
        }
    }
    /// The right that opens it.
    fn right(self) -> &'static str {
        match self {
            Self::Companies => "crm.objects.companies.read",
            Self::Deals => "crm.objects.deals.read",
            Self::Emails => "sales-email-read",
            _ => "crm.objects.contacts.read",
        }
    }
    /// What it can point at.
    fn links(self) -> &'static [Self] {
        match self {
            Self::Companies => &[],
            Self::Contacts => &[Self::Companies],
            Self::Deals => &[Self::Companies, Self::Contacts],
            _ => &[Self::Contacts, Self::Companies, Self::Deals],
        }
    }
    /// The properties of what was said and what is to do. The others say theirs by themselves.
    fn reads(self) -> &'static [&'static str] {
        match self {
            Self::Notes => &["hs_note_body", "hs_attachment_ids"],
            Self::Calls => &[
                "hs_call_title",
                "hs_call_body",
                "hs_call_direction",
                "hs_call_duration",
                "hs_call_disposition",
                "hs_attachment_ids",
            ],
            Self::Meetings => &[
                "hs_meeting_title",
                "hs_meeting_body",
                "hs_internal_meeting_notes",
                "hs_meeting_start_time",
                "hs_meeting_end_time",
                "hs_meeting_location",
                "hs_meeting_outcome",
                "hs_attachment_ids",
            ],
            Self::Emails => &[
                "hs_email_subject",
                "hs_email_text",
                "hs_email_html",
                "hs_email_direction",
                "hs_email_from_email",
                "hs_email_to_email",
                "hs_attachment_ids",
            ],
            Self::Tasks => &[
                "hs_task_subject",
                "hs_task_body",
                "hs_task_status",
                "hs_task_priority",
                "hs_task_type",
                "hs_createdate",
                "hs_attachment_ids",
            ],
            _ => &[],
        }
    }
}
#[derive(Clone, Copy)]
enum Step {
    Account,
    /// Whoever left, too.
    People(bool),
    Fields(Kind),
    Pipelines,
    Records(Kind),
}
fn steps(mails: bool) -> Vec<Step> {
    use self::Kind::*;
    let mut all = vec![Step::Account, Step::People(false), Step::People(true)];
    all.extend([Companies, Contacts, Deals].map(Step::Fields));
    all.push(Step::Pipelines);
    all.extend([Companies, Contacts, Deals, Tasks, Notes, Meetings, Calls].map(Step::Records));
    if mails {
        all.push(Step::Records(Emails));
    }
    all
}

/// Where the reader stands.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Place {
    step: usize,
    after: Option<String>,
    /// The properties to ask for, by the kind of record.
    asks: BTreeMap<String, Vec<String>>,
    /// Rights that the key does not have, and links that it does not open, like `deals to contacts`.
    closed: Vec<String>,
    files: u32,
    /// Some company belongs to another one.
    parents: bool,
}
enum Stop {
    /// The key has no right for this.
    Denied,
    Halt {
        why: ImportWhy,
        again: Option<Duration>,
    },
    Code(ErrorCode),
}
impl From<ErrorCode> for Stop {
    fn from(code: ErrorCode) -> Self {
        Self::Code(code)
    }
}
struct Reader<'a> {
    app: &'a Arc<App>,
    http: &'a reqwest::Client,
    reading: Reading,
    place: Place,
    asked: &'a mut Option<Instant>,
    out: Batch,
}

fn text<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    value
        .get(name)?
        .as_str()
        .map(str::trim)
        .filter(|t| !t.is_empty())
}
/// An id is a number here and a text there.
fn number(value: &Value) -> Option<String> {
    match value {
        Value::String(id) => Some(id.clone()),
        Value::Number(id) => Some(id.to_string()),
        _ => None,
    }
}
fn list<'a>(value: &'a Value, name: &str) -> impl Iterator<Item = &'a Value> {
    value
        .get(name)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}
fn next(value: &Value) -> Option<String> {
    number(value.get("paging")?.get("next")?.get("after")?)
}

impl Reader<'_> {
    /// One step of the reader. What it found is in `out`.
    async fn read(&mut self) -> Result<(), Stop> {
        let steps = steps(self.reading.mails);
        let Some(step) = steps.get(self.place.step) else {
            self.out.last = true;
            return Ok(());
        };
        let done = match *step {
            Step::Account => self.account().await?,
            Step::People(left) => self.people(left).await?,
            Step::Fields(kind) => self.fields(kind).await?,
            Step::Pipelines => self.pipelines().await?,
            Step::Records(kind) => self.records(kind).await?,
        };
        if done {
            (self.place.step, self.place.after) = (self.place.step + 1, None);
        }
        if self.place.step == steps.len() {
            self.out.last = true;
            if self.place.files > 0 {
                let files = Some(self.place.files.to_string());
                self.out
                    .problems
                    .push((ImportKind::Note, ImportWhy::Files, files));
            }
            if self.place.parents {
                let parents = (ImportKind::Company, ImportWhy::Parents, None);
                self.out.problems.push(parents);
            }
        }
        Ok(())
    }
    /// Says once which right is missing.
    fn closed(&mut self, kind: Kind, right: &str) {
        if !self.place.closed.iter().any(|c| c == right) {
            self.out
                .problems
                .push((kind.of(), ImportWhy::NoRight, Some(right.to_owned())));
            self.place.closed.push(right.to_owned());
        }
    }
    fn is_closed(&self, kind: Kind) -> bool {
        self.place.closed.iter().any(|c| c == kind.right())
    }

    async fn account(&mut self) -> Result<bool, Stop> {
        match self
            .ask(
                Method::GET,
                &format!("/account-info/{VERSION}/details"),
                &[],
                None,
            )
            .await
        {
            Ok(answer) => self.out.account = answer.get("portalId").and_then(number),
            // The records come without it as well.
            Err(Stop::Denied) => {}
            Err(stop) => return Err(stop),
        }
        Ok(true)
    }

    async fn people(&mut self, left: bool) -> Result<bool, Stop> {
        let mut query = vec![("limit", "100".to_owned()), ("archived", left.to_string())];
        query.extend(self.place.after.clone().map(|after| ("after", after)));
        let answer = match self
            .ask(Method::GET, &format!("/crm/owners/{VERSION}"), &query, None)
            .await
        {
            Ok(answer) => answer,
            Err(Stop::Denied) => {
                self.closed(Kind::Contacts, "crm.objects.owners.read");
                return Ok(true);
            }
            Err(stop) => return Err(stop),
        };
        for owner in list(&answer, "results") {
            let Some(id) = owner.get("id").and_then(number) else {
                continue;
            };
            let mail = text(owner, "email");
            let both: Vec<&str> = ["firstName", "lastName"]
                .iter()
                .filter_map(|n| text(owner, n))
                .collect();
            let name = Some(both.join(" ")).filter(|n| !n.is_empty());
            let name = name
                .or(mail.map(str::to_owned))
                .unwrap_or_else(|| id.clone());
            self.out.people.push((id, name, mail.map(str::to_owned)));
        }
        self.place.after = next(&answer);
        Ok(self.place.after.is_none())
    }

    /// What Zack knows, what the team made for itself, and the few of HubSpot's own that a person fills
    /// in. Everything else HubSpot counts by itself.
    async fn fields(&mut self, kind: Kind) -> Result<bool, Stop> {
        let of = kind.of();
        let known = crm_columns::KNOWN
            .iter()
            .filter(|k| k.of == of && k.field != "id");
        let known: Vec<_> = known
            .filter(|k| !k.inside.is_empty() && !k.inside.starts_with("associa"))
            .collect();
        let answer = match self
            .ask(
                Method::GET,
                &format!("/crm/properties/{VERSION}/{}", kind.path()),
                &[],
                None,
            )
            .await
        {
            Ok(answer) => answer,
            Err(Stop::Denied) => {
                self.closed(kind, kind.right());
                Value::Null
            }
            Err(stop) => return Err(stop),
        };
        let mut asks = vec![];
        for property in list(&answer, "results") {
            let Some(inside) = text(property, "name") else {
                continue;
            };
            let name = text(property, "label").unwrap_or(inside).to_owned();
            let is = |flag: &str| property.get(flag).and_then(Value::as_bool) == Some(true);
            let options = || {
                let all = list(property, "options");
                all.filter_map(|o| {
                    Some((
                        o.get("value").and_then(number)?,
                        text(o, "label")?.to_owned(),
                    ))
                })
            };
            let mut column = Known {
                of,
                column: inside.to_owned(),
                field: "-".into(),
                name,
                r#type: None,
                options: vec![],
            };
            if let Some(k) = known.iter().find(|k| k.inside == inside) {
                column.field = k.field.to_owned();
                if k.field == "fields.annual_revenue" {
                    column.r#type = Some(FieldType::Money);
                }
            } else {
                let calculated = is("calculated") || text(property, "calculationFormula").is_some();
                let theirs = is("hubspotDefined") && !BY_HAND.contains(&inside);
                if theirs || is("hidden") || is("archived") || calculated {
                    continue;
                }
                let Some(key) = crm_columns::key(inside) else {
                    continue;
                };
                // Whoever wants one that has no place here names a field for it.
                column.field = match crm_columns::goes(of, inside) {
                    Goes::Nowhere if is("hubspotDefined") => "-".into(),
                    _ => format!("fields.{key}"),
                };
                column.r#type = match (
                    text(property, "type").unwrap_or_default(),
                    text(property, "fieldType").unwrap_or_default(),
                ) {
                    // Who that is and what is in a file nobody here can say.
                    _ if text(property, "referencedObjectType").is_some() => None,
                    (_, "file") => None,
                    ("bool", _) | (_, "booleancheckbox") => Some(FieldType::Yesno),
                    ("enumeration", "checkbox") => Some(FieldType::Choices),
                    ("enumeration", _) => Some(FieldType::Choice),
                    ("number", _) if is("showCurrencySymbol") => Some(FieldType::Money),
                    ("number", _) => Some(FieldType::Number),
                    ("date", _) => Some(FieldType::Date),
                    ("datetime", _) => Some(FieldType::Moment),
                    (_, "phonenumber") | ("phone_number", _) => Some(FieldType::Phone),
                    (_, "textarea" | "html") => Some(FieldType::Long),
                    _ => Some(FieldType::Text),
                };
                if column.r#type.is_none() {
                    column.field = "-".into();
                }
                let options = options().filter_map(|(key, name)| {
                    Some(FieldOption {
                        key: Short::new(&key)?,
                        name: Short::new(&name)?,
                    })
                });
                column.options = options.collect();
            }
            asks.push(inside.to_owned());
            self.out.columns.push(column);
        }
        self.place.asks.insert(kind.path().to_owned(), asks);
        Ok(true)
    }

    async fn pipelines(&mut self) -> Result<bool, Stop> {
        let answer = match self
            .ask(
                Method::GET,
                &format!("/crm/pipelines/{VERSION}/deals"),
                &[],
                None,
            )
            .await
        {
            Ok(answer) => answer,
            Err(Stop::Denied) => {
                self.closed(Kind::Deals, Kind::Deals.right());
                return Ok(true);
            }
            Err(stop) => return Err(stop),
        };
        let order = |v: &&Value| {
            v.get("displayOrder")
                .and_then(Value::as_i64)
                .unwrap_or(i64::MAX)
        };
        let mut all: Vec<&Value> = list(&answer, "results").collect();
        all.sort_by_key(order);
        for pipeline in all {
            let Some(id) = pipeline.get("id").and_then(number) else {
                continue;
            };
            let mut stages: Vec<&Value> = list(pipeline, "stages").collect();
            stages.sort_by_key(order);
            let stages = stages.into_iter().filter_map(|stage| {
                let meta = stage.get("metadata").unwrap_or(&Value::Null);
                let likely: f64 = text(meta, "probability").and_then(|p| p.parse().ok()).unwrap_or(0.5);
                // Older accounts do not say that a stage is closed, only that nothing or all is won.
                let closed = text(meta, "isClosed").map_or(likely <= 0.0 || likely >= 1.0, |c| c == "true");
                let kind = match closed {
                    true if likely >= 0.5 => StageKind::Won,
                    true => StageKind::Lost,
                    false => StageKind::Open,
                };
                Some(json!({"outside": stage.get("id").and_then(number)?, "name": text(stage, "label")?, "kind": kind}))
            });
            let stages: Vec<Value> = stages.collect();
            let data = Map::from_iter([
                ("name".to_owned(), json!(text(pipeline, "label"))),
                ("stages".to_owned(), stages.into()),
            ]);
            self.out.rows.push(Outside {
                of: ImportKind::Pipeline,
                id,
                data,
            });
        }
        Ok(true)
    }

    /// Some pages of records with what they point at.
    async fn records(&mut self, kind: Kind) -> Result<bool, Stop> {
        if self.is_closed(kind) {
            return Ok(true);
        }
        let mut found: Vec<(String, Map<String, Value>)> = vec![];
        let mut size = 0;
        for _ in 0..PAGES {
            let page = match self.page(kind).await {
                Ok(page) => page,
                Err(Stop::Denied) => {
                    self.closed(kind, kind.right());
                    return Ok(true);
                }
                Err(stop) => return Err(stop),
            };
            for record in list(&page.0, "results") {
                let (Some(id), Some(said)) =
                    (record.get("id").and_then(number), record.get("properties"))
                else {
                    continue;
                };
                let data = self.record(kind, said);
                size += data
                    .values()
                    .filter_map(Value::as_str)
                    .map(str::len)
                    .sum::<usize>();
                found.push((id, data));
            }
            self.place.after = page.1;
            if self.place.after.is_none() || size > TEXT {
                break;
            }
        }
        for to in kind.links() {
            if self.is_closed(*to) {
                continue;
            }
            let ids: Vec<&str> = found.iter().map(|(id, _)| &**id).collect();
            let mut links = self.linked(kind, *to, &ids).await?;
            for (id, data) in &mut found {
                if let Some(all) = links.remove(id) {
                    data.insert(format!("={}", to.path()), all.join(";").into());
                }
            }
        }
        let of = kind.of();
        for (id, data) in found {
            // Each kind of what was said there counts for itself.
            let id = match kind {
                Kind::Calls => format!("call:{id}"),
                Kind::Meetings => format!("meeting:{id}"),
                Kind::Emails => format!("email:{id}"),
                _ => id,
            };
            self.out.rows.push(Outside { of, id, data });
        }
        Ok(self.place.after.is_none())
    }
    /// A hundred records, and where the next ones begin.
    async fn page(&mut self, kind: Kind) -> Result<(Value, Option<String>), Stop> {
        let mut asks = self
            .place
            .asks
            .get(kind.path())
            .cloned()
            .unwrap_or_default();
        asks.extend(kind.reads().iter().map(|p| (*p).to_owned()));
        if kind == Kind::Companies {
            asks.push(PARENT.to_owned());
        }
        if !kind.reads().is_empty() {
            asks.extend(["hs_timestamp".to_owned(), "hubspot_owner_id".to_owned()]);
        }
        let names = asks.join(",");
        let path = format!("/crm/objects/{VERSION}/{}", kind.path());
        let mut query = vec![("limit", "100".to_owned())];
        query.extend(self.place.after.clone().map(|after| ("after", after)));
        let short = names.len() <= LONG;
        if short {
            query.push(("properties", names));
        }
        let answer = self.ask(Method::GET, &path, &query, None).await?;
        let after = next(&answer);
        if short {
            return Ok((answer, after));
        }
        // So many names go into the body of a second request.
        let ids: Vec<Value> = list(&answer, "results")
            .filter_map(|r| Some(json!({"id": number(r.get("id")?)?})))
            .collect();
        if ids.is_empty() {
            return Ok((answer, after));
        }
        let body = json!({"properties": asks, "inputs": ids});
        Ok((
            self.ask(Method::POST, &format!("{path}/batch/read"), &[], Some(body))
                .await?,
            after,
        ))
    }
    /// What each of these points at, the main one first.
    async fn linked(
        &mut self,
        from: Kind,
        to: Kind,
        ids: &[&str],
    ) -> Result<HashMap<String, Vec<String>>, Stop> {
        let path = format!(
            "/crm/associations/{VERSION}/{}/{}/batch/read",
            from.path(),
            to.path()
        );
        let mut out: HashMap<String, Vec<String>> = HashMap::new();
        for ids in ids.chunks(1000) {
            let mut asks: Vec<Value> = ids.iter().map(|id| json!({"id": id})).collect();
            while !asks.is_empty() {
                let answer = match self
                    .ask(Method::POST, &path, &[], Some(json!({"inputs": asks})))
                    .await
                {
                    Ok(answer) => answer,
                    Err(Stop::Denied) => {
                        // Both come over, and nothing of what belongs to what. Somebody has to know.
                        let once = format!("{} to {}", from.path(), to.path());
                        if !self.place.closed.contains(&once) {
                            let right = Some(to.right().to_owned());
                            let told = (from.of(), ImportWhy::NoLinks, right);
                            self.out.problems.push(told);
                            self.place.closed.push(once);
                        }
                        return Ok(out);
                    }
                    Err(stop) => return Err(stop),
                };
                asks.clear();
                for one in list(&answer, "results") {
                    let Some(id) = one.get("from").and_then(|f| f.get("id")).and_then(number)
                    else {
                        continue;
                    };
                    let all = out.entry(id.clone()).or_default();
                    for link in list(one, "to") {
                        let Some(there) = link.get("toObjectId").and_then(number) else {
                            continue;
                        };
                        let main = list(link, "associationTypes")
                            .any(|t| text(t, "label") == Some("Primary"));
                        match all.contains(&there) {
                            true => {}
                            false if main => all.insert(0, there),
                            false => all.push(there),
                        }
                    }
                    // Whoever has very many gets the rest with a request of their own.
                    if let Some(after) = next(one) {
                        asks.push(json!({"id": id, "after": after}));
                    }
                }
            }
        }
        Ok(out)
    }

    /// The properties of a record as the import takes them.
    fn record(&mut self, kind: Kind, said: &Value) -> Map<String, Value> {
        let mut data = Map::new();
        if kind.reads().is_empty() {
            self.place.parents |= kind == Kind::Companies && text(said, PARENT).is_some();
            for (name, value) in said.as_object().into_iter().flatten() {
                if let Some(value) = value.as_str().map(str::trim).filter(|v| !v.is_empty()) {
                    data.insert(name.clone(), value.into());
                }
            }
            // The answer names a few that nobody asked for.
            let asks = self.place.asks.get(kind.path());
            data.retain(|name, _| asks.is_some_and(|a| a.contains(name)));
            return data;
        }
        let mut put = |field: &str, value: Option<String>| {
            if let Some(value) = value.filter(|v| !v.trim().is_empty()) {
                data.insert(format!("={field}"), value.into());
            }
        };
        let raw = |name: &str| text(said, name).map(str::to_owned);
        let clean = |name: &str| text(said, name).map(plain).filter(|t| !t.is_empty());
        let files = text(said, "hs_attachment_ids").map_or(0, |ids| {
            ids.split(';').filter(|i| !i.trim().is_empty()).count()
        });
        self.place.files += u32::try_from(files).unwrap_or(0);
        if kind == Kind::Tasks {
            put("due", raw("hs_timestamp"));
            put("owner", raw("hubspot_owner_id"));
            put("title", raw("hs_task_subject"));
            put("text", clean("hs_task_body"));
            put("status", raw("hs_task_status"));
            put("priority", raw("hs_task_priority"));
            put("task", raw("hs_task_type"));
            put("created", raw("hs_createdate"));
            return data;
        }
        put("author", raw("hubspot_owner_id"));
        match kind {
            Kind::Calls => {
                put("kind", Some("call".into()));
                put("at", raw("hs_timestamp"));
                put("title", raw("hs_call_title"));
                put("text", clean("hs_call_body"));
                put("direction", raw("hs_call_direction"));
                put("milliseconds", raw("hs_call_duration"));
                put("outcome", text(said, "hs_call_disposition").map(outcome));
            }
            Kind::Meetings => {
                let (begin, end) = (raw("hs_meeting_start_time"), raw("hs_meeting_end_time"));
                let at =
                    |t: &Option<String>| chrono::DateTime::parse_from_rfc3339(t.as_deref()?).ok();
                let long = at(&begin)
                    .zip(at(&end))
                    .map(|(a, b)| (b - a).num_minutes())
                    .filter(|m| *m > 0);
                put("kind", Some("meeting".into()));
                put("at", begin.or_else(|| raw("hs_timestamp")));
                put("title", raw("hs_meeting_title"));
                let parts = [
                    raw("hs_meeting_location"),
                    clean("hs_meeting_body"),
                    clean("hs_internal_meeting_notes"),
                ];
                put(
                    "text",
                    Some(parts.into_iter().flatten().collect::<Vec<_>>().join("\n\n")),
                );
                put(
                    "outcome",
                    raw("hs_meeting_outcome").map(|o| o.to_lowercase().replace('_', " ")),
                );
                put("minutes", long.map(|m| m.to_string()));
            }
            Kind::Emails => {
                put("kind", Some("email".into()));
                put("at", raw("hs_timestamp"));
                put("title", raw("hs_email_subject"));
                put(
                    "text",
                    raw("hs_email_text").or_else(|| clean("hs_email_html")),
                );
                put("direction", raw("hs_email_direction"));
                put("from", raw("hs_email_from_email"));
                put("to", raw("hs_email_to_email"));
            }
            _ => {
                put("kind", Some("note".into()));
                put("at", raw("hs_timestamp"));
                put("text", clean("hs_note_body"));
            }
        }
        data
    }

    /// Asks HubSpot something, slowly enough, and again if it has no time.
    async fn ask(
        &mut self,
        method: Method,
        path: &str,
        query: &[(&str, String)],
        body: Option<Value>,
    ) -> Result<Value, Stop> {
        let mut url =
            Url::parse(&format!("https://{HOST}{path}")).map_err(|_| ErrorCode::Unavailable)?;
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        let mut failed = 0;
        loop {
            if let Some(last) = *self.asked {
                tokio::time::sleep_until(last + GAP).await;
            }
            *self.asked = Some(Instant::now());
            let answer = self
                .send(method.clone(), url.clone(), body.as_ref())
                .await?;
            let wait = match answer {
                Some((status, _, text)) if status.is_success() => {
                    match serde_json::from_slice(&text) {
                        Ok(value) => return Ok(value),
                        Err(_) => None,
                    }
                }
                Some((StatusCode::UNAUTHORIZED, ..)) => {
                    return Err(Stop::Halt {
                        why: ImportWhy::KeyWrong,
                        again: None,
                    });
                }
                Some((StatusCode::FORBIDDEN | StatusCode::NOT_FOUND, ..)) => {
                    return Err(Stop::Denied);
                }
                Some((StatusCode::TOO_MANY_REQUESTS, wait, text)) => {
                    let said: Value = serde_json::from_slice(&text).unwrap_or_default();
                    if said["policyName"] == "DAILY" {
                        // Their day ends at midnight of the account, whenever that is.
                        let again = Some(Duration::from_secs(30 * 60));
                        return Err(Stop::Halt {
                            why: ImportWhy::DayOver,
                            again,
                        });
                    }
                    Some(wait.unwrap_or(10).min(60))
                }
                Some((status, ..)) => {
                    // No words of theirs go into the log, they can be about a customer.
                    tracing::warn!(%status, path, "HubSpot refused a request of an import");
                    None
                }
                None => None,
            };
            failed += 1;
            if failed > if wait.is_some() { 12 } else { 4 } {
                return Err(Stop::Halt {
                    why: ImportWhy::NoAnswer,
                    again: Some(Duration::from_secs(60)),
                });
            }
            let wait = wait.map_or(Duration::from_millis(500 << failed), Duration::from_secs);
            tokio::time::sleep(wait).await;
        }
    }
    /// One request with the key. `None` if there was no answer.
    async fn send(
        &self,
        method: Method,
        url: Url,
        body: Option<&Value>,
    ) -> Result<Option<(StatusCode, Option<u64>, Vec<u8>)>, Stop> {
        let (app, auth) = (self.app, self.reading.auth);
        let root = app.core.root.as_ref().ok_or(ErrorCode::Unavailable)?;
        let mut tx = app.scoped(auth.workspace, auth.actor).await?;
        let once = format!("crm-import-{}", Id::new_v4());
        let wanted = Wanted {
            key: &self.reading.key.r#ref,
            host: Some(HOST),
            method: method.as_str(),
            headers: &[],
            idempotency_key: &once,
        };
        let started = begin(&mut tx, root, auth, wanted)
            .await
            .map_err(|refusal| {
                let halt = |why| Stop::Halt { why, again: None };
                match refusal {
                    Refusal::NotReleased
                    | Refusal::Code(
                        ErrorCode::Expired
                        | ErrorCode::KeyChanged
                        | ErrorCode::NotFound
                        | ErrorCode::Forbidden,
                    ) => halt(ImportWhy::KeyNotReleased),
                    Refusal::NoHost | Refusal::OtherHost(_) | Refusal::OwnHeader(_) => {
                        halt(ImportWhy::KeyHost)
                    }
                    Refusal::Code(ErrorCode::Unauthenticated) => halt(ImportWhy::SignedOut),
                    Refusal::Code(code) => Stop::Code(code),
                    Refusal::Repeated(_) => Stop::Code(ErrorCode::Unavailable),
                }
            })?;
        tx.commit().await.map_err(crate::db)?;
        let (name, value) = started.used.header(started.value.expose());
        let mut value = header::HeaderValue::from_str(&value).map_err(|_| Stop::Halt {
            why: ImportWhy::KeyWrong,
            again: None,
        })?;
        value.set_sensitive(true);
        let mut request = self
            .http
            .request(method, url)
            .header(name, value)
            .header(header::USER_AGENT, "zack");
        request = request.header(header::ACCEPT_ENCODING, "identity");
        if let Some(body) = body {
            request = request.json(body);
        }
        // The error of a client names the address and never a header, and neither is told.
        let Ok(mut response) = request.send().await else {
            return Ok(None);
        };
        let status = response.status();
        let mut tx = app.scoped(auth.workspace, auth.actor).await?;
        answered(&mut tx, auth.workspace, started.id, status.as_u16()).await?;
        tx.commit().await.map_err(crate::db)?;
        let wait = response
            .headers()
            .get(header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok()?.parse().ok());
        // Whatever comes back is kept, so a key that somebody repeats is taken out first.
        let mut scrubber = Scrubber::any_case(started.used.forms(started.value.expose()));
        let mut text: Vec<u8> = vec![];
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) if text.len() + chunk.len() <= LARGEST => {
                    text.extend_from_slice(&scrubber.push(&chunk))
                }
                Ok(None) => break,
                _ => return Ok(None),
            }
        }
        text.extend_from_slice(&scrubber.finish());
        Ok(Some((status, wait, text)))
    }
}

/// How a call ended. HubSpot has an id for each, and these are the ones that every account has.
fn outcome(id: &str) -> String {
    match id {
        "9d9162e7-6cf3-4944-bf63-4dff82258764" => "Busy",
        "f240bbac-87c9-4f6e-bf70-924b57d47db7" => "Connected",
        "a4c4c377-d246-4b32-a13b-75a56a4cd0ff" => "Left live message",
        "b2cf5968-551e-4856-9783-52b3da59a7d0" => "Left voicemail",
        "73a0d17f-1163-4015-bdd5-ec830791da20" => "No answer",
        "17b47fee-58de-441e-a44c-c6300d46f273" => "Wrong number",
        _ => "Other",
    }
    .into()
}
