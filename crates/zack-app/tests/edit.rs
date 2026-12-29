//! What an issue gets besides its fields: one line that makes it, files, templates and its history.
//! Every step is a key, a press or a drop, in the window without a server.
use rune::{Env, Key, KeyEvent, Mods, Runtime};
use serde_json::json;
use std::path::PathBuf;
use zack_app::actions::{self, On};
use zack_app::model::Issue;
use zack_app::state::templates::{self, Of};
use zack_app::state::{Act, Overlay, Screen, State};
use zack_app::{keys, views};
use zack_proto::{Change, Event, Id, Ref, Seq};

const ONE: &str = "Z-40";

struct Ui(Runtime<State>);
impl Ui {
    fn new() -> Self {
        let mut s = State::mock();
        s.apply(Act::Go(Screen::Issues));
        let mut rt = Runtime::new(s, views::view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.hooks.on_key_capture = Some(keys::capture);
        let mut ui = Self(rt);
        ui.draw();
        ui
    }
    fn open() -> Self {
        let mut ui = Self::new();
        ui.run(Act::Open(ONE.into()));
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
    fn press(&mut self, key: Key, mods: Mods) {
        self.0.key(KeyEvent { key, mods });
        self.draw();
    }
    fn key(&mut self, key: Key) {
        self.press(key, Mods::default());
    }
    fn send(&mut self) {
        let mac = cfg!(target_os = "macos");
        let mods = Mods {
            cmd: true,
            ctrl: !mac,
            ..Mods::default()
        };
        self.press(Key::Enter, mods);
    }
    fn write(&mut self, text: &str) {
        for c in text.chars() {
            let key = Key::Text(c.to_string());
            self.0.key(KeyEvent {
                key,
                mods: Mods::default(),
            });
        }
        self.draw();
    }
    fn at(&self, key: &str) -> (f32, f32) {
        let at = self.0.find(key);
        at.unwrap_or_else(|| panic!("{key} is not on screen"))
    }
    fn click(&mut self, key: &str) {
        let (x, y) = self.at(key);
        self.0.pointer_down(x, y);
        self.0.pointer_up(x, y);
        self.draw();
    }
    fn drop_on(&mut self, key: &str, files: Vec<PathBuf>) {
        let at = self.at(key);
        self.0.drop_files(files, Some(at));
        self.draw();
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
    fn issue(&self) -> &Issue {
        self.s().db.issue(ONE).unwrap()
    }
    fn toast(&self) -> &str {
        self.s().toast.as_ref().map_or("", |t| &t.text)
    }
}

// ── One line ───────────────────────────────────────────────────────────────

#[test]
fn a_line_makes_a_private_issue_of_mine_with_the_day_out_of_its_words() {
    let mut ui = Ui::new();
    let before = ui.s().db.issues.len();
    ui.run(Act::Capture);
    assert!(ui.s().draft.line && ui.s().draft.private);
    ui.write("Call the printer tomorrow");
    let day = ui.s().draft_day();
    assert_eq!(day.0, "Call the printer");
    ui.key(Key::Enter);
    assert!(ui.s().ov.is_none());
    let made = &ui.s().db.issues[0];
    assert_eq!(made.title, "Call the printer");
    assert!(made.private && made.due.is_some() && made.project.is_empty());
    assert_eq!(made.who, ui.s().db.me);
    assert_eq!(ui.s().db.issues.len(), before + 1);
}

#[test]
fn a_day_that_somebody_closed_is_text_again_and_a_day_alone_is_a_title() {
    let mut ui = Ui::new();
    ui.run(Act::Capture);
    ui.write("Call the printer tomorrow");
    ui.run(Act::DraftDay(None));
    ui.key(Key::Enter);
    let made = &ui.s().db.issues[0];
    assert_eq!(made.title, "Call the printer tomorrow");
    assert!(made.due.is_none());

    ui.run(Act::Capture);
    ui.write("tomorrow");
    assert!(ui.s().day_said().is_none());
    // The whole form keeps what was typed.
    ui.click("new-more");
    assert!(!ui.s().draft.line);
    assert_eq!(ui.s().draft.title.text, "tomorrow");
}

// ── Files ──────────────────────────────────────────────────────────────────

/// A folder of its own for one test, gone with it.
struct Dir(PathBuf);
impl Dir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("zack-edit-{}", Id::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }
    fn picture(&self, name: &str) -> PathBuf {
        let rgba = [200, 80, 40, 255].repeat(40 * 30);
        let image = rune::ClipboardImage::from_rgba(40, 30, &rgba).unwrap();
        self.file(name, image.png())
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_file_dropped_on_the_panel_is_under_the_issue_and_a_picture_opens_large() {
    let dir = Dir::new();
    let mut ui = Ui::open();
    assert!(!ui.says("Files"));
    let two = vec![dir.picture("shot.png"), dir.file("notes.txt", b"words")];
    ui.drop_on("issue-title", two);
    let names: Vec<_> = ui.s().files().iter().map(|x| &*x.file.name).collect();
    assert_eq!(names, ["shot.png", "notes.txt"]);
    let id = ui.s().files()[0].file.id;
    assert_eq!(ui.s().picture(id).unwrap().size, [40, 30]);

    ui.run(Act::Files(zack_app::state::files::Do::Show(id)));
    assert!(ui.0.find("file-large").is_some());
    // One press asks, the second one does it.
    ui.click("file-remove");
    assert!(ui.says("Remove for good") && ui.s().files().len() == 2);
    ui.click("file-remove");
    assert_eq!(ui.s().files().len(), 1);
    assert!(ui.s().ov.is_none());
}

#[test]
fn a_link_in_a_comment_leads_where_it_says() {
    let mut ui = Ui::open();
    let page = ui.s().db.pages[0].id.clone();
    let words = format!("[[{page}]] https://a.example\n\nand [[Z-42]]");
    ui.0.update(|s, _| s.comment = rune::TextEdit::new(&*words));
    ui.run(Act::Comment);
    let links = |ui: &Ui| -> Vec<[f32; 4]> {
        let all = ui.0.elements();
        let inside = all
            .iter()
            .filter(|e| e.path.contains("inspector-") && e.role == "link");
        inside.map(|e| e.rect).collect()
    };
    let press = |ui: &mut Ui, n: usize| {
        let [x, y, w, h] = links(ui)[n];
        ui.0.pointer_down(x + w / 2.0, y + h / 2.0);
        ui.0.pointer_up(x + w / 2.0, y + h / 2.0);
        ui.draw();
    };
    let last = links(&ui).len() - 1;
    press(&mut ui, last);
    assert_eq!(ui.s().open.as_deref(), Some("Z-42"));
    ui.run(Act::Open(ONE.into()));
    press(&mut ui, 0);
    assert_eq!((ui.s().screen, &*ui.s().page), (Screen::Wiki, &*page));
}

#[test]
fn a_file_dropped_on_the_comment_goes_with_it_and_its_words_stay_clean() {
    let dir = Dir::new();
    let mut ui = Ui::open();
    ui.drop_on("comment", vec![dir.picture("a [first] shot.png")]);
    let id = ui.s().files_with()[0].file.id;
    assert!(ui.0.find(&format!("with-{id}")).is_some());
    ui.click("comment");
    ui.write("Look");
    ui.send();
    assert!(ui.s().files_with().is_empty());
    let said = ui.issue().act.iter().find(|a| a.say).unwrap();
    assert_eq!(
        said.text,
        format!("Look\n![a first shot.png](/attachments/{id})")
    );
    assert!(ui.0.find(&format!("said-{id}-{id}")).is_some());
    assert!(!ui.says("/attachments/"));
}

#[test]
fn what_cannot_be_added_says_why() {
    let dir = Dir::new();
    let mut ui = Ui::open();
    ui.drop_on("issue-title", vec![dir.0.clone()]);
    assert!(ui.toast().contains("Add its files"), "{}", ui.toast());
    ui.drop_on("issue-title", vec![dir.file("none.txt", b"")]);
    assert!(ui.toast().contains("empty"), "{}", ui.toast());
    assert!(ui.s().files().is_empty());
}

#[test]
fn a_drawing_becomes_a_picture_under_the_issue() {
    use zack_app::state::pad;
    let mut ui = Ui::open();
    ui.run(pad::Do::Open.into());
    ui.click("pad-add");
    assert!(ui.s().ov.is_some(), "nothing drawn, nothing to add");
    let (x, y) = ui.at("pad");
    for by in [0.0, 60.0] {
        ui.0.pointer_down(x, y + by);
        ui.0.pointer_move(x + 80.0, y + by);
        ui.0.pointer_up(x + 80.0, y + by);
        ui.draw();
    }
    ui.key(Key::Text("z".into()));
    let dark = |ui: &Ui| {
        let shown = ui.s().pad.shown.clone().unwrap().rgba();
        shown.chunks(4).filter(|p| p[0] < 128).count()
    };
    let one = dark(&ui);
    assert!(one > 300, "{one}");
    // Closing keeps it.
    ui.run(Act::CloseOverlay);
    ui.run(pad::Do::Open.into());
    assert_eq!(dark(&ui), one);
    ui.click("pad-add");
    assert!(ui.s().ov.is_none());
    let file = &ui.s().files()[0].file;
    assert!(file.name.starts_with("drawing-"));
    let size = [pad::WIDE as usize, pad::HIGH as usize];
    let seen = ui.s().picture(file.id).unwrap().size;
    assert_eq!(seen.map(|n| n as usize), size);
    ui.run(pad::Do::Open.into());
    assert!(ui.s().pad.is_empty(), "the next one starts on white paper");
}

// ── Templates ──────────────────────────────────────────────────────────────

#[test]
fn an_issue_becomes_a_template_and_a_new_one_starts_from_it() {
    let mut ui = Ui::new();
    let mut all = ui.s().db.issues.iter();
    let from = all.find(|i| !i.draft && !i.subs.is_empty());
    let from = from.expect("one with sub-issues").clone();
    ui.run(Act::New(String::new()));
    assert!(ui.0.find("new-template").is_none(), "nothing to choose yet");
    ui.run(Act::CloseOverlay);

    let rows = actions::rows(ui.s(), &On::Issues(vec![from.id.clone()]));
    let save = rows.iter().find(|r| r.name == "Save as template").unwrap();
    ui.run(save.act.clone());
    let (key, md) = {
        let all = ui.s().templates(Of::Issue);
        assert_eq!(all[0].name, from.title);
        (all[0].key().to_string(), all[0].md.clone())
    };
    assert!(md.starts_with(from.desc.trim()));
    assert!(ui.s().db.page("templates/issues").is_some());

    ui.run(Act::New(String::new()));
    ui.click("new-template");
    assert!(matches!(ui.s().ov, Some(Overlay::Menu(_))));
    ui.run(Act::MenuRun(0));
    assert!(matches!(ui.s().ov, Some(Overlay::NewIssue)));
    assert_eq!(ui.s().draft.title.text, from.title);
    assert_eq!(ui.s().draft.more.subs.len(), from.subs.len());
    ui.run(Act::Create);
    let made = ui
        .s()
        .db
        .issues
        .iter()
        .find(|i| i.title == from.title && i.id != from.id && i.parent.is_empty());
    let made = made.expect("a new one");
    assert_eq!(made.subs.len(), from.subs.len());
    assert_eq!(made.prio, from.prio);

    // Typed words win, and what comes along can be left out.
    ui.run(Act::New("Mine".into()));
    let choose = templates::Do::Use(Of::Issue, key);
    ui.run(Act::Template(choose));
    assert_eq!(ui.s().draft.title.text, "Mine");
    ui.click("new-more");
    assert!(ui.s().draft.more.is_empty());
}

/// The page of a template is for everybody who sees the issue. Nobody learns there what is private.
#[test]
fn a_template_of_a_shared_issue_leaves_private_sub_issues_out() {
    let mut ui = Ui::new();
    let mut from = ui.s().db.issues.iter();
    let from = from.find(|i| !i.draft && !i.private && i.subs.len() > 1);
    let from = from.expect("one with sub-issues").clone();
    let secret = "Nobody else may read this";
    ui.0.update(|s, _| {
        let sub = s.db.issue_mut(&from.subs[0]).unwrap();
        (sub.title, sub.private) = (secret.into(), true);
    });
    ui.run(Act::Template(templates::Do::SaveIssue(from.id.clone())));
    let page = ui.s().templates(Of::Issue)[0].clone();
    assert!(!page.private && !page.md.contains(secret), "{}", page.md);
    ui.run(Act::New(String::new()));
    let make = templates::Do::Use(Of::Issue, page.key().into());
    ui.run(Act::Template(make));
    assert_eq!(ui.s().draft.more.subs.len(), from.subs.len() - 1);
    ui.run(Act::CloseOverlay);

    // The template of a private issue is private, and has them all.
    ui.0.update(|s, _| {
        let i = s.db.issue_mut(&from.id).unwrap();
        (i.title, i.private) = ("Only mine".into(), true);
    });
    ui.run(Act::Template(templates::Do::SaveIssue(from.id.clone())));
    let mut all = ui.s().templates(Of::Issue).into_iter();
    let mine = all.find(|p| p.name == "Only mine").unwrap();
    assert!(mine.private && mine.md.contains(secret));
}

#[test]
fn a_project_from_a_template_has_its_milestones() {
    let mut ui = Ui::new();
    let from = ui.s().db.project("infra").unwrap().clone();
    let count = from.ms.len() + from.undated.len();
    assert!(count > 0);
    ui.run(Act::Template(templates::Do::SaveProject("infra".into())));
    ui.run(Act::NewProject);
    ui.write("Second");
    let key = ui.s().templates(Of::Project)[0].key().to_string();
    ui.run(Act::Template(templates::Do::Use(Of::Project, key)));
    ui.run(Act::CreateProject);
    let made = ui.s().db.projects.iter().find(|p| p.name == "Second");
    let made = made.expect("it is there");
    assert_eq!(made.ms.len() + made.undated.len(), count);
    assert_eq!((&made.tier, &made.goal), (&from.tier, &from.goal));
}

// ── History ────────────────────────────────────────────────────────────────

#[test]
fn history_folds_a_burst_and_each_line_of_it_can_be_taken_back() {
    let mut ui = Ui::open();
    let (issue, who) = (Id::new_v4(), Id::new_v4());
    let event = |n: i64, field: &str, after: serde_json::Value| Event {
        id: Id::new_v4(),
        seq: Seq::new(10 - n).unwrap(),
        at: chrono::Utc::now() - chrono::Duration::seconds(n * 20 + 60),
        actor: who,
        op: "issue.update".into(),
        subjects: vec![Ref::Object {
            kind: "issue".into(),
            id: issue,
        }],
        changes: vec![Change {
            subject: Ref::Object {
                kind: "issue".into(),
                id: issue,
            },
            field: field.into(),
            before: None,
            after: Some(after),
        }],
        undoable: true,
        inverse_of: None,
        left: None,
    };
    let all = vec![
        event(0, "title", json!("Third")),
        event(1, "priority", json!("high")),
        event(2, "due_on", json!("2027-01-08")),
    ];
    let first = all[0].id;
    ui.0.update(|s, _| s.past.events = all);
    ui.draw();
    let lines = ui.s().past_lines(&[]);
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].fold.map(|f| (f.1, f.2)), Some((3, false)));
    ui.run(Act::FoldPast(first));
    let lines = ui.s().past_lines(&[]);
    assert_eq!(lines.len(), 4);
    assert!(lines[1..].iter().all(|l| l.inner && l.undo.is_some()));

    // The same lines for a German reader, with their day.
    thread_local!(static SPOKEN: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) });
    zack_i18n::ASKED.get_or_init(|| || SPOKEN.get());
    SPOKEN.set(Some(1));
    let lines = ui.s().past_lines(&[]);
    assert_eq!(lines[0].text, "Jemand: 3 Ereignisse");
    let due = "Jemand hat das Fälligkeitsdatum für ein Issue auf Fr., 8. Jan. gesetzt";
    assert_eq!(lines[3].text, due);
}
