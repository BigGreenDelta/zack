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
    // What is no number changes nothing, and no day has more hours than it has.
    for text in ["soon", "30:00"] {
        put(&mut s, "Z-42", 1, text);
        assert_eq!(hours(&s, "Z-42", 1), 60, "{text}");
        put(&mut s, "Z-49", 1, text);
        assert_eq!(
            (hours(&s, "Z-49", 1), hours(&s, "Z-49", 0)),
            (0, 0),
            "{text}"
        );
    }
}

/// What somebody did before starts again with one press: the same place, words and price, a new time.
#[test]
fn an_entry_starts_again_with_one_press() {
    let mut s = State::mock();
    s.apply(Act::Go(crate::state::Screen::Time));
    let old = s.time_recent()[0].clone();
    let all = s.db.work.len();
    s.db.work_mut(&old.id).unwrap().billable = !old.billable;
    s.apply(Act::Time(TimeAct::Again(old.id.clone())));
    let new = s.running().unwrap().clone();
    assert_eq!(
        (&new.issue, &new.project, &new.note, new.billable),
        (&old.issue, &old.project, &old.note, !old.billable)
    );
    assert!(new.id != old.id && new.start > old.end.unwrap() && new.locked == old.locked);
    assert_eq!(s.db.work.len(), all + 1);
    // Each thing stands there once, and what runs does not.
    let names: Vec<_> = s
        .time_recent()
        .iter()
        .map(|w| (&w.issue, &w.note))
        .collect();
    let once: HashSet<_> = names.iter().collect();
    assert_eq!(once.len(), names.len());
    assert!(!names.contains(&(&old.issue, &old.note)));
}

/// Hours that came after their day was closed are in no budget. They stand beside it.
#[test]
fn late_hours_are_in_no_budget() {
    let mut s = State::mock();
    let id =
        s.db.work
            .iter()
            .find(|w| w.project == "checkout" && !w.agent && w.end.is_some())
            .unwrap()
            .id
            .clone();
    let (before, spent) = (
        s.spent_on_project("checkout").0,
        s.db.work_mut(&id).unwrap().minutes(chrono::Utc::now()),
    );
    s.db.work_mut(&id).unwrap().late = true;
    assert_eq!(s.spent_on_project("checkout").0, before - spent);
    assert_eq!(s.late_on_project("checkout"), (spent, 0));
}

/// The work of an agent on a closed day is late everywhere, and in the sum again when the day opens.
#[test]
fn late_work_of_an_agent_is_told_apart_everywhere() {
    let mut s = State::mock();
    s.apply(Act::Go(crate::state::Screen::Time));
    let one = s.time_entries(true)[0].clone();
    s.db.work.retain(|w| !w.agent || w.id == one.id);
    let (people, spent) = (s.time_total(false), one.minutes(s.now()));
    for late in [true, false] {
        s.db.work_mut(&one.id).unwrap().late = late;
        let (sum, after) = if late { (0, spent) } else { (spent, 0) };
        let week = s.time_total(true);
        assert_eq!((week.total(), week.late), (sum, after));
        assert_eq!(s.spent_on_project(&one.project).1, sum);
        assert_eq!(s.late_on_project(&one.project), (0, after));
        assert_eq!(s.time_total(false), people);
    }
}

/// The clock is right again and the timer starts in the future. Nothing ends it before somebody said
/// when it began.
#[test]
fn a_timer_from_a_wrong_clock_asks_when_it_began() {
    let mut s = State::mock();
    s.apply(Act::Time(TimeAct::Toggle(Some("Z-42".into()))));
    let id = s.running().unwrap().id.clone();
    let ahead = chrono::Duration::minutes(45);
    s.db.work_mut(&id).unwrap().start += ahead;
    s.time_tick();
    assert!(s.time.doubt.as_ref().is_some_and(|d| d.ahead));
    // By now that start is over. The queue still knows that nobody answered.
    let w = s.db.work_mut(&id).unwrap();
    (w.start, w.asks) = (w.start - ahead, true);
    s.time_tick();
    assert!(s.time.doubt.as_ref().is_some_and(|d| d.ahead));
    s.apply(Act::Time(TimeAct::Toggle(None)));
    assert!(s.running().is_some());
    assert!(s.on_time() && s.time.fix.as_deref() == Some(&*id));
    let began = s.now() - ahead;
    let words = format!(
        "since {}",
        began.with_timezone(&chrono::Local).format("%H:%M")
    );
    s.time.words = rune::TextEdit::new(words);
    s.apply(Act::Time(TimeAct::SaveFix));
    assert!(s.running().unwrap().start <= s.now());
    s.time_tick();
    assert!(s.time.doubt.is_none());
}

/// An hour that waits here is billable as its project says, also after the window opened again.
#[test]
fn what_waits_is_billable_like_its_project() {
    let row = |kind: &str, id: &str, data: Value| {
        Arc::new(Row {
            kind: kind.into(),
            id: id.into(),
            rev: "1".into(),
            data,
        })
    };
    let (me, place) = (
        "018f0000-0000-7000-8000-000000000001",
        "018f0000-0000-7000-8000-000000000002",
    );
    let rows = vec![
        row(
            "actor",
            me,
            json!({"kind":"human","name":"Leo","handle":"leo","admin":true,"enabled":true}),
        ),
        row(
            "project",
            place,
            json!({"name":"Fair","slug":"fair","tier":"firma","health":"unknown","archived":false}),
        ),
        row(
            "time_project",
            place,
            json!({"billable":true,"rate_cents":9000,"currency":"EUR"}),
        ),
    ];
    for said in [None, Some(false)] {
        let mut input = json!({"id":"018f0000-0000-7000-8000-000000000003","expected":"0","project":place,
            "start":"2026-12-21T08:00:00Z","end":"2026-12-21T09:00:00Z"});
        if let Some(said) = said {
            input["billable"] = json!(said);
        }
        let waits = Pending {
            op: "time.save".into(),
            key: "k".into(),
            input,
            base_rev: "0".into(),
        };
        let today = "2026-12-21".parse().unwrap();
        let rows = overlay(rows.clone(), &[waits], DaysOf::default());
        let db = project(rows, today, Some(me.parse().unwrap()));
        assert_eq!(db.work[0].billable, said.is_none());
        assert_eq!(db.work[0].rate, Some((9000, "EUR".into())));
    }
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
        "Day,Person,Entered by,Agent work,Project,Issue,Title,Note,Start,End,Minutes,Billable,Settled,Hourly rate,Amount,Currency\n"
    ));
    // Somebody else gets one's own hours, without a word about money.
    if let Some(w) = s.db.who.row(|w| w.id == "leo") {
        w.admin = false;
    }
    assert_eq!(people(&s), 0);
    assert!(!s.time_team() && !s.time_sheet(day(21), day(27)).contains("Amount"));
}

/// What came over from version 1 was settled there. A week with work from here still asks.
#[test]
fn a_week_from_version_1_asks_for_nothing() {
    let mut s = State::mock();
    s.apply(Act::Go(crate::state::Screen::Time));
    assert!(s.can_hand_in() && s.week_asks());
    let old = |s: &mut State, but: usize| {
        for (n, w) in s.db.work.iter_mut().enumerate() {
            std::sync::Arc::make_mut(w).old = n != but;
        }
    };
    old(&mut s, usize::MAX);
    assert!(s.can_hand_in() && !s.week_asks());
    let me = s.db.me.clone();
    let mine = s.db.work.iter().position(|w| w.who == me && !w.agent);
    old(&mut s, mine.unwrap());
    assert!(s.week_asks());
}

#[test]
fn hours_for_nothing_show_no_amount() {
    let mut s = State::mock();
    s.apply(Act::Go(crate::state::Screen::Time));
    for w in s.db.work.iter_mut() {
        let w = std::sync::Arc::make_mut(w);
        (w.billable, w.rate) = (true, Some((0, "EUR".into())));
    }
    let all = s.time_total(false);
    assert!(all.billable > 0 && all.cents.is_empty());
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
        w.unsent = true;
        w
    };
    let mut all = [
        work("c", 11, None),
        work("b", 10, Some(12)),
        work("a", 8, None),
    ];
    // What the server has already is as it says, or this window and an invoice would disagree.
    let mut known = all.clone();
    for w in &mut known {
        w.unsent = false;
    }
    let as_told = known.clone();
    cut_timers(&mut known);
    assert_eq!(known, as_told);
    cut_timers(&mut all);
    let ends = all.map(|w| (w.end.map(|e| e.format("%H").to_string()), w.cut));
    let hour = |h: &str| Some(h.to_string());
    assert_eq!(
        ends,
        [(None, false), (hour("11"), true), (hour("10"), true)]
    );
}

/// Somebody changes a word of an entry, and its times stay to the second, also those that the words
/// cannot say: less than a minute, more than a day, the hour that comes twice.
#[test]
fn a_new_note_moves_no_time() {
    let t = |text: &str| text.parse::<DateTime<Utc>>().unwrap();
    for (start, end, minutes) in [
        ("2026-12-26T08:00:10Z", "2026-12-26T08:00:40Z", 0),
        (
            "2026-12-25T08:00:10Z",
            "2026-12-26T10:00:40.123456Z",
            26 * 60,
        ),
        ("2026-10-25T00:30:00Z", "2026-10-25T01:30:00Z", 60),
    ] {
        let mut d = Desk::new("i1");
        d.ui.update(|s, _| {
            s.apply(Act::Go(crate::state::Screen::Time));
            let mut w = (*s.db.work[0]).clone();
            (w.id, w.rev, w.start, w.end) = ("e1".into(), "3".into(), t(start), Some(t(end)));
            w.day = w.start.with_timezone(&Local).date_naive();
            (w.who, w.author) = (s.db.me.clone(), s.db.me.clone());
            w.note = "Mail on Monday, 2h".into();
            s.db.work.insert(0, Arc::new(w));
        });
        time(&mut d, TimeAct::Fix("e1".into()));
        d.ui.update(|s, _| {
            let words = format!("{} again", s.time.words.text);
            s.time.words = rune::TextEdit::new(words);
        });
        time(&mut d, TimeAct::SaveFix);
        let sent = d.sent();
        let [(_, note)] = &sent[..] else {
            panic!("{sent:?}")
        };
        assert_eq!(
            (&note["note"], note.get("start"), note.get("end")),
            (&json!("Mail on Monday, 2h again"), None, None)
        );
        let w = d.ui.state.db.work.iter().find(|w| w.id == "e1").unwrap();
        assert_eq!((w.start, w.end), (t(start), Some(t(end))));
        assert_eq!(w.minutes(Utc::now()), minutes);
    }
}
/// Only the end was typed anew. More than a day of it stays, and the start keeps its seconds.
#[test]
fn a_long_entry_keeps_its_days() {
    let mut s = State::mock();
    let here = |text: &str| {
        let there = text.parse::<chrono::NaiveDateTime>().unwrap();
        Local
            .from_local_datetime(&there)
            .earliest()
            .unwrap()
            .to_utc()
    };
    let (start, end) = (here("2026-12-21T08:00:10"), here("2026-12-22T10:00:40"));
    let id =
        s.db.work
            .iter()
            .find(|w| w.who == "leo" && !w.agent)
            .unwrap()
            .id
            .clone();
    let w = s.db.work_mut(&id).unwrap();
    (w.start, w.end, w.locked) = (start, Some(end), false);
    s.apply(Act::Time(TimeAct::Fix(id.clone())));
    let words = s.time.words.text.replace("10:00", "10:30");
    s.time.words = rune::TextEdit::new(words);
    s.apply(Act::Time(TimeAct::SaveFix));
    let w = s.db.work.iter().find(|w| w.id == id).unwrap();
    assert_eq!((w.start, w.end), (start, Some(here("2026-12-22T10:30:00"))));
}

/// Somebody who is not in the list any more is still somebody else.
#[test]
fn hours_of_a_stranger_are_never_mine() {
    let row = |kind: &str, id: &str, data: Value| Row {
        kind: kind.into(),
        id: id.into(),
        rev: "1".into(),
        data,
    };
    let me = "018f0000-0000-7000-8000-000000000001";
    let gone = "018f0000-0000-7000-8000-00000000dead";
    let entry = |id: &str, person: Option<&str>| {
        let mut data = json!({"start":"2026-12-21T08:00:00Z","end":"2026-12-21T09:00:00Z","day":"2026-12-21",
            "rate_cents":9000,"currency":"USD","billable":true});
        if let Some(person) = person {
            (data["person"], data["author"]) = (json!(person), json!(person));
        }
        row("time_entry", id, data)
    };
    let actor = json!({"kind":"human","name":"Leo","handle":"leo","admin":true,"enabled":true});
    let rows = vec![
        row("actor", me, actor),
        entry("a", Some(gone)),
        entry("b", Some(me)),
        entry("c", None),
    ];
    let today = "2026-12-21".parse().unwrap();
    let db = project(rows, today, Some(me.parse().unwrap()));
    let of = |id: &str| db.work.iter().find(|w| w.id == id).unwrap();
    assert_eq!((&*of("b").who, &*of("c").who), (&*db.me, &*db.me));
    assert_eq!(of("a").who, gone);
    assert_eq!(of("a").rate, Some((9000, "USD".into())));
}

/// A person hands in a week, and an admin settles it or gives it back. It is closed at once, and each
/// try has a name of its own.
#[test]
fn a_week_goes_to_an_admin_and_back() {
    let mut d = Desk::new("i1");
    d.ui.update(|s, tx| {
        let monday = zack_proto::phrase::monday(s.today());
        crate::demo::time::fill(&mut s.db, monday);
        s.run(Act::Go(crate::state::Screen::Time), tx);
    });
    time(&mut d, TimeAct::HandIn);
    let sent = d.sent();
    let [(op, week)] = &sent[..] else {
        panic!("{sent:?}")
    };
    assert_eq!(
        (&**op, &week["state"], week.get("archived")),
        ("time.lock", &json!("handed_in"), Some(&json!(false)))
    );
    let s = &d.ui.state;
    let monday = s.time_week()[0];
    assert_eq!(week["from"], json!(monday));
    let mine = |s: &State| {
        let mut all = s.db.work.iter();
        let all = all.by_ref().filter(|w| w.who == s.db.me && w.day >= monday);
        all.filter(|w| w.end.is_some()).all(|w| w.locked)
    };
    assert!(mine(s) && !s.can_hand_in());
    let id = week["id"].as_str().unwrap().to_owned();
    // An admin says why it comes back.
    time(&mut d, TimeAct::Team(true));
    assert_eq!(d.ui.state.weeks_to_settle().len(), 1);
    time(&mut d, TimeAct::Why(Some(id.clone())));
    assert!(d.ui.find("time-why").is_some());
    d.ui.update(|s, _| s.time.why = rune::TextEdit::new("Tuesday is missing"));
    time(&mut d, TimeAct::SendBack(id.clone()));
    let sent = d.sent();
    assert_eq!(
        (&sent[0].1["state"], &sent[0].1["note"], &sent[0].1["id"]),
        (&json!("returned"), &json!("Tuesday is missing"), &json!(id))
    );
    time(&mut d, TimeAct::Team(false));
    assert!(!mine(&d.ui.state) && d.ui.state.can_hand_in());
    // The next try is another one, and this time it is settled.
    time(&mut d, TimeAct::HandIn);
    let again = d.sent()[0].1["id"].as_str().unwrap().to_owned();
    assert_ne!(again, id);
    assert_eq!(d.ui.state.db.closed.len(), 1);
    time(&mut d, TimeAct::Settle(again));
    assert_eq!(d.sent()[0].1["state"], "settled");
    let s = &d.ui.state;
    let settled =
        s.db.work
            .iter()
            .find(|w| w.who == s.db.me && w.day >= monday);
    assert!(settled.unwrap().settled);
}

/// What somebody said about a week holds here before the server repeats it, in both directions.
#[test]
fn a_week_closes_and_opens_without_a_network() {
    let (me, week) = (
        "018f0000-0000-7000-8000-000000000001",
        "018f0000-0000-7000-8000-000000000002",
    );
    let row = |kind: &str, id: &str, data: Value| {
        Arc::new(Row {
            kind: kind.into(),
            id: id.into(),
            rev: "1".into(),
            data,
        })
    };
    let lock = |state: &str, gone: bool| json!({"id":week,"person":me,"from":"2026-12-14","until":"2026-12-20","state":state,"archived":gone});
    let entry = |id: &str, day: &str, locked: bool| {
        let (start, end) = (format!("{day}T08:00:00Z"), format!("{day}T09:00:00Z"));
        let data = json!({"person":me,"start":start,"end":end,"day":day,"locked":locked});
        row("time_entry", id, data)
    };
    let actor = json!({"kind":"human","name":"Leo","handle":"leo","admin":true,"enabled":true});
    let shown = |known: bool, input: Value| {
        let mut rows = vec![
            row("actor", me, actor.clone()),
            entry("in", "2026-12-16", known),
            entry("out", "2026-12-21", false),
        ];
        if known {
            rows.push(row("time_lock", week, lock("handed_in", false)));
        }
        let said = Pending {
            op: "time.lock".into(),
            key: "k".into(),
            input,
            base_rev: "0".into(),
        };
        let today = "2026-12-21".parse().unwrap();
        let db = project(
            overlay(rows, &[said], DaysOf::default()),
            today,
            Some(me.parse().unwrap()),
        );
        let of = |id: &str| db.work.iter().find(|w| w.id == id).unwrap();
        assert!(!of("out").locked);
        (of("in").locked, of("in").settled)
    };
    assert_eq!(shown(false, lock("handed_in", false)), (true, false));
    assert_eq!(shown(true, lock("settled", false)), (true, true));
    assert_eq!(shown(true, lock("returned", false)), (false, false));
    assert_eq!(shown(true, lock("handed_in", true)), (false, false));
}

/// An import is one step: its parts go out together and come back together.
#[test]
fn an_import_is_one_step() {
    let mut d = Desk::new("i1");
    d.ui.update(|s, tx| s.run(Act::Go(crate::state::Screen::Time), tx));
    let line = |n: usize| {
        format!(
            "Call {n},2026-11-{:02},{:02}:00,2026-11-{:02},{:02}:30\n",
            n % 28 + 1,
            n / 28,
            n % 28 + 1,
            n / 28
        )
    };
    let text: String = (0..300).map(line).collect();
    let text = format!("Description,Start Date,Start Time,End Date,End Time\n{text}");
    let steps = |s: &State| s.undo_steps();
    let before = steps(&d.ui.state);
    d.ui.update(|s, _| s.read_table(&text).unwrap());
    // Nothing goes out before the server said what would come of it.
    time(&mut d, TimeAct::Bring);
    assert!(d.sent().iter().all(|(op, _)| op != "time.import"));
    d.ui.update(|s, _| {
        if let Some(b) = &mut s.time.brought {
            b.tried = crate::state::time::bring::Tried::Is([300, 0, 0, 0, 0]);
        }
    });
    time(&mut d, TimeAct::Bring);
    let sent = d.sent();
    let parts: Vec<usize> = sent
        .iter()
        .map(|(_, v)| v["rows"].as_array().unwrap().len())
        .collect();
    assert_eq!(parts, [250, 50]);
    assert_eq!(steps(&d.ui.state), before + 1);
}
