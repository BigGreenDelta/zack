//! Files of the open issue, between the window and a server that takes them or does not.
use super::shown::Desk;
use super::*;
use crate::model::Remote;
use crate::state::pad::Do;
use crate::sync::files::{Ask, File, Told};
use rune::Phase;

/// A window with an open issue that the server has.
fn desk() -> Desk {
    let mut d = Desk::new("i3");
    d.sync(|db| {
        db.issue_mut("Z-40").unwrap().remote = Some(Remote {
            id: I1.into(),
            rev: "3".into(),
        });
    });
    run(&mut d, Act::Open("Z-40".into()));
    d
}
fn run(d: &mut Desk, act: Act) {
    d.ui.update(|s, tx| s.run(act, tx));
}
fn told(d: &mut Desk, news: News) {
    d.tell_at(news, Frame::default());
    d.sync(|_| {});
}
fn asked(d: &mut Desk) -> Vec<Ask> {
    std::iter::from_fn(|| d.asked.try_recv().ok()).collect()
}
/// Puts the drawing under the issue. The id of the one file that goes out.
fn add(d: &mut Desk) -> zack_proto::Id {
    asked(d);
    run(d, Do::Add.into());
    let all = asked(d);
    let [Ask::Add { issue, file, .. }] = &all[..] else {
        panic!("{} questions", all.len())
    };
    assert_eq!(issue, I1);
    *file
}

#[test]
fn a_drawing_that_was_not_taken_is_on_its_sheet_again() {
    let mut d = desk();
    run(&mut d, Do::Open.into());
    d.ui.state.pad.stroke(Phase::Down, [200., 200.]);
    d.ui.state.pad.stroke(Phase::Move, [400., 300.]);
    let ink = |d: &Desk| {
        let paper = d.ui.state.pad.shown.clone().unwrap().rgba();
        paper.chunks(4).filter(|p| p[0] < 128).count()
    };
    let drawn = ink(&d);
    assert!(drawn > 300);

    let file = add(&mut d);
    assert!(d.ui.state.ov.is_none() && d.ui.state.files().len() == 1);
    let no = Told::Added(I1.into(), file, Err("No room.".into()));
    told(&mut d, News::File(no));
    assert!(d.ui.state.files().is_empty());
    assert!(d.toast().contains("still on its sheet"), "{}", d.toast());

    // The same drawing goes out once more, and then it is gone from the sheet.
    run(&mut d, Do::Open.into());
    assert_eq!(ink(&d), drawn);
    let file = add(&mut d);
    let there = File {
        id: file,
        name: "drawing.png".into(),
        mime: "image/png".into(),
        size: 9,
        by: file,
    };
    told(&mut d, News::File(Told::Added(I1.into(), file, Ok(there))));
    assert_eq!(d.ui.state.files().len(), 1);
    run(&mut d, Do::Open.into());
    assert!(d.ui.state.pad.is_empty());
}

/// Somebody else added a file. The issue has the same version as before.
#[test]
fn news_about_the_open_issue_ask_for_its_files_again() {
    let mut d = desk();
    let first = asked(&mut d);
    assert!(matches!(&first[..], [Ask::List { issue }] if issue == I1));
    told(&mut d, News::Changed(vec![P1.into()]));
    assert!(asked(&mut d).is_empty(), "nothing about this one");
    told(&mut d, News::Changed(vec![P1.into(), I1.into()]));
    let again = asked(&mut d);
    assert!(matches!(&again[..], [Ask::List { issue }] if issue == I1));
}
