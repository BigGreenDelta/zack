//! A rule means the same in memory and in SQL: made up records, made up rules, and both have to find
//! the same ids in the same order. The rows go into the database without any code of Zack, and the
//! records are read from the same values, so nothing in between can hide a difference.
//!
//! `CRM_RULES_SEED` runs another seed, `CRM_RULES_CASES` more cases.
use serde_json::{Map, Value as Json, json};
use sqlx::{PgPool, postgres::PgPoolOptions};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use zack_core::access::{Viewer, scope_tx};
use zack_core::crm::query::{Place, Query, Setup};
use zack_proto::crm_fields::{self, Holds, Known, Points};
use zack_proto::rules::{Order, Others, Plan, Record, Seen, Value, Zone};
use zack_proto::*;

mod common;

struct Dice(u64);
impl Dice {
    fn roll(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.roll() % n as u64) as usize
    }
    fn one<'a, T>(&mut self, of: &'a [T]) -> &'a T {
        &of[self.below(of.len())]
    }
    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
    fn id(&mut self) -> Id {
        Id::from_u64_pair(self.roll(), self.roll())
    }
    fn some<'a, T>(&mut self, of: &'a [T], most: usize) -> Vec<&'a T> {
        let mut all: Vec<&T> = vec![];
        for _ in 0..self.below(most + 1) {
            let one = self.one(of);
            if !all.iter().any(|a| std::ptr::eq(*a, one)) {
                all.push(one);
            }
        }
        all
    }
}

/// Few and alike, so that rules hit and orders tie. Signs of LIKE, accents, both ways to write an
/// umlaut, other alphabets.
const TEXTS: &[&str] = &[
    "Müller",
    "muller",
    "Mu\u{308}ller",
    "MÜLLER GmbH",
    "Straße 5",
    "STRASSE 5",
    "100% Bio",
    "100 Bio",
    "a_b",
    "aXb",
    "back\\slash",
    "Ärzte",
    "Zebra",
    "apfel",
    "Łódź",
    "Ñandú",
    "İzmir",
    "Ωmega",
    "ωmega",
    "Берлин",
    "it's \"x\"",
    // Punctuation stands before the digits in a language and behind them in "C".
    "a:b",
    "a1b",
    "two\nlines",
    "a",
    "Čapek 'n' Söhne",
    "Émile",
    "$1",
    "日本",
];
const DAYS: &[&str] = &[
    "2026-01-01",
    "2026-03-29",
    "2026-09-30",
    "2026-10-01",
    "2026-10-25",
    "2026-12-24",
    "2026-12-27",
    "2026-12-28",
    "2026-12-31",
    "2027-01-01",
    "2028-02-29",
    "1999-12-31",
];
/// The edges of days in Berlin and in London, also where the clock changes.
const MOMENTS: &[&str] = &[
    "2026-03-28T23:00:00Z",
    "2026-03-29T22:00:00Z",
    "2026-03-29T21:59:59Z",
    "2026-10-24T22:00:00Z",
    "2026-10-25T23:00:00Z",
    "2026-12-26T23:00:00Z",
    "2026-12-26T22:59:59Z",
    "2026-12-27T00:00:00Z",
    "2026-12-31T23:00:00Z",
    "2027-01-01T00:00:00Z",
];
const NUMBERS: &[f64] = &[0.0, 1.0, 2.0, 20.0, 50.0, 100.0, -5.0, 1050.0, 99999.0, 0.5];
const OPTIONS: &[&str] = &["gold", "silver", "tin"];

/// What the database says about the days of a zone: the same source that the server asks.
struct Clock(BTreeMap<Date, Time>);
impl Clock {
    async fn load(pool: &PgPool, zone: &str) -> Self {
        let all: Vec<(Date, Time)> = sqlx::query_as(
            "SELECT d::date,d::date::timestamp AT TIME ZONE $1 FROM generate_series('1990-01-01'::timestamp,'2040-01-01','1 day') d",
        )
        .bind(zone)
        .fetch_all(pool)
        .await
        .unwrap();
        Self(all.into_iter().collect())
    }
}
impl Zone for Clock {
    fn day(&self, at: Time) -> Date {
        *self
            .0
            .iter()
            .rev()
            .find(|(_, start)| **start <= at)
            .unwrap()
            .0
    }
    fn start(&self, day: Date) -> Time {
        self.0[&day]
    }
}

#[derive(Default)]
struct World {
    contacts: Vec<Contact>,
    companies: Vec<Company>,
    deals: Vec<Deal>,
    tasks: Vec<Issue>,
    names: HashMap<Id, String>,
    /// Everything that a rule can point at.
    people: Vec<Id>,
    projects: Vec<Id>,
    labels: Vec<Id>,
    pipelines: Vec<Pipeline>,
    fields: Vec<Field>,
}
/// What the app works out from the records that somebody sees.
#[derive(Default)]
struct Rest {
    names: HashMap<Id, String>,
    computed: HashMap<(CrmKind, String, Id), Value<'static>>,
}
impl Others for Rest {
    fn name(&self, _: Points, id: Id) -> Option<String> {
        self.names.get(&id).cloned()
    }
    fn computed(&self, of: CrmKind, field: &str, id: Id) -> Value<'_> {
        let found = self.computed.get(&(of, field.to_owned(), id));
        found.cloned().unwrap_or(Value::Nothing)
    }
}
impl Rest {
    fn of(world: &World, me: &[Id]) -> Self {
        let sees = |scope: Scope, creator: Id| scope == Scope::Workspace || me.contains(&creator);
        let mut rest = Self {
            names: world.names.clone(),
            ..Self::default()
        };
        let none: &[Id] = &[];
        let mut put = |of, field: &str, id, value| {
            rest.computed.insert((of, field.to_owned(), id), value);
        };
        type About = fn(&zack_proto::About) -> &[Id];
        let kinds: [(CrmKind, Vec<Id>, About); 3] = [
            (
                CrmKind::Contact,
                world.contacts.iter().map(|r| r.id).collect(),
                zack_proto::About::contacts,
            ),
            (
                CrmKind::Company,
                world.companies.iter().map(|r| r.id).collect(),
                zack_proto::About::companies,
            ),
            (
                CrmKind::Deal,
                world.deals.iter().map(|r| r.id).collect(),
                zack_proto::About::deals,
            ),
        ];
        for (of, ids, about) in kinds {
            for id in ids {
                let tasks = world.tasks.iter().filter(|t| {
                    t.archived.is_none()
                        && !matches!(t.status, Status::Done | Status::Canceled)
                        && sees(t.scope.unwrap(), t.creator)
                        && t.about.as_ref().map_or(none, about).contains(&id)
                });
                if let Some(day) = tasks.filter_map(|t| t.due_on).min() {
                    put(of, "next_task", id, Value::Day(day));
                }
            }
        }
        for company in &world.companies {
            let has = |all: &Option<Vec<Id>>| all.iter().flatten().any(|id| *id == company.id);
            let contacts = world.contacts.iter();
            let contacts =
                contacts.filter(|k| !k.archived && has(&k.companies) && sees(k.scope, k.creator));
            put(
                CrmKind::Company,
                "contacts",
                company.id,
                Value::Number(contacts.count() as f64),
            );
            for (name, kind) in [("open", StageKind::Open), ("won", StageKind::Won)] {
                let mut sums: BTreeMap<&str, i64> = BTreeMap::new();
                for d in &world.deals {
                    let stage = zack_proto::rules::stage(d, &world.pipelines).unwrap();
                    let counts = !d.archived
                        && stage.kind == kind
                        && has(&d.companies)
                        && sees(d.scope, d.creator);
                    if let Some(cents) = d.cents.filter(|_| counts) {
                        *sums.entry(&d.currency).or_default() += cents;
                    }
                }
                if let Some(most) = sums.values().max() {
                    put(
                        CrmKind::Company,
                        name,
                        company.id,
                        Value::Number(*most as f64),
                    );
                }
            }
        }
        rest
    }
}

/// One record twice: the row, and what a replica gets.
#[derive(Default)]
struct Both(Map<String, Json>, Map<String, Json>);
impl Both {
    fn row(&mut self, column: &str, value: Json) {
        self.0.insert(column.into(), value);
    }
    /// The same value in both. Nothing is left out of a record.
    fn put(&mut self, column: &str, name: &str, value: Json) {
        let empty = value.is_null() || value.as_array().is_some_and(Vec::is_empty);
        if !empty {
            self.1.insert(name.into(), value.clone());
        }
        self.row(column, value);
    }
    fn read<T: serde::de::DeserializeOwned>(&self) -> T {
        let json = Json::Object(self.1.clone());
        serde_json::from_value(json.clone()).unwrap_or_else(|e| panic!("{e}: {json}"))
    }
}
async fn insert(pool: &PgPool, table: &str, rows: Vec<Map<String, Json>>) {
    let columns: Vec<String> = rows[0].keys().map(|k| format!("\"{k}\"")).collect();
    let columns = columns.join(",");
    sqlx::query(&format!(
        "INSERT INTO {table}({columns}) SELECT {columns} FROM jsonb_populate_recordset(NULL::{table},$1)"
    ))
    .bind(json!(rows))
    .execute(pool)
    .await
    .unwrap_or_else(|e| panic!("{table}: {e}"));
}

struct Maker<'a> {
    dice: &'a mut Dice,
    ws: Id,
    now: Time,
    world: World,
}
impl Maker<'_> {
    fn maybe(&mut self, value: impl Into<Json>) -> Json {
        let there = self.dice.chance(65);
        if there { value.into() } else { Json::Null }
    }
    fn text(&mut self) -> Json {
        let text = *self.dice.one(TEXTS);
        self.maybe(text)
    }
    fn day(&mut self) -> Json {
        let near = self.now.date_naive() + chrono::Days::new(self.dice.below(9) as u64)
            - chrono::Days::new(4);
        let day = if self.dice.chance(40) {
            near.to_string()
        } else {
            (*self.dice.one(DAYS)).into()
        };
        self.maybe(day)
    }
    fn moment(&mut self) -> String {
        if self.dice.chance(50) {
            let past = chrono::Duration::hours(self.dice.below(24 * 15) as i64);
            return json!(self.now - past).as_str().unwrap().into();
        }
        (*self.dice.one(MOMENTS)).into()
    }
    fn at(&mut self) -> Json {
        let at = self.moment();
        self.maybe(at)
    }
    fn pick(&mut self, of: &[&str]) -> Json {
        let one = *self.dice.one(of);
        self.maybe(one)
    }
    fn id_of(&mut self, of: &[Id]) -> Json {
        let one = *self.dice.one(of);
        self.maybe(one.to_string())
    }
    fn ids(&mut self, of: &[Id]) -> Json {
        json!(self.dice.some(of, 3))
    }
    /// Its id, who made it and who sees it.
    fn start(&mut self, name: &str) -> Both {
        let mut both = Both::default();
        both.row("workspace_id", json!(self.ws));
        both.put("id", "id", json!(self.dice.id()));
        both.row("rev", json!(1));
        both.1.insert("rev".into(), json!("1"));
        let text = *self.dice.one(TEXTS);
        both.put(name, name, json!(text));
        both.put(
            "creator_id",
            "creator",
            json!(self.dice.one(&self.world.people.clone())),
        );
        let scope = if self.dice.chance(25) {
            "private"
        } else {
            "workspace"
        };
        both.put("scope", "scope", json!(scope));
        let archived = self.dice.chance(15);
        both.row(
            "archived_at",
            if archived {
                json!(self.now)
            } else {
                Json::Null
            },
        );
        both.1.insert("archived".into(), json!(archived));
        both
    }
    /// What contacts, companies and deals have in common.
    fn customer(&mut self, of: CrmKind) -> Both {
        let mut both = self.start("name");
        let (people, labels) = (self.world.people.clone(), self.world.labels.clone());
        both.put("owner_id", "owner", self.id_of(&people));
        both.put("labels", "labels", self.ids(&labels));
        both.put("source", "source", self.pick(&["hubspot", "csv"]));
        both.put("last_at", "last", self.at());
        both.put("contacted_at", "contacted", self.at());
        both.put("created_at", "created", json!(self.moment()));
        let mut own = Map::new();
        for field in self.world.fields.clone().iter().filter(|f| f.of == of) {
            if self.dice.chance(65) {
                own.insert(field.key.clone(), self.own(field.r#type));
            }
        }
        both.put("fields", "fields", Json::Object(own));
        both
    }
    fn own(&mut self, of: FieldType) -> Json {
        if self.dice.chance(12) {
            let person = self.world.people[0].to_string().to_uppercase();
            let odd = [
                json!("hello"),
                json!(3),
                json!(true),
                json!(["gold"]),
                json!([]),
                json!(""),
                json!("2026-02-31"),
                json!("2026-1-1"),
                json!("today"),
                json!("2026-12-24T25:00:00Z"),
                json!("2026-12-24T23:59:60Z"),
                json!("0000-01-01"),
                json!("platinum"),
                json!(person),
                json!("2026-12-24T10:00:00+01:00"),
            ];
            return self.dice.one(&odd).clone();
        }
        match of {
            FieldType::Number | FieldType::Money | FieldType::Percent => {
                json!(self.dice.one(NUMBERS))
            }
            FieldType::Date => json!(self.dice.one(DAYS)),
            FieldType::Moment => json!(self.dice.one(MOMENTS)),
            FieldType::Yesno => json!(self.dice.chance(50)),
            FieldType::Choice => json!(self.dice.one(OPTIONS)),
            FieldType::Choices => json!(self.dice.some(OPTIONS, 2)),
            FieldType::Person => json!(self.dice.one(&self.world.people)),
            _ => json!(self.dice.one(TEXTS)),
        }
    }
    fn place(&mut self, both: &mut Both) {
        for name in [
            "phone", "website", "linkedin", "address", "zip", "city", "country",
        ] {
            both.put(name, name, self.text());
        }
        let options = |of: &str| {
            crm_fields::find(CrmKind::Contact, of, &[])
                .unwrap()
                .options()
        };
        both.put("lifecycle", "lifecycle", self.pick(&options("lifecycle")));
        both.put("lead", "lead", self.pick(&options("lead")));
    }
    fn company(&mut self, shared: &[Id]) -> Both {
        let mut both = self.customer(CrmKind::Company);
        self.place(&mut both);
        both.put(
            "domain",
            "domain",
            self.pick(&["example.com", "a_b.example", "axb.example"]),
        );
        both.put(
            "domains",
            "domains",
            json!(self.dice.some(&["one.example", "two.example"], 2)),
        );
        both.put("industry", "industry", self.text());
        let size = *self.dice.one(&[0, 1, 2, 20, 50]);
        both.put("size", "size", self.maybe(size));
        both.put("about", "about", self.text());
        both.put(
            "parent_id",
            "parent",
            if shared.is_empty() {
                Json::Null
            } else {
                self.id_of(shared)
            },
        );
        both
    }
    fn contact(&mut self, companies: &[Id]) -> Both {
        let mut both = self.customer(CrmKind::Contact);
        self.place(&mut both);
        for name in ["role", "company", "email", "mobile", "next_step"] {
            both.put(name, name, self.text());
        }
        let day = if both.0["next_step"].is_null() {
            Json::Null
        } else {
            self.day()
        };
        both.put("next_on", "next_on", day);
        both.put("emails", "emails", json!(self.dice.some(&TEXTS[..8], 2)));
        both.put("companies", "companies", self.ids(companies));
        let projects = self.world.projects.clone();
        both.put("project_id", "project", self.id_of(&projects));
        both.put("stage", "stage", json!("lead"));
        both.put("no_mail", "no_mail", json!(self.dice.chance(30)));
        both
    }
    fn deal(&mut self, companies: &[Id], contacts: &[Id]) -> Both {
        let mut both = self.customer(CrmKind::Deal);
        let pipeline = self.dice.one(&self.world.pipelines).clone();
        let stage = self.dice.one(&pipeline.stages).clone();
        both.put("pipeline_id", "pipeline", json!(pipeline.id));
        both.put("stage_id", "stage", json!(stage.id));
        both.row("state", json!(stage.kind));
        let closed = if stage.kind == StageKind::Open {
            Json::Null
        } else {
            json!(self.moment())
        };
        both.put("closed_at", "closed", closed);
        both.put("stage_since", "stage_since", json!(self.moment()));
        let cents = *self.dice.one(&[0_i64, 1, 1050, 99_999, 333_333, -5]);
        both.put("cents", "cents", self.maybe(cents));
        both.put(
            "currency",
            "currency",
            json!(self.dice.one(&["EUR", "USD"])),
        );
        both.put("close_on", "close_on", self.day());
        both.put("companies", "companies", self.ids(companies));
        both.put("contacts", "contacts", self.ids(contacts));
        both.put(
            "priority",
            "priority",
            self.pick(&["urgent", "high", "medium", "low", "none"]),
        );
        both.put("kind", "kind", self.pick(&["new", "existing"]));
        let percent = *self.dice.one(&[0, 20, 33, 100]);
        both.put("probability", "probability", self.maybe(percent));
        for name in ["next", "about", "reason"] {
            both.put(name, name, self.text());
        }
        let projects = self.world.projects.clone();
        both.put("project_id", "project", self.id_of(&projects));
        both.put("position", "position", json!(*self.dice.one(NUMBERS)));
        both
    }
    fn task(&mut self, number: usize, companies: &[Id], contacts: &[Id], deals: &[Id]) -> Both {
        let mut both = self.start("title");
        if both.1["archived"] == json!(false) {
            both.1.remove("archived");
        }
        both.put("number", "number", json!(number + 1));
        let status = crm_fields::find(CrmKind::Task, "status", &[])
            .unwrap()
            .options();
        let status = *self.dice.one(&status);
        both.put("status", "status", json!(status));
        both.put(
            "expires_at",
            "expires_at",
            if status == "backlog" {
                json!(self.now)
            } else {
                Json::Null
            },
        );
        both.put(
            "priority",
            "priority",
            json!(self.dice.one(&["urgent", "high", "medium", "low", "none"])),
        );
        both.put("task", "task", self.pick(&["todo", "call", "email"]));
        both.put("due_on", "due_on", self.day());
        both.put("due_time", "due_time", self.pick(&["09:00", "17:30"]));
        both.put("planned_on", "planned_on", self.day());
        both.put("body", "body", self.text());
        both.put("updated_at", "updated_at", json!(self.moment()));
        let (people, projects) = (self.world.people.clone(), self.world.projects.clone());
        both.put("assignee_id", "assignee", self.id_of(&people));
        both.put("project_id", "project", self.id_of(&projects));
        let mut about = Map::new();
        for (name, of) in [
            ("contacts", contacts),
            ("companies", companies),
            ("deals", deals),
        ] {
            let ids = self.ids(of);
            both.row(&format!("about_{name}"), ids.clone());
            if ids != json!([]) {
                about.insert(name.into(), ids);
            }
        }
        if !about.is_empty() {
            both.1.insert("about".into(), Json::Object(about));
        }
        let labels = self.world.labels.clone();
        if let ids @ Json::Array(_) = self.ids(&labels)
            && ids != json!([])
        {
            both.1.insert("labels".into(), ids);
        }
        both
    }
}
fn split(all: Vec<Both>) -> (Vec<Map<String, Json>>, Vec<Both>) {
    let rows = all.iter().map(|b| b.0.clone()).collect();
    (rows, all)
}
/// What everybody sees. Only that is linked, as the server sees to it.
fn shared(all: &[Both]) -> Vec<Id> {
    let shared = all.iter().filter(|b| b.1["scope"] == "workspace");
    shared
        .map(|b| serde_json::from_value(b.1["id"].clone()).unwrap())
        .collect()
}

async fn build(pool: &PgPool, dice: &mut Dice, ws: Id, people: Vec<Id>) -> World {
    let now: Time = sqlx::query_scalar("SELECT clock_timestamp()")
        .fetch_one(pool)
        .await
        .unwrap();
    let mut world = World {
        people,
        ..World::default()
    };
    let named = |dice: &mut Dice, table: &str, more: Json| {
        let mut row = Map::new();
        let id = dice.id();
        row.insert("workspace_id".into(), json!(ws));
        row.insert("id".into(), json!(id));
        let name = format!("{} {}", dice.one(TEXTS), dice.below(1000));
        row.insert("name".into(), json!(name));
        row.extend(more.as_object().unwrap().clone());
        (table.to_owned(), id, name, row)
    };
    for n in 0..4 {
        for (table, more) in [
            (
                "projects",
                json!({"slug":format!("p-{n}"),"tier":"produkt"}),
            ),
            ("labels", json!({"color":"red"})),
        ] {
            let (_, id, name, row) = named(dice, table, more);
            insert(pool, table, vec![row]).await;
            world.names.insert(id, name);
            if table == "labels" {
                world.labels.push(id)
            } else {
                world.projects.push(id)
            }
        }
    }
    let actors: Vec<(Id, String)> =
        sqlx::query_as("SELECT id,name FROM actors WHERE workspace_id=$1")
            .bind(ws)
            .fetch_all(pool)
            .await
            .unwrap();
    world.names.extend(actors);
    for n in 0..2 {
        let kinds = ["open", "open", "open", "won", "lost"];
        let stages: Vec<Json> = kinds.iter().map(|kind| {
            let mut stage = json!({"id":dice.id(),"name":kind,"kind":kind,"probability":dice.one(&[0, 20, 40, 100])});
            if dice.chance(60) {
                stage["stale_days"] = json!(dice.one(&[0, 3, 7]));
            }
            stage
        }).collect();
        // The second one comes first.
        let (_, id, name, row) = named(dice, "", json!({"position":-n,"stages":stages}));
        insert(pool, "crm_pipelines", vec![row]).await;
        world.pipelines.push(
            serde_json::from_value(json!({"id":id,"rev":"1","name":name,"position":-n,"stages":stages,"archived":false}))
                .unwrap(),
        );
    }
    let options: Vec<Json> = OPTIONS.iter().map(|o| json!({"key":o,"name":o})).collect();
    for of in ["contact", "company", "deal"] {
        for (n, kind) in FieldType::ALL.iter().enumerate() {
            let choice = matches!(kind, FieldType::Choice | FieldType::Choices);
            let options = if choice { options.clone() } else { vec![] };
            let key = format!("own_{}", json!(kind).as_str().unwrap());
            let more = json!({"of":of,"key":key,"type":kind,"options":options,"position":n});
            let (_, id, name, row) = named(dice, "", more);
            insert(pool, "crm_fields", vec![row]).await;
            world.fields.push(
                serde_json::from_value(
                    json!({"id":id,"rev":"1","of":of,"key":key,"name":name,"type":kind,
                    "options":options,"position":n,"archived":false}),
                )
                .unwrap(),
            );
        }
    }
    let mut make = Maker {
        dice,
        ws,
        now,
        world,
    };
    let roots: Vec<Both> = (0..30).map(|_| make.company(&[])).collect();
    let parents = shared(&roots);
    let all = roots
        .into_iter()
        .chain((0..60).map(|_| make.company(&parents)));
    let (rows, all) = split(all.collect());
    insert(pool, "companies", rows).await;
    let companies = shared(&all);
    make.world.companies = all.iter().map(Both::read).collect();
    let (rows, all) = split((0..120).map(|_| make.contact(&companies)).collect());
    insert(pool, "contacts", rows).await;
    let contacts = shared(&all);
    make.world.contacts = all.iter().map(Both::read).collect();
    let (rows, all) = split((0..120).map(|_| make.deal(&companies, &contacts)).collect());
    insert(pool, "deals", rows).await;
    let deals = shared(&all);
    make.world.deals = all.iter().map(Both::read).collect();
    let all = (0..120)
        .map(|n| make.task(n, &companies, &contacts, &deals))
        .collect();
    let (rows, all) = split(all);
    insert(pool, "issues", rows).await;
    make.world.tasks = all.iter().map(Both::read).collect();
    let labels: Vec<Map<String, Json>> = make
        .world
        .tasks
        .iter()
        .flat_map(|t| {
            t.labels.iter().flatten().map(|l| {
                json!({"workspace_id":ws,"issue_id":t.id,"label_id":l})
                    .as_object()
                    .unwrap()
                    .clone()
            })
        })
        .collect();
    insert(pool, "issue_labels", labels).await;
    let mut world = make.world;
    world
        .names
        .extend(world.companies.iter().map(|r| (r.id, r.name.clone())));
    world
        .names
        .extend(world.contacts.iter().map(|r| (r.id, r.name.clone())));
    world
        .names
        .extend(world.deals.iter().map(|r| (r.id, r.name.clone())));
    world
}

/// A piece of a text, in some other way of writing.
fn piece(dice: &mut Dice) -> String {
    loop {
        let all: Vec<char> = dice.one(TEXTS).chars().collect();
        let start = dice.below(all.len());
        let long = 1 + dice.below(all.len() - start);
        let text: String = match dice.below(3) {
            0 => all.iter().collect(),
            _ => all[start..start + long].iter().collect(),
        };
        let text = if dice.chance(30) {
            text.to_uppercase()
        } else {
            text
        };
        if !zack_proto::rules::fold(text.trim()).is_empty() {
            return text;
        }
    }
}
fn rule(dice: &mut Dice, field: Known<'_>, world: &World) -> Json {
    let is = *dice.one(field.holds().asks());
    let one = |dice: &mut Dice| -> Json {
        let id = |dice: &mut Dice, of: &[Id]| json!(dice.one(of));
        match field.holds() {
            Holds::Text | Holds::Long | Holds::Mail | Holds::Phone | Holds::Link | Holds::Texts => {
                json!(piece(dice))
            }
            Holds::Number | Holds::Money | Holds::Percent => json!(dice.one(NUMBERS)),
            Holds::Yesno => json!(dice.chance(50)),
            Holds::Choice | Holds::Choices => match field {
                Known::Own(_) if dice.chance(20) => json!("platinum"),
                _ => json!(dice.one(&field.options())),
            },
            Holds::Date | Holds::Moment if matches!(is, Is::LastDays | Is::NextDays) => {
                json!(dice.below(12))
            }
            // So many days ago, or ahead.
            Holds::Date | Holds::Moment
                if matches!(is, Is::Before | Is::After) && dice.chance(30) =>
            {
                json!(dice.below(12))
            }
            Holds::Date | Holds::Moment if dice.chance(25) => json!("today"),
            Holds::Date | Holds::Moment => json!(dice.one(DAYS)),
            Holds::One(what) | Holds::Many(what) => match what {
                Points::Person if dice.chance(40) => json!("me"),
                Points::Person => id(dice, &world.people),
                Points::Project => id(dice, &world.projects),
                Points::Label => id(dice, &world.labels),
                Points::Pipeline => json!(dice.one(&world.pipelines).id),
                Points::Stage => json!(dice.one(&dice_stages(world)).id),
                Points::Company => json!(dice.one(&world.companies).id),
                Points::Contact => json!(dice.one(&world.contacts).id),
                Points::Deal => json!(dice.one(&world.deals).id),
            },
        }
    };
    let mut rule = json!({"field":field.name(),"is":is});
    match is {
        is if zack_proto::rules::takes_nothing(is) => {}
        Is::Between => rule["value"] = json!([one(dice), one(dice)]),
        Is::AnyOf | Is::NoneOf | Is::Contains | Is::NotContains | Is::Starts if dice.chance(60) => {
            let many = 1 + dice.below(4);
            rule["value"] = json!((0..many).map(|_| one(dice)).collect::<Vec<_>>());
        }
        _ => rule["value"] = one(dice),
    }
    if dice.chance(30) {
        rule["or_empty"] = json!(dice.chance(80));
    }
    rule
}
fn dice_stages(world: &World) -> Vec<DealStage> {
    world
        .pipelines
        .iter()
        .flat_map(|p| p.stages.clone())
        .collect()
}

fn number(name: &str, other: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(other)
}
async fn compare(of: CrmKind) {
    let url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://zack:zack@127.0.0.1:54517/zack_v2".into());
    let admin = PgPoolOptions::new()
        .max_connections(2)
        .connect(&url)
        .await
        .expect("local Postgres");
    let migrations = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
    zack_core::run_migrations(&admin, &migrations)
        .await
        .unwrap();
    let seed = number("CRM_RULES_SEED", 20_261_229) ^ ((of as u64) << 32);
    let mut dice = Dice(seed);
    let ada = common::workspace(&admin).await;
    let ws = ada.workspace;
    let others: Vec<Id> = sqlx::query_scalar(
        "INSERT INTO actors(workspace_id,name,handle,kind,owner_id,slack_zone)
         VALUES($1,'Émil','bob','human',NULL,'America/Sao_Paulo'),($1,'ada''s agent','robot','agent',$2,'UTC') RETURNING id",
    )
    .bind(ws)
    .bind(ada.actor)
    .fetch_all(&admin)
    .await
    .unwrap();
    sqlx::query("UPDATE actors SET digest_zone='Europe/Berlin' WHERE id=$1")
        .bind(ada.actor)
        .execute(&admin)
        .await
        .unwrap();
    let (bob, robot) = (others[0], others[1]);
    let connect =
        "INSERT INTO connections(workspace_id,actor_id,device_label,client_id,proof_public_key)
        VALUES($1,$2,'test','test','') RETURNING id";
    let connection: Id = sqlx::query_scalar(connect)
        .bind(ws)
        .bind(bob)
        .fetch_one(&admin)
        .await
        .unwrap();
    let bobs = AuthContext {
        actor: bob,
        connection,
        ..ada
    };
    let world = build(&admin, &mut dice, ws, vec![ada.actor, bob, robot]).await;

    let options: sqlx::postgres::PgConnectOptions = url.parse().unwrap();
    let options = options.options([("role", "zack_runtime")]);
    let runtime = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap();
    let (mut mixed, mut asked) = (0, HashMap::<String, usize>::new());
    let cases = number("CRM_RULES_CASES", 300);
    for (auth, circle, zone) in [
        (ada, vec![ada.actor, robot], "Europe/Berlin"),
        (bobs, vec![bob], "America/Sao_Paulo"),
    ] {
        let clock = Clock::load(&admin, zone).await;
        let rest = Rest::of(&world, &circle);
        let mut tx = runtime.begin().await.unwrap();
        scope_tx(&mut tx, ws, Some(auth.actor)).await.unwrap();
        let viewer = Viewer::load(&mut tx, auth).await.unwrap();
        let setup = Setup::load(&mut tx, &viewer).await.unwrap();
        assert_eq!(setup.zone, zone);
        assert_eq!(setup.fields.len(), world.fields.len());
        let seen = Seen {
            me: auth.actor,
            now: setup.now,
            zone: &clock,
            fields: &world.fields,
            pipelines: &world.pipelines,
            others: &rest,
        };
        let records: Vec<Record> = match of {
            CrmKind::Contact => world.contacts.iter().map(Record::from).collect(),
            CrmKind::Company => world.companies.iter().map(Record::from).collect(),
            CrmKind::Deal => world.deals.iter().map(Record::from).collect(),
            CrmKind::Task => world.tasks.iter().map(Record::from).collect(),
        };
        let sees = |r: &Record| {
            let (scope, creator) = match r {
                Record::Contact(r) => (r.scope, r.creator),
                Record::Company(r) => (r.scope, r.creator),
                Record::Deal(r) => (r.scope, r.creator),
                Record::Task(r) => (r.scope.unwrap(), r.creator),
            };
            scope == Scope::Workspace || circle.contains(&creator)
        };
        let records: Vec<Record> = records.into_iter().filter(sees).collect();
        let fields = crm_fields::all(of, &world.fields);
        let filters: Vec<Known> = fields.iter().copied().filter(Known::filters).collect();
        let sorts: Vec<Known> = fields.iter().copied().filter(Known::sorts).collect();
        // Each question to each field at least once, then whatever comes.
        for case in 0..cases / 2 + filters.len() as u64 {
            let groups: Vec<Json> = match filters.get(case as usize) {
                Some(field) => vec![json!({"all":[rule(&mut dice, *field, &world)]})],
                None => (0..dice.below(4))
                    .map(|_| {
                        let all = (0..dice.below(4)).map(|_| {
                            let field = *dice.one(&filters);
                            rule(&mut dice, field, &world)
                        });
                        json!({"all":all.collect::<Vec<_>>()})
                    })
                    .collect(),
            };
            let sort: Vec<Json> = match sorts.get(case as usize) {
                Some(field) => vec![json!({"field":field.name(),"down":dice.chance(50)})],
                None => (0..dice.below(4))
                    .map(|_| json!({"field":dice.one(&sorts).name(),"down":dice.chance(50)}))
                    .collect(),
            };
            let words = 1 + dice.below(2);
            let text = (dice.chance(20)).then(|| {
                (0..words)
                    .map(|_| piece(&mut dice))
                    .collect::<Vec<_>>()
                    .join(" ")
            });
            let told = json!({"any":groups,"sort":sort,"text":text});
            let rules: Rules = serde_json::from_value(json!({"any":groups})).unwrap();
            let sort: Vec<Sort> = serde_json::from_value(json!(sort)).unwrap();
            for rule in rules.any.iter().flat_map(|g| &g.all) {
                *asked.entry(format!("{:?}", rule.is)).or_default() += 1;
            }

            let plan = Plan::new(of, Some(&rules), text.as_deref(), &seen)
                .unwrap_or_else(|w| panic!("{w:?} {told}"));
            let mut fit: Vec<Record> = records
                .iter()
                .copied()
                .filter(|r| plan.fits(*r, &seen))
                .collect();
            Order::new(of, Some(&sort), &world.fields)
                .unwrap()
                .sort(&mut fit, &seen);
            let expected: Vec<Id> = fit.iter().map(|r| r.id()).collect();
            mixed += usize::from(!expected.is_empty() && expected.len() < records.len());

            let query = Query::new(
                of,
                Some(&rules),
                Some(&sort),
                text.as_deref(),
                &viewer,
                &setup,
            )
            .unwrap();
            let (mut found, mut after) = (vec![], None::<Place>);
            let limit = *dice.one(&[17, 40, 100]);
            loop {
                let page = query
                    .page(&mut tx, &format!("{}.rev", query.alias), limit, after)
                    .await;
                let page = page.unwrap_or_else(|e| panic!("{e:?} seed {seed} case {case} {told}"));
                assert!(
                    page.rows.is_empty() || page.total as usize == expected.len(),
                    "total, case {case} {told}"
                );
                found.extend(page.ids());
                let Some(next) = page.next else { break };
                // As a cursor carries it.
                after = Some(serde_json::from_value(json!(next)).unwrap());
            }
            if found != expected {
                let name = |id: &Id| world.names.get(id).cloned().unwrap_or_default();
                let more: Vec<_> = found
                    .iter()
                    .filter(|i| !expected.contains(i))
                    .map(|i| (i, name(i)))
                    .collect();
                let less: Vec<_> = expected
                    .iter()
                    .filter(|i| !found.contains(i))
                    .map(|i| (i, name(i)))
                    .collect();
                let at = found.iter().zip(&expected).position(|(a, b)| a != b);
                let show = |id: Option<&Id>| {
                    let record = fit.iter().find(|r| Some(&r.id()) == id);
                    record.map(|r| {
                        told["sort"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|s| {
                                let field = crm_fields::find(
                                    of,
                                    s["field"].as_str().unwrap(),
                                    &world.fields,
                                )
                                .unwrap();
                                format!("{:?}", r.value(field, &seen))
                            })
                            .collect::<Vec<_>>()
                    })
                };
                panic!(
                    "seed {seed} case {case} {told}\nonly in SQL: {more:?}\nonly in memory: {less:?}\nfirst other place: {at:?}, SQL {:?}, memory {:?}",
                    show(at.map(|n| &found[n])),
                    show(at.map(|n| &expected[n])),
                );
            }
        }
    }
    println!("{of:?}: {mixed} cases found some and left out others, {asked:?}");
    assert!(mixed > 150, "the rules are too easy: {mixed}");
}

#[tokio::test]
async fn contacts_are_found_the_same_way() {
    compare(CrmKind::Contact).await;
}
#[tokio::test]
async fn companies_are_found_the_same_way() {
    compare(CrmKind::Company).await;
}
#[tokio::test]
async fn deals_are_found_the_same_way() {
    compare(CrmKind::Deal).await;
}
#[tokio::test]
async fn tasks_are_found_the_same_way() {
    compare(CrmKind::Task).await;
}
