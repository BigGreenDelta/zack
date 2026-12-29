//! What the window writes about contacts, against the real server and its database.
use super::*;
use zack_app::{
    model::{CrmKind, RecordId},
    state::{
        Act, State, ToastAct,
        contacts::ContactAct,
        crm::CrmAct,
        crm_lists,
        crm_record::{Do as Rec, Write},
    },
    sync, views,
};

pub(super) type Window = rune::Runtime<State>;

pub(super) async fn window(stack: &Stack, home: &Temp) -> Window {
    let (key, tokens) = stack.desktop().await;
    let login = sync::Login {
        origin: stack.origin.clone(),
        token: text(&tokens["access_token"]).into(),
        key: Some(key),
        profile: None,
    };
    let handle = sync::start(login, Some(home.0.join("replica.sqlite3")), || {}).unwrap();
    Window::new(
        State::live(handle),
        views::view,
        (1440., 900.),
        rune::Env::new(true, 1.),
    )
}
/// Runs the window until `ready`. A write that the server refuses fails at once.
pub(super) async fn until(ui: &mut Window, what: &str, ready: impl AsyncFn(&State) -> bool) {
    let end = Instant::now() + Duration::from_secs(25);
    loop {
        ui.update(|s, tx| {
            s.poll(0., tx);
        });
        if ready(&ui.state).await {
            return;
        }
        let toast = ui.state.toast.as_ref();
        assert!(
            Instant::now() < end && !toast.is_some_and(|t| matches!(t.act, ToastAct::Retry(_))),
            "{what}: {toast:?}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn contacts_reach_a_project_that_is_no_product() {
    let stack = Stack::new().await;
    let home = Temp::new();
    let project = Id::new_v4();
    stack
        .op(
            "project.save",
            json!({"id": project, "expected": "0", "name": "Fair", "slug": "fair",
                "tier": "firma", "health": "unknown", "archived": false}),
        )
        .await;
    let mut ui = window(&stack, &home).await;
    until(&mut ui, "the project", async |s| {
        s.db.project("fair").is_some() && !s.db.me.is_empty()
    })
    .await;
    // One act of the window, then until the database says `n`.
    macro_rules! act {
        ($a:expr, $sql:expr, $n:expr) => {{
            let act = $a;
            let what = format!("{act:?}");
            ui.state.apply(act);
            until(&mut ui, &what, async |_| stack.count($sql).await == $n).await;
        }};
    }
    let shown = async |id: &str| {
        let all = stack.op("contact.list", json!({"id": id})).await;
        all["items"][0].clone()
    };
    let on = |act| Act::Crm(CrmAct::Record(act));

    ui.state.apply(Act::OpenProject("fair".into()));
    ui.state.apply(Act::Contact(ContactAct::Tab(true)));
    ui.state.crm.lists.add.text = "Anna Berg, anna@example.com\nBen Ray, ben@example.com".into();
    act!(
        Act::Crm(CrmAct::Lists(crm_lists::Do::Add)),
        "SELECT count(*) FROM contacts WHERE workspace_id=$1 AND project_id IS NOT NULL \
         AND name IN ('Anna Berg', 'Ben Ray')",
        2
    );
    until(&mut ui, "both here", async |s| {
        s.db.contacts.iter().all(|c| c.remote.is_some())
    })
    .await;
    let anna = ui.state.db.contacts.iter().find(|c| c.name == "Anna Berg");
    let anna = anna.unwrap().id.clone();
    let open = || Act::Crm(CrmAct::Open(RecordId::new(CrmKind::Contact, &*anna)));
    ui.state.apply(open());

    // Help for this contact, in its menu and once in Cmd K, on the page for exactly this one. Offline there is none.
    ui.state.apply(on(Rec::Menu));
    let Some(zack_app::state::Overlay::Menu(menu)) = &ui.state.ov else {
        panic!("no menu");
    };
    assert!(menu.items.iter().any(|i| i.text == "Help a customer"));
    ui.state.apply(Act::Close);
    ui.state.apply(Act::Palette);
    ui.state.query = rune::TextEdit::new("help a customer");
    let found: Vec<_> = ui.state.results().into_iter().flatten().collect();
    let mut helps = found.iter().filter(|i| i.text == "Help a customer");
    let (Some(help), None) = (helps.next(), helps.next()) else {
        panic!("{:?}", found.iter().map(|i| &i.text).collect::<Vec<_>>());
    };
    assert!(matches!(&help.act, Act::Help(id) if *id == anna));
    let id = ui
        .state
        .db
        .contact(&anna)
        .unwrap()
        .remote
        .clone()
        .unwrap()
        .id;
    let page = format!("{}/help?contact={id}", stack.origin);
    assert_eq!(ui.state.help_page(&anna), Some(page));
    let page = format!("{}/help", stack.origin);
    assert_eq!(ui.state.help_page(""), Some(page));
    ui.state.offline = true;
    assert_eq!(ui.state.help_page(&anna), None);
    ui.state.offline = false;
    ui.state.apply(Act::Close);
    ui.state.apply(open());

    // The next step is an issue about them.
    ui.state.crm.record.then.text = "Send the offer tomorrow".into();
    act!(
        Act::Comment,
        "SELECT count(*) FROM issues WHERE workspace_id=$1 AND title='Send the offer' AND due_on IS NOT NULL",
        1
    );

    // A colleague writes down the role while the number is typed here. Both stay.
    ui.state.apply(on(Rec::Edit(
        RecordId::new(CrmKind::Contact, &*anna),
        "phone".into(),
    )));
    ui.state.crm.record.text = rune::TextEdit::new("+49 30 123456");
    let mut theirs = shown(&anna).await["contact"].clone();
    theirs["role"] = json!("Buyer");
    theirs["expected"] = theirs["rev"].take();
    let fields = theirs.as_object_mut().unwrap();
    // What only the server writes, and the stage, which is on the deal.
    let read_only = [
        "rev",
        "creator",
        "source",
        "last",
        "contacted",
        "created",
        "stage",
    ];
    fields.retain(|k, _| !read_only.contains(&k.as_str()));
    stack.op("contact.save", theirs).await;
    until(&mut ui, "their role", async |s| {
        s.db.contact(&anna).is_some_and(|c| c.role == "Buyer")
    })
    .await;
    assert_eq!(ui.state.crm.record.text.text, "+49 30 123456");
    act!(
        Act::Close,
        "SELECT count(*) FROM contacts WHERE workspace_id=$1 AND role='Buyer' \
         AND phone='+49 30 123456' AND email='anna@example.com'",
        1
    );

    // A note is written, corrected, removed and brought back.
    const LIVE: &str =
        "SELECT count(*) FROM contact_notes WHERE workspace_id=$1 AND archived_at IS NULL";
    ui.state.apply(open());
    ui.state.apply(on(Rec::Write(Write::Note)));
    ui.state.comment.text = "Met at the fair".into();
    act!(Act::Comment, LIVE, 1);
    // Both write from the same address, so the note is about the firm they are at.
    let firm = ui.state.record().unwrap().id;
    let note = ui.state.db.notes_of(&firm)[0].id.clone();
    ui.state.apply(on(Rec::Fix(note.clone())));
    ui.state.crm.record.words.text = "Met at the fair in Berlin".into();
    act!(
        Act::Close,
        "SELECT count(*) FROM contact_notes WHERE workspace_id=$1 AND text='Met at the fair in Berlin'",
        1
    );
    until(&mut ui, "the new words", async |s| {
        s.db.notes_of(&firm)[0].rev == "2"
    })
    .await;
    ui.state.apply(open());
    act!(on(Rec::Forget(note)), LIVE, 0);
    ui.state.apply(Act::Undo { sure: true });
    until(&mut ui, "the note again", async |s| {
        stack.count(LIVE).await == 1 && s.db.notes_of(&firm).len() == 1
    })
    .await;
    assert_eq!(
        ui.state.db.notes_of(&firm)[0].text,
        "Met at the fair in Berlin"
    );
}

/// Mails reach their customer over an address of the server. It is one click away in a window that
/// was open before, and there is no entry for it as long as the server has none.
#[tokio::test]
async fn the_address_for_mails_is_copied_from_the_customers() {
    let mut stack = Stack::new().await;
    stack.op("crm.setup", json!({})).await;
    let home = Temp::new();
    let mut ui = window(&stack, &home).await;
    until(&mut ui, "the settings", async |s| {
        !s.db.crm_settings.is_empty()
    })
    .await;
    let clip = rune::clipboard::memory();
    ui.use_clipboard(&clip);
    let run = |ui: &mut Window, act: crm_lists::Do| {
        ui.update(|s, tx| s.run(Act::Crm(CrmAct::Lists(act)), tx));
    };
    let offered = |ui: &Window| {
        let Some(zack_app::state::Overlay::Menu(menu)) = &ui.state.ov else {
            panic!("no menu");
        };
        menu.items.iter().any(|i| i.text == "Send mails along")
    };
    run(&mut ui, crm_lists::Do::More);
    assert!(!offered(&ui));
    ui.state.apply(Act::Close);

    stack.env.extend([
        ("ZACK_MAIL_DOMAIN", "in.example.com".into()),
        ("ZACK_MAIL_WEBHOOK_SECRET", "whsec_dGVzdA==".into()),
        ("RESEND_API_KEY", "test".into()),
    ]);
    stack.restart().await;
    let setup = stack.op("crm.setup", json!({})).await;
    let mail = text(&setup["settings"]["mail"]).to_owned();
    assert!(mail.ends_with("@in.example.com"), "{mail}");
    until(&mut ui, "the address", async |s| {
        s.db.crm_settings[0].mail.as_ref() == Some(&mail)
    })
    .await;
    run(&mut ui, crm_lists::Do::More);
    assert!(offered(&ui));
    ui.state.apply(Act::Close);
    run(&mut ui, crm_lists::Do::Mail);
    assert_eq!(clip.text().as_deref(), Some(&mail));
    assert_eq!(ui.state.toast.as_ref().unwrap().text, "Copied");
}

/// Two files, one of them longer than one request: what the window sends the server reads, writes
/// and takes back again.
#[tokio::test]
async fn files_come_in_and_go_out_again() {
    use zack_app::state::{Screen, crm_import::Do as Bring};
    use zack_proto::{ImportKind, ImportState, ImportStep};
    const PEOPLE: u32 = 510;
    let stack = Stack::new().await;
    let home = Temp::new();
    let mut ui = window(&stack, &home).await;
    until(&mut ui, "somebody", async |s| !s.db.me.is_empty()).await;
    let (firms, people) = (home.0.join("companies.csv"), home.0.join("contacts.csv"));
    std::fs::write(
        &firms,
        "Record ID,Company name,Company Domain Name\n1,Flowers,flowers.example\n",
    )
    .unwrap();
    let mut rows = "Record ID,First Name,Last Name,Email\n".to_owned();
    for n in 0..PEOPLE {
        rows += &format!("{n},Test,Person{n},p{n}@flowers.example\n");
    }
    std::fs::write(&people, rows).unwrap();
    let live = async |of: &str| {
        let sql =
            format!("SELECT count(*) FROM {of} WHERE workspace_id=$1 AND archived_at IS NULL");
        stack.count(&sql).await
    };
    let bring = |ui: &mut Window, act: Bring| {
        ui.update(|s, tx| s.run(Act::Crm(CrmAct::Import(act)), tx));
    };
    // The window asks again after a while how far it is, so its clock has to go on.
    let reaches = async |ui: &mut Window, to: ImportState| {
        let end = Instant::now() + Duration::from_secs(40);
        loop {
            ui.frame(0.5);
            ui.update(|s, tx| {
                s.poll(tx.clock(), tx);
            });
            let here = &ui.state.crm.import;
            assert_eq!(here.failed, None);
            if let Some(run) = here.run().filter(|r| r.state == to) {
                return run.clone();
            }
            assert!(Instant::now() < end, "{to:?}: {:?}", here.run());
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };

    ui.update(|s, tx| s.run(Act::Go(Screen::CrmImport), tx));
    bring(&mut ui, Bring::Add(vec![firms, people]));
    let run = reaches(&mut ui, ImportState::Ready).await;
    let new = |of: ImportKind| run.counts.iter().find(|c| c.of == of).map(|c| c.new);
    assert_eq!(
        [new(ImportKind::Company), new(ImportKind::Contact)],
        [Some(1), Some(PEOPLE)],
        "{run:?}"
    );
    // So far it only looked.
    assert_eq!([live("companies").await, live("contacts").await], [0, 0]);

    bring(&mut ui, Bring::Step(run.id, ImportStep::Write));
    reaches(&mut ui, ImportState::Done).await;
    assert_eq!(
        [live("companies").await, live("contacts").await],
        [1, i64::from(PEOPLE)]
    );
    until(&mut ui, "them in the window", async |s| {
        s.db.contacts.len() == PEOPLE as usize && s.db.companies.len() == 1
    })
    .await;

    bring(&mut ui, Bring::Step(run.id, ImportStep::Undo));
    reaches(&mut ui, ImportState::Undone).await;
    assert_eq!([live("companies").await, live("contacts").await], [0, 0]);
    until(&mut ui, "nobody in the window", async |s| {
        s.db.contacts.is_empty() && s.db.companies.is_empty()
    })
    .await;
}
