//! Bringing customers in and making one of two, with made up answers. For pictures.
use super::*;
use crate::model::wire_id;
use crate::state::crm_import::{Do as Bring, Table, Unclear};
use crate::state::crm_merge::Do as Merge;
use serde_json::{Value, json};
use zack_proto::ImportKind;

const RUN: &str = "00000000-0000-0000-0000-000000000077";

fn bring(s: &mut State, act: Bring) {
    at(s, [Act::Crm(CrmAct::Import(act))]);
}
fn merging(s: &mut State, act: Merge) {
    at(s, [Act::Crm(CrmAct::Merge(act))]);
}
fn run(state: &str, more: Value) -> Value {
    let mut run = json!({"id": RUN, "source": "hubspot", "state": state, "account": "4471201",
        "by": "00000000-0000-0000-0000-000000000001", "at": "2026-12-27T09:00:00Z",
        "counts": [], "people": [], "columns": [], "problems": [], "problems_count": 0});
    if let (Some(run), Some(more)) = (run.as_object_mut(), more.as_object()) {
        run.extend(more.clone());
    }
    run
}
fn count(of: &str, all: u32, done: u32, new: u32, changed: u32, left_out: u32) -> Value {
    json!({"of": of, "all": all, "done": done, "new": new, "changed": changed,
        "same": all.saturating_sub(new + changed + left_out), "left_out": left_out})
}
/// What a large account looks like: `done` out of a hundred of every kind are through.
fn counts(done: u32) -> Value {
    let one = |of, all: u32, new, changed, left_out| {
        count(of, all, all * done / 100, new, changed, left_out)
    };
    json!([
        one("contact", 4180, 4012, 41, 3),
        one("company", 1240, 1198, 12, 0),
        one("deal", 386, 386, 0, 0),
        one("note", 12630, 12630, 0, 0),
        one("task", 214, 214, 0, 0),
        one("pipeline", 2, 1, 1, 0),
        one("field", 14, 9, 0, 0),
    ])
}
fn people(s: &State) -> Value {
    let first = s.db.who.iter().find(|w| w.human && !w.gone);
    let is = first.map(|w| wire_id(&s.db.lasting_person(&w.id)));
    json!([
        {"outside": "41000001", "name": "Mia Sample", "email": "mia.sample@example.com",
            "is": is, "records": 2140},
        {"outside": "41000002", "name": "Jon Placeholder", "email": "jon@example.com",
            "records": 388},
        {"outside": "41000003", "name": "Former Colleague", "records": 12},
    ])
}
fn columns() -> Value {
    let one = |of: &str, column: &str, field: &str, samples: [&str; 3], guessed: bool| {
        json!({"of": of, "column": column, "field": field, "samples": samples,
            "guessed": guessed})
    };
    json!([
        one(
            "contact",
            "Email",
            "email",
            ["ada@example.com", "bo@example.com", "cy@example.com"],
            false
        ),
        one(
            "contact",
            "Kundennummer",
            "fields.kundennummer",
            ["K-1001", "K-1002", "K-1003"],
            true
        ),
        one(
            "contact",
            "Lead Source",
            "source",
            ["Trade fair", "Website", "Referral"],
            true
        ),
        one(
            "company",
            "Company name",
            "name",
            ["Northwind GmbH", "Fjord AS", "Atlas Ltd"],
            false
        ),
        one(
            "company",
            "Annual Revenue",
            "-",
            ["1200000", "350000", ""],
            true
        ),
        one(
            "deal",
            "Terminals",
            "fields.terminals",
            ["4", "12", "1"],
            true
        ),
    ])
}
fn problems() -> Value {
    json!([
        {"of": "contact", "outside": "77", "name": "Ada Example",
            "why": "several_fit", "says": ""},
        {"of": "company", "outside": "12", "name": "Northwind GmbH & Co. KG",
            "why": "kept_here", "with": "city", "says": ""},
        {"of": "contact", "outside": "91", "why": "no_name", "says": ""},
    ])
}
fn everything(s: &State, done: u32) -> Value {
    json!({"counts": counts(done), "people": people(s), "columns": columns(),
        "problems": problems(), "problems_count": 3})
}
fn heard(s: &mut State, said: Value) {
    s.import_heard(Ok(said));
}
fn key_list(with: bool) -> Value {
    let keys = match with {
        true => json!([{"key_ref": {"ref": "hubspot/TOKEN", "version": "1"}}]),
        false => json!([]),
    };
    json!({"items": [{"keys": keys}]})
}
/// On the page, with what the server told of runs and keys.
fn page(s: &mut State, runs: Vec<Value>, key: bool) {
    at(s, [Act::Go(Screen::CrmImport)]);
    heard(s, json!({ "runs": runs }));
    heard(s, key_list(key));
}
fn in_state(s: &mut State, state: &str, done: u32, more: Value) {
    let mut all = everything(s, done);
    if let (Some(all), Some(more)) = (all.as_object_mut(), more.as_object()) {
        all.extend(more.clone());
    }
    page(s, vec![run(state, all)], true);
    // One that is through does not come to the front by itself.
    bring(s, Bring::Show(RUN.parse().unwrap_or_default()));
}
fn files(s: &mut State) {
    let table = |file: &str, of, rows: usize| Table {
        file: file.into(),
        of,
        columns: vec!["a".into()],
        rows: vec![vec!["1".into()]; rows],
    };
    s.crm.import.files = vec![
        table(
            "hubspot-crm-exports-all-contacts-2026-12-29.csv",
            ImportKind::Contact,
            4180,
        ),
        table("companies.csv", ImportKind::Company, 1240),
        table("deals.zip / all-deals.csv", ImportKind::Deal, 386),
    ];
}
fn earlier(s: &mut State) {
    let done = run("done", json!({"counts": counts(100)}));
    let mut old = run(
        "undone",
        json!({"source": "csv", "account": "contacts.csv",
        "counts": [count("contact", 57, 57, 57, 0, 0)]}),
    );
    old["id"] = json!("00000000-0000-0000-0000-000000000076");
    old["at"] = json!("2026-12-20T15:30:00Z");
    page(s, vec![done, old], true);
}
fn nothing_yet(s: &mut State) {
    let mut db = s.db.clone();
    db.contacts.clear();
    db.companies.clear();
    db.deals.clear();
    s.replace_db(db);
    at(s, [Act::Go(Screen::Customers)]);
}
fn elsewhere(s: &mut State) {
    in_state(s, "writing", 43, json!({}));
    at(s, [Act::Go(Screen::Customers)]);
}
fn refused(s: &mut State) {
    page(s, vec![], true);
    bring(s, Bring::Hubspot);
    s.import_heard(Err(crate::sync::No {
        code: String::new(),
        text: "No connection to the server.".into(),
        said: Value::Null,
    }));
}
/// Two people with one address, and two companies with one name.
fn doubled(s: &mut State) -> RecordId {
    let mut db = s.db.clone();
    let mut a = db.contacts[0].as_ref().clone();
    a.id = "00000000-0000-0000-0000-0000000000a1".into();
    (a.name, a.email) = ("Alexandra Sample".into(), "alex.sample@example.com".into());
    (a.phone, a.mobile, a.no_mail) = ("+49 731 1234".into(), String::new(), false);
    let mut b = a.clone();
    b.id = "00000000-0000-0000-0000-0000000000b2".into();
    (b.name, b.phone, b.mobile) = ("A. Sample".into(), String::new(), "+49 170 9876".into());
    (b.email, b.no_mail) = ("ALEX.SAMPLE@example.com".into(), true);
    db.contacts.push(a.into());
    db.contacts.push(b.into());
    let mut firm = db.companies[0].as_ref().clone();
    firm.id = "00000000-0000-0000-0000-0000000000c3".into();
    firm.is.name = format!("{} GmbH", firm.name);
    firm.is.domain = None;
    db.companies.push(firm.into());
    s.replace_db(db);
    RecordId::new(CrmKind::Contact, "00000000-0000-0000-0000-0000000000a1")
}
fn find(s: &mut State) {
    let one = doubled(s);
    at(s, [Act::Go(Screen::Customers)]);
    merging(s, Merge::With(one));
}
fn both(s: &mut State) {
    find(s);
    let two = RecordId::new(CrmKind::Contact, "00000000-0000-0000-0000-0000000000b2");
    merging(s, Merge::Other(two));
}
fn how(s: &mut State) {
    page(s, vec![], false);
    bring(s, Bring::How);
}
fn from_files(s: &mut State) {
    in_state(s, "ready", 0, json!({"source": "csv", "account": null}));
    files(s);
    s.crm.import.on = RUN.parse().ok();
}

pub(super) fn show(s: &mut State, name: &str) {
    let waits = |why: &str| json!({"waits_for": {"why": why}});
    match name {
        "empty" => nothing_yet(s),
        "settings" => settings(s, Page::Team),
        "palette" => palette(s, "hubspot"),
        "first" => page(s, vec![], true),
        "how" => how(s),
        "earlier" => earlier(s),
        "reading" => in_state(
            s,
            "reading",
            0,
            json!({"people": [], "columns": [], "problems": [], "problems_count": 0}),
        ),
        "ready" => in_state(s, "ready", 0, json!({})),
        "ready-files" => from_files(s),
        "ready-all" => {
            in_state(s, "ready", 0, json!({}));
            bring(s, Bring::All(Unclear::Owners));
            bring(s, Bring::All(Unclear::Fields));
        }
        "writing" => in_state(s, "writing", 43, json!({})),
        "elsewhere" => elsewhere(s),
        "done" => in_state(s, "done", 100, json!({})),
        "stopped" => in_state(s, "stopped", 43, waits("day_over")),
        "failed" => in_state(s, "failed", 12, waits("key_wrong")),
        "undone" => in_state(s, "undone", 100, json!({})),
        "refused" => refused(s),
        "find" => find(s),
        "both" => both(s),
        _ => {}
    }
}
