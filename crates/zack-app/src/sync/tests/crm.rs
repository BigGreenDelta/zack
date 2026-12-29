//! Companies, deals and what a team sets up, between the window and a server.
use super::*;
use crate::model::{CrmKind, Note, NoteKind, RecordId};
use crate::state::crm::{Asker, CrmAct, SetUp};

const FIRM: &str = "00000000-0000-4000-8000-0000000000c1";
const DEAL: &str = "00000000-0000-4000-8000-0000000000d1";
const LINE: &str = "00000000-0000-4000-8000-0000000000e1";
const FIRST: &str = "00000000-0000-4000-8000-0000000000f1";
const WON: &str = "00000000-0000-4000-8000-0000000000f2";
const SECOND: &str = "00000000-0000-4000-8000-0000000000f3";
const LOST: &str = "00000000-0000-4000-8000-0000000000f4";

fn firm(rev: &str, till: &str) -> Row {
    let data = json!({"name": "Vogt Flowers", "domain": "vogt.example.com", "scope": "workspace",
        "fields": {"till": till, "shops": 2.0}, "creator": U1, "created": AT, "archived": false});
    row("company", FIRM, rev, data)
}
fn all() -> Vec<Row> {
    let stage = |id: &str, name: &str, kind: &str, probability: u8| json!({"id": id, "name": name, "kind": kind, "probability": probability});
    let mut lost = stage(LOST, "Lost", "lost", 0);
    lost["needs"] = json!(["reason"]);
    let stages = [
        stage(FIRST, "First", "open", 20),
        stage(SECOND, "Second", "open", 50),
        stage(WON, "Won", "won", 100),
        lost,
    ];
    let line = json!({"name": "Shops", "position": 1.0, "stages": stages, "archived": false});
    // Somebody without a project.
    let mut alone = lena("3", "Vogt Flowers");
    alone.data["project"].take();
    alone.data["companies"] = json!([FIRM]);
    vec![
        alone,
        firm("2", "counter"),
        row("crm_pipeline", LINE, "1", line),
        deal("4", json!({})),
    ]
}
/// The deal at this revision, with what somebody else changed.
fn deal(rev: &str, new: Value) -> Row {
    let mut deal = json!({"name": "Terminals", "cents": 120_000, "currency": "EUR",
        "pipeline": LINE, "stage": FIRST, "companies": [FIRM], "position": 1.0, "stage_since": AT,
        "scope": "workspace", "creator": U1, "created": AT, "archived": false});
    for (k, v) in new.as_object().unwrap() {
        deal[k] = v.clone();
    }
    row("deal", DEAL, rev, deal)
}
/// Somebody else saved this row.
fn elsewhere(fake: &Mutex<Fake>, row: Row) {
    let mut f = fake.lock().unwrap();
    let place = f.more.iter().position(|r| r.id == row.id).unwrap();
    f.more[place] = row;
    f.rev += 1;
}
/// Somebody else archived it, and the server refuses the next write.
fn archived(fake: &Mutex<Fake>, kind: &'static str, id: &'static str) {
    let mut f = fake.lock().unwrap();
    f.more.retain(|r| r.id != id);
    f.away.push((kind, id));
    f.rev += 1;
    f.refuse = true;
}
fn open() -> (Arc<Mutex<Fake>>, Device, Window) {
    let (origin, fake) = serve();
    fake.lock().unwrap().more = all();
    let device = device_of_leo(&origin, &fake);
    let mut ui = window(&device);
    wait(&mut ui, "the deal", |s| s.db.deal(DEAL).is_some());
    (fake, device, ui)
}
fn on(kind: CrmKind, id: &str) -> RecordId {
    RecordId::new(kind, id)
}
/// The bodies of all writes to `op`, as they came.
fn bodies(fake: &Mutex<Fake>, op: &str) -> Vec<Value> {
    let line = format!("POST /api/v1/op/{op}");
    let fake = fake.lock().unwrap();
    let hits = fake.seen.iter().filter(|s| s.line == line);
    hits.map(|s| s.body.clone()).collect()
}

#[test]
fn a_person_without_a_project_is_there_with_their_company_and_deal() {
    let (_fake, _device, mut ui) = open();
    let db = &ui.state.db;
    assert!(db.contact(C1).unwrap().project.is_empty());
    assert_eq!(db.people_of(FIRM)[0].id, C1);
    assert_eq!(db.deals_of(FIRM)[0].id, DEAL);
    ui.update(|s, tx| s.run(Act::Crm(CrmAct::Open(on(CrmKind::Contact, C1))), tx));
    assert_eq!(
        (ui.state.screen, ui.state.record()),
        (Screen::Record, Some(&on(CrmKind::Contact, C1)))
    );
}

/// Everything somebody does without a connection shows at once, and arrives in that order.
#[test]
fn what_is_done_offline_reaches_the_server_whole_and_in_order() {
    let (fake, _device, mut ui) = open();
    fake.lock().unwrap().down = true;
    let mut made = vec![];
    ui.update(|s, _| {
        made = s.new_records(
            "Added",
            vec![(
                CrmKind::Company,
                json!({"name": "Ott Bikes", "city": "Münster"}),
            )],
        );
        let company = &made[0].id;
        made.extend(s.new_records(
            "Added",
            vec![(
                CrmKind::Deal,
                json!({"name": "Second shop", "companies": [company]}),
            )],
        ));
        s.save_record("Won", &on(CrmKind::Deal, DEAL), json!({"stage": WON}), None);
        let mut note = Note::blank("", s.now());
        (note.kind, note.text) = (NoteKind::Call, "Wants two terminals".into());
        note.about = vec![made[0].clone(), on(CrmKind::Contact, C1)];
        s.new_activity("Saved", note, None);
        let mut task = crate::model::Issue::new("", "Send the offer", Stored::Todo);
        task.about = vec![made[1].clone()];
        s.new_task("Added", task);
        s.save_setup(
            "Saved",
            SetUp::View,
            &Id::new_v4().to_string(),
            json!({"of": "deal", "name": "Mine", "visibility": "private"}),
        );
    });
    let seen = |s: &State| {
        let deal = s.db.deal(DEAL).unwrap();
        let first = s.db.open_pipelines().next().unwrap().stages[0].id;
        assert!(deal.closed.is_some() && deal.stage.to_string() == WON);
        assert_eq!(s.db.deal(&made[1].id).unwrap().stage, first);
        assert_eq!(s.db.notes_of(C1)[0].text, "Wants two terminals");
        assert_eq!(s.db.notes_of(&made[0].id).len(), 1);
        assert_eq!(s.db.tasks_of(&made[1].id)[0].title, "Send the offer");
        assert_eq!(s.db.crm_views[0].name, "Mine");
    };
    seen(&ui.state);
    // The same from the queue, without what the window itself remembers.
    wait(&mut ui, "all queued", |s| s.queued == 6);
    wait(&mut ui, "the queue shown", |s| {
        s.db.company(&made[0].id).is_some_and(|c| c.unsent)
    });
    seen(&ui.state);

    fake.lock().unwrap().down = false;
    round_now(&mut ui);
    wait(&mut ui, "an empty queue", |s| s.queued == 0);
    assert!(ui.state.ov.is_none(), "nothing was refused");
    let deals: Vec<zack_proto::DealSaveInput> = sent(&fake, "deal.save");
    let last = &deals[deals.len() - 2..];
    assert_eq!(
        last[0].companies.as_ref().unwrap()[0].to_string(),
        made[0].id
    );
    assert_eq!(last[1].stage.unwrap().to_string(), WON);
    // Only the stage: the server sets the day, and nothing else of the deal is written again.
    let moved = bodies(&fake, "deal.save").pop().unwrap();
    assert_eq!(moved.as_object().unwrap().len(), 3, "{moved}");
    let _: Vec<zack_proto::CompanySaveInput> = sent(&fake, "company.save");
    let _: Vec<zack_proto::CrmSaveInput> = sent(&fake, "crm.save");
    let _: Vec<zack_proto::dto::NoteSaveInput> = sent(&fake, "note.save");
    let _: Vec<zack_proto::dto::IssueCreateInput> = sent(&fake, "issue.create");
    wait(&mut ui, "the company as saved", |s| {
        s.db.company(&made[0].id).is_some_and(|c| !c.unsent)
    });
}

/// Two people change two own fields of one company: both stay. If it is the same one, the second is
/// asked, and only about that field.
#[test]
fn own_fields_meet_one_by_one() {
    let (fake, _device, mut ui) = open();
    let company = on(CrmKind::Company, FIRM);
    let save = |ui: &mut Window, own: Value| {
        ui.update(|s, _| {
            let seen = s.record_seen(&company);
            s.save_record("Saved", &company, json!({ "fields": own }), seen);
        });
    };
    fake.lock().unwrap().down = true;
    save(&mut ui, json!({"till": "tablet"}));
    wait(&mut ui, "queued", |s| s.queued == 1);
    {
        // Meanwhile somebody else says that there is none.
        let mut f = fake.lock().unwrap();
        let place = f.more.iter().position(|r| r.id == FIRM).unwrap();
        f.more[place] = firm("3", "none");
        f.rev += 1;
        (f.down, f.refuse) = (false, true);
    }
    round_now(&mut ui);
    wait(&mut ui, "the question", |s| s.deciding());
    let Some(crate::state::Overlay::Conflict(p)) = &ui.state.ov else {
        panic!("no question")
    };
    let left = p.remaining(&ui.state).unwrap();
    assert_eq!(json!(left), json!({"fields.till": "tablet"}));
    let now = ui.state.db.company(FIRM).unwrap();
    assert_eq!(json!(now.fields), json!({"till": "none", "shops": 2.0}));
}

/// A server from before this part: no word of customers, and everything else as always.
#[test]
fn a_server_without_customers_shows_the_rest() {
    let (origin, fake) = serve();
    fake.lock().unwrap().no_crm = true;
    let device = Device::new(&origin);
    let mut ui = window(&device);
    wait(&mut ui, "the rows", |s| s.db.issue("Z-42").is_some());
    let s = &ui.state;
    assert!(!s.db.crm && !s.has_crm() && !s.db.older);
    assert!(!s.off(zack_proto::parts::Part::Time) && !s.off(zack_proto::parts::Part::Contacts));
    ui.update(|s, _| s.apply(Act::Go(Screen::Deals)));
    assert_eq!(ui.state.screen, Screen::Inbox);
    assert!(toasted(&ui.state, t!("company.server_is_older")));
    ui.update(|s, _| s.apply(Act::Go(Screen::Time)));
    assert_eq!(ui.state.screen, Screen::Time);
    // It is updated while the window is open.
    fake.lock().unwrap().no_crm = false;
    round_now(&mut ui);
    wait(&mut ui, "the new part", State::has_crm);
}

/// A screen asks something that is no row here, and hears the answer or why there is none.
#[test]
fn what_a_screen_asks_comes_back_to_it() {
    let (fake, _device, mut ui) = open();
    let ask = |ui: &mut Window, input: Value| {
        let mut key = None;
        ui.update(|s, _| key = s.crm_ask(Asker::Report, "crm.report", input));
        key.unwrap()
    };
    let heard = |ui: &mut Window, key: &str| {
        let end = Instant::now() + Wait::from_secs(10);
        loop {
            for news in ui.state.live.as_mut().unwrap().drain() {
                if let News::Answer(of, said) = news
                    && of == key
                {
                    return said;
                }
            }
            assert!(Instant::now() < end, "no answer");
            std::thread::sleep(Wait::from_millis(5));
        }
    };
    let input = json!({"owner": U1});
    let key = ask(&mut ui, input.clone());
    let said = heard(&mut ui, &key);
    assert!(said.is_ok(), "{said:?}");
    // What does not fit is not even sent.
    let key = ask(&mut ui, json!({"nonsense": true}));
    assert_eq!(heard(&mut ui, &key).unwrap_err().code, "invalid_input");
    assert_eq!(bodies(&fake, "crm.report").len(), 1);
    fake.lock().unwrap().down = true;
    let key = ask(&mut ui, input);
    assert_eq!(heard(&mut ui, &key).unwrap_err().code, "");
}

/// What an import brought is in no replica, so the page asks for it, one part after the other.
#[test]
fn the_past_of_an_import_comes_in_pages() {
    use crate::state::crm_record::Do;
    let (fake, _device, mut ui) = open();
    let r = on(CrmKind::Contact, C1);
    let texts = |s: &State| -> Vec<String> {
        let all = s.timeline(&on(CrmKind::Contact, C1)).into_iter();
        let all = all.filter(|n| n.source == "import");
        all.map(|n| n.text.clone()).collect()
    };
    ui.update(|s, tx| s.run(Act::Crm(CrmAct::Open(r.clone())), tx));
    wait(&mut ui, "the first page", |s| texts(s) == ["Came first"]);
    assert!(ui.state.past_shown(1).1, "there is more");
    ui.update(|s, tx| s.run(Do::Older.into(), tx));
    wait(&mut ui, "the second page", |s| texts(s).len() == 2);
    assert!(!ui.state.past_shown(2).1);
    let asked = bodies(&fake, "note.list");
    assert_eq!(
        (&asked[0]["contact"], &asked[1]["cursor"]),
        (&json!(C1), &json!("next"))
    );
    // Without a server the page is there, says so, and asks again on a press.
    fake.lock().unwrap().down = true;
    let firm = on(CrmKind::Company, FIRM);
    ui.update(|s, tx| s.run(Act::Crm(CrmAct::Open(firm)), tx));
    wait(&mut ui, "no answer", |s| s.crm.record.failed());
}

/// Somebody types in a field, and a colleague archives the record. The words come back as a question,
/// on the page and in the table.
#[test]
fn words_typed_in_a_record_that_somebody_archives_come_back() {
    use crate::state::{crm_lists, crm_record};
    let asks = |ui: &mut Window, fake: &Mutex<Fake>, op: &str, field: &str, words: &str| {
        round_now(ui);
        wait(ui, "the question", |s| s.deciding());
        assert_eq!(bodies(fake, op).pop().unwrap()[field], words);
        let Some(crate::state::Overlay::Conflict(p)) = &ui.state.ov else {
            panic!("no question")
        };
        assert_eq!(p.input[field], words);
    };

    let (fake, _device, mut ui) = open();
    ui.update(|s, tx| {
        s.run(Act::Crm(CrmAct::Open(on(CrmKind::Company, FIRM))), tx);
        s.run(crm_record::Do::Edit("phone".into()).into(), tx);
        s.crm.record.text = TextEdit::new("+49 251 1234");
    });
    archived(&fake, "company", FIRM);
    asks(&mut ui, &fake, "company.save", "phone", "+49 251 1234");

    let (fake, _device, mut ui) = open();
    ui.update(|s, tx| {
        s.run(Act::Go(Screen::Companies), tx);
        let edit = crm_lists::Do::Edit(FIRM.into(), "domain".into());
        s.run(Act::Crm(CrmAct::Lists(edit)), tx);
        let cell = s.crm.lists.cell.as_mut().expect("a cell");
        cell.entry.text = TextEdit::new("vogt-flowers.example.com");
    });
    archived(&fake, "company", FIRM);
    let new = "vogt-flowers.example.com";
    asks(&mut ui, &fake, "company.save", "domain", new);
}

/// Two people say why a deal was lost. The dialog knows what the deal was when it opened, so the
/// second one is asked and writes over nobody.
#[test]
fn what_a_stage_needs_is_saved_on_what_was_seen() {
    use crate::state::crm_record::Do;
    let (fake, _device, mut ui) = open();
    ui.update(|s, _| {
        s.to_stage(&on(CrmKind::Deal, DEAL), LOST.parse().unwrap());
        s.crm.record.text = TextEdit::new("Too expensive");
    });
    elsewhere(&fake, deal("5", json!({"reason": "Too late"})));
    round_now(&mut ui);
    let reason = |s: &State| s.db.deal(DEAL).unwrap().reason.clone();
    wait(&mut ui, "their reason", |s| {
        reason(s).as_deref() == Some("Too late")
    });
    fake.lock().unwrap().refuse = true;
    ui.update(|s, tx| s.run(Do::Move.into(), tx));
    wait(&mut ui, "the question", |s| s.deciding());
    let sent = bodies(&fake, "deal.save");
    assert_eq!((sent.len(), &sent[0]["expected"]), (1, &json!("4")));
    assert_eq!(reason(&ui.state).as_deref(), Some("Too late"));
}

/// The same on the board, where the dialog is another one.
#[test]
fn what_a_stage_needs_on_the_board_is_saved_on_what_was_seen() {
    use crate::state::crm_lists::Do;
    let (fake, _device, mut ui) = open();
    let run = |ui: &mut Window, act: Do| {
        ui.update(|s, tx| s.run(Act::Crm(CrmAct::Lists(act)), tx));
    };
    ui.update(|s, tx| s.run(Act::Go(Screen::Deals), tx));
    run(&mut ui, Do::Drop(vec![DEAL.into()], LOST.into(), None));
    ui.update(|s, _| {
        let form = s.crm.lists.form.as_mut().expect("a form");
        form.entries[0].text = TextEdit::new("Too expensive");
    });
    elsewhere(&fake, deal("5", json!({"reason": "Too late"})));
    round_now(&mut ui);
    wait(&mut ui, "their reason", |s| {
        s.db.deal(DEAL).unwrap().reason.as_deref() == Some("Too late")
    });
    fake.lock().unwrap().refuse = true;
    run(&mut ui, Do::FormDone);
    wait(&mut ui, "the question", |s| s.deciding());
    assert_eq!(bodies(&fake, "deal.save")[0]["expected"], "4");
}

/// Offline a deal goes on by two stages, and somebody else gives it another name. The server gets
/// both steps, because each one makes tasks and a line of its own.
#[test]
fn every_step_of_a_deal_arrives() {
    let (fake, _device, mut ui) = open();
    fake.lock().unwrap().down = true;
    for stage in [SECOND, WON] {
        ui.update(|s, _| {
            let r = on(CrmKind::Deal, DEAL);
            s.save_record("Moved", &r, json!({ "stage": stage }), None);
        });
    }
    wait(&mut ui, "both queued", |s| s.queued == 2);
    let before = bodies(&fake, "deal.save").len();
    elsewhere(&fake, deal("5", json!({"name": "Six terminals"})));
    {
        let mut f = fake.lock().unwrap();
        (f.down, f.refuse) = (false, true);
    }
    round_now(&mut ui);
    wait(&mut ui, "an empty queue", |s| s.queued == 0);
    assert!(!ui.state.deciding());
    let sent = bodies(&fake, "deal.save");
    let sent: Vec<_> = sent[before..].iter().map(|b| b["stage"].clone()).collect();
    assert_eq!(sent, [SECOND, SECOND, WON], "refused, again, and the next");
}

/// What the server can do is known without a connection too, until it says something else.
#[test]
fn a_start_without_a_connection_shows_the_customers() {
    let (fake, device, ui) = open();
    drop(ui);
    fake.lock().unwrap().gone = true;
    let mut ui = window(&device);
    wait(&mut ui, "the rows", |s| s.db.deal(DEAL).is_some());
    assert!(ui.state.has_crm());
    // The server is an older one now.
    {
        let mut f = fake.lock().unwrap();
        (f.gone, f.no_crm) = (false, true);
    }
    round_now(&mut ui);
    wait(&mut ui, "the answer", |s| !s.has_crm());
    drop(ui);
    fake.lock().unwrap().gone = true;
    let mut ui = window(&device);
    wait(&mut ui, "the rows again", |s| s.db.issue("Z-42").is_some());
    assert!(!ui.state.has_crm());
}

/// Whoever archives something says which revision they saw, or the server refuses it.
#[test]
fn what_is_archived_names_its_revision() {
    let (fake, _device, mut ui) = open();
    let gone = [
        (CrmKind::Deal, DEAL, "deal.save", "4"),
        (CrmKind::Company, FIRM, "company.save", "2"),
        (CrmKind::Contact, C1, "contact.save", "3"),
    ];
    for (kind, id, op, rev) in gone {
        ui.update(|s, _| s.save_record("Gone", &on(kind, id), json!({"archived": true}), None));
        wait(&mut ui, "saved", |_| !bodies(&fake, op).is_empty());
        assert_eq!(bodies(&fake, op)[0]["expected"], rev, "{op}");
    }
}

/// "Today" is the day in the profile, as the server counts it, wherever this computer stands.
#[test]
fn today_is_the_day_of_the_profile() {
    let now = Utc::now();
    let far = |hours: i32| {
        let zone = chrono::FixedOffset::east_opt(hours * 3600).unwrap();
        now.with_timezone(&zone).date_naive()
    };
    // Never the same day in both.
    for (zone, hours) in [("Pacific/Kiritimati", 14), ("Etc/GMT+12", -12)] {
        let (origin, fake) = serve();
        {
            let mut f = fake.lock().unwrap();
            f.more = all();
            f.zone = Some(zone);
            f.more.pop();
            f.more
                .push(deal("4", json!({ "close_on": far(hours).to_string() })));
        }
        let device = device_of_leo(&origin, &fake);
        let today = json!({"any": [{"all": [{"field": "close_on", "is": "today"}]}]});
        let today: zack_proto::Rules = serde_json::from_value(today).unwrap();
        let found = |s: &State| {
            let found = s.db.found(CrmKind::Deal, Some(&today), None, None, s.now());
            assert_eq!(found.unwrap().len(), 1, "{zone}");
        };
        let mut ui = window(&device);
        wait(&mut ui, "the deal", |s| s.db.deal(DEAL).is_some());
        found(&ui.state);
        drop(ui);
        // It is the same without a connection.
        fake.lock().unwrap().gone = true;
        let mut ui = window(&device);
        wait(&mut ui, "the deal again", |s| s.db.deal(DEAL).is_some());
        found(&ui.state);
        // A deal that is won closes on that day, here and in the queue.
        let won = json!({"stage": WON, "close_on": null});
        ui.update(|s, _| s.save_record("Won", &on(CrmKind::Deal, DEAL), won, None));
        let closes = |s: &State| s.db.deal(DEAL).unwrap().close_on;
        assert_eq!(closes(&ui.state), Some(far(hours)), "{zone}");
        wait(&mut ui, "the queue shown", |s| {
            s.queued == 1 && s.db.deal(DEAL).is_some_and(|d| d.unsent)
        });
        round_now(&mut ui);
        assert_eq!(closes(&ui.state), Some(far(hours)), "{zone}");
    }
}

/// A task has changed when the server says, and not just now.
#[test]
fn a_task_from_last_year_did_not_change_today() {
    let mut rows = rows();
    let task = rows.iter_mut().find(|r| r.id == I1).unwrap();
    task.data["task"] = json!("todo");
    task.data["updated_at"] = json!("2025-06-01T10:00:00Z");
    let db = project(rows, today(), Some(U1.parse().unwrap()));
    let asked = |is: Value| {
        let rules = json!({"any": [{"all": [is]}]});
        let rules: zack_proto::Rules = serde_json::from_value(rules).unwrap();
        let found = db.found(CrmKind::Task, Some(&rules), None, None, Utc::now());
        found.unwrap().len()
    };
    assert_eq!(asked(json!({"field": "updated_at", "is": "today"})), 0);
    let old = json!({"field": "updated_at", "is": "before", "value": "2025-06-03"});
    assert_eq!(asked(old), 1);
}
