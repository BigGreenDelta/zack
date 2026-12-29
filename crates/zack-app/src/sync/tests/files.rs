//! Documents on their way into the wiki, in a real window and with a server.
use super::*;
use crate::state::adding::{Add, Stage};
use std::path::PathBuf;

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
        assert_eq!(page["scope"], json!((!team).then_some("private")));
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
