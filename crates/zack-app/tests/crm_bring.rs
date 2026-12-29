//! From another program into Zack, and one record instead of two, in the window with a made up server.
use rune::{Env, Runtime};
use serde_json::{Value, json};
use std::path::PathBuf;
use zack_app::model::*;
use zack_app::state::crm::CrmAct;
use zack_app::state::crm_import::{self, Do as Bring, why_not};
use zack_app::state::crm_merge::{self, Do as Merge};
use zack_app::state::{Act, Overlay, Screen, State, ToastAct};
use zack_app::sync::No;
use zack_app::{keys, views};
use zack_proto::{ImportKind, ImportWhy};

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
                "records": 12}, {"outside": "41000002", "name": "Nora Known", "records": 3,
                "is": "00000000-0000-0000-0000-000000000001"}],
            "columns": [{"of": "contact", "column": "Vorname", "field": "first_name",
                "guessed": false}, {"of": "contact", "column": "Kundennummer", "field": "fields.kundennummer",
                "samples": ["K-1001", "K-1002"], "guessed": true}],
            "problems": [{"of": "contact", "outside": "77", "name": "Ada Example",
                "why": "bad_value", "with": "email", "says": ""}],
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
fn a_key_leads_through_what_comes_in_to_the_import_and_back() {
    let mut ui = at_import();
    // Without a key the page says how to get one, and sees by itself when it is there.
    ui.click("bring-hubspot");
    assert!(ui.says("crm.objects.deals.read") && ui.says("api.hubapi.com"));
    assert_eq!(ui.asked().len(), 1, "no key yet, so nothing starts");
    ui.hears(key_list());
    // It fades away.
    for _ in 0..60 {
        ui.0.frame(1.0 / 60.0);
    }
    assert!(!ui.says("crm.objects.deals.read"));
    ui.click("bring-hubspot");
    let start = ui.last_asked()["start"].clone();
    assert_eq!(
        (&start["source"], &start["mails"]),
        (&json!("hubspot"), &json!(true))
    );
    // The key for HubSpot is taken, never another one.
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
        "This comes in",
        "117 new · 1 changed · 2 the same",
        "Still unclear",
        "Mia Sample",
        "Kundennummer",
        "K-1001",
        "does not fit there",
        "Ada Example",
        "1 more",
    ] {
        assert!(ui.says(words), "{words}");
    }
    assert!(ui.says("You can undo it afterwards."));
    assert!(!ui.says("Nothing in Zack changes yet"));
    // What Zack is sure of stays a press away.
    assert!(!ui.says("Nora Known") && !ui.says("Vorname"));
    ui.click("bring-all-Owners");
    assert!(ui.says("Nora Known") && !ui.says("Vorname"));
    ui.click("bring-all-Owners");
    ui.click("bring-all-Fields");
    assert!(!ui.says("Nora Known") && ui.says("Vorname"));
    ui.click("bring-all-Fields");
    assert!(ui.says("Owners") && ui.says("Fields"));

    ui.click("bring-person-41000001");
    let person = ui.s().db.who.iter().find(|w| w.human).unwrap().name.clone();
    ui.pick(&person);
    let sent = ui.last_asked()["run"].clone();
    assert_eq!(sent["step"], "look");
    assert!(sent["people"]["41000001"].is_string(), "{sent}");
    assert!(ui.says("Mia Sample"), "what was just said does not vanish");
    ui.hears(preview(&id));

    ui.click("bring-column-Contact-Kundennummer");
    ui.pick("Do not import");
    let into = ui.last_asked()["run"]["into"].clone();
    assert_eq!(
        into,
        json!([{"of": "contact", "column": "Kundennummer", "field": "-"}])
    );
    ui.hears(preview(&id));

    ui.click("bring-Write");
    assert_eq!(ui.last_asked()["run"]["step"], "write");
    ui.hears(run(
        &id,
        "writing",
        json!({"counts": [count("contact", 120, 60, 57)]}),
    ));
    assert!(ui.says("50%") && ui.says("60 of 120") && ui.says("You can go on working"));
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
    assert!(ui.says("See the customers"));
    ui.click("bring-Undo");
    assert_eq!(ui.last_asked()["run"]["step"], "undo");
    ui.hears(run(&id, "undone", json!({})));
    assert!(ui.says("Taken back"));
}
fn crm_import_show(id: &str) -> Act {
    Act::Crm(CrmAct::Import(Bring::Show(id.parse().unwrap())))
}

#[test]
fn a_run_somebody_closed_is_found_again() {
    let mut ui = Ui::new(State::mock(), Screen::CrmImport);
    let id = "00000000-0000-0000-0000-000000000077";
    let waits = json!({"waits_for": {"why": "key_not_released"}});
    ui.hears(run(id, "stopped", waits));
    assert!(ui.says("Stopped") && ui.says("Release the key"));
    ui.click("bring-another");
    assert!(ui.says("Earlier imports"));
    ui.click(&format!("bring-run-{id}"));
    assert_eq!(ui.last_asked()["run"]["id"], id);
}

#[test]
fn what_was_only_looked_at_does_not_come_back() {
    let mut ui = Ui::new(State::mock(), Screen::CrmImport);
    let id = "00000000-0000-0000-0000-000000000077";
    ui.hears(preview(id));
    ui.hears(key_list());
    ui.click("bring-another");
    let sent = ui.last_asked()["run"].clone();
    assert_eq!((&sent["id"], &sent["step"]), (&json!(id), &json!("undo")));
}

/// The server has more reasons with every version. Each one needs words here, and names a field as the
/// window calls it.
#[test]
fn every_reason_has_a_sentence() {
    let ui = at_import();
    for why in ImportWhy::ALL {
        let said = why_not(ui.s(), ImportKind::Contact, *why, Some("phone"));
        assert!(
            said.ends_with('.') && !said.contains("{{"),
            "{why:?}: {said}"
        );
    }
    let second = why_not(
        ui.s(),
        ImportKind::Contact,
        ImportWhy::Second,
        Some("phone"),
    );
    assert!(second.contains("Phone"), "{second}");
}

#[test]
fn a_refusal_stands_there_and_a_lost_word_goes_again_as_it_was() {
    let mut ui = at_import();
    ui.hears(key_list());
    ui.click("bring-hubspot");
    ui.refused("forbidden", "You may not use this key.");
    assert!(ui.says("You may not use this key."));
    assert!(!ui.says("Try again"));
    ui.click("bring-hubspot");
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
    // Nobody has to say that Zack should look.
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
            (p["of"].as_str().unwrap(), rows, p["last"] == true)
        })
        .collect();
    assert_eq!(
        shape,
        [
            ("company", 1, false),
            ("contact", 500, false),
            ("contact", 100, false),
            ("contact", 10, true),
        ]
    );
    // A column in which nobody wrote anything says nothing.
    assert_eq!(
        parts[1]["columns"],
        json!(["Record ID", "First Name", "Last Name", "Email"])
    );
    assert!(!ui.s().crm.import.busy());
    // One more file makes a new run of all four, and what was only looked at goes.
    ui.run(crm_import_show(&id));
    ui.hears(run(&id, "ready", json!({"source": "csv"})));
    let more = a.with_file_name("more.csv");
    std::fs::write(&more, "Email\nlast@example.com\n").unwrap();
    ui.run(Act::Crm(CrmAct::Import(Bring::Add(vec![more]))));
    let asked = ui.asked();
    let [.., undo, again] = &asked[..] else {
        panic!("{asked:?}")
    };
    assert_eq!(undo.1["run"]["step"], "undo");
    assert_eq!(again.1["start"]["source"], "csv");
    assert_eq!(ui.s().crm.import.files.len(), 4);
    let zone = start["zone"].as_str();
    assert!(
        zone.is_none_or(|z| z.contains('/') || z == "UTC"),
        "{zone:?}"
    );
    std::fs::remove_dir_all(a.parent().unwrap()).unwrap();
}

#[test]
fn a_file_that_tells_nothing_holds_people_and_an_empty_one_says_so() {
    let dir = std::env::temp_dir().join(format!("zack-bring-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&dir).unwrap();
    let odd = dir.join("odd.csv");
    std::fs::write(&odd, "a,b\n1,2\n").unwrap();
    let empty = dir.join("empty.csv");
    std::fs::write(&empty, "a,b\n").unwrap();
    let mut ui = at_import();
    ui.run(Act::Crm(CrmAct::Import(Bring::Add(vec![odd, empty]))));
    assert!(ui.says("empty.csv"));
    assert_eq!(ui.s().crm.import.files[0].of, ImportKind::Contact);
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
fn two_of_one_become_one_and_two_again() {
    let mut ui = Ui::new(doubled(), Screen::Customers);
    let one = |id: &str| RecordId::new(CrmKind::Contact, format!("{}{id}", "0".repeat(8)));
    let [a, b] = ["a1", "b2"].map(|x| one(&format!("-0000-0000-0000-0000000000{x}")));
    ui.run(Act::Crm(CrmAct::Merge(Merge::With(a.clone()))));
    assert!(ui.says("Who is the same as Test Person?"));
    // Without a word whoever shares an address stands there.
    assert_eq!(crm_merge::choices(ui.s()), std::slice::from_ref(&b));
    ui.click("merge-choice-0");
    let both = |ui: &Ui| (ui.s().crm.merge.keep.clone(), ui.s().crm.merge.gone.clone());
    let now = both(&ui);
    ui.click("merge-swap");
    assert_eq!(both(&ui), (now.1.clone(), now.0.clone()));
    ui.click("merge-swap");
    ui.click("merge-go");
    let sent = ui.s().crm.merge.asked().expect("sent").clone();
    let ids = now.0.zip(now.1).unwrap();
    assert_eq!(
        (&sent["of"], &sent["keep"], &sent["gone"]),
        (&json!("contact"), &json!(ids.0.id), &json!(ids.1.id))
    );
    assert!(sent.get("expected").is_some() && sent.get("gone_expected").is_some());
    // A refusal stands in the dialog, and nothing is lost.
    let no = No {
        code: "stale_revision".into(),
        text: "Somebody changed it meanwhile.".into(),
        said: Value::Null,
    };
    ui.0.update(|s, _| s.merge_heard(Err(no)));
    ui.draw();
    assert!(ui.says("Somebody changed it meanwhile.") && !ui.s().crm.merge.busy());
    ui.click("merge-go");
    let event = "00000000-0000-0000-0000-0000000000e1";
    ui.0.update(|s, _| s.merge_heard(Ok(json!({"contact": null, "event_id": event}))));
    ui.draw();
    assert!(ui.s().ov.is_none() && ui.says("is now part of"));
    let act = ui.s().toast.as_ref().unwrap().act.clone();
    assert_eq!(act, ToastAct::Unmerge(event.parse().unwrap()));
    ui.run(crm_merge_undo(event));
    let sent = ui.s().crm.merge.asked().expect("sent");
    assert_eq!(sent["event_id"], event);
    ui.0.update(|s, _| s.merge_heard(Ok(json!({}))));
    ui.draw();
    assert!(ui.says("Both are there again"));
}
fn crm_merge_undo(event: &str) -> Act {
    Act::Crm(CrmAct::Merge(Merge::Undo(event.parse().unwrap())))
}

#[test]
fn a_company_is_the_same_without_its_legal_form() {
    assert_eq!(crm_merge::plain_company("Muster GmbH & Co. KG"), "muster");
    assert_eq!(crm_merge::plain_company("MUSTER, Inc."), "muster");
    assert_eq!(crm_merge::plain_company("SE"), "se");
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
