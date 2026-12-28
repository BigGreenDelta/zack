//! Closing is not discarding. A real window over a real store: whatever closes a dialog, its text is
//! on the disk at once, also if the app dies right after, and back when the same dialog opens again.
use super::*;
use crate::state::Overlay;
use rune::{Key, KeyEvent, Mods, TextEdit};

const WORDS: &str = "Half a thought";

/// A dialog to type in: what opens it, its first field and what sends it.
type Dialog = (&'static str, fn() -> Act, fn(&mut State) -> &mut TextEdit);
fn needs(issue: &str) -> Act {
    Act::Status(vec![issue.into()], crate::model::St::Needs)
}
const DIALOGS: [Dialog; 3] = [
    (
        "new issue",
        || Act::New(String::new()),
        |s| &mut s.draft.title,
    ),
    ("new project", || Act::NewProject, |s| &mut s.draft.title),
    ("question", || needs("Z-42"), |s| &mut s.question),
];
fn send_of(name: &str) -> Act {
    match name {
        "new issue" => Act::Create,
        "new project" => Act::CreateProject,
        _ => Act::Ask("Z-42".into()),
    }
}

/// Everything that closes a dialog. Each ends with no dialog on screen.
type Way = (&'static str, fn(&mut Window));
const WAYS: [Way; 7] = [
    ("a click beside it", |ui| {
        // The sidebar, under the scrim.
        ui.pointer_down(40.0, 700.0);
        ui.pointer_up(40.0, 700.0);
    }),
    ("Esc", |ui| press(ui, Key::Escape)),
    ("its button", |ui| {
        let all = ui.elements();
        let close = |e: &&rune::ElementInfo| {
            e.role == "button" && e.accessible_name.as_deref() == Some("Close")
        };
        let [x, y, w, h] = all.iter().rfind(close).expect("no Close button").rect;
        ui.pointer_down(x + w / 2.0, y + h / 2.0);
        ui.pointer_up(x + w / 2.0, y + h / 2.0);
    }),
    ("a link", |ui| {
        ui.update(|s, tx| crate::platform::links::opened(s, "zack://wiki", tx));
    }),
    ("the menu bar", |ui| {
        ui.update(|s, tx| s.run(Act::Go(crate::state::Screen::Projects), tx));
    }),
    ("the search", |ui| {
        ui.update(|s, tx| {
            s.run(Act::Palette, tx);
            s.run(Act::CloseOverlay, tx);
        });
    }),
    ("another dialog", |ui| {
        ui.update(|s, tx| {
            s.run(Act::Connect, tx);
            s.run(Act::CloseOverlay, tx);
        });
    }),
];

fn desk(device: &Device) -> Window {
    let mut ui = window(device);
    ui.hooks.on_key_capture = Some(crate::keys::capture);
    wait(&mut ui, "a list", |s| {
        s.db.issue("Z-42").is_some() && s.current
    });
    ui
}
fn run(ui: &mut Window, act: Act) {
    ui.update(|s, tx| s.run(act, tx));
    ui.frame(0.0);
    ui.frame(0.5);
}
/// The next frame takes the key.
fn press(ui: &mut Window, key: Key) {
    let mods = Mods::default();
    ui.key(KeyEvent { key, mods });
    ui.frame(1.0 / 60.0);
}
/// What lies on the disk. The file is read by somebody else, as after a crash.
fn stored(device: &Device) -> String {
    let db = rusqlite::Connection::open(device.0.join("replica.sqlite3")).unwrap();
    let row = "SELECT coalesce((SELECT local FROM conflicts WHERE key='drafts'),'')";
    db.query_row(row, [], |r| r.get(0)).unwrap()
}
fn lands(device: &Device, what: &str, f: impl Fn(&str) -> bool) {
    let end = Instant::now() + Wait::from_secs(10);
    while !f(&stored(device)) {
        assert!(Instant::now() < end, "{what}: {}", stored(device));
        std::thread::sleep(Wait::from_millis(5));
    }
}
/// The app is gone without a chance to save anything.
fn died(device: &Device, ui: Window) -> Window {
    drop(ui);
    desk(device)
}
fn button(ui: &mut Window, name: &str) -> bool {
    ui.frame(0.0);
    let all = ui.elements();
    all.iter()
        .any(|e| e.role == "button" && e.accessible_name.as_deref() == Some(name))
}
fn typed_into(ui: &mut Window, open: Act, field: fn(&mut State) -> &mut TextEdit, words: &str) {
    run(ui, open);
    assert_eq!(field(&mut ui.state).text, "", "somebody else's words");
    assert!(!button(ui, "Discard draft"), "nothing was kept yet");
    // A person types, so the field has the caret.
    for c in words.chars() {
        press(ui, Key::Text(c.to_string()));
    }
    assert_eq!(field(&mut ui.state).text, words);
}
fn comes_back(ui: &mut Window, open: Act, field: fn(&mut State) -> &mut TextEdit, what: &str) {
    run(ui, open);
    let edit = field(&mut ui.state);
    assert_eq!(edit.text, WORDS, "{what}");
    let caret = (edit.anchor, edit.focus);
    assert_eq!(caret, (WORDS.len(), WORDS.len()), "{what}: the caret");
    assert!(button(ui, "Discard draft"), "{what}");
}

#[test]
fn whatever_closes_a_dialog_keeps_its_text_here_and_on_the_disk() {
    for (name, open, field) in DIALOGS {
        let (origin, _fake) = serve();
        for (way, close) in WAYS {
            let what = format!("{name}, {way}");
            let device = Device::new(&origin);
            let mut ui = desk(&device);
            typed_into(&mut ui, open(), field, WORDS);
            close(&mut ui);
            ui.frame(1.0);
            assert!(ui.state.ov.is_none(), "{what}: {:?}", ui.state.ov);
            assert!(!on_screen(&mut ui, WORDS), "{what}");
            lands(&device, &what, |d| d.contains(WORDS));
            comes_back(&mut ui, open(), field, &what);

            // Closed again, and the app dies. The next one opens without the dialog, and has it.
            run(&mut ui, Act::CloseOverlay);
            lands(&device, &what, |d| d.contains("\"shut\":true"));
            let mut ui = died(&device, ui);
            assert!(ui.state.ov.is_none(), "{what}: it opened by itself");
            comes_back(&mut ui, open(), field, &what);

            // Quit with the dialog open: it is on screen again, and closes like any other.
            assert_eq!(quit(&mut ui).1, rune::QuitResponse::Quit);
            let mut ui = died(&device, ui);
            wait(&mut ui, "the dialog", |s| s.holding());
            assert_eq!(field(&mut ui.state).text, WORDS, "{what}");
            ui.frame(0.0);
            ui.frame(0.5);
            close(&mut ui);
            ui.frame(2.0);
            lands(&device, &what, |d| d.contains("\"shut\":true"));
            comes_back(&mut ui, open(), field, &what);

            // Sent, it is gone everywhere.
            run(&mut ui, send_of(name));
            lands(&device, &what, str::is_empty);
            run(&mut ui, open());
            assert_eq!(field(&mut ui.state).text, "", "{what}: sent");
            let mut ui = died(&device, ui);
            run(&mut ui, open());
            assert_eq!(field(&mut ui.state).text, "", "{what}: sent, restarted");
        }
    }
}

#[test]
fn discarding_is_one_act_and_undo_takes_it_back() {
    for (name, open, field) in DIALOGS {
        let (origin, _fake) = serve();
        let device = Device::new(&origin);
        let mut ui = desk(&device);
        typed_into(&mut ui, open(), field, WORDS);
        run(&mut ui, Act::CloseOverlay);
        comes_back(&mut ui, open(), field, name);
        for _ in 0..2 {
            run(&mut ui, Act::DropDraft);
            assert!(ui.state.ov.is_none() && toasted(&ui.state, "Draft discarded"));
            lands(&device, name, str::is_empty);
            assert!(button(&mut ui, "Undo"));
            // The key beside the word in the notice.
            press(&mut ui, Key::Text("z".into()));
            ui.frame(1.0);
            assert!(ui.state.holding(), "{name}");
            assert_eq!(field(&mut ui.state).text, WORDS, "{name}");
            lands(&device, name, |d| d.contains(WORDS));
        }
        run(&mut ui, Act::DropDraft);
        lands(&device, name, str::is_empty);
        run(&mut ui, open());
        assert_eq!(field(&mut ui.state).text, "", "{name}");
        assert!(!button(&mut ui, "Discard draft"), "{name}");
        run(&mut ui, Act::CloseOverlay);
        assert!(!toasted(&ui.state, "kept"), "{name}: nothing was typed");
        let mut ui = died(&device, ui);
        run(&mut ui, open());
        assert_eq!(field(&mut ui.state).text, "", "{name}");
    }
}

/// Two drafts of one kind, and a question for each issue.
#[test]
fn no_draft_takes_the_place_of_another() {
    let (origin, _fake) = serve();
    let device = Device::new(&origin);
    let mut ui = desk(&device);
    run(&mut ui, Act::New("First".into()));
    // The search starts another one with a title of its own.
    run(&mut ui, Act::New("Second".into()));
    assert_eq!(ui.state.draft.title.text, "Second");
    let other = ui.state.db.issues.iter().find(|i| i.id != "Z-42");
    let other = other.unwrap().id.clone();
    for (issue, words) in [("Z-42", "Mine"), (&other, "Theirs")] {
        run(&mut ui, needs(issue));
        assert_eq!(ui.state.question.text, "", "{issue}");
        ui.update(|s, _| s.question = TextEdit::new(words));
    }
    run(&mut ui, Act::CloseOverlay);
    lands(&device, "all of it", |d| {
        ["First", "Second", "Mine", "Theirs"].map(|w| d.contains(w)) == [true; 4]
    });
    let mut ui = died(&device, ui);
    run(&mut ui, needs("Z-42"));
    assert_eq!(ui.state.question.text, "Mine");
    run(&mut ui, needs(&other));
    assert_eq!(ui.state.question.text, "Theirs");
    // The search lists what waits, and opens it.
    run(&mut ui, Act::Palette);
    assert!(on_screen(&mut ui, "Continue new issue: First"));
    run(&mut ui, Act::CloseOverlay);
    for title in ["Second", "First", ""] {
        run(&mut ui, Act::New(String::new()));
        assert_eq!(ui.state.draft.title.text, title);
        run(&mut ui, Act::Create);
        run(&mut ui, Act::CloseOverlay);
    }
}

/// Both windows are of one person on one device. Neither takes a draft of the other from the disk.
#[test]
fn two_windows_keep_the_drafts_of_both() {
    let (origin, _fake) = serve();
    let device = Device::new(&origin);
    let [mut one, mut two] = [desk(&device), desk(&device)];
    run(&mut one, Act::New("From one".into()));
    run(&mut one, Act::CloseOverlay);
    lands(&device, "one", |d| d.contains("From one"));
    run(&mut two, Act::New("From two".into()));
    run(&mut two, Act::CloseOverlay);
    lands(&device, "two", |d| {
        d.contains("From one") && d.contains("From two")
    });
    // What the first one sends is gone, and only that.
    run(&mut one, Act::New(String::new()));
    assert_eq!(one.state.draft.title.text, "From one");
    run(&mut one, Act::Create);
    lands(&device, "sent", |d| {
        !d.contains("From one") && d.contains("From two")
    });
    for ui in [&mut one, &mut two] {
        assert_eq!(quit(ui).1, rune::QuitResponse::Quit);
    }
    drop(one);
    let mut ui = died(&device, two);
    run(&mut ui, Act::New(String::new()));
    assert_eq!(ui.state.draft.title.text, "From two");
}

/// A closed draft opens only for who wrote it, in the workspace it is about.
#[test]
fn a_draft_opens_for_nobody_else_and_nowhere_else() {
    let (origin, fake) = serve();
    let device = Device::new(&origin);
    let mut ui = desk(&device);
    for (_, open, field) in DIALOGS {
        typed_into(&mut ui, open(), field, WORDS);
        run(&mut ui, Act::CloseOverlay);
    }
    // Another person, and the same person in another workspace. First in the window that is open.
    for (token, ids, file) in [
        ("other-token", [1, 9, 9], "person.sqlite3"),
        ("elsewhere", [7, 2, 8], "workspace.sqlite3"),
    ] {
        fake.lock().unwrap().who.insert(token.into(), ids);
        device.sign_in_as(&origin, token, ids);
        let theirs = Some(device.0.join(file));
        let live = start(device.login(), theirs.clone(), || {}).unwrap();
        ui.update(|s, _| s.signed_in(|| Ok(live), &[], None));
        for restarted in [false, true] {
            if restarted {
                let live = start(device.login(), theirs.clone(), || {}).unwrap();
                ui = window_of(live);
            }
            wait(&mut ui, "their list", |s| {
                s.current && s.db.issue("Z-42").is_some()
            });
            assert!(ui.state.ov.is_none(), "{token}");
            for (name, open, field) in DIALOGS {
                run(&mut ui, open());
                assert_eq!(field(&mut ui.state).text, "", "{token}, {name}");
                assert!(!button(&mut ui, "Discard draft"), "{token}, {name}");
                run(&mut ui, Act::CloseOverlay);
            }
            run(&mut ui, Act::Palette);
            assert!(!on_screen(&mut ui, WORDS), "{token}");
            run(&mut ui, Act::CloseOverlay);
        }
    }
    device.sign_in(&origin, "old-token");
    let mut ui = died(&device, ui);
    for (name, open, field) in DIALOGS {
        comes_back(&mut ui, open(), field, name);
        run(&mut ui, Act::CloseOverlay);
    }
}

fn with_an_agent() -> (Arc<Mutex<Fake>>, Device) {
    let (origin, fake) = serve();
    let bot = uuid::Uuid::from_u128(12);
    {
        let mut f = fake.lock().unwrap();
        f.who.insert("bot".into(), [1, 12, 3]);
        let data = json!({"kind": "agent", "name": "Bot", "handle": "bot"});
        f.more = vec![row("actor", &bot.to_string(), "1", data)];
    }
    let device = Device::new(&origin);
    device.sign_in_as(&origin, "bot", [1, 12, 3]);
    (fake, device)
}
/// An agent says why it changes something. What it typed for that waits like any other text, and the
/// change is sent once, with the evidence, or not at all.
#[test]
fn evidence_waits_with_its_change() {
    let (fake, device) = with_an_agent();
    let note = |s: &mut State| s.evidence = TextEdit::new(WORDS);
    let open = |s: &State| matches!(s.ov, Some(Overlay::Evidence));

    // A new title.
    let mut ui = desk(&device);
    run(&mut ui, Act::Open("Z-42".into()));
    ui.update(|s, _| s.title_edit = TextEdit::new("Retitled"));
    run(&mut ui, Act::Close);
    assert!(open(&ui.state));
    ui.update(|s, _| note(s));
    ui.update(|s, tx| crate::platform::links::opened(s, "zack://wiki", tx));
    assert!(ui.state.ov.is_none() && toasted(&ui.state, "Not sent"));
    lands(&device, "the change", |d| {
        d.contains(WORDS) && d.contains("Retitled")
    });
    let mut ui = died(&device, ui);
    assert!(ui.state.ov.is_none());
    run(&mut ui, Act::Palette);
    assert!(on_screen(
        &mut ui,
        &format!("Continue evidence: Retitled, {WORDS}")
    ));
    let at = first_of(&ui.state, "Continue evidence");
    run(&mut ui, Act::PaletteRun(at));
    assert!(open(&ui.state) && button(&mut ui, "Discard draft"));
    assert_eq!(ui.state.evidence.text, WORDS);
    run(&mut ui, Act::DropDraft);
    lands(&device, "discarded", str::is_empty);
    run(&mut ui, Act::Undo { sure: true });
    assert_eq!(ui.state.evidence.text, WORDS);
    ui.update(|s, _| s.source_ref = TextEdit::new("Z-1"));
    run(&mut ui, Act::SubmitEvidence);
    lands(&device, "sent", str::is_empty);
    wait(&mut ui, "sent", |s| {
        s.queued == 0 && !posts(&fake).is_empty()
    });
    let f = fake.lock().unwrap();
    let mut bodies = f.seen.iter().filter(|s| s.line.contains(UPDATE));
    let body = bodies.next().unwrap().body.to_string();
    assert!(body.contains("Retitled") && body.contains(WORDS), "{body}");
    assert!(bodies.next().is_none(), "sent twice");
    drop(f);

    // A new issue: evidence and issue wait as one.
    run(&mut ui, Act::New("From a bot".into()));
    run(&mut ui, Act::Create);
    assert!(open(&ui.state));
    ui.update(|s, _| note(s));
    run(&mut ui, Act::Go(crate::state::Screen::Wiki));
    assert!(ui.state.ov.is_none());
    lands(&device, "the issue", |d| {
        d.contains("From a bot") && d.contains(WORDS)
    });
    let mut ui = died(&device, ui);
    run(&mut ui, Act::New(String::new()));
    assert_eq!(ui.state.draft.title.text, "From a bot");
    run(&mut ui, Act::Create);
    assert!(open(&ui.state) && ui.state.evidence.text == WORDS);
}
fn first_of(s: &State, text: &str) -> usize {
    let rows = s.results();
    let mut items = rows.iter().flatten();
    items.position(|i| i.text.starts_with(text)).unwrap()
}

/// An edit of a page, `n` as in [`Act::Edit`], and the evidence dialog it opens.
fn rewrite(ui: &mut Window, n: usize, words: &str) {
    run(ui, Act::Edit(n));
    ui.update(|s, _| s.block_edit = TextEdit::new(words));
    run(ui, Act::EndEdit);
    assert!(matches!(ui.state.ov, Some(Overlay::Evidence)), "{words}");
}
fn give(ui: &mut Window, note: &str) {
    ui.update(|s, _| s.evidence = TextEdit::new(note));
}
fn submit(ui: &mut Window) {
    ui.update(|s, _| s.source_ref = TextEdit::new("Z-1"));
    run(ui, Act::SubmitEvidence);
}
/// What reached the server for this operation.
fn arrived(ui: &mut Window, fake: &Mutex<Fake>, op: &str, count: usize) -> Vec<Value> {
    let bodies = || -> Vec<Value> {
        let f = fake.lock().unwrap();
        let hits = f.seen.iter().filter(|s| s.line.ends_with(op));
        hits.map(|s| s.body.clone()).collect()
    };
    wait(ui, op, |s| s.queued == 0 && bodies().len() == count);
    bodies()
}
fn a_page(ui: &mut Window) {
    let page = ui.state.db.pages.iter().find(|p| p.remote.is_some());
    let page = page.unwrap().id.clone();
    run(ui, Act::OpenPage(page));
}

/// A page is sent whole. The second edit is made on the page without the first one, so the first one
/// has to come along, or it would be gone.
#[test]
fn a_second_edit_of_a_page_takes_the_waiting_one_along() {
    let (fake, device) = with_an_agent();
    let mut ui = desk(&device);
    a_page(&mut ui);
    rewrite(&mut ui, 0, "FirstWords");
    give(&mut ui, WORDS);
    run(&mut ui, Act::CloseOverlay);
    lands(&device, "the first", |d| d.contains("FirstWords"));
    for (n, words) in [(1, "SecondWords"), (usize::MAX, "ThirdWords")] {
        rewrite(&mut ui, n, words);
        assert_eq!(ui.state.evidence.text, WORDS, "{words}");
        run(&mut ui, Act::CloseOverlay);
        lands(&device, words, |d| {
            d.contains("FirstWords") && d.contains(words)
        });
        ui = died(&device, ui);
        a_page(&mut ui);
    }
    run(&mut ui, Act::Palette);
    let at = first_of(&ui.state, "Continue evidence: ThirdWords");
    run(&mut ui, Act::PaletteRun(at));
    submit(&mut ui);
    let sent = arrived(&mut ui, &fake, "page.save", 1).remove(0);
    let text = sent["markdown"].as_str().unwrap();
    assert!(text.starts_with("FirstWords\n\n"), "{text}");
    assert!(text.contains("SecondWords") && text.contains("- one\n- two"));
    assert_eq!(sent["title"], "ThirdWords");
    lands(&device, "sent", str::is_empty);
}

/// Two versions of the same words. Both wait, each with its own evidence, also over a restart. The one
/// that is sent last says which version it was written for, so the server can ask.
#[test]
fn two_versions_of_the_same_words_both_wait() {
    type Write = fn(&mut Window, &str);
    let kinds: [(&str, &str, Write); 2] = [
        ("page.save", "1", |ui, words| {
            a_page(ui);
            rewrite(ui, 0, words);
        }),
        ("issue.update", "4", |ui, words| {
            run(ui, Act::Open("Z-42".into()));
            ui.update(|s, _| s.title_edit = TextEdit::new(words));
            run(ui, Act::Close);
        }),
    ];
    for (op, rev, write) in kinds {
        let (fake, device) = with_an_agent();
        let mut ui = desk(&device);
        for (words, note) in [("OneWay", "Because one"), ("AnotherWay", "Because two")] {
            write(&mut ui, words);
            assert_eq!(ui.state.evidence.text, "", "{op}: evidence for other words");
            give(&mut ui, note);
            run(&mut ui, Act::CloseOverlay);
        }
        lands(&device, op, |d| {
            ["OneWay", "Because one", "AnotherWay", "Because two"].map(|w| d.contains(w))
                == [true; 4]
        });
        let mut ui = died(&device, ui);
        for (count, words) in [(1, "Because two"), (2, "Because one")] {
            ui.update(|s, tx| {
                s.run(Act::Palette, tx);
                s.query = TextEdit::new(words);
            });
            let at = first_of(&ui.state, "Continue evidence");
            run(&mut ui, Act::PaletteRun(at));
            assert_eq!(ui.state.evidence.text, words, "{op}");
            submit(&mut ui);
            let sent = arrived(&mut ui, &fake, op, count);
            assert_eq!(sent[count - 1]["expected"], rev, "{op}, {words}");
        }
        let sent = arrived(&mut ui, &fake, op, 2);
        assert!(sent[0].to_string().contains("AnotherWay"), "{op}");
        assert!(sent[1].to_string().contains("OneWay"), "{op}");
    }
}

/// Fields that lie on a screen and not in a dialog: whatever comes after typing puts them on the
/// disk, without a quit.
#[test]
fn a_field_on_a_screen_is_on_the_disk_after_the_next_action() {
    let (_fake, device, mut ui) = open_window();
    wait(&mut ui, "a list", |s| s.current);
    ui.hooks.on_key_capture = Some(crate::keys::capture);
    ui.update(|s, tx| {
        s.comment = TextEdit::new("TypedComment");
        s.run(Act::Go(crate::state::Screen::Inbox), tx);
    });
    lands(&device, "the comment", |d| d.contains("TypedComment"));
    ui.update(|s, _| _ = s.reply.insert("ask".into(), TextEdit::new("TypedAnswer")));
    run(&mut ui, Act::OpenProject("checkout".into()));
    lands(&device, "the answer", |d| d.contains("TypedAnswer"));
    run(&mut ui, Act::Contact(ContactAct::Start));
    ui.frame(1.0);
    ui.update(|s, _| s.contacts.add = TextEdit::new("TypedContact"));
    // Esc leaves the field.
    press(&mut ui, Key::Escape);
    lands(&device, "the contact", |d| {
        ["TypedComment", "TypedAnswer", "TypedContact"].map(|w| d.contains(w)) == [true; 3]
    });
}
