//! Documents on their way into the wiki, in a real window and with a server.
use super::*;
use crate::state::adding::{Add, Stage};
use std::path::PathBuf;
use zack_proto::original;

fn paper(name: &str) -> PathBuf {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    dir.join("tests/papers").join(name)
}
fn run(ui: &mut Window, add: Add) {
    ui.update(|s, tx| s.run(Act::Adding(add), tx));
}
fn read(s: &State) -> bool {
    let all = &s.adding.items;
    !all.is_empty() && !all.iter().any(|i| matches!(i.stage, Stage::Reading))
}
fn drop_on(ui: &mut Window, files: &[&str], project: Option<&str>) {
    let files = files.iter().map(|f| paper(f)).collect();
    run(ui, Add::Files(files, project.map(String::from)));
    assert!(matches!(ui.state.ov, Some(crate::state::Overlay::Adding)));
    wait(ui, "the files read", read);
}
fn saves(fake: &Mutex<Fake>) -> Vec<(String, Value)> {
    let f = fake.lock().unwrap();
    let ours = |s: &&Seen| s.line.contains("/originals/") || s.line.contains("page.save");
    let all = f.seen.iter().filter(ours);
    all.map(|s| (s.line.clone(), s.body.clone())).collect()
}

/// The file goes first, so no page ever stands there with a link to nothing, and the page is for one
/// person until they say otherwise.
#[test]
fn a_document_becomes_a_page_with_its_file() {
    for team in [false, true] {
        let (fake, _device, mut ui) = open_window();
        drop_on(&mut ui, &["report.pdf"], None);
        assert!(ui.state.adding.private);
        if team {
            run(&mut ui, Add::Private);
        }
        run(&mut ui, Add::Save);
        wait(&mut ui, "both", |_| saves(&fake).len() == 2);
        let all = saves(&fake);
        let (line, page) = (&all[0].0, &all[1].1);
        let id = page["id"].as_str().unwrap();
        assert_eq!(*line, format!("PUT /originals/{id}?name=report.pdf"));
        let md = page["markdown"].as_str().unwrap();
        assert!(md.contains(&format!("](/originals/{id})")), "{md}");
        assert_eq!(
            page["scope"],
            json!(if team { "workspace" } else { "private" })
        );
        assert!(ui.state.ov.is_none() && ui.state.adding.items.is_empty());
        let said = ui.state.toast.clone().unwrap().text;
        assert!(said.starts_with("report added."), "{said}");
        // Z takes the page out again.
        let there = |s: &State| s.db.pages.iter().any(|p| p.name == "report");
        assert!(there(&ui.state));
        ui.update(|s, tx| s.run(Act::Undo { sure: true }, tx));
        assert!(!there(&ui.state));
    }
}
/// A link of version 1 to a file asks the server for it.
#[test]
fn a_file_of_version_1_is_fetched_from_its_old_address() {
    use crate::document::inline::Style;
    let (fake, _device, mut ui) = open_window();
    let path = original::old_path(Id::new_v4());
    let link = Style::Link(format!("{path}?play=1"));
    ui.update(|s, tx| s.open_link(link, tx));
    let said = |s: &State, words: &str| s.toast.as_ref().is_some_and(|t| t.text == words);
    wait(&mut ui, "the answer", |s| {
        said(s, "The server does not have this file.")
    });
    let f = fake.lock().unwrap();
    let asked = format!("GET {path}");
    assert_eq!(f.seen.iter().filter(|s| s.line == asked).count(), 1);
    drop(f);
    let none = Style::Link("/api/v1/files/x".into());
    ui.update(|s, tx| s.open_link(none, tx));
    assert!(said(&ui.state, "Zack cannot open this link"));
}
/// What the server does not take stays in the dialog with everything in it.
#[test]
fn a_file_the_server_refuses_can_be_added_again() {
    let (fake, _device, mut ui) = open_window();
    fake.lock().unwrap().down = true;
    drop_on(&mut ui, &["report.docx"], None);
    run(&mut ui, Add::Save);
    let failed = |s: &State| matches!(s.adding.items[..], [ref i] if matches!(i.stage, Stage::Failed(_, Some(_))));
    wait(&mut ui, "the refusal", failed);
    assert_eq!(ui.state.adding.ready(), 1);
    assert!(!ui.state.db.pages.iter().any(|p| p.name == "report"));
    fake.lock().unwrap().down = false;
    run(&mut ui, Add::Save);
    wait(&mut ui, "the page", |s| {
        s.db.pages.iter().any(|p| p.name == "report")
    });
    assert!(ui.state.adding.items.is_empty());
}
/// Files that are no pages say why, and the others go on without them.
#[test]
fn a_bad_file_holds_no_other_up() {
    let (_fake, _device, mut ui) = open_window();
    let project = ui.state.db.projects[0].id.clone();
    let files = ["locked.odt", "report.docx", "none.pdf"];
    drop_on(&mut ui, &files, Some(&project));
    assert_eq!(ui.state.adding.ready(), 1);
    run(&mut ui, Add::Save);
    wait(&mut ui, "the page", |s| {
        s.db.pages.iter().any(|p| p.name == "report")
    });
    let page = ui.state.db.pages.iter().find(|p| p.name == "report");
    assert_eq!(page.unwrap().project.as_ref(), Some(&project));
    // The two others are still there to be read about.
    assert_eq!(ui.state.adding.items.len(), 2);
    assert!(matches!(ui.state.ov, Some(crate::state::Overlay::Adding)));
}
/// A recording waits until somebody has agreed to the model, also while the dialog is closed.
#[test]
fn a_recording_waits_for_the_model() {
    let (fake, _device, mut ui) = open_window();
    let sound = std::env::temp_dir().join(format!("zack-{}.m4a", Id::new_v4()));
    std::fs::write(&sound, b"no sound").unwrap();
    let add = Add::Files(vec![sound.clone()], None);
    run(&mut ui, add);
    wait(&mut ui, "the wait", |s| s.adding.waits());
    assert_eq!(ui.state.adding.ready(), 0);
    let texts = words(&mut ui);
    assert!(texts.iter().any(|w| w == "Download 636 MB"), "{texts:?}");
    ui.update(|s, tx| s.run(Act::CloseOverlay, tx));
    run(&mut ui, Add::Open(None));
    assert!(ui.state.adding.waits(), "it is still on the list");
    let id = ui.state.adding.items[0].id;
    run(&mut ui, Add::Leave(id));
    assert!(ui.state.adding.items.is_empty() && saves(&fake).is_empty());
    std::fs::remove_file(sound).unwrap();
}
/// The switch is for what is added next. What is on its way goes to whom it was added for.
#[test]
fn a_switch_during_the_upload_changes_nothing_on_its_way() {
    let (fake, _device, mut ui) = open_window();
    drop_on(&mut ui, &["report.pdf"], None);
    // The answer comes after the switch.
    run(&mut ui, Add::Save);
    let page = ui.state.adding.items[0].page;
    run(&mut ui, Add::Private);
    assert!(!ui.state.adding.private);
    let shown = words(&mut ui);
    assert!(
        shown.iter().any(|w| w == "Adding, only for you…"),
        "{shown:?}"
    );
    wait(&mut ui, "both", |_| saves(&fake).len() == 2);
    let all = saves(&fake);
    assert_eq!(all[1].1["scope"], "private");
    assert_eq!(all[1].1["id"], json!(page));
    let said = ui.state.toast.clone().unwrap().text;
    assert!(said.contains("Only you"), "{said}");
}
/// One is for one person and one is for the team, so the message for both says nothing about it.
#[test]
fn two_uploads_for_different_people_share_no_promise() {
    let (fake, _device, mut ui) = open_window();
    drop_on(&mut ui, &["report.pdf"], None);
    run(&mut ui, Add::Save);
    run(&mut ui, Add::Private);
    ui.update(|s, _| {
        let mut second = s.adding.items[0].clone();
        let Stage::Going(_, paper) = second.stage.clone() else {
            panic!("it is on its way");
        };
        (second.id, second.page) = (u64::MAX, Id::new_v4());
        second.stage = Stage::Ready(paper);
        s.adding.items.push(second);
    });
    run(&mut ui, Add::Save);
    wait(&mut ui, "all four", |_| saves(&fake).len() == 4);
    let all = saves(&fake);
    let scopes = all.iter().filter_map(|s| s.1["scope"].as_str());
    let mut scopes: Vec<_> = scopes.collect();
    scopes.sort_unstable();
    assert_eq!(scopes, ["private", "workspace"]);
    let said = ui.state.toast.clone().unwrap().text;
    assert_eq!(said, "2 documents added.");
}
/// The answer got lost. Another try is the same file for the same page.
#[test]
fn another_try_is_no_second_file() {
    let (fake, _device, mut ui) = open_window();
    fake.lock().unwrap().down = true;
    drop_on(&mut ui, &["report.docx"], None);
    let puts = |f: &Mutex<Fake>| {
        let f = f.lock().unwrap();
        let puts = f
            .seen
            .iter()
            .filter(|s| s.line.starts_with("PUT /originals/"));
        puts.map(|s| s.line.clone()).collect::<Vec<_>>()
    };
    for _ in 0..2 {
        run(&mut ui, Add::Save);
        wait(&mut ui, "the refusal", |s| s.adding.ready() == 1);
    }
    let all = puts(&fake);
    assert!(all.len() == 2 && all[0] == all[1], "{all:?}");
}
fn protocol(ui: &mut Window, project: Option<&str>) {
    run(ui, Add::Open(project.map(String::from)));
    let paper = crate::papers::written("Weekly.m4a", "**Speaker 1** Hello.".into());
    ui.state.adding.items = vec![crate::state::adding::Item {
        id: 1,
        page: Id::new_v4(),
        name: "Weekly.m4a".into(),
        stage: Stage::Hearing(0.5),
        stop: Default::default(),
    }];
    ui.update(|s, tx| s.run(Act::CloseOverlay, tx));
    ui.update(|s, tx| s.run(Act::New("Mine".into()), tx));
    ui.state.adding.finish(1, paper);
    ui.update(|s, tx| {
        s.poll(0.0, tx);
    });
}
/// It took long to write down. It waits behind a dialog that is open, and nothing but a person
/// throws it away.
#[test]
fn a_finished_protocol_waits() {
    let (_fake, _device, mut ui) = open_window();
    protocol(&mut ui, None);
    assert!(matches!(ui.state.ov, Some(crate::state::Overlay::NewIssue)));
    assert_eq!(ui.state.adding.ready(), 1);
    assert!(ui.state.unsent().is_some(), "leaving asks about it");
    ui.update(|s, tx| s.run(Act::CloseOverlay, tx));
    wait(&mut ui, "the dialog", |s| {
        matches!(s.ov, Some(crate::state::Overlay::Adding))
    });
    for _ in 0..2 {
        ui.update(|s, tx| s.run(Act::CloseOverlay, tx));
        run(&mut ui, Add::Open(None));
        assert_eq!(ui.state.adding.ready(), 1);
    }
    run(&mut ui, Add::Leave(1));
    assert!(ui.state.adding.items.is_empty());
    // Leaving asks about the title of the new issue as well, until that is on the disk.
    wait(&mut ui, "nothing to ask about", |s| s.unsent().is_none());
}
/// A list goes to one place. What is dropped on another one meanwhile is not taken.
#[test]
fn a_second_project_does_not_get_into_the_first() {
    let (_fake, _device, mut ui) = open_window();
    let one = ui.state.db.projects[0].id.clone();
    protocol(&mut ui, Some(&one));
    ui.update(|s, tx| s.run(Act::CloseOverlay, tx));
    ui.update(|s, tx| s.run(Act::CloseOverlay, tx));
    run(&mut ui, Add::Files(vec![paper("report.pdf")], None));
    assert_eq!(ui.state.adding.items.len(), 1);
    assert_eq!(ui.state.adding.project.as_ref(), Some(&one));
    let said = ui.state.toast.clone().unwrap().text;
    assert!(said.starts_with("Not added. First finish"), "{said}");
}
/// Zack ends only after the spoken words are in their field and on the disk.
#[test]
fn quitting_waits_for_spoken_words() {
    use crate::platform::leave;
    use crate::state::voice::{Field, Now};
    use rune::{QuitReason, QuitResponse};
    let (_fake, device, mut ui) = open_window();
    let id = ui.state.open.clone().unwrap();
    ui.state.speech.now = Now::Writing(Field::Comment(id));
    let quit = |ui: &mut Window| {
        let mut said = None;
        ui.update(|s, tx| said = Some(leave::quit(s, QuitReason::User, tx)));
        said.unwrap()
    };
    assert_eq!(quit(&mut ui), QuitResponse::Defer);
    assert!(toasted(&ui.state, "once your words are written"));
    let finish = |ui: &mut Window| {
        let mut done = false;
        ui.update(|s, tx| done = leave::finish(s, tx));
        done
    };
    assert!(!finish(&mut ui), "they are not there yet");
    ui.state.speech.pretend_words("Spoken words");
    wait(&mut ui, "the words", |s| s.comment.text == "Spoken words");
    assert!(finish(&mut ui));
    device.close(ui);
    // The next start has them.
    let mut ui = window(&device);
    wait(&mut ui, "rows", |s| s.db.issue("Z-42").is_some());
    ui.update(|s, tx| s.run(Act::Open("Z-42".into()), tx));
    // The rows may be there a moment before what was typed.
    wait(&mut ui, "them", |s| s.comment.text == "Spoken words");
}
/// Whoever asks a second time does not want to wait.
#[test]
fn a_second_quit_leaves_without_the_words() {
    use crate::platform::leave;
    use crate::state::voice::{Field, Now};
    use rune::{QuitReason, QuitResponse};
    let (_fake, _device, mut ui) = open_window();
    let id = ui.state.open.clone().unwrap();
    ui.state.speech.now = Now::Writing(Field::Comment(id));
    for want in [QuitResponse::Defer, QuitResponse::Quit] {
        ui.update(|s, tx| assert_eq!(leave::quit(s, QuitReason::User, tx), want));
    }
}
