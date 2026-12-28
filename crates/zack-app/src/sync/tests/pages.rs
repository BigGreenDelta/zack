//! Words typed into a page, and everything that can happen before they are saved.
use super::*;
use crate::document::edit::{Caret, Spot};

/// Types at the start of the page, a moment before the window would save it.
fn type_words(ui: &mut Window, text: &str) {
    ui.update(|s, tx| {
        s.run(Act::OpenPage("payments".into()), tx);
        let spot = Spot::from(s.wiki.ed.doc.blocks[0].id);
        s.wiki.ed.place(Caret::at(spot.block, 0));
        s.wiki.ed.field(spot).unwrap().insert(text);
        s.wiki_typed(spot, tx);
    });
    assert!(ui.state.wiki_unsaved());
}
fn shows(s: &State, text: &str) -> bool {
    s.db.page("payments").is_some_and(|p| p.md.contains(text))
}
fn sign_out(fake: &Mutex<Fake>, ui: &mut Window) {
    deny(fake, "", 401, "unauthenticated");
    round_now(ui);
}
fn full_disk(device: &Device) -> rusqlite::Connection {
    let disk = rusqlite::Connection::open(device.0.join("replica.sqlite3")).unwrap();
    disk.execute_batch(
        "CREATE TRIGGER full BEFORE INSERT ON pending BEGIN SELECT RAISE(ABORT,'full'); END;
         CREATE TRIGGER full_kept BEFORE INSERT ON conflicts BEGIN SELECT RAISE(ABORT,'full'); END;",
    )
    .unwrap();
    disk
}
/// Everything of pages on this disk that no server has, as `zack-app --unsent` finds it.
fn on_disk(device: &Device) -> Vec<String> {
    let path = device.0.join("replica.sqlite3");
    let queued = store::unsent(&path).unwrap().into_iter().map(|p| p.input);
    let refused = store::refused(&path).unwrap();
    queued
        .chain(refused.into_iter().map(|mut c| c.1["input"].take()))
        .filter_map(|v| v["markdown"].as_str().map(String::from))
        .collect()
}

/// The login ends before the page was saved. Nobody else sees the words, and their writer finds them
/// again in the same window and after a restart.
#[test]
fn a_lock_keeps_the_words_of_a_page_for_their_writer() {
    for restart in [false, true] {
        let (fake, device, mut ui) = open_window();
        let origin = device.login().origin;
        type_words(&mut ui, "Typed ");
        sign_out(&fake, &mut ui);
        wait(&mut ui, "the lock", |s| s.locked.is_some());
        assert_closed(&mut ui, SIGNED_OUT);
        assert!(!words(&mut ui).iter().any(|w| w.contains("Typed")));
        assert!(on_disk(&device).iter().any(|w| w.starts_with("Typed ")));
        if restart {
            drop(ui);
            let who = ("other-token".to_string(), [1, 9, 9]);
            fake.lock().unwrap().who.extend([who]);
            device.sign_in_as(&origin, "other-token", [1, 9, 9]);
            let refused = device.start().err().unwrap();
            assert!(refused.contains("belongs to another login"), "{refused}");
            device.sign_in(&origin, "old-token");
            ui = window(&device);
        }
        // Signed in again, but the server takes no edit yet.
        {
            let mut f = fake.lock().unwrap();
            f.denied.clear();
            f.down = true;
        }
        round_now(&mut ui);
        wait(&mut ui, "the words", |s| shows(s, "Typed "));
        fake.lock().unwrap().down = false;
        round_now(&mut ui);
        wait(&mut ui, "the save", |_| {
            let f = fake.lock().unwrap();
            let mut saves = f.seen.iter().filter(|s| s.line.contains("page.save"));
            saves.any(|s| s.body["markdown"].as_str().unwrap().starts_with("Typed "))
        });
    }
}

/// The profile file names somebody else in the moment the page is saved.
#[test]
fn a_page_saved_under_another_login_stays_with_its_writer() {
    let (fake, device, mut ui) = open_window();
    let origin = device.login().origin;
    fake.lock().unwrap().down = true;
    let who = ("other-token".to_string(), [1, 9, 9]);
    fake.lock().unwrap().who.extend([who]);
    type_words(&mut ui, "Typed ");
    device.sign_in_as(&origin, "other-token", [1, 9, 9]);
    ui.update(|s, _| s.wiki_save());
    wait(&mut ui, "the lock", |s| s.locked.is_some());
    assert_closed(&mut ui, MISMATCH);
    assert!(on_disk(&device).iter().any(|w| w.starts_with("Typed ")));
    let sent = posts(&fake);
    assert!(sent.iter().all(|p| p.0 != "Bearer other-token"), "{sent:?}");
}

/// No room: the login ended and the page stays on screen until its words are on the disk. The same for
/// an edit that already waits for a person.
#[test]
fn a_lock_clears_no_page_the_disk_refuses() {
    for waits in [false, true] {
        let (fake, device, mut ui) = open_window();
        if waits {
            deny(&fake, "page.save", 400, "invalid_state");
            type_words(&mut ui, "First ");
            ui.update(|s, _| s.wiki_save());
            wait(&mut ui, "the refusal", |s| s.kept().is_some());
            fake.lock().unwrap().denied.clear();
        }
        let disk = full_disk(&device);
        type_words(&mut ui, "Typed ");
        sign_out(&fake, &mut ui);
        let start = Instant::now();
        let until = |ui: &mut Window, f: &dyn Fn(&State) -> bool| {
            while !f(&ui.state) {
                assert!(start.elapsed() < Wait::from_secs(20), "never");
                ui.update(|s, tx| {
                    s.poll(start.elapsed().as_secs_f64(), tx);
                });
                std::thread::sleep(Wait::from_millis(5));
            }
        };
        until(&mut ui, &|s| {
            toasted(s, SIGNED_OUT) && toasted(s, "disk space")
        });
        // Longer than it takes to try again.
        let more = start.elapsed() + Wait::from_secs(3);
        until(&mut ui, &|s| {
            assert!(s.locked.is_none());
            assert!(s.wiki.ed.doc.markdown().starts_with("Typed "));
            start.elapsed() > more
        });
        assert!(ui.state.wiki_keep().is_err());
        disk.execute_batch("DROP TRIGGER full; DROP TRIGGER full_kept")
            .unwrap();
        until(&mut ui, &|s| s.locked.is_some());
        assert!(!words(&mut ui).iter().any(|w| w.contains("Typed")));
        assert!(on_disk(&device).iter().any(|w| w.starts_with("Typed ")));
    }
}

/// A full disk for a while is no reason to lose the page or to say it is saved.
#[test]
fn a_page_the_disk_refuses_is_saved_once_there_is_room() {
    let (fake, device, mut ui) = open_window();
    let disk = full_disk(&device);
    type_words(&mut ui, "Typed ");
    ui.update(|s, _| s.wiki_save());
    wait(&mut ui, "the reason", |s| toasted(s, "disk space"));
    round_now(&mut ui);
    wait(&mut ui, "a new list", |s| s.queued == 1);
    assert!(shows(&ui.state, "Typed ") && on_disk(&device).is_empty());
    disk.execute_batch("DROP TRIGGER full").unwrap();
    round_now(&mut ui);
    wait(&mut ui, "the save", |s| s.queued == 0);
    let f = fake.lock().unwrap();
    assert!(f.seen.iter().any(|s| s.line.contains("page.save")));
}
