//! From another program into Zack, and one record instead of two, in the window with a made up server.
use rune::{Env, Runtime};
use serde_json::{Value, json};
use std::path::PathBuf;
use zack_app::model::*;
use zack_app::state::crm::CrmAct;
use zack_app::state::crm_import::{self, Do as Bring};
use zack_app::state::crm_merge::{self, Do as Merge};
use zack_app::state::{Act, Overlay, Screen, State};
use zack_app::sync::No;
use zack_app::{keys, views};

struct Ui(Runtime<State>);
impl Ui {
    fn new(s: State, to: Screen) -> Self {
        let mut rt = Runtime::new(s, views::view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.hooks.on_key_capture = Some(keys::capture);
        let mut ui = Self(rt);
        ui.run(Act::Go(to));
        ui
    }
    fn draw(&mut self) {
        for _ in 0..3 {
            self.0.frame(1.0 / 60.0);
        }
    }
    fn run(&mut self, act: Act) {
        self.0.update(|s, tx| s.run(act, tx));
        self.draw();
    }
    fn click(&mut self, key: &str) {
        let at = self.0.find(key);
        let (x, y) = at.unwrap_or_else(|| panic!("{key} is not on screen"));
        self.0.pointer_down(x, y);
        self.0.pointer_up(x, y);
        self.draw();
    }
    /// Picks the entry with these words out of the open menu.
    fn pick(&mut self, words: &str) {
        let Some(Overlay::Menu(menu)) = &self.0.state.ov else {
            panic!("no menu")
        };
        let n = menu.items.iter().position(|i| i.text == words);
        self.run(Act::MenuRun(
            n.unwrap_or_else(|| panic!("{words} is not offered")),
        ));
    }
    fn says(&self, words: &str) -> bool {
        self.0.elements().iter().any(|e| {
            let texts = [e.text.as_deref(), e.label.as_deref()];
            texts.into_iter().flatten().any(|t| t.contains(words))
        })
    }
    fn s(&self) -> &State {
        &self.0.state
    }
    /// The server answers the question that was asked first.
    fn hears(&mut self, answer: Value) {
        self.0.update(|s, _| s.import_heard(Ok(answer)));
        self.draw();
    }
    fn refused(&mut self, code: &str, text: &str) {
        let no = No {
            code: code.into(),
            text: text.into(),
            said: Value::Null,
        };
        self.0.update(|s, _| s.import_heard(Err(no)));
        self.draw();
    }
    fn asked(&self) -> Vec<(String, Value)> {
        let all = self.s().crm.import.asked();
        all.map(|(op, v)| (op.to_owned(), v.clone())).collect()
    }
    fn last_asked(&self) -> Value {
        self.asked().pop().expect("nothing was asked").1
    }
}

fn run(id: &str, state: &str, more: Value) -> Value {
    let mut run = json!({"id": id, "source": "hubspot", "state": state, "account": "4471201",
        "by": "00000000-0000-0000-0000-000000000001", "at": "2026-12-27T09:00:00Z",
        "counts": [], "people": [], "columns": [], "problems": [], "problems_count": 0});
    if let (Some(run), Some(more)) = (run.as_object_mut(), more.as_object()) {
        run.extend(more.clone());
    }
    json!({ "runs": [run] })
}
fn count(of: &str, all: u32, done: u32, new: u32) -> Value {
    json!({"of": of, "all": all, "done": done, "new": new, "changed": 1, "same": 2, "left_out": 0})
}
fn preview(id: &str) -> Value {
    run(
        id,
        "ready",
        json!({
            "counts": [count("contact", 120, 0, 117), count("company", 30, 0, 27)],
            "people": [{"outside": "41000001", "name": "Mia Sample", "email": "mia@example.com",
                "records": 12}],
            "columns": [{"of": "contact", "column": "Kundennummer", "field": "fields.kundennummer",
                "samples": ["K-1001", "K-1002"], "guessed": true}],
            "problems": [{"of": "contact", "outside": "77", "name": "Ada Example",
                "says": "The address is used twice."}],
            "problems_count": 3
        }),
    )
}
fn key_list() -> Value {
    let key = |name: &str| json!({"key_ref": {"ref": name, "version": "2"}, "updated_at": "2026-12-27T09:00:00Z"});
    let collection = |slug: &str, keys: Vec<Value>| {
        json!({"id": "00000000-0000-0000-0000-0000000000aa", "rev": "1", "slug": slug,
            "purpose": "", "owner": "00000000-0000-0000-0000-000000000001",
            "visible_to": [], "writers": [], "approvers": [], "keys": keys})
    };
    json!({"items": [collection("mail", vec![key("mail/TOKEN")]),
        collection("hubspot", vec![key("hubspot/TOKEN")])]})
}
/// Somebody came to the page: it asks for the imports of before and for the keys.
fn at_import() -> Ui {
    let mut ui = Ui::new(State::mock(), Screen::CrmImport);
    let ops: Vec<String> = ui.asked().into_iter().map(|a| a.0).collect();
    assert_eq!(ops, ["crm.import", "key.list"]);
    ui.hears(json!({"runs": []}));
    ui
}

#[test]
fn a_key_leads_through_the_preview_to_the_import_and_back() {
    let mut ui = at_import();
    assert!(ui.says("crm.objects.deals.read") && ui.says("api.hubapi.com"));
    ui.click("bring-look-key");
    assert_eq!(ui.asked().len(), 1, "no key yet, so nothing starts");
    ui.hears(key_list());
    // The key named hubspot is taken, never another one.
    assert!(ui.says("hubspot/TOKEN"));
    ui.click("bring-mails");
    assert!(!ui.says("sales-email-read"));
    ui.click("bring-look-key");
    let start = ui.last_asked()["start"].clone();
    assert_eq!(
        (&start["source"], &start["mails"]),
        (&json!("hubspot"), &json!(false))
    );
    assert_eq!(
        start["key"],
        json!({"ref": "hubspot/TOKEN", "version": "2"})
    );
    let id = start["id"].as_str().unwrap().to_owned();

    ui.hears(run(
        &id,
        "reading",
        json!({"counts": [count("contact", 50, 0, 0)]}),
    ));
    assert!(ui.says("Nothing in Zack changes yet"));
    ui.run(Act::Go(Screen::Inbox));
    assert!(
        ui.says("Reading"),
        "the sidebar says that something goes on"
    );
    ui.run(Act::Go(Screen::CrmImport));
    ui.hears(run(&id, "reading", json!({})));
    ui.hears(key_list());
    // The window looks again by itself. Here the test does it.
    ui.run(crm_import_show(&id));
    ui.hears(preview(&id));
    for words in [
        "This will happen",
        "Mia Sample",
        "Kundennummer",
        "K-1001",
        "guessed",
    ] {
        assert!(ui.says(words), "{words}");
    }
    assert!(ui.says("Ada Example") && ui.says("And 2 more"));

    ui.click("bring-person-41000001");
    let person = ui.s().db.who.iter().find(|w| w.human).unwrap().name.clone();
    ui.pick(&person);
    let sent = ui.last_asked()["run"].clone();
    assert_eq!(sent["step"], "look");
    assert!(sent["people"]["41000001"].is_string(), "{sent}");
    ui.hears(preview(&id));

    ui.click("bring-column-Contact-Kundennummer");
    ui.pick("Do not import");
    let into = ui.last_asked()["run"]["into"].clone();
    assert_eq!(
        into,
        json!([{"of": "contact", "column": "Kundennummer", "field": "-"}])
    );
    ui.hears(preview(&id));

    ui.click("bring-write");
    assert_eq!(ui.last_asked()["run"]["step"], "write");
    ui.hears(run(
        &id,
        "writing",
        json!({"counts": [count("contact", 120, 60, 57)]}),
    ));
    assert!(ui.says("50%") && ui.says("You can go on working"));
    ui.run(Act::Go(Screen::Inbox));
    ui.run(Act::Go(Screen::CrmImport));
    ui.hears(run(&id, "writing", json!({})));
    ui.hears(key_list());
    ui.run(crm_import_show(&id));
    ui.hears(run(
        &id,
        "done",
        json!({"counts": [count("contact", 120, 120, 117)]}),
    ));
    assert!(ui.says("Show contacts"));
    ui.click("bring-undo");
    assert!(ui.says("Take everything back?"));
    ui.click("bring-undo-yes");
    assert_eq!(ui.last_asked()["run"]["step"], "undo");
    assert!(ui.s().ov.is_none());
    ui.hears(run(&id, "undone", json!({})));
    assert!(ui.says("Everything is taken back"));
}
fn crm_import_show(id: &str) -> Act {
    Act::Crm(CrmAct::Import(Bring::Show(id.parse().unwrap())))
}

#[test]
fn a_run_somebody_closed_is_found_again() {
    let mut ui = Ui::new(State::mock(), Screen::CrmImport);
    let id = "00000000-0000-0000-0000-000000000077";
    ui.hears(run(id, "stopped", json!({"waits": "Release the key."})));
    assert!(ui.says("Stopped") && ui.says("Release the key."));
    ui.click("bring-another");
    assert!(ui.says("Earlier imports"));
    ui.click(&format!("bring-run-{id}"));
    assert_eq!(ui.last_asked()["run"]["id"], id);
}

#[test]
fn a_refusal_stands_there_and_a_lost_word_goes_again_as_it_was() {
    let mut ui = at_import();
    ui.hears(key_list());
    ui.click("bring-look-key");
    ui.refused("forbidden", "You may not use this key.");
    assert!(ui.says("You may not use this key."));
    assert!(!ui.says("Try again"));
    ui.click("bring-look-key");
    let first = ui.last_asked();
    ui.refused("", "No connection");
    ui.click("bring-failed");
    ui.run(Act::Crm(CrmAct::Import(Bring::Again)));
    assert_eq!(ui.last_asked(), first, "the same question once more");
}

/// Invented people and companies, as the two files of an export name them.
fn files() -> (PathBuf, PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("zack-bring-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&dir).unwrap();
    let people = |name: &str, from: usize, to: usize| {
        let mut text = "Record ID,First Name,Last Name,Email,Empty\n".to_owned();
        for n in from..to {
            text += &format!("{n},Test,Person{n},p{n}@example.com,\n");
        }
        let path = dir.join(name);
        std::fs::write(&path, text).unwrap();
        path
    };
    let companies = dir.join("companies.csv");
    std::fs::write(
        &companies,
        "Datensatz-ID;Unternehmensname;Ort\n1;Muster GmbH;Ulm\n",
    )
    .unwrap();
    (
        people("contacts-1.csv", 0, 600),
        people("contacts-2.csv", 600, 610),
        companies,
    )
}

#[test]
fn files_are_sent_in_parts_and_only_the_last_one_says_so() {
    let (a, b, c) = files();
    let mut ui = at_import();
    ui.hears(key_list());
    ui.run(Act::Crm(CrmAct::Import(Bring::Add(vec![a.clone(), b, c]))));
    assert!(ui.says("600 rows") && ui.says("1 row") && ui.says("Companies"));
    ui.click("bring-look-files");
    let start = ui.last_asked()["start"].clone();
    assert_eq!(start["source"], "csv");
    assert!(start.get("key").is_none());
    let id = start["id"].as_str().unwrap().to_owned();
    let mut parts = vec![];
    ui.hears(run(&id, "reading", json!({})));
    while let Some((_, sent)) = ui.asked().into_iter().find(|a| a.1.get("rows").is_some()) {
        parts.push(sent["rows"].clone());
        ui.hears(run(&id, "reading", json!({})));
    }
    let shape: Vec<_> = (parts.iter())
        .map(|p| {
            let rows = p["rows"].as_array().unwrap().len();
            (
                p["of"].as_str().unwrap(),
                p["first"].as_u64().unwrap(),
                rows,
                p["last"] == true,
            )
        })
        .collect();
    assert_eq!(
        shape,
        [
            ("company", 0, 1, false),
            ("contact", 0, 500, false),
            ("contact", 500, 100, false),
            ("contact", 600, 10, true),
        ]
    );
    // A column in which nobody wrote anything says nothing.
    assert_eq!(
        parts[1]["columns"],
        json!(["Record ID", "First Name", "Last Name", "Email"])
    );
    assert!(!ui.s().crm.import.busy() && ui.s().crm.import.files.is_empty());
    let zone = start["zone"].as_str();
    assert!(
        zone.is_none_or(|z| z.contains('/') || z == "UTC"),
        "{zone:?}"
    );
    std::fs::remove_dir_all(a.parent().unwrap()).unwrap();
}

#[test]
fn a_file_that_fits_nothing_asks_what_is_in_it() {
    let dir = std::env::temp_dir().join(format!("zack-bring-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&dir).unwrap();
    let odd = dir.join("odd.csv");
    std::fs::write(&odd, "a,b\n1,2\n").unwrap();
    let empty = dir.join("empty.csv");
    std::fs::write(&empty, "a,b\n").unwrap();
    let mut ui = at_import();
    ui.run(Act::Crm(CrmAct::Import(Bring::Add(vec![odd, empty]))));
    assert!(ui.says("What is in it?") && ui.says("empty.csv"));
    ui.click("bring-look-files");
    assert_eq!(ui.asked().len(), 1, "only the keys are still asked for");
    ui.click("bring-kind-0");
    ui.pick("Deals");
    ui.click("bring-look-files");
    assert!(ui.last_asked().get("start").is_some());
    std::fs::remove_dir_all(dir).unwrap();
}

/// Two people with one address, and two companies with one name.
fn doubled() -> State {
    let mut s = State::mock();
    let mut a = s.db.contacts[0].as_ref().clone();
    a.id = "00000000-0000-0000-0000-0000000000a1".into();
    (a.name, a.email, a.phone) = (
        "Test Person".into(),
        "twice@example.com".into(),
        "+49 1".into(),
    );
    (a.mobile, a.no_mail) = (String::new(), false);
    let mut b = a.clone();
    b.id = "00000000-0000-0000-0000-0000000000b2".into();
    (b.name, b.phone, b.mobile) = ("T. Person".into(), String::new(), "+49 170 2".into());
    (b.email, b.no_mail) = ("TWICE@example.com".into(), true);
    let mut db = s.db.clone();
    db.contacts.push(a.into());
    db.contacts.push(b.into());
    s.replace_db(db);
    s
}

#[test]
fn two_of_one_are_found_shown_merged_and_taken_back() {
    let mut ui = Ui::new(doubled(), Screen::CrmMerge);
    let pair = ui.s().crm.merge.pairs.iter();
    let n = pair
        .enumerate()
        .find(|(_, p)| p.a.id.ends_with("a1") || p.b.id.ends_with("a1"));
    let n = n.expect("the two with one address").0;
    ui.click(&format!("merge-pair-{n}"));
    let (keep, gone) = (
        ui.s().crm.merge.first.clone(),
        ui.s().crm.merge.other.clone(),
    );
    let (keep, gone) = (keep.unwrap(), gone.unwrap());
    let lines = crm_merge::compare(ui.s(), &keep, &gone);
    let line = |name: &str| {
        lines
            .iter()
            .find(|l| l.name == name)
            .unwrap_or_else(|| panic!("{name}"))
    };
    // What one lacks comes from the other, and "no mail" wins.
    assert_eq!(line("Phone").after, "+49 1");
    assert_eq!(line("Mobile").after, "+49 170 2");
    assert_eq!(line("No mail").after, "Yes");
    assert!(ui.says("Afterwards") && ui.says("T. Person"));

    ui.click("merge-swap");
    assert_eq!(ui.s().crm.merge.first, Some(gone.clone()));
    ui.click("merge-swap");
    ui.click("merge-go");
    let (op, sent) = ui.s().crm.merge.asked().expect("sent");
    assert_eq!((op, &sent["of"]), ("crm.merge", &json!("contact")));
    assert_eq!(
        (&sent["keep"], &sent["gone"]),
        (&json!(keep.id), &json!(gone.id))
    );
    assert!(sent.get("expected").is_some() && sent.get("gone_expected").is_some());
    let event = "00000000-0000-0000-0000-0000000000e1";
    ui.0.update(|s, _| s.merge_heard(Ok(json!({"contact": null, "event_id": event}))));
    ui.draw();
    assert!(ui.says("is now part of"));
    ui.click("merge-undo");
    let (op, sent) = ui.s().crm.merge.asked().expect("sent");
    assert_eq!((op, &sent["event_id"]), ("event.undo", &json!(event)));
    ui.0.update(|s, _| s.merge_heard(Ok(json!({}))));
    ui.draw();
    assert!(ui.says("Both are there again"));
}

#[test]
fn any_two_can_be_chosen_from_one_of_them() {
    let mut ui = Ui::new(doubled(), Screen::Contacts);
    let one = RecordId::new(CrmKind::Contact, "00000000-0000-0000-0000-0000000000a1");
    ui.run(Act::Crm(CrmAct::Merge(Merge::With(one.clone()))));
    assert_eq!(ui.s().screen, Screen::CrmMerge);
    assert!(ui.says("Merge Test Person with"));
    // Without a word the ones that look like it stand there.
    assert_eq!(crm_merge::choices(ui.s(), &one).len(), 1);
    ui.click("merge-choice-0");
    assert!(ui.s().crm.merge.other.is_some());
    // A refusal stands there, and nothing is lost.
    ui.click("merge-go");
    ui.0.update(|s, _| {
        s.merge_heard(Err(No {
            code: "stale_revision".into(),
            text: "Somebody changed it meanwhile.".into(),
            said: Value::Null,
        }))
    });
    ui.draw();
    assert!(ui.says("Somebody changed it meanwhile."));
    assert!(ui.s().crm.merge.other.is_some() && !ui.s().crm.merge.busy());
}

#[test]
fn the_same_record_is_seen_while_it_is_typed() {
    let s = doubled();
    let found = crm_merge::already_typed(&s.db, "Somebody, <Twice@Example.com>");
    assert!(found.is_some_and(|r| r.kind == CrmKind::Contact));
    assert_eq!(
        crm_merge::already_typed(&s.db, "Somebody new@example.com"),
        None
    );
    assert_eq!(crm_merge::plain_company("Muster GmbH & Co. KG"), "muster");
    assert_eq!(crm_merge::plain_company("MUSTER, Inc."), "muster");
    assert_eq!(crm_merge::plain_company("SE"), "se");
    let company = &s.db.companies[0];
    let name = format!("{} GmbH", company.name);
    let by_name = crm_merge::already(&s.db, CrmKind::Company, &name, "");
    assert!(by_name.is_some(), "{name}");
    assert_eq!(
        crm_import::percent(
            &serde_json::from_value(
                run(
                    "00000000-0000-0000-0000-000000000001",
                    "writing",
                    json!({"counts": [count("contact", 8, 2, 0)]})
                )["runs"][0]
                    .clone()
            )
            .unwrap()
        ),
        Some(25)
    );
}
