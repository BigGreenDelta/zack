//! The timer and the week, by the keys and fields a person uses, and what of it goes to the server.
use super::shown::Desk;
use super::*;
use crate::model::Work;
use crate::state::time::{Spot, TimeAct};
use rune::Key;

fn time(d: &mut Desk, act: TimeAct) {
    d.ui.update(|s, tx| s.run(Act::Time(act), tx));
    d.wait(0.1);
}
fn t(text: &str) -> Key {
    Key::Text(text.into())
}
/// The own entries of the day on screen, as they stand there.
fn day(s: &State) -> Vec<(String, i64)> {
    let now = s.now();
    let all = s.time_entries(false).into_iter();
    all.map(|w| (w.issue.clone(), w.minutes(now))).collect()
}
fn at(v: &Value) -> DateTime<Utc> {
    v.as_str().unwrap().parse().unwrap()
}

#[test]
fn one_key_starts_the_timer_and_stops_it() {
    let mut d = Desk::new("i1");
    d.ui.update(|s, tx| s.run(Act::Go(crate::state::Screen::Issues), tx));
    d.wait(0.1);
    d.ui.update(|s, _| s.cur = "Z-45".into());
    d.key(t("t"));
    assert!(d.ui.state.runs_on("Z-45"));
    // It stands in the sidebar, on every screen.
    d.wait(0.1);
    assert!(d.ui.find("timer-stop").is_some());
    let sent = d.sent();
    let [(op, start)] = &sent[..] else {
        panic!("{sent:?}")
    };
    assert_eq!(
        (&**op, &start["expected"], start.get("end")),
        ("time.save", &json!("0"), None)
    );
    // The next one ends the first at the same moment.
    d.ui.update(|s, _| s.cur = "Z-42".into());
    d.key(t("t"));
    let s = &d.ui.state;
    let running: Vec<&Work> =
        s.db.work
            .iter()
            .map(|w| &**w)
            .filter(|w| w.runs())
            .collect();
    assert_eq!(running.len(), 1);
    let first = s.db.work.iter().find(|w| w.id == start["id"]).unwrap();
    assert_eq!((first.end, first.cut), (Some(running[0].start), true));
    let second = running[0].id.clone();
    d.sent();
    d.click("timer-stop");
    assert!(d.ui.state.running().is_none());
    let sent = d.sent();
    let [(_, stop)] = &sent[..] else {
        panic!("{sent:?}")
    };
    // Nothing but the end, so the server takes it whatever it knew before.
    assert_eq!(
        (&stop["id"], stop.as_object().unwrap().len()),
        (&json!(second), 3)
    );
    // One step back and it goes on.
    let mut s = State::mock();
    s.apply(Act::Time(TimeAct::Toggle(Some("Z-42".into()))));
    s.apply(Act::Time(TimeAct::Stop(None)));
    assert!(s.running().is_none());
    s.apply(Act::Undo { sure: true });
    assert!(s.running().is_some());
}

#[test]
fn a_cell_takes_hours_and_gives_them_back() {
    let mut s = State::mock();
    s.apply(Act::Go(crate::state::Screen::Time));
    let spot = |issue: &str| Spot {
        who: "leo".into(),
        project: "checkout".into(),
        issue: issue.into(),
    };
    let put = |s: &mut State, issue: &str, day: usize, text: &str| {
        s.apply(Act::Time(TimeAct::Cell(spot(issue), day)));
        s.time.amount = rune::TextEdit::new(text);
        s.apply(Act::Time(TimeAct::SaveCell));
    };
    let hours = |s: &State, issue: &str, day: usize| {
        let line = s.time_lines().into_iter().find(|l| l.spot.issue == issue);
        line.map_or(0, |l| l.cells[day])
    };
    // Tuesday has 185 minutes on Z-42 and nothing on Z-45.
    assert_eq!((hours(&s, "Z-42", 1), hours(&s, "Z-45", 1)), (185, 0));
    put(&mut s, "Z-45", 1, "1:30");
    assert_eq!(hours(&s, "Z-45", 1), 90);
    // It begins where the last one ended, so nothing overlaps.
    let new =
        s.db.work
            .iter()
            .find(|w| w.issue == "Z-45" && w.minutes(s.now()) == 90 && w.author == "leo");
    assert_eq!(
        new.unwrap().start,
        s.db.work
            .iter()
            .find(|w| w.id == "w6")
            .unwrap()
            .end
            .unwrap()
    );
    put(&mut s, "Z-45", 1, "2");
    put(&mut s, "Z-42", 1, "1");
    assert_eq!((hours(&s, "Z-45", 1), hours(&s, "Z-42", 1)), (120, 60));
    put(&mut s, "Z-45", 1, "");
    assert_eq!(hours(&s, "Z-45", 1), 0);
    s.apply(Act::Undo { sure: true });
    assert_eq!(hours(&s, "Z-45", 1), 120);
    // What is no number changes nothing.
    put(&mut s, "Z-42", 1, "soon");
    assert_eq!(hours(&s, "Z-42", 1), 60);
}

#[test]
fn words_make_an_entry_and_change_it() {
    let mut s = State::mock();
    let add = |s: &mut State, text: &str| {
        s.apply(Act::Time(TimeAct::New));
        s.time.add = rune::TextEdit::new(text);
        s.apply(Act::Time(TimeAct::Add));
    };
    add(&mut s, "8-8:45 yesterday Z-49 Release notes");
    assert_eq!(day(&s), [("Z-49".to_string(), 45)]);
    let id = s.time_entries(false)[0].id.clone();
    s.apply(Act::Time(TimeAct::Fix(id.clone())));
    assert_eq!(s.time.words.text, "08:00-08:45 Z-49 Release notes");
    s.time.words = rune::TextEdit::new("08:00-09:15 #infra Release notes, again");
    s.apply(Act::Time(TimeAct::SaveFix));
    let w = s.db.work.iter().find(|w| w.id == id).unwrap();
    assert_eq!(
        (w.minutes(s.now()), &*w.issue, &*w.project),
        (75, "", "infra")
    );
    assert_eq!(w.note, "Release notes, again");
    // Words that say nothing about it stay there to be put right.
    s.apply(Act::Time(TimeAct::Fix(id.clone())));
    s.time.words = rune::TextEdit::new("Z-9999 08:00-09:00");
    s.apply(Act::Time(TimeAct::SaveFix));
    assert_eq!(s.time.fix.as_ref(), Some(&id));
    // Without a time it is a timer.
    add(&mut s, "Z-42 Review");
    assert!(s.runs_on("Z-42"));
    // Nobody names a project, issue or day that is not there.
    let before = s.db.work.len();
    add(&mut s, "1h #nowhere");
    add(&mut s, "1h tomorrow");
    assert_eq!(s.db.work.len(), before);
}

/// A timer over ten hours asks once, and so does one that ran while the computer slept.
#[test]
fn a_forgotten_timer_asks_once() {
    let mut d = Desk::new("i1");
    d.ui.update(|s, tx| s.run(Act::Time(TimeAct::Toggle(None)), tx));
    let minute = |d: &mut Desk| {
        d.wait(61.0);
        d.ui.update(|s, tx| _ = s.poll(tx.clock(), tx));
        d.wait(0.1);
    };
    let started = |d: &mut Desk, hours: i64| {
        d.ui.update(|s, _| {
            let id = s.running().unwrap().id.clone();
            s.db.work_mut(&id).unwrap().start = Utc::now() - chrono::Duration::hours(hours);
        });
        minute(d);
    };
    started(&mut d, 9);
    assert_eq!(d.ui.state.time.doubt, None);
    started(&mut d, 11);
    let doubt = d.ui.state.time.doubt.clone().expect("it asks");
    assert!(!doubt.slept && doubt.end < Utc::now());
    assert!(d.ui.find("timer-doubt").is_some());
    time(&mut d, TimeAct::GoOn);
    minute(&mut d);
    assert_eq!(d.ui.state.time.doubt, None);
    assert!(d.ui.state.running().is_some());
    // The end it proposes is what is written.
    let end = Utc::now() - chrono::Duration::hours(2);
    d.sent();
    time(&mut d, TimeAct::Stop(Some(end)));
    assert_eq!(at(&d.sent()[0].1["end"]), end);
}

#[test]
fn only_admins_have_the_week_of_the_team_and_what_it_is_worth() {
    let mut s = State::mock();
    s.apply(Act::Go(crate::state::Screen::Time));
    s.apply(Act::Time(TimeAct::Team(true)));
    let people = |s: &State| s.time_lines().iter().filter(|l| l.whole).count();
    assert_eq!(people(&s), 4);
    let lines = s.time_lines();
    let keys: std::collections::HashSet<_> = lines.iter().map(|l| l.key()).collect();
    assert_eq!(keys.len(), lines.len());
    let all = s.time_total(false);
    assert!(all.cents["EUR"] > 0 && all.billable < all.total());
    // The hours of agents are in no sum of people.
    assert_eq!(s.time_total(true).total(), 266);
    s.apply(Act::Time(TimeAct::Only(crate::state::time::Only::Project(
        "infra".into(),
    ))));
    assert_eq!(people(&s), 2);
    let day = |d| chrono::NaiveDate::from_ymd_opt(2026, 12, d).unwrap();
    let sheet = s.time_sheet(day(21), day(27));
    assert_eq!(sheet.lines().count(), 6);
    assert!(sheet.starts_with(
        "Day,Person,Agent,Project,Issue,Title,Note,Start,End,Minutes,Billable,Amount,Currency\n"
    ));
    // Somebody else gets one's own hours, without a word about money.
    if let Some(w) = s.db.who.row(|w| w.id == "leo") {
        w.admin = false;
    }
    assert_eq!(people(&s), 0);
    assert!(!s.time_team() && !s.time_sheet(day(21), day(27)).contains("Amount"));
}

/// The own work of an agent becomes a person's only by that person's word.
#[test]
fn the_time_of_an_agent_is_taken_by_hand() {
    let mut s = State::mock();
    s.apply(Act::Go(crate::state::Screen::Time));
    let mine = s.time_total(false).total();
    s.apply(Act::Time(TimeAct::Take("w25".into())));
    assert_eq!(s.time_total(false).total(), mine + 45);
    s.apply(Act::Undo { sure: true });
    assert_eq!(s.time_total(false).total(), mine);
}

/// Two starts wait without network. The first ends where the second begins, as it does on the server.
#[test]
fn a_queue_of_starts_holds_one_timer() {
    let zone = chrono::Utc;
    let work = |id: &str, h: u32, end: Option<u32>| {
        let mut w = (*State::mock().db.work[0]).clone();
        let at = |h| zone.with_ymd_and_hms(2026, 12, 21, h, 0, 0).unwrap();
        (w.id, w.start, w.end, w.timer) = (id.into(), at(h), end.map(at), true);
        w
    };
    let mut all = [
        work("c", 11, None),
        work("b", 10, Some(12)),
        work("a", 8, None),
    ];
    cut_timers(&mut all);
    let ends = all.map(|w| (w.end.map(|e| e.format("%H").to_string()), w.cut));
    let hour = |h: &str| Some(h.to_string());
    assert_eq!(
        ends,
        [(None, false), (hour("11"), true), (hour("10"), true)]
    );
}
