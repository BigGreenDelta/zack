//! What a team knows about its customers: people, companies, deals and what happened with them.
//! Companies, deals and everything a team sets up are the records of the protocol in a thin [`Rec`].
use super::*;
use crate::table::Memo;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use std::ops::Deref;
use std::sync::LazyLock;
use zack_proto::rules::Zone;
pub use zack_proto::{
    About, Company, CrmKind, CrmSettings, Deal, DealStage, Direction, Field, FieldPatch,
    FieldValue, FieldValues, Id, NoteKind, Pipeline, StageKind, TaskKind,
};

/// Names one record of the CRM. A task is an issue, and its ID is the lasting one.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RecordId {
    pub kind: CrmKind,
    pub id: String,
}
impl RecordId {
    pub fn new(kind: CrmKind, id: impl Into<String>) -> Self {
        let id = id.into();
        Self { kind, id }
    }
    /// The kind of its row in the replica.
    pub fn row(&self) -> &'static str {
        row_kind(self.kind)
    }
}
pub fn row_kind(kind: CrmKind) -> &'static str {
    match kind {
        CrmKind::Contact => "contact",
        CrmKind::Company => "company",
        CrmKind::Deal => "deal",
        CrmKind::Task => "issue",
    }
}
/// The records that a note or a task is about, in the order of the protocol.
pub fn about(all: &[RecordId]) -> About {
    let of = |kind| {
        let ids = all.iter().filter(|r| r.kind == kind);
        let ids: Vec<Id> = ids.map(|r| wire_id(&r.id)).collect();
        (!ids.is_empty()).then_some(ids)
    };
    About {
        contacts: of(CrmKind::Contact),
        companies: of(CrmKind::Company),
        deals: of(CrmKind::Deal),
    }
}
/// The same the other way round. What cannot be read names nothing.
pub fn read_about(v: &Value) -> Vec<RecordId> {
    let kinds = [
        (CrmKind::Contact, "contacts"),
        (CrmKind::Company, "companies"),
        (CrmKind::Deal, "deals"),
    ];
    let of = |(kind, name): (CrmKind, &str)| {
        let ids = texts(&v[name]);
        ids.into_iter().map(move |id| RecordId::new(kind, id))
    };
    kinds.into_iter().flat_map(of).collect()
}
/// The ID that the server has or would have for something here. The sample calls its people, projects
/// and first contacts by names, so there an ID is made of the name.
pub fn wire_id(id: &str) -> Id {
    id.parse().unwrap_or_else(|_| crate::demo::key_id(id))
}
/// Only of something that has a name instead of an ID.
fn alias(id: &str) -> Option<String> {
    let named = id.parse::<Id>().is_err();
    named.then(|| wire_id(id).to_string())
}

/// A record as the protocol has it, with what the server does not know yet already in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Rec<T> {
    pub id: String,
    /// "0" until the server has it.
    pub rev: String,
    /// Some of it still waits here.
    pub unsent: bool,
    pub is: T,
}
impl<T> Deref for Rec<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.is
    }
}
impl<T: Clone> Row for Rec<T> {
    fn id(&self) -> &str {
        &self.id
    }
}
impl<T: Clone + serde::Serialize + DeserializeOwned> Rec<T> {
    /// The same record after a save with these fields. `None` when they do not fit it.
    pub fn patched(&self, patch: &Value) -> Option<Self> {
        let mut data = serde_json::to_value(&self.is).ok()?;
        merge(&mut data, patch);
        without_nulls(&mut data);
        let is = serde_json::from_value(data).ok()?;
        Some(Self {
            is,
            unsent: true,
            ..self.clone()
        })
    }
}
/// Puts the fields of a save into a record. `null` clears a field, and own fields are set one by one.
pub fn merge(data: &mut Value, patch: &Value) {
    for (k, v) in patch.as_object().into_iter().flatten() {
        match (k.as_str(), v.as_object()) {
            ("id" | "expected" | "told" | "moved", _) => {}
            ("fields", Some(own)) => {
                let mut all = data["fields"].as_object().cloned().unwrap_or_default();
                for (key, v) in own {
                    match v {
                        Value::Null => drop(all.remove(key)),
                        v => drop(all.insert(key.clone(), v.clone())),
                    }
                }
                data["fields"] = json!((!all.is_empty()).then_some(all));
            }
            _ => data[k] = v.clone(),
        }
    }
}

/// Where the days of the person begin and end, for the day a deal closes, which
/// the server counts too. It is the zone in their profile. Without one, from an older
/// server or in the sample, it is the one of this computer.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DaysOf(pub Option<chrono_tz::Tz>);
impl Zone for DaysOf {
    fn day(&self, at: DateTime<Utc>) -> NaiveDate {
        match self.0 {
            Some(zone) => zone.day(at),
            None => chrono::Local.day(at),
        }
    }
}
/// A deal came to another stage by this save: `ends` is `open`, `won` or `lost`. The server does the
/// same. The end has a day, and opening it again takes that away.
pub fn moved(deal: &mut Value, ends: Option<&str>, by: &Value, now: DateTime<Utc>, days: DaysOf) {
    deal["stage_since"] = json!(now);
    match ends {
        Some("won" | "lost") => {
            if deal["closed"].is_null() {
                deal["closed"] = json!(now);
            }
            // It closed on the day somebody named, if that is not still to come.
            let today = days.day(now);
            let day = known::<NaiveDate>(&deal["close_on"]);
            if day.is_none_or(|day| day > today) {
                deal["close_on"] = json!(today);
            }
        }
        Some(_) => {
            deal["closed"] = Value::Null;
            if by["reason"].is_null() {
                deal["reason"] = Value::Null;
            }
        }
        None => {}
    }
}
/// A record has no `null`: what is empty is not there.
fn without_nulls(v: &mut Value) {
    match v {
        Value::Object(all) => {
            all.retain(|_, v| !v.is_null());
            all.values_mut().for_each(without_nulls);
        }
        Value::Array(all) => all.iter_mut().for_each(without_nulls),
        _ => {}
    }
}

/// The same without what says nothing.
pub fn without_empty(mut v: Value) -> Value {
    without_nulls(&mut v);
    v
}

/// A record that was archived, as its row has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Away {
    pub at: RecordId,
    pub rev: String,
    pub name: String,
    /// The firms it belongs to, or the people of a deal without one.
    pub with: Vec<String>,
    pub data: Value,
}
impl Away {
    pub fn new(kind: CrmKind, id: &str, rev: &str, data: &Value) -> Self {
        let ids = |k: &str| -> Vec<String> {
            let all = data[k].as_array().into_iter().flatten();
            all.filter_map(|v| Some(v.as_str()?.to_owned())).collect()
        };
        let mut with = ids("companies");
        if with.is_empty() && kind == CrmKind::Deal {
            with = ids("contacts");
        }
        Self {
            at: RecordId::new(kind, id),
            rev: rev.into(),
            name: data["name"].as_str().unwrap_or_default().into(),
            with,
            data: data.clone(),
        }
    }
}

/// What a row of this kind has as long as nobody said anything else.
fn blank(kind: &str, me: Option<Id>, now: DateTime<Utc>) -> Value {
    let mut all = json!({"name": "", "archived": false, "position": 0.0, "creator": me.unwrap_or_default(),
        "created": now, "scope": "workspace", "stage_since": now, "currency": "EUR",
        "pipeline": Id::nil(), "stage": Id::nil(), "stages": [], "of": "contact", "key": "",
        "type": "text", "owner": me.unwrap_or_default(), "company_by_mail": true});
    let needs: &[&str] = match kind {
        "company" => &["name", "archived", "creator", "created", "scope"],
        "deal" => &[
            "name",
            "archived",
            "creator",
            "created",
            "scope",
            "stage_since",
            "currency",
            "pipeline",
            "stage",
        ],
        "crm_pipeline" => &["name", "archived", "position", "stages"],
        "crm_field" => &["name", "archived", "position", "of", "key", "type"],
        "crm_settings" => &["currency", "company_by_mail"],
        _ => &[],
    };
    if let Some(all) = all.as_object_mut() {
        all.retain(|k, _| needs.contains(&&**k));
    }
    all
}
/// Reads a row. A newer server can say more than this program knows, and a row that waits here says
/// less than a whole one. Neither hides a record: what is not known is left out, and what is missing
/// is as in a new one.
pub fn read<T: DeserializeOwned>(
    [kind, id, rev]: [&str; 3],
    data: &Value,
    me: Option<Id>,
    now: DateTime<Utc>,
) -> Option<Rec<T>> {
    static UNKNOWN: LazyLock<std::sync::Mutex<HashSet<(String, String)>>> =
        LazyLock::new(Default::default);
    let mut whole = blank(kind, me, now);
    whole["id"] = json!(id);
    whole["rev"] = json!(rev);
    let own = ["id", "rev", "unsent", "expected", "told"];
    let mut said = data.clone();
    without_nulls(&mut said);
    let mut said: Map<String, Value> = said.as_object()?.clone();
    said.retain(|k, _| !own.contains(&&**k));
    if let Ok(unknown) = UNKNOWN.lock()
        && !unknown.is_empty()
    {
        said.retain(|k, _| !unknown.contains(&(kind.into(), k.clone())));
    }
    let with = |said: &Map<String, Value>| {
        let mut all = whole.clone();
        all.as_object_mut()?.extend(said.clone());
        Some(serde_json::from_value::<T>(all))
    };
    let is = match with(&said)? {
        Ok(is) => is,
        Err(_) => {
            // One by one, so only what does not fit is lost.
            let mut fits = Map::new();
            for (k, v) in said {
                fits.insert(k.clone(), v);
                if let Some(Err(e)) = with(&fits) {
                    fits.remove(&k);
                    if e.to_string().starts_with("unknown field")
                        && let Ok(mut unknown) = UNKNOWN.lock()
                    {
                        unknown.insert((kind.into(), k));
                    }
                }
            }
            with(&fits)?.ok()?
        }
    };
    Some(Rec {
        id: id.into(),
        rev: rev.into(),
        unsent: data["unsent"] == true,
        is,
    })
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().into()
}
fn texts(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().map(text).collect()
}
fn some(s: &str) -> Option<String> {
    (!s.is_empty()).then(|| s.into())
}
fn many<T>(all: Vec<T>) -> Option<Vec<T>> {
    (!all.is_empty()).then_some(all)
}
fn known<T: DeserializeOwned>(v: &Value) -> Option<T> {
    T::deserialize(v).ok()
}
fn number<T: TryFrom<u64>>(v: &Value) -> Option<T> {
    v.as_u64()?.try_into().ok()
}
/// How the window calls the person, the project and the issue with this ID of the server.
#[derive(Clone, Copy)]
pub struct Names<'a> {
    pub person: &'a dyn Fn(&Value) -> String,
    pub project: &'a dyn Fn(&Value) -> String,
    pub issue: &'a dyn Fn(&Value) -> String,
}

/// Something that happened with a customer: a note, a call, a mail or a meeting. Its text is what
/// somebody wrote.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub id: String,
    pub rev: String,
    pub kind: NoteKind,
    pub at: DateTime<Utc>,
    pub title: String,
    pub text: String,
    /// How it ended, by its key like `no_answer`.
    pub outcome: String,
    pub direction: Option<Direction>,
    pub minutes: Option<u32>,
    /// Of a mail.
    pub from: String,
    pub to: Vec<String>,
    pub pinned: bool,
    /// Where an import brought it from.
    pub source: String,
    pub with: Vec<String>,
    pub who: String,
    /// Everybody and everything it is about, people first.
    pub about: Vec<RecordId>,
}
impl Note {
    /// `now` is when it happened if nobody says a time.
    pub fn read(id: &str, rev: &str, d: &Value, names: Names, now: DateTime<Utc>) -> Self {
        let mut about = read_about(&d["about"]);
        // An older server names only one person.
        let one = d["contact"]
            .as_str()
            .map(|id| RecordId::new(CrmKind::Contact, id));
        if let Some(one) = one.filter(|one| !about.contains(one)) {
            about.insert(0, one);
        }
        Self {
            id: id.into(),
            rev: rev.into(),
            kind: known(&d["kind"]).unwrap_or(NoteKind::Note),
            at: known(&d["at"]).unwrap_or(now),
            title: text(&d["title"]),
            text: text(&d["text"]),
            outcome: text(&d["outcome"]),
            direction: known(&d["direction"]),
            minutes: number(&d["minutes"]),
            from: text(&d["from"]),
            to: texts(&d["to"]),
            pinned: d["pinned"] == true,
            source: text(&d["source"]),
            with: texts(&d["attendees"]),
            who: (names.person)(&d["author"]),
            about,
        }
    }
    pub fn blank(id: &str, at: DateTime<Utc>) -> Self {
        let names = Names {
            person: &text,
            project: &text,
            issue: &text,
        };
        Self::read(id, "0", &Value::Null, names, at)
    }
    /// The same after a save with these fields.
    pub fn patched(&self, patch: &Value) -> Self {
        let mut new = self.clone();
        for (k, v) in patch.as_object().into_iter().flatten() {
            match k.as_str() {
                "kind" => new.kind = known(v).unwrap_or(new.kind),
                "at" => new.at = known(v).unwrap_or(new.at),
                "title" => new.title = text(v),
                "text" => new.text = text(v),
                "outcome" => new.outcome = text(v),
                "direction" => new.direction = known(v),
                "minutes" => new.minutes = number(v),
                "from" => new.from = text(v),
                "to" => new.to = texts(v),
                "attendees" => new.with = texts(v),
                "pinned" => new.pinned = *v == true,
                "about" => new.about = read_about(v),
                _ => {}
            }
        }
        new
    }
    pub fn is_about(&self, id: &str) -> bool {
        self.about.iter().any(|r| r.id == id)
    }
}

/// Somebody a team talks to. The next step is a follow-up here or a linked issue.
#[derive(Clone, Debug, PartialEq)]
pub struct Contact {
    pub id: String,
    /// Empty without one.
    pub project: String,
    pub name: String,
    /// The name of the main company, or what somebody wrote there.
    pub company: String,
    pub email: String,
    pub phone: String,
    pub role: String,
    pub website: String,
    pub next_step: String,
    pub next_on: Option<NaiveDate>,
    pub stage: Stage,
    pub owner: String,
    /// Who added it.
    pub creator: String,
    pub next: String,
    pub private: bool,
    /// Further addresses.
    pub emails: Vec<String>,
    pub mobile: String,
    /// IDs, the main one first.
    pub companies: Vec<String>,
    /// IDs.
    pub labels: Vec<String>,
    pub linkedin: String,
    pub address: String,
    pub zip: String,
    pub city: String,
    pub country: String,
    /// Asked for no more mail.
    pub no_mail: bool,
    pub fields: FieldValues,
    pub source: String,
    /// The last thing that happened, and the last call, mail or meeting, as the server knows them.
    pub last: Option<DateTime<Utc>>,
    pub contacted: Option<DateTime<Utc>>,
    pub created: Option<DateTime<Utc>>,
    pub remote: Option<Remote>,
}
impl Row for Contact {
    fn id(&self) -> &str {
        &self.id
    }
    fn alias(&self) -> Option<String> {
        alias(&self.id)
    }
}
impl Contact {
    pub fn new(id: &str, name: &str) -> Self {
        let names = Names {
            person: &text,
            project: &text,
            issue: &text,
        };
        Self {
            remote: None,
            ..Self::read(id, "0", &json!({ "name": name }), names)
        }
    }
    pub fn read(id: &str, rev: &str, d: &Value, names: Names) -> Self {
        let own = |(k, v): (&String, &Value)| Some((k.clone(), known(v)?));
        Self {
            id: id.into(),
            project: (names.project)(&d["project"]),
            name: text(&d["name"]),
            company: text(&d["company"]),
            email: text(&d["email"]),
            phone: text(&d["phone"]),
            role: text(&d["role"]),
            website: text(&d["website"]),
            next_step: text(&d["next_step"]),
            next_on: known(&d["next_on"]),
            stage: Stage::ALL
                .into_iter()
                .find(|x| d["stage"] == x.wire())
                .unwrap_or(Stage::Lead),
            owner: (names.person)(&d["owner"]),
            creator: (names.person)(&d["creator"]),
            next: (names.issue)(&d["next"]),
            private: d["scope"] == "private",
            emails: texts(&d["emails"]),
            mobile: text(&d["mobile"]),
            companies: texts(&d["companies"]),
            labels: texts(&d["labels"]),
            linkedin: text(&d["linkedin"]),
            address: text(&d["address"]),
            zip: text(&d["zip"]),
            city: text(&d["city"]),
            country: text(&d["country"]),
            no_mail: d["no_mail"] == true,
            fields: d["fields"]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(own)
                .collect(),
            source: text(&d["source"]),
            last: known(&d["last"]),
            contacted: known(&d["contacted"]),
            created: known(&d["created"]),
            remote: Some(Remote {
                id: id.into(),
                rev: rev.into(),
            }),
        }
    }
    /// The record of the protocol, for everything that treats people, companies and deals alike.
    pub fn wire(&self, db: &Db) -> zack_proto::Contact {
        let ids = |all: &[String]| many(all.iter().map(|id| wire_id(id)).collect());
        let one = |id: String| (!id.is_empty()).then(|| wire_id(&id));
        let rev = self.remote.as_ref().and_then(|r| r.rev.parse().ok());
        zack_proto::Contact {
            id: wire_id(&self.id),
            rev: rev.unwrap_or(zack_proto::Rev::ZERO),
            project: one(db.lasting_project(&self.project)),
            name: self.name.clone(),
            company: some(&self.company),
            email: some(&self.email),
            phone: some(&self.phone),
            role: some(&self.role),
            website: some(&self.website),
            next_step: some(&self.next_step),
            next_on: self.next_on,
            stage: known(&json!(self.stage.wire())).unwrap_or(zack_proto::Stage::Lead),
            owner: one(db.lasting_person(&self.owner)),
            next: one(db.lasting_issue(&self.next)),
            scope: match self.private {
                true => zack_proto::Scope::Private,
                false => zack_proto::Scope::Workspace,
            },
            creator: wire_id(&db.lasting_person(&self.creator)),
            archived: false,
            emails: many(self.emails.clone()),
            mobile: some(&self.mobile),
            companies: ids(&self.companies),
            labels: ids(&self.labels),
            linkedin: some(&self.linkedin),
            address: some(&self.address),
            zip: some(&self.zip),
            city: some(&self.city),
            country: some(&self.country),
            no_mail: self.no_mail.then_some(true),
            fields: (!self.fields.is_empty()).then(|| self.fields.clone()),
            source: some(&self.source),
            last: self.last,
            contacted: self.contacted,
            created: self.created,
        }
    }
    /// The same person after a save with these fields.
    pub fn patched(&self, db: &Db, patch: &Value) -> Self {
        let mut data = json!(self.wire(db));
        merge(&mut data, patch);
        if patch["companies"].is_array() {
            let first = data["companies"][0].as_str();
            let main = first.and_then(|id| db.company(id));
            data["company"] = json!(main.map(|c| &c.name));
        }
        let names = Names {
            person: &|v| db.person_called(v),
            project: &|v| db.project_called(v),
            issue: &|v| {
                db.issue(v.as_str().unwrap_or("-"))
                    .map_or(String::new(), |i| i.id.clone())
            },
        };
        let remote = self.remote.clone();
        // Another name for the same sample is no ID of it.
        let next = match patch.get("next") {
            None => self.next.clone(),
            Some(next) => (names.issue)(next),
        };
        Self {
            next,
            remote,
            ..Self::read(&self.id, "0", &data, names)
        }
    }
}

/// One row of the customers: a deal with the company and the people behind it, or a company or a
/// person that has none. It is called like the company, else like the person.
#[derive(Clone, Debug)]
pub struct Customer<'a> {
    pub deal: Option<&'a Rec<Deal>>,
    pub stage: Option<&'a DealStage>,
    pub firm: Option<&'a Rec<Company>>,
    /// Those of the deal first.
    pub people: Vec<&'a Contact>,
}
impl<'a> Customer<'a> {
    /// The record whose ID the row has. Who is in charge stands there, and the labels.
    pub fn main(&self) -> RecordId {
        match (self.deal, self.firm) {
            (Some(d), _) => RecordId::new(CrmKind::Deal, &*d.id),
            (_, Some(c)) => RecordId::new(CrmKind::Company, &*c.id),
            _ => RecordId::new(CrmKind::Contact, self.people.first().map_or("", |c| &c.id)),
        }
    }
    /// Everything it is made of, its own record first.
    pub fn records(&self) -> Vec<RecordId> {
        let deal = self.deal.map(|d| RecordId::new(CrmKind::Deal, &*d.id));
        let firm = self.firm.map(|c| RecordId::new(CrmKind::Company, &*c.id));
        let people = self.people.iter();
        let people = people.map(|c| RecordId::new(CrmKind::Contact, &*c.id));
        deal.into_iter().chain(firm).chain(people).collect()
    }
    /// The company, else the person. A deal of nobody has only its own name.
    pub fn named(&self) -> Option<RecordId> {
        let mut all = self.records().into_iter();
        let not_deal = all.clone().find(|r| r.kind != CrmKind::Deal);
        not_deal.or_else(|| all.next())
    }
    pub fn name(&self) -> &'a str {
        let person = || self.people.first().map(|c| &*c.name);
        let deal = || self.deal.map(|d| &*d.name);
        let firm = self.firm.map(|c| &*c.name);
        firm.or_else(person).or_else(deal).unwrap_or_default()
    }
    /// Whom one talks to, where the name is the one of a company.
    pub fn person(&self) -> Option<&'a Contact> {
        self.people.first().copied().filter(|_| self.firm.is_some())
    }
    /// Empty without a stage.
    pub fn stage(&self) -> String {
        self.stage.map_or(String::new(), |x| x.id.to_string())
    }
    pub fn owner(&self, db: &Db) -> String {
        match (self.deal, self.firm, self.people.first()) {
            (Some(d), ..) => db.person_of(d.owner),
            (_, Some(c), _) => db.person_of(c.owner),
            (.., c) => c.map_or(String::new(), |c| c.owner.clone()),
        }
    }
    /// Of the deal, else of the first person that has one.
    pub fn project(&self, db: &Db) -> String {
        let deal = self.deal.and_then(|d| d.is.project);
        let deal = deal.map(|id| db.project_called(&json!(id)));
        let person = || self.people.iter().find(|c| !c.project.is_empty());
        let deal = deal.filter(|p| !p.is_empty());
        deal.or_else(|| Some(person()?.project.clone()))
            .unwrap_or_default()
    }
    /// The last call, mail or meeting with any of them.
    pub fn contacted(&self) -> Option<DateTime<Utc>> {
        let deal = self.deal.and_then(|d| d.contacted);
        let firm = self.firm.and_then(|c| c.contacted);
        let people = self.people.iter().map(|c| c.contacted);
        people.chain([deal, firm]).max().flatten()
    }
    /// The open issues about it, the next one first. What names another deal belongs to that one.
    pub fn steps(&self, db: &'a Db) -> Vec<&'a Issue> {
        let own = self.deal.map(|d| &*d.id);
        let mine = |i: &&Issue| {
            let mut deals = i.about.iter().filter(|r| r.kind == CrmKind::Deal);
            let open = !matches!(i.stored, Stored::Done | Stored::Canceled);
            open && (deals.clone().next().is_none() || deals.any(|r| Some(&*r.id) == own))
        };
        let mut all: Vec<&Issue> = vec![];
        for r in self.records() {
            for i in db.tasks_of(&r.id).into_iter().filter(mine) {
                if !all.iter().any(|x| x.id == i.id) {
                    all.push(i);
                }
            }
        }
        all.sort_by_key(|i| {
            let day = i.due.as_ref().map_or(i32::MAX, |d| d.day);
            (day, i.due_time.clone())
        });
        all
    }
}

/// Which records belong together, by the ID of either side.
#[derive(Debug, Default)]
pub struct Kin {
    /// Where the people, the deals and the companies below this one stand in their tables.
    contacts: HashMap<String, Vec<usize>>,
    deals: HashMap<String, Vec<usize>>,
    below: HashMap<String, Vec<usize>>,
}
/// Where something stands in its table, by the ID of the record it is about.
type Places = HashMap<String, Vec<usize>>;
/// Everything of the CRM that is worked out only when somebody looks.
#[derive(Clone, Debug, Default)]
pub struct Looked {
    kin: Memo<Kin>,
    notes: Memo<Places>,
    tasks: Memo<Places>,
}
/// It says nothing that the tables do not say.
impl PartialEq for Looked {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Db {
    /// How the window calls the person with this ID, also in the sample. Empty for nobody.
    pub fn person_called(&self, id: &Value) -> String {
        let Some(id) = id.as_str() else {
            return String::new();
        };
        let found = self.person(id).or_else(|| {
            let mut all = self.who.iter().filter(|w| w.remote.is_none());
            all.find(|w| alias(&w.id).as_deref() == Some(id))
        });
        found.map_or(String::new(), |w| w.id.clone())
    }
    pub fn project_called(&self, id: &Value) -> String {
        let Some(id) = id.as_str() else {
            return String::new();
        };
        let found = self.project(id).or_else(|| {
            let mut all = self.projects.iter().filter(|p| p.remote.is_none());
            all.find(|p| alias(&p.id).as_deref() == Some(id))
        });
        found.map_or(String::new(), |p| p.id.clone())
    }
    /// The same for an ID of a record in [`Rec`].
    pub fn person_of(&self, id: Option<Id>) -> String {
        self.person_called(&json!(id))
    }

    pub fn contact(&self, id: &str) -> Option<&Contact> {
        self.contacts.by_id(id).map(|c| &**c)
    }
    pub fn contact_mut(&mut self, id: &str) -> Option<&mut Contact> {
        let id = self.contact(id)?.id.clone();
        self.contacts.row(|c| c.id == id).map(Arc::make_mut)
    }
    pub fn company(&self, id: &str) -> Option<&Rec<Company>> {
        self.companies.by_id(id).map(|c| &**c)
    }
    pub fn deal(&self, id: &str) -> Option<&Rec<Deal>> {
        self.deals.by_id(id).map(|d| &**d)
    }
    /// The pipelines in use, in their order.
    pub fn open_pipelines(&self) -> impl Iterator<Item = &Rec<Pipeline>> {
        self.pipelines.iter().filter(|p| !p.archived)
    }
    pub fn pipeline(&self, id: &Id) -> Option<&Rec<Pipeline>> {
        self.pipelines.iter().find(|p| p.is.id == *id)
    }
    /// Where a deal stands.
    pub fn deal_stage(&self, deal: &Deal) -> Option<&DealStage> {
        let all = &self.pipeline(&deal.pipeline)?.is.stages;
        all.iter().find(|s| s.id == deal.stage)
    }
    /// A stage of a pipeline in use, by its ID.
    pub fn stage(&self, id: &str) -> Option<&DealStage> {
        let mut all = self.open_pipelines().flat_map(|p| &p.is.stages);
        all.find(|x| x.id.to_string() == id)
    }
    /// The customer whose row has this ID: one of a deal, else of a company, else of a person.
    pub fn customer_at(&self, id: &str) -> Option<Customer<'_>> {
        let (stage, people) = (None, vec![]);
        if let Some(d) = self.deal(id) {
            let all = d.companies.iter().flatten();
            let firm = all.filter_map(|c| self.company(&c.to_string())).next();
            let all = d.contacts.iter().flatten();
            let mut people: Vec<&Contact> =
                all.filter_map(|c| self.contact(&c.to_string())).collect();
            for c in firm.map(|c| self.people_of(&c.id)).unwrap_or_default() {
                if !people.iter().any(|x| x.id == c.id) {
                    people.push(c);
                }
            }
            let stage = self.deal_stage(d);
            let stage = stage.filter(|x| self.stage(&x.id.to_string()).is_some());
            let deal = Some(d);
            return Some(Customer {
                deal,
                stage,
                firm,
                people,
            });
        }
        let deal = None;
        if let Some(c) = self.company(id) {
            let (firm, people) = (Some(c), self.people_of(id));
            return Some(Customer {
                deal,
                stage,
                firm,
                people,
            });
        }
        let people = [people, vec![self.contact(id)?]].concat();
        let firm = None;
        Some(Customer {
            deal,
            stage,
            firm,
            people,
        })
    }
    /// The row that shows a record: a person stands with the company, and both with their open deal.
    pub fn row_of(&self, r: &RecordId) -> Option<RecordId> {
        let person = self.contact(&r.id).filter(|_| r.kind == CrmKind::Contact);
        let mut own = person.into_iter().flat_map(|c| &c.companies);
        let firm = own.find_map(|id| self.company(id));
        let deal = |id: &str| {
            let all = self.deals_of(id);
            let open = |d: &&&Rec<Deal>| {
                let stage = self.deal_stage(d);
                stage.is_some_and(|x| x.kind == StageKind::Open)
            };
            let deal = all.iter().find(open).or(all.first())?;
            Some(RecordId::new(CrmKind::Deal, &*deal.id))
        };
        self.record_name(r)?;
        if r.kind == CrmKind::Deal || r.kind == CrmKind::Task {
            return Some(r.clone());
        }
        let up = || firm.map(|c| RecordId::new(CrmKind::Company, &*c.id));
        let own = deal(&r.id).or_else(|| deal(&firm?.id));
        own.or_else(up).or_else(|| Some(r.clone()))
    }
    /// Own fields in use, in their order.
    pub fn own_fields(&self, of: CrmKind) -> impl Iterator<Item = &Rec<Field>> {
        self.fields
            .iter()
            .filter(move |f| f.of == of && !f.archived)
    }
    /// What the team set up, or what holds until somebody does.
    pub fn currency(&self) -> &str {
        self.crm_settings.first().map_or("EUR", |s| &s.currency)
    }
    /// The words that stand for a record in a list, a title or a message.
    pub fn record_name(&self, r: &RecordId) -> Option<&str> {
        match r.kind {
            CrmKind::Contact => self.contact(&r.id).map(|c| &*c.name),
            CrmKind::Company => self.company(&r.id).map(|c| &*c.name),
            CrmKind::Deal => self.deal(&r.id).map(|d| &*d.name),
            CrmKind::Task => self.issue(&r.id).map(|i| &*i.title),
        }
    }
    /// Everything that happened with a record and is on this computer, newest first. What an import
    /// brought is not among it: the server pages that.
    pub fn notes_of(&self, id: &str) -> Vec<&Note> {
        let places = self.looked.notes.get([self.notes.turn()], || {
            let mut order: Vec<usize> = (0..self.notes.len()).collect();
            order.sort_by_key(|n| std::cmp::Reverse(self.notes[*n].at));
            let mut places = Places::new();
            for n in order {
                for r in &self.notes[n].about {
                    places.entry(r.id.clone()).or_default().push(n);
                }
            }
            places
        });
        let found = places.get(id).into_iter().flatten();
        found
            .filter_map(|n| self.notes.get(*n).map(|n| &**n))
            .collect()
    }
    /// The tasks about a record: open ones by their day, then finished ones.
    pub fn tasks_of(&self, id: &str) -> Vec<&Issue> {
        let places = self.looked.tasks.get([self.issues.turn()], || {
            let all = self.issues.iter().enumerate();
            let mut order: Vec<_> = all.filter(|(_, i)| !i.about.is_empty()).collect();
            order.sort_by_cached_key(|(_, i)| {
                let day = i.due.as_ref().map_or(i32::MAX, |d| d.day);
                (i.stored.plain() == St::Done, day, i.due_time.clone())
            });
            let mut places = Places::new();
            for (n, i) in order {
                for r in &i.about {
                    places.entry(r.id.clone()).or_default().push(n);
                }
            }
            places
        });
        let found = places.get(id).into_iter().flatten();
        found
            .filter_map(|n| self.issues.get(*n).map(|i| &**i))
            .collect()
    }
    fn kin(&self) -> Arc<Kin> {
        let of = [
            self.contacts.turn(),
            self.companies.turn(),
            self.deals.turn(),
        ];
        self.looked.kin.get(of, || {
            let mut kin = Kin::default();
            for (n, c) in self.contacts.iter().enumerate() {
                for id in &c.companies {
                    kin.contacts.entry(id.clone()).or_default().push(n);
                }
            }
            for (n, d) in self.deals.iter().enumerate() {
                let both = d.is.contacts.iter().chain(&d.is.companies).flatten();
                for id in both {
                    kin.deals.entry(id.to_string()).or_default().push(n);
                }
            }
            for (n, c) in self.companies.iter().enumerate() {
                if let Some(up) = c.parent {
                    kin.below.entry(up.to_string()).or_default().push(n);
                }
            }
            kin
        })
    }
    /// The people of a company.
    pub fn people_of(&self, company: &str) -> Vec<&Contact> {
        let kin = self.kin();
        let found = kin.contacts.get(company).into_iter().flatten();
        found
            .filter_map(|n| self.contacts.get(*n).map(|c| &**c))
            .collect()
    }
    /// The companies below this one.
    pub fn companies_below(&self, company: &str) -> Vec<&Rec<Company>> {
        let kin = self.kin();
        let found = kin.below.get(company).into_iter().flatten();
        found
            .filter_map(|n| self.companies.get(*n).map(|c| &**c))
            .collect()
    }
    /// The deals of a person or a company, by its ID here.
    pub fn deals_of(&self, id: &str) -> Vec<&Rec<Deal>> {
        let id = wire_id(id).to_string();
        let kin = self.kin();
        let found = kin.deals.get(&id).into_iter().flatten();
        found
            .filter_map(|n| self.deals.get(*n).map(|d| &**d))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> DateTime<Utc> {
        "2026-12-27T10:00:00Z".parse().unwrap()
    }
    fn company(data: Value) -> Rec<Company> {
        let id = Id::from_u128(1).to_string();
        read(["company", &id, "3"], &data, None, now()).expect("a company")
    }

    #[test]
    fn a_row_never_disappears_because_of_what_it_says() {
        let c = company(json!({"name": "Acme", "size": 12, "unsent": true, "domain": null}));
        assert_eq!(
            (&*c.name, c.size, c.unsent, &*c.rev),
            ("Acme", Some(12), true, "3")
        );
        assert_eq!(c.created, now());
        // A newer server says more, and one thing in a way that nobody here knows.
        for _ in 0..2 {
            let c =
                company(json!({"name": "Acme", "mood": "fine", "size": "many", "city": "Bonn"}));
            assert_eq!(
                (&*c.name, c.size, c.city.as_deref()),
                ("Acme", None, Some("Bonn"))
            );
        }
        let deal = json!({"name": "Shop", "cents": 420_000, "archived": null});
        let id = Id::from_u128(2).to_string();
        let deal: Rec<Deal> = read(["deal", &id, "0"], &deal, None, now()).unwrap();
        assert_eq!((deal.cents, &*deal.currency), (Some(420_000), "EUR"));
    }

    #[test]
    fn a_save_changes_only_what_it_names() {
        let c =
            company(json!({"name": "Acme", "city": "Bonn", "fields": {"tier": "a", "seats": 4.0}}));
        let new =
            c.patched(&json!({"city": null, "fields": {"tier": null, "since": "2026-01-01"}}));
        let new = new.unwrap();
        assert_eq!((&*new.name, &new.city, new.unsent), ("Acme", &None, true));
        let keys: Vec<_> = new.fields.iter().flatten().map(|f| &**f.0).collect();
        assert_eq!(keys, ["seats", "since"]);
        assert_eq!(c.patched(&json!({"size": "many"})), None);
    }

    #[test]
    fn a_contact_goes_to_the_protocol_and_back() {
        let db = crate::demo::db();
        for c in &db.contacts {
            let same = c.patched(&db, &json!({}));
            assert_eq!(same, **c);
        }
        let lena = db.contact("lena").unwrap();
        let new = lena.patched(
            &db,
            &json!({"project": null, "mobile": "+49 170 5550", "no_mail": true}),
        );
        assert_eq!(
            (&*new.project, &*new.mobile, new.no_mail),
            ("", "+49 170 5550", true)
        );
        assert_eq!((&new.owner, &new.next), (&lena.owner, &lena.next));
        assert_eq!(db.contact(&wire_id("lena").to_string()).unwrap().id, "lena");
    }
}
