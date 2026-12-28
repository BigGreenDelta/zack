//! What the app says by itself: toasts, and the two dialogs that ask about a change it could not save.
use rune::{Env, Key, KeyEvent, Mods, Runtime};
use serde_json::json;
use zack_app::model::Remote;
use zack_app::state::wiki::Do;
use zack_app::state::{Act, ContactAct, Overlay, Screen, State};
use zack_app::store::Pending;
use zack_app::sync::News;
use zack_app::views::toasts::KEEP_FREE;
use zack_app::{keys, views};

const DT: f64 = 1.0 / 60.0;

struct Ui(Runtime<State>);
impl Ui {
    fn of(s: State, size: (f32, f32)) -> Self {
        let mut rt = Runtime::new(s, views::view, size, Env::new(true, 1.0));
        rt.hooks.on_key_capture = Some(keys::capture);
        rt.enable_key_warnings();
        rt.frame(0.0);
        Self(rt)
    }
    fn run(&mut self, act: Act) {
        self.0.update(|s, tx| s.run(act, tx));
        self.settle();
    }
    fn settle(&mut self) {
        for _ in 0..60 {
            self.0.frame(DT);
        }
    }
    fn say(&mut self, news: Vec<News>) {
        self.0.update(|s, tx| {
            s.receive(news, tx.clock());
            // As after every wake.
            s.over_toasts(false, tx);
        });
        self.settle();
    }
    fn key(&mut self, key: Key) {
        let mods = Mods::default();
        self.0.key(KeyEvent { key, mods });
        self.0.frame(DT);
    }
    fn click(&mut self, name: &str) {
        let all = self.0.elements();
        let e = all.iter().find(|e| e.label.as_deref() == Some(name));
        let [x, y, w, h] = e.unwrap_or_else(|| panic!("{name} is not drawn")).rect;
        self.0.pointer_down(x + w / 2.0, y + h / 2.0);
        self.0.pointer_up(x + w / 2.0, y + h / 2.0);
        self.0.frame(DT);
    }
    fn rect(&self, key: &str) -> Option<[f32; 4]> {
        let all = self.0.elements();
        let e = all.iter().find(|e| e.key.as_deref() == Some(key));
        e.map(|e| e.rect)
    }
    fn words(&self) -> String {
        self.0.accessibility_json().to_string()
    }
    fn problems(&self) -> Vec<String> {
        let all = self.0.elements();
        let notes = all.iter().filter(|e| {
            let k = e.key.as_deref().unwrap_or_default();
            k.starts_with("problem-")
        });
        notes.filter_map(|e| e.label.clone()).collect()
    }
}
fn trouble(n: usize) -> Vec<News> {
    (0..n)
        .map(|n| News::Say(format!("Not saved: the server refused change {n}")))
        .collect()
}

#[test]
fn a_problem_stays_until_somebody_closes_it() {
    let mut ui = Ui::of(State::mock(), (1440.0, 900.0));
    ui.say(trouble(2));
    let id = ui.0.state.db.issues[0].id.clone();
    ui.run(Act::Priority(vec![id], 4));
    assert_eq!(ui.problems().len(), 2, "the change took no problem away");
    assert!(ui.rect("toast").is_some());
    for _ in 0..12 {
        ui.0.frame(1.0);
        ui.0.update(|s, tx| {
            let now = tx.clock();
            s.poll(now, tx);
        });
    }
    ui.settle();
    assert!(ui.rect("toast").is_none(), "what worked goes by itself");
    assert_eq!(ui.problems().len(), 2);
    ui.click("Dismiss");
    ui.settle();
    assert_eq!(ui.problems().len(), 1);
    ui.click("Dismiss");
    ui.settle();
    assert!(ui.rect("toasts").is_none());
}

#[test]
fn a_sync_problem_goes_when_sync_works_again() {
    let mut ui = Ui::of(State::mock(), (1440.0, 900.0));
    let bad = || News::Sync("Sync refused: too many requests".into());
    let link = |offline| News::Link {
        offline,
        queued: 0,
        unconfirmed: false,
    };
    ui.say(vec![bad(), link(true)]);
    ui.say(vec![bad(), link(true)]);
    assert_eq!(
        ui.problems().len(),
        1,
        "one problem, however often it is said"
    );
    ui.say(vec![link(false)]);
    assert!(ui.problems().is_empty());
    // Closed by hand it does not come back with the next try, only with the next outage.
    ui.say(vec![bad(), link(true)]);
    ui.click("Dismiss");
    ui.say(vec![bad(), link(true)]);
    assert!(ui.problems().is_empty());
    ui.say(vec![link(false)]);
    ui.say(vec![bad(), link(true)]);
    assert_eq!(ui.problems().len(), 1);
}

#[test]
fn no_toast_covers_a_field() {
    let s = State::mock();
    let contact = s.db.contacts[0].clone();
    let contacts = |more: Vec<ContactAct>| {
        let all = [ContactAct::Tab(true)].into_iter().chain(more);
        let mut way = vec![Act::OpenProject(contact.project.clone())];
        way.extend(all.map(Act::Contact));
        way
    };
    let ask = s.db.inbox[0].id.clone();
    let pick = s.db.issues[0].id.clone();
    let issues = Act::Go(Screen::Issues);
    let scenes: Vec<(&str, Vec<Act>)> = vec![
        ("a reply", vec![Act::Reply(ask)]),
        ("an issue", vec![issues.clone(), Act::Open("Z-42".into())]),
        ("a selection", vec![issues, Act::Pick(pick)]),
        ("contacts", contacts(vec![])),
        (
            "a contact",
            contacts(vec![ContactAct::Open(contact.id.clone())]),
        ),
        (
            "a meeting",
            contacts(vec![
                ContactAct::Open(contact.id.clone()),
                ContactAct::Meeting(true),
            ]),
        ),
        (
            "a wiki page",
            vec![Act::OpenPage("payments".into()), Act::Wiki(Do::End)],
        ),
        ("a new issue", vec![Act::New(String::new())]),
        ("a new project", vec![Act::NewProject]),
        ("connect", vec![Act::Connect]),
        ("the palette", vec![Act::Palette]),
    ];
    for size in [(1440.0, 900.0), (1100.0, 700.0)] {
        for (name, way) in &scenes {
            let mut ui = Ui::of(State::mock(), size);
            way.iter().for_each(|a| ui.run(a.clone()));
            ui.say(trouble(3));
            assert_eq!(ui.problems().len(), 3, "{name}");
            let [x, y, w, h] = ui.rect("toasts").unwrap();
            assert!(
                x >= 0.0 && y >= 0.0 && x + w <= size.0 && y + h <= size.1,
                "{name}: the toasts leave the window at {:?}",
                [x, y, w, h]
            );
            let all = ui.0.elements();
            for e in all.iter().filter(|e| !e.exiting) {
                let key = e.key.as_deref().unwrap_or_default();
                let typed = matches!(e.role, "textbox" | "searchbox" | "text_input" | "textarea");
                // In a page every block is a field, and only the one with the cursor counts.
                let block = key.starts_with("text-") || key.starts_with("cell-");
                if typed && block && !e.focused {
                    continue;
                }
                assert!(
                    !typed || block || KEEP_FREE.contains(&key),
                    "{name}: {key} can be covered"
                );
                if !typed && key != "capsule" {
                    continue;
                }
                let [a, b, c, d] = e.rect;
                assert!(
                    a >= x + w || x >= a + c || b >= y + h || y >= b + d,
                    "{name} at {size:?}: the toasts at {:?} cover {key} at {:?}",
                    [x, y, w, h],
                    e.rect
                );
            }
        }
    }
}

/// An issue the server knows, and a write to it that came too late.
fn late(title: &str) -> (State, Pending) {
    let mut s = State::mock();
    let i = s.db.issue_mut("Z-42").unwrap();
    i.title = "Verify webhooks before the launch".into();
    i.remote = Some(Remote {
        id: "i-42".into(),
        rev: "8".into(),
    });
    let p = Pending {
        key: "write-1".into(),
        op: "issue.update".into(),
        input: json!({"id": "i-42", "patch": {"title": title}}),
        base_rev: "7".into(),
    };
    (s, p)
}

#[test]
fn a_conflict_says_what_happened_and_marks_the_words() {
    let (s, write) = late("Verify all webhooks before the demo");
    let mut ui = Ui::of(s, (1440.0, 900.0));
    ui.say(vec![News::Rejected {
        write,
        text: "Someone changed this first".into(),
        stale: true,
        restored: false,
    }]);
    ui.0.update(|s, tx| {
        let now = tx.clock();
        s.poll(now, tx);
    });
    ui.settle();
    assert!(matches!(ui.0.state.ov, Some(Overlay::Conflict(_))));
    let words = ui.words();
    for w in [
        "Edit not saved",
        "Z-42 changed while you were editing",
        "Current title",
        "Your title",
        "Keep current",
        "Use mine",
    ] {
        assert!(words.contains(w), "{w}");
    }
    let shown = |key: &str| {
        let all = ui.0.elements();
        let e = all.iter().find(|e| e.key.as_deref() == Some(key));
        e.and_then(|e| e.text.clone()).unwrap_or_default()
    };
    assert_eq!(shown("current-title"), "Verify webhooks before the launch");
    assert_eq!(shown("mine-title"), "Verify all webhooks before the demo");
}

#[test]
fn evidence_says_what_waits_and_why() {
    let (s, mut write) = late("Verify all webhooks");
    write.input["evidence"] = json!({"source_ref": "a call", "note": ""});
    let mut ui = Ui::of(s, (1440.0, 900.0));
    ui.say(vec![News::Rejected {
        write,
        text: "Not saved: the source is unknown".into(),
        stale: false,
        restored: false,
    }]);
    ui.0.update(|s, tx| {
        let now = tx.clock();
        s.poll(now, tx);
    });
    ui.settle();
    assert!(matches!(ui.0.state.ov, Some(Overlay::Evidence)));
    let words = ui.words();
    for w in [
        "Add evidence",
        "Not sent yet. This profile is an agent",
        "Z-42 Verify webhooks before the launch",
        "Not saved: the source is unknown",
    ] {
        assert!(words.contains(w), "{w}");
    }
    ui.key(Key::Escape);
    assert!(ui.0.state.ov.is_none() && ui.0.state.proof_note().is_none());
}
