//! One row of the other program as a record of Zack, before anybody looks whether it is here already.
use super::Run;
use super::settle::{columns, owns};
use super::values::{self, Clock, Way};
use crate::access::wire;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use zack_proto::{same::core as bare, *};

/// What every row of a run needs to be understood.
pub(super) struct Sense {
    pub clock: Clock,
    pub currency: String,
    /// Column to field, for the kind that is being read, and which one counts first of several that go
    /// into the same field.
    pub fields: HashMap<String, (usize, String, Way)>,
    /// Who the people there are here, and how they are called.
    pub people: HashMap<String, (Option<Id>, String)>,
    pub own: HashMap<(CrmKind, String), (FieldType, Vec<FieldOption>)>,
    pub pipes: Vec<Pipe>,
}
/// A pipeline there with what it is here.
pub(super) struct Pipe {
    /// Its id there or `name:` and the name in a file.
    pub outside: String,
    pub id: Id,
    /// By their ids there. `+open` is where a deal begins that says no stage.
    pub stages: Vec<(String, Id, StageKind)>,
}
impl Sense {
    pub fn reads(run: &Run, of: ImportKind) -> HashMap<String, (usize, String, Way)> {
        let mine = columns(run, of).into_iter().enumerate();
        mine.map(|(n, c)| (c.column.clone(), (n, c.field.clone(), c.way)))
            .collect()
    }
}

/// A record that something points at.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum To {
    Id(String),
    /// Only a file names a company instead of its id.
    Name(String),
}
#[derive(Default)]
pub(super) struct Shaped {
    /// The columns of the table here. What is empty there is left out.
    pub cols: Map<String, Value>,
    pub own: Map<String, Value>,
    /// Column here, what it points at, in order.
    pub refs: Vec<(&'static str, ImportKind, Vec<To>)>,
    /// The stage of a deal with everything that follows from it.
    pub stage: Map<String, Value>,
    /// Columns that nobody said there: what a new record needs, or a guess. They only fill what is
    /// empty here.
    pub weak: Vec<&'static str>,
    /// What says who it is: `m:` an address, `d:` a domain, `n:` a name, `c:` a name
    /// without its legal form.
    pub keys: Vec<String>,
    /// Other ids there that became this one.
    pub merged: Vec<String>,
    pub created: Option<Time>,
    pub problems: Vec<(ImportWhy, Option<String>)>,
    /// Without it the record stays there.
    pub out: Option<ImportWhy>,
}

struct Cells<'a> {
    /// Usually one. The first one counts, and a list takes all.
    by_field: HashMap<&'a str, Vec<(&'a str, Way)>>,
    clock: &'a Clock,
    problems: Vec<(ImportWhy, Option<String>)>,
}
impl Cells<'_> {
    fn has(&self, field: &str) -> Option<&str> {
        Some(self.by_field.get(field)?.first()?.0)
    }
    /// Text with at most so many characters. Only a long one tells that it was cut.
    fn text(&mut self, field: &str, most: usize) -> Option<String> {
        let cell = values::clean(self.has(field)?);
        // A name stands in one line, so that it is found again by it.
        let line = (field == "name").then(|| cell.split_whitespace().collect::<Vec<_>>().join(" "));
        let (text, short) = values::cut(line.as_deref().unwrap_or(cell), most);
        if short && most >= 1000 {
            self.problems.push((ImportWhy::Cut, None));
        }
        Some(text).filter(|t| !t.is_empty())
    }
    fn read<T>(&mut self, field: &str, how: impl Fn(&str, Way, &Clock) -> Option<T>) -> Option<T> {
        let (cell, way) = *self.by_field.get(field)?.first()?;
        let value = how(cell, way, self.clock);
        if value.is_none() {
            self.problems
                .push((ImportWhy::BadValue, Some(field.to_owned())));
        }
        value
    }
    fn list(&self, field: &str) -> Vec<String> {
        let cells = self.by_field.get(field).into_iter().flatten();
        let all = cells.flat_map(|(cell, _)| values::parts(cell));
        all.map(str::to_owned).collect()
    }
    /// The records that this one points at, the main one first.
    fn to(&self, field: &str, main: &str) -> Vec<To> {
        let mut all = self.list(main);
        for id in self.list(field) {
            if !all.contains(&id) {
                all.push(id);
            }
        }
        all.into_iter().map(To::Id).collect()
    }
}
/// Fields that hold several, so two columns for one of them say it together.
const LISTS: [&str; 10] = [
    "email",
    "emails",
    "domains",
    "companies",
    "main_company",
    "contacts",
    "deals",
    "merged",
    "to",
    "attendees",
];
fn put<T: serde::Serialize>(cols: &mut Map<String, Value>, name: &str, value: Option<T>) {
    if let Some(value) = value {
        cols.insert(name.into(), json!(value));
    }
}

pub(super) fn shape(sense: &Sense, of: ImportKind, data: &Map<String, Value>) -> Shaped {
    let mut filled: Vec<(usize, &str, &str, Way)> = vec![];
    for (column, cell) in data {
        let to = match column.strip_prefix('=') {
            Some(field) => Some((0, field, Way::default())),
            None => sense
                .fields
                .get(column)
                .map(|(n, field, way)| (*n, &**field, *way)),
        };
        if let (Some((n, field, way)), Some(cell)) =
            (to, cell.as_str().filter(|c| !c.trim().is_empty()))
        {
            filled.push((n, field, cell, way));
        }
    }
    filled.sort_by_key(|(n, ..)| *n);
    let mut by_field: HashMap<&str, Vec<(&str, Way)>> = HashMap::new();
    let mut problems = vec![];
    for (_, field, cell, way) in filled {
        let held = by_field.entry(field).or_default();
        let other = |first: &(&str, Way)| values::name_key(first.0) != values::name_key(cell);
        // When it was made says less than when it happened, and is no other value for it.
        if held.first().is_some_and(other) && !LISTS.contains(&field) && field != "at" {
            problems.push((ImportWhy::Second, Some(field.to_owned())));
        }
        held.push((cell, way));
    }
    let mut cells = Cells {
        by_field,
        clock: &sense.clock,
        problems,
    };
    let mut out = match of {
        ImportKind::Contact => contact(sense, &mut cells),
        ImportKind::Company => company(sense, &mut cells, data),
        ImportKind::Deal => deal(sense, &mut cells),
        ImportKind::Note => note(sense, &mut cells),
        ImportKind::Task => task(sense, &mut cells),
        ImportKind::Pipeline | ImportKind::Field => Shaped::default(),
    };
    if let Some(of) = owns(of) {
        let own: Vec<_> = cells
            .by_field
            .iter()
            .filter_map(|(f, all)| {
                let (cell, way) = all.first()?;
                Some((f.strip_prefix("fields.")?, *cell, *way))
            })
            .collect();
        for (key, cell, way) in own {
            let Some((kind, options)) = sense.own.get(&(of, key.to_owned())) else {
                continue;
            };
            match values::own(*kind, options, cell, way, &sense.clock) {
                Some(value) => drop(out.own.insert(key.into(), json!(value))),
                None => cells
                    .problems
                    .push((ImportWhy::BadValue, Some(format!("fields.{key}")))),
            }
        }
    }
    if data.contains_key("=twice") {
        out.out = Some(ImportWhy::Twice);
    }
    out.created = cells.read("created", values::moment);
    out.merged = cells.list("merged");
    out.problems.append(&mut cells.problems);
    out
}
/// The person here, or nobody.
fn owner(sense: &Sense, cells: &Cells, field: &str) -> Option<Id> {
    sense.people.get(cells.has(field)?)?.0
}
fn places(cells: &mut Cells, cols: &mut Map<String, Value>) {
    for (name, most) in [
        ("address", 300),
        ("zip", 30),
        ("city", 160),
        ("country", 160),
    ] {
        put(cols, name, cells.text(name, most));
    }
    put(cols, "phone", cells.text("phone", 60));
    put(cols, "website", cells.text("website", 500));
}

fn contact(sense: &Sense, cells: &mut Cells) -> Shaped {
    let mut out = Shaped::default();
    let mut mails: Vec<String> = vec![];
    for field in ["email", "emails"] {
        for mail in cells.list(field).iter().filter_map(|m| values::mail(m)) {
            if !mails.iter().any(|m| m.eq_ignore_ascii_case(&mail)) {
                mails.push(mail);
            }
        }
    }
    let both: Vec<String> = ["first_name", "last_name"]
        .iter()
        .filter_map(|f| cells.text(f, 90))
        .collect();
    let name = Some(both.join(" "))
        .filter(|n| !n.is_empty())
        .or_else(|| cells.text("name", 180));
    if name.is_none() {
        out.weak.push("name");
    }
    let before_at = || {
        Some(
            mails
                .first()?
                .split('@')
                .next()?
                .chars()
                .take(180)
                .collect(),
        )
    };
    let name = name
        .or_else(before_at)
        .or_else(|| cells.text("company", 160));
    if name.is_none() {
        out.out = Some(ImportWhy::NoName);
    }
    put(&mut out.cols, "name", name);
    places(cells, &mut out.cols);
    put(&mut out.cols, "company", cells.text("company", 160));
    put(&mut out.cols, "mobile", cells.text("mobile", 60));
    put(&mut out.cols, "role", cells.text("role", 160));
    put(&mut out.cols, "linkedin", cells.text("linkedin", 500));
    put(&mut out.cols, "owner_id", owner(sense, cells, "owner"));
    if cells.has("no_mail").and_then(values::yes) == Some(true) {
        out.cols.insert("no_mail".into(), true.into());
    }
    out.keys = mails
        .iter()
        .map(|m| format!("m:{}", m.to_lowercase()))
        .collect();
    let mut mails = mails.into_iter();
    put(&mut out.cols, "email", mails.next());
    put(
        &mut out.cols,
        "emails",
        Some(mails.take(20).collect::<Vec<_>>()).filter(|m| !m.is_empty()),
    );
    let mut companies = cells.to("companies", "main_company");
    if companies.is_empty() {
        companies.extend(cells.has("company").map(|n| To::Name(values::name_key(n))));
    }
    out.refs.push(("companies", ImportKind::Company, companies));
    out
}
fn company(sense: &Sense, cells: &mut Cells, data: &Map<String, Value>) -> Shaped {
    let mut out = Shaped::default();
    let site = cells.has("domain").or_else(|| cells.has("website"));
    let domain = site.and_then(values::domain);
    let mut domains: Vec<String> = cells
        .list("domains")
        .iter()
        .filter_map(|d| values::domain(d))
        .collect();
    domains.retain(|d| Some(d) != domain.as_ref());
    domains.truncate(20);
    let name = cells.text("name", 180);
    if name.is_none() {
        out.weak.push("name");
    }
    // Only a guess from the address of somebody who works there.
    if data.contains_key("=domain") {
        out.weak.push("domain");
    }
    let name = name.or_else(|| domain.clone().map(|d| d.chars().take(180).collect()));
    if name.is_none() {
        out.out = Some(ImportWhy::NoName);
    }
    out.keys = domain
        .iter()
        .chain(&domains)
        .map(|d| format!("d:{d}"))
        .collect();
    if let Some(name) = &name {
        out.keys.push(format!("n:{}", values::name_key(name)));
        out.keys.push(format!("c:{}", bare(name)));
    }
    put(&mut out.cols, "name", name);
    put(&mut out.cols, "domain", domain);
    put(
        &mut out.cols,
        "domains",
        Some(domains).filter(|d| !d.is_empty()),
    );
    places(cells, &mut out.cols);
    put(&mut out.cols, "about", cells.text("about", 4000));
    put(&mut out.cols, "owner_id", owner(sense, cells, "owner"));
    out
}
fn deal(sense: &Sense, cells: &mut Cells) -> Shaped {
    let mut out = Shaped::default();
    let name = cells.text("name", 180);
    if name.is_none() {
        out.out = Some(ImportWhy::NoName);
    }
    put(&mut out.cols, "name", name);
    put(
        &mut out.cols,
        "cents",
        cells.read("amount", |c, w, _| values::cents(c, w)),
    );
    let currency = cells
        .has("currency")
        .map(|c| c.trim().to_uppercase())
        .filter(|c| is_currency(c));
    if currency.is_none() {
        out.weak.push("currency");
    }
    out.cols.insert(
        "currency".into(),
        currency.unwrap_or_else(|| sense.currency.clone()).into(),
    );
    put(&mut out.cols, "owner_id", owner(sense, cells, "owner"));
    let close: Option<Time> = cells.read("close_on", values::moment);
    put(
        &mut out.cols,
        "close_on",
        cells.read("close_on", values::date),
    );
    put(&mut out.cols, "next", cells.text("next", 1000));
    put(&mut out.cols, "about", cells.text("about", 4000));
    let mut companies = cells.to("companies", "main_company");
    if companies.is_empty() {
        companies.extend(cells.has("company").map(|n| To::Name(values::name_key(n))));
    }
    out.refs.push(("companies", ImportKind::Company, companies));
    out.refs
        .push(("contacts", ImportKind::Contact, cells.to("contacts", "")));
    // Which pipeline and stage. The id of a stage is there once for each pipeline.
    let named = cells.has("pipeline").unwrap_or_default();
    let by_name = format!("name:{}", values::squeezed(named));
    let pipe = sense
        .pipes
        .iter()
        .find(|p| p.outside == named || p.outside == by_name);
    let stage = cells.has("stage").unwrap_or_default();
    let pipe = pipe.or_else(|| {
        sense
            .pipes
            .iter()
            .find(|p| p.stages.iter().any(|(o, ..)| o == stage))
    });
    let Some(pipe) = pipe.or(sense.pipes.first()) else {
        out.out = out.out.or(Some(ImportWhy::Missing));
        out.problems
            .push((ImportWhy::Missing, Some(format!("pipeline {named}"))));
        return out;
    };
    let small = values::squeezed(stage);
    let found = pipe.stages.iter().find(|(o, ..)| o == stage || *o == small);
    if found.is_none() && !stage.is_empty() {
        out.problems
            .push((ImportWhy::Missing, Some(format!("stage {stage}"))));
    }
    if found.is_none() {
        // Where a new one begins says nothing about one that is here.
        out.weak.push("stage_id");
    }
    let first = || pipe.stages.iter().find(|(o, ..)| o == "+open");
    let Some((_, stage, kind)) = found.or_else(first) else {
        out.out = Some(ImportWhy::Missing);
        return out;
    };
    let created = cells.read("created", values::moment);
    let now = chrono::Utc::now();
    let closed = close.or(created).unwrap_or(now).min(now);
    let since = cells.read("stage_since", values::moment);
    let since = since.unwrap_or(if *kind == StageKind::Open {
        created.unwrap_or(now)
    } else {
        closed
    });
    put(
        &mut out.cols,
        "reason",
        match kind {
            StageKind::Open => None,
            StageKind::Won => cells.text("won", 1000),
            StageKind::Lost => cells.text("lost", 1000),
        },
    );
    out.stage = Map::from_iter([
        ("pipeline_id".to_owned(), json!(pipe.id)),
        ("stage_id".to_owned(), json!(stage)),
        ("state".to_owned(), json!(kind)),
        (
            "closed_at".to_owned(),
            json!((*kind != StageKind::Open).then_some(closed)),
        ),
        ("stage_since".to_owned(), json!(since)),
    ]);
    out
}
fn priority(cell: &str) -> Option<Priority> {
    Some(match values::squeezed(cell).as_str() {
        "high" | "hoch" => Priority::High,
        "medium" | "mittel" => Priority::Medium,
        "low" | "niedrig" => Priority::Low,
        "urgent" | "dringend" => Priority::Urgent,
        _ => return None,
    })
}
fn about(cells: &Cells, names: [&'static str; 3]) -> Vec<(&'static str, ImportKind, Vec<To>)> {
    let [contacts, companies, deals] = names;
    vec![
        (contacts, ImportKind::Contact, cells.to("contacts", "")),
        (companies, ImportKind::Company, cells.to("companies", "")),
        (deals, ImportKind::Deal, cells.to("deals", "")),
    ]
}
fn note(sense: &Sense, cells: &mut Cells) -> Shaped {
    let mut out = Shaped::default();
    let kind = match cells.has("kind").map(values::squeezed).as_deref() {
        Some("call" | "anruf") => NoteKind::Call,
        Some("email" | "mail" | "incomingemail" | "forwardedemail") => NoteKind::Email,
        Some("meeting" | "termin" | "besprechung") => NoteKind::Meeting,
        said => {
            if said.is_none() {
                out.weak.push("kind");
            }
            NoteKind::Note
        }
    };
    let title = cells.text("title", 300);
    let text = cells.text("text", 20_000);
    if title.is_none() && text.is_none() {
        // A call without a word still happened.
        match kind {
            NoteKind::Note => out.out = Some(ImportWhy::NoName),
            _ => {
                out.cols.insert("title".into(), json!(wire(&kind)));
                out.weak.push("title");
            }
        }
    }
    put(&mut out.cols, "title", title);
    if text.is_none() {
        out.weak.push("text");
    }
    out.cols
        .insert("text".into(), text.unwrap_or_default().into());
    out.cols.insert("kind".into(), json!(kind));
    let at = cells
        .read("at", values::moment)
        .or_else(|| cells.read("created", values::moment));
    if at.is_none() {
        out.weak.push("at");
    }
    out.cols
        .insert("at".into(), json!(at.unwrap_or_else(chrono::Utc::now)));
    put(&mut out.cols, "outcome", cells.text("outcome", 80));
    let direction = cells
        .has("direction")
        .and_then(|d| match values::squeezed(d).as_str() {
            "inbound" | "incomingemail" | "in" | "eingehend" => Some(Direction::In),
            "outbound" | "email" | "forwardedemail" | "out" | "ausgehend" => Some(Direction::Out),
            _ => None,
        });
    put(&mut out.cols, "direction", direction);
    let long = |cell: &str, way, _: &Clock| values::number(cell, way).filter(|n| *n >= 0.0);
    let minutes = cells.read("minutes", long);
    let minutes = minutes.or_else(|| Some((cells.read("milliseconds", long)? / 60_000.0).ceil()));
    put(
        &mut out.cols,
        "minutes",
        minutes.map(|m| m.min(10_000.0) as i64),
    );
    let author = owner(sense, cells, "author");
    put(&mut out.cols, "author_id", author);
    // Whoever wrote it and is not here keeps the name.
    let writer = cells.has("author").filter(|_| author.is_none());
    let name = || Some(sense.people.get(writer?)?.1.clone());
    let from = cells
        .has("from")
        .map(|f| values::cut(f, 254).0)
        .or_else(name);
    if cells.has("from").is_none() {
        out.weak.push("sender");
    }
    put(&mut out.cols, "sender", from.filter(|f| !f.is_empty()));
    let to: Vec<String> = cells
        .list("to")
        .iter()
        .map(|t| values::cut(t, 254).0)
        .take(100)
        .collect();
    put(
        &mut out.cols,
        "receivers",
        Some(to).filter(|t| !t.is_empty()),
    );
    let there: Vec<String> = cells
        .list("attendees")
        .iter()
        .map(|t| values::cut(t, 180).0)
        .take(50)
        .collect();
    put(
        &mut out.cols,
        "attendees",
        Some(there).filter(|t| !t.is_empty()),
    );
    out.refs = about(cells, ["contacts", "companies", "deals"]);
    out
}
fn task(sense: &Sense, cells: &mut Cells) -> Shaped {
    let mut out = Shaped::default();
    let text = cells.text("text", 20_000);
    let first = || {
        text.as_deref()?
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .map(|l| values::cut(l, 180).0)
    };
    let title = cells.text("title", 180).or_else(first);
    if title.is_none() {
        out.out = Some(ImportWhy::NoName);
    }
    put(&mut out.cols, "title", title);
    put(&mut out.cols, "body", text);
    let status = cells.has("status").map(values::squeezed);
    let status = match status.as_deref() {
        Some("completed" | "done" | "erledigt" | "abgeschlossen" | "true" | "yes" | "ja") => {
            Status::Done
        }
        // Work in progress has somebody at it, and nobody here is.
        said => {
            if said.is_none() {
                out.weak.push("status");
            }
            Status::Todo
        }
    };
    out.cols.insert("status".into(), json!(status));
    put(
        &mut out.cols,
        "priority",
        cells.has("priority").and_then(priority),
    );
    let kind = match cells.has("task").map(values::squeezed).as_deref() {
        Some("call" | "anruf") => TaskKind::Call,
        Some("email" | "mail") => TaskKind::Email,
        said => {
            if said.is_none() {
                out.weak.push("task");
            }
            TaskKind::Todo
        }
    };
    out.cols.insert("task".into(), json!(kind));
    put(&mut out.cols, "assignee_id", owner(sense, cells, "owner"));
    if let Some(due) = cells.read("due", values::moment) {
        let due = sense.clock.shows(due);
        out.cols.insert("due_on".into(), json!(due.date()));
        let time = Some(due.format("%H:%M").to_string()).filter(|t| t != "00:00");
        out.cols.insert("due_time".into(), json!(time));
    }
    out.refs = about(cells, ["about_contacts", "about_companies", "about_deals"]);
    out
}
/// The name of a record for the list of problems.
pub(super) fn called(shaped: &Shaped) -> Option<String> {
    let name = shaped
        .cols
        .get("name")
        .or_else(|| shaped.cols.get("title"))?;
    Some(values::cut(name.as_str()?, 180).0)
}
