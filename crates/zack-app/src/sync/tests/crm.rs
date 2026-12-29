//! Companies, deals and what a team sets up, between the window and a server.
use super::*;
use crate::model::{CrmKind, Note, NoteKind, RecordId};
use crate::state::crm::{Asker, CrmAct, SetUp};

const FIRM: &str = "00000000-0000-4000-8000-0000000000c1";
const DEAL: &str = "00000000-0000-4000-8000-0000000000d1";
const LINE: &str = "00000000-0000-4000-8000-0000000000e1";
const FIRST: &str = "00000000-0000-4000-8000-0000000000f1";
const WON: &str = "00000000-0000-4000-8000-0000000000f2";

fn firm(rev: &str, till: &str) -> Row {
    let data = json!({"name": "Vogt Flowers", "domain": "vogt.example.com", "scope": "workspace",
        "fields": {"till": till, "shops": 2.0}, "creator": U1, "created": AT, "archived": false});
    row("company", FIRM, rev, data)
}
fn all() -> Vec<Row> {
    let stage = |id: &str, name: &str, kind: &str, probability: u8| json!({"id": id, "name": name, "kind": kind, "probability": probability});
    let stages = [
        stage(FIRST, "First", "open", 20),
        stage(WON, "Won", "won", 100),
    ];
    let line = json!({"name": "Shops", "position": 1.0, "stages": stages, "archived": false});
    let deal = json!({"name": "Terminals", "cents": 120_000, "currency": "EUR", "pipeline": LINE,
        "stage": FIRST, "companies": [FIRM], "position": 1.0, "stage_since": AT, "scope": "workspace",
        "creator": U1, "created": AT, "archived": false});
    // Somebody without a project.
    let mut alone = lena("3", "Vogt Flowers");
    alone.data["project"].take();
    alone.data["companies"] = json!([FIRM]);
    vec![
        alone,
        firm("2", "counter"),
        row("crm_pipeline", LINE, "1", line),
        row("deal", DEAL, "4", deal),
    ]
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
