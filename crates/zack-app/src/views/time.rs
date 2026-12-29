//! Worked time: one line to add, the week as a grid, and what the chosen day is made of.
use super::issues::{ROOMY, TIGHT};
use super::widgets::*;
use crate::icons;
use crate::model::*;
use crate::state::time::bring::{self, Brought, Tried, Whose, outcome};
use crate::state::time::{Doubt, Line, Only, Spot, TimeAct, money};
use crate::state::{Act, State};
use crate::theme::Tokens;
use chrono::{DateTime, Datelike, Local, NaiveDate, Utc};
use rune::{Color, El, GrowthSpec, Side as Edge, TextStyle, col, el, row, text_input};
use std::collections::BTreeMap;
use std::rc::Rc;
use zack_proto::LockState;
use zack_proto::phrase::hours;

const ROW: f32 = 36.0;
/// With less than this the grid shows the chosen day alone.
const WEEK: f32 = 520.0;
const DAY: f32 = 60.0;
const DAY_TIGHT: f32 = 46.0;
const TOTAL: f32 = 64.0;
const PAID: f32 = 72.0;
const AMOUNT: f32 = 124.0;

fn act(a: TimeAct) -> Act {
    Act::Time(a)
}
fn clock(at: DateTime<Utc>) -> String {
    at.with_timezone(&Local).format("%H:%M").to_string()
}
/// "Dec 21 to 27", "Dec 28 to Jan 3". Another year is named.
fn span(week: [NaiveDate; 7], today: NaiveDate) -> String {
    let [a, .., b] = week;
    let end = if a.month() == b.month() {
        "%-d"
    } else {
        "%b %-d"
    };
    let year = if b.year() == today.year() {
        String::new()
    } else {
        format!(", {}", b.year())
    };
    format!("{} to {}{year}", a.format("%b %-d"), b.format(end))
}

/// Which columns there is room for.
#[derive(Clone, Copy, PartialEq)]
struct Columns {
    /// The chosen day, 0 is Monday.
    day: usize,
    today: Option<usize>,
    /// All seven days, otherwise only the chosen one.
    week: bool,
    wide: f32,
    team: bool,
    /// Billable hours and what they are worth.
    paid: bool,
}
impl Columns {
    fn new(s: &State, width: f32) -> Self {
        let week = s.time_week();
        let (day, today, team) = (s.time_day(), s.today(), s.time_team());
        Self {
            day: week.iter().position(|d| *d == day).unwrap_or(0),
            today: week.iter().position(|d| *d == today),
            week: width >= WEEK,
            wide: if width >= ROOMY { DAY } else { DAY_TIGHT },
            team,
            paid: team && width >= 900.0,
        }
    }
    fn days(self) -> impl Iterator<Item = usize> {
        (0..7).filter(move |n| self.week || *n == self.day)
    }
}

pub fn view(s: &State, room: super::Room) -> El {
    let width = room.list();
    let c = Columns::new(s, width);
    let lines = s.time_lines();
    let agents = s.time_total(true);
    let mut body = scroll("time").pb(72.0).mr(room.covered);
    let weeks: Vec<String> = s.weeks_to_settle().iter().map(|c| c.id.clone()).collect();
    if lines.is_empty() && agents.total() == 0 && weeks.is_empty() {
        let (title, hint) = match (&s.time.only, c.team) {
            (Only::All, true) => (
                "No time in this week",
                "It shows up here once somebody tracks it.",
            ),
            (_, true) => (
                "No time in this week",
                "Another project or company may have some.",
            ),
            _ => (
                "No time in this week",
                "Press T on an issue, or type above what you did.",
            ),
        };
        body = body.child(empty(&s.t, title, hint, None));
    } else {
        let mut parts = vec![];
        if !weeks.is_empty() {
            parts.push(Part::Waits(weeks.len()));
            parts.extend(weeks.into_iter().map(Part::Week));
        }
        parts.push(Part::Days);
        parts.extend(lines.into_iter().map(Part::Line));
        parts.push(Part::Sum(s.time_total(false), false));
        if agents.total() > 0 {
            parts.push(Part::Sum(agents, true));
        }
        for agent in [false, true] {
            let all = s.time_entries(agent);
            if !all.is_empty() || !agent {
                parts.push(Part::Day(agent));
            }
            parts.extend(all.iter().map(|w| Part::Entry(w.id.clone())));
        }
        body = body.child(list(parts, c, width));
    }
    let mut e = col().grow(1.0).min_h(0.0).child(head_line(s, c, room));
    if let Some(found) = &s.time.brought {
        e = e.child(brought(s, found).mr(room.covered));
    } else if !c.team {
        e = e.child(add_line(s, width).mr(room.covered));
        e = e.children(week_line(s).map(|e| e.mr(room.covered)));
    }
    e.child(body)
}

/// What stands below each other: the week, then the chosen day.
enum Part {
    /// So many weeks wait for an admin, and one of them.
    Waits(usize),
    Week(String),
    Days,
    Line(Line),
    /// Everything of the week in one line, of people or of agents.
    Sum(Line, bool),
    /// The heading of the day, of people's time or the own work of agents.
    Day(bool),
    Entry(String),
}
/// Only what is near the window is built.
fn list(parts: Vec<Part>, c: Columns, width: f32) -> El {
    let parts = Rc::new(parts);
    let of = parts.clone();
    let key = |p: &Part| match p {
        Part::Waits(_) => "time-waits".into(),
        Part::Week(id) => format!("time-week-{id}"),
        Part::Days => "time-days".into(),
        Part::Line(l) => format!("time-line-{}", l.key()),
        Part::Sum(_, agent) => format!("time-sum-{agent}"),
        Part::Day(agent) => format!("time-list-{agent}"),
        Part::Entry(id) => format!("time-{id}"),
    };
    col()
        .key("time-list")
        .growth(GrowthSpec::default())
        .virtual_rows(
            parts.len(),
            ROW,
            move |_: &State, n| of.get(n).map(key).unwrap_or_default().into(),
            move |s: &State, n| match parts.get(n) {
                Some(Part::Waits(n)) => waits(s, *n),
                Some(Part::Week(id)) => waiting(s, id, width),
                Some(Part::Days) => days(s, c),
                Some(Part::Line(l)) => line(s, l, c),
                Some(Part::Sum(l, agent)) => sum(s, l, *agent, c),
                Some(Part::Day(agent)) => day(s, *agent),
                Some(Part::Entry(id)) => {
                    let w = s.db.work.iter().find(|w| w.id == *id);
                    w.map_or_else(el, |w| entry(s, w, width))
                }
                None => el(),
            },
        )
        .scroll_anchor_off_top()
}

fn head_line(s: &State, c: Columns, room: super::Room) -> El {
    let t = &s.t;
    let (step, name) = match c.week {
        true => (TimeAct::Turn as fn(i64) -> TimeAct, "week"),
        false => (TimeAct::Step as fn(i64) -> TimeAct, "day"),
    };
    let words = match c.week {
        true => span(s.time_week(), s.today()),
        false => s.time_day().format("%a, %b %-d").to_string(),
    };
    let mut e = head(t)
        .pr(10.0 + room.covered)
        .child(txt("Time", BOLD, t.ink).role("heading"))
        .child(el().size(1.0, 16.0).ml(6.0).mr(2.0).fill(t.line2))
        .child(icon_button(
            t,
            &icons::CHEVL,
            &format!("Previous {name}"),
            act(step(-1)),
        ))
        .child(txt(words, num(MEDIUM), t.ink).key("time-span"))
        .child(icon_button(
            t,
            &icons::CHEV,
            &format!("Next {name}"),
            act(step(1)),
        ));
    if s.time_day() != s.today() {
        e = e.child(ghost(t, "Today", t.ink2, act(TimeAct::Today)));
    }
    e = e.child(gap());
    if c.team {
        let on_ = s.time.only != Only::All;
        let name = match &s.time.only {
            Only::All => String::new(),
            Only::Project(p) => s.db.project(p).map(|p| p.name.clone()).unwrap_or_default(),
            Only::Company(name) => name.clone(),
        };
        if on_ && room.list() >= ROOMY {
            e = e.child(cut(name, META_M, t.ink2).max_w(160.0));
        }
        let filter = icon_button(t, &icons::FILTER, "Filter", act(TimeAct::FilterMenu));
        let filter = filter.key("time-filter");
        e = e.child(if on_ { filter.fill(t.selected) } else { filter });
    }
    let files = icon_button(
        t,
        &icons::ARROWDOWN,
        "Import or export",
        act(TimeAct::ExportMenu),
    );
    e = e.child(files.key("time-export"));
    if s.db.is_admin() {
        let part = |name: &str, team| {
            (
                None,
                name.to_string(),
                s.time.team == team,
                act(TimeAct::Team(team)),
            )
        };
        e = e.child(segment(
            t,
            "Whose time",
            vec![part("Mine", false), part("Team", true)],
        ));
    }
    e
}

/// What is in a file, what it leaves open, and what would come of it. Nothing is written before a yes.
fn brought(s: &State, found: &Brought) -> El {
    let t = &s.t;
    let open = found.names.iter().any(|n| n.whose == Whose::Open);
    let (note, ink) = match &found.tried {
        Tried::Is(counts) => (outcome(*counts, true), t.ink2),
        Tried::Asked(_) => ("Asking the server what is there already…".into(), t.ink3),
        Tried::Failed(why) => (why.clone(), t.needs.ink),
        Tried::Not if open => (
            "Say who everybody is, then you see what would change.".into(),
            t.ink3,
        ),
        Tried::Not => (
            "Answer what is open, then you see what would change.".into(),
            t.ink3,
        ),
    };
    let import = button(t, Kind::Primary, None, "Import", "", act(TimeAct::Bring));
    let import = match found.ready() {
        true => import,
        false => import.opacity(0.4),
    };
    let head = row()
        .gap(8.0)
        .items_center()
        .child(
            col()
                .grow(1.0)
                .w(0.0)
                .min_w(0.0)
                .child(para(&found.text, MEDIUM, t.ink))
                .child(para(note, META, ink).key("time-tried").role("status")),
        )
        .child(button(
            t,
            Kind::Quiet,
            None,
            "Cancel",
            "",
            act(TimeAct::BringNot),
        ))
        .child(import);
    let ask = |words: &str| {
        row()
            .min_h(32.0)
            .gap(8.0)
            .items_center()
            .flex_wrap()
            .child(txt(words, BODY, t.ink2).min_w(0.0).shrink())
    };
    let mut e = col()
        .key("time-brought")
        .px(16.0)
        .py(8.0)
        .gap(2.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .child(head);
    if !found.more.is_empty() {
        e = e.child(para(&found.more, META, t.ink3));
    }
    if let Some(date) = &found.unclear {
        let part = |first: bool| {
            let day = bring::date(date, first).map(|d| d.format("%B %-d").to_string());
            (
                None,
                day.unwrap_or_default(),
                found.day_first == Some(first),
                act(TimeAct::DayFirst(first)),
            )
        };
        e = e.child(ask(&format!("Which day is {date}?")).child(segment(
            t,
            "Which day it is",
            vec![part(true), part(false)],
        )));
    }
    if found.asks_zone {
        let input = text_input(&s.time.zone, BODY)
            .key("time-zone")
            .label("Time zone of this file")
            .placeholder("Europe/Berlin", t.ink3)
            .color(t.ink)
            .on_edit(|s: &mut State| &mut s.time.zone)
            .on_submit(|_: &mut State, tx| tx.blur())
            .on_focus_change(|s: &mut State, there, tx| {
                if !there {
                    s.run(act(TimeAct::Place), tx);
                }
            });
        let edge = if s.time.zone.focused {
            t.accent.mark
        } else {
            t.line2
        };
        let input = row()
            .h(28.0)
            .w(180.0)
            .px(9.0)
            .items_center()
            .radius(6.0)
            .fill(t.field)
            .border(1.0, edge)
            .child(input.grow(1.0).min_w(0.0));
        e = e.child(ask("In which time zone did the clock show this?").child(input));
    }
    if !found.first.is_empty() && (found.asks_zone || found.unclear.is_some()) {
        e = e.child(para(&found.first, META, t.ink3).key("time-first"));
    }
    let named = found
        .names
        .iter()
        .enumerate()
        .filter(|(_, n)| !n.name.is_empty());
    let named: Vec<El> = named
        .map(|(at, n)| {
            let entries = if n.entries == 1 { "entry" } else { "entries" };
            let (whose, ink) = match &n.whose {
                Whose::Open => ("Choose who this is".into(), t.needs.ink),
                Whose::Out => ("Left out".into(), t.ink3),
                Whose::Is(who) => (s.time_who(who), t.ink),
            };
            let pick = row()
                .key(format!("time-whose-{at}"))
                .h(28.0)
                .px(9.0)
                .gap(6.0)
                .items_center()
                .radius(6.0)
                .border(1.0, t.line2)
                .hover_fill(t.hover)
                .role("button")
                .label(format!("{}: {whose}", n.name));
            let pick = match &n.whose {
                Whose::Is(who) => pick.child(badge(s, who)),
                _ => pick,
            };
            let pick = pick
                .child(cut(whose, META_M, ink).max_w(200.0))
                .on_press(on(act(TimeAct::WhoseMenu(at))));
            row()
                .min_h(32.0)
                .gap(8.0)
                .items_center()
                .child(cut(&n.name, BODY, t.ink))
                .child(txt(format!("{} {entries}", n.entries), num(META), t.ink3))
                .child(gap())
                .child(focusable(pick, t))
        })
        .collect();
    if !named.is_empty() {
        let list = scroll("time-names").max_h(224.0).children(named);
        e = e.child(list);
    }
    e
}
/// What became of your week on screen, and what you can do about it.
fn week_line(s: &State) -> Option<El> {
    let t = &s.t;
    let monday = s.time_week()[0];
    let said = s.week_of(&s.db.me, monday);
    let hand = |words: &str| button(t, Kind::Secondary, None, words, "", act(TimeAct::HandIn));
    let (text, press) = match said.map(|c| (c, c.state)) {
        Some((c, LockState::HandedIn)) => (
            "This week is handed in and waits for an admin.".to_string(),
            Some(button(
                t,
                Kind::Quiet,
                None,
                "Take back",
                "",
                act(TimeAct::TakeBack(c.id.clone())),
            )),
        ),
        Some((_, LockState::Settled)) => ("This week is settled.".into(), None),
        Some((c, LockState::Returned)) => {
            let text = match &*c.note {
                "" => "This week came back. Change what is wrong and hand it in again.".to_string(),
                note => format!("This week came back: {note}"),
            };
            (text, s.can_hand_in().then(|| hand("Hand in again")))
        }
        // While the week still goes on nobody has to think of it.
        None if s.can_hand_in() && s.today() >= monday + chrono::Days::new(4) => (
            "Is everything in this week?".into(),
            Some(hand("Hand in week")),
        ),
        None => return None,
    };
    let e = row()
        .key("time-week")
        .min_h(40.0)
        .px(16.0)
        .py(4.0)
        .gap(8.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .child(para(text, BODY, t.ink2).grow(1.0).w(0.0).min_w(0.0));
    Some(e.children(press))
}
/// A week that somebody handed in. An admin settles it or gives it back and says why.
fn waiting(s: &State, id: &str, width: f32) -> El {
    let t = &s.t;
    let Some(c) = s.db.closed.iter().find(|c| c.id == id) else {
        return el();
    };
    let who = c.who.as_deref().unwrap_or_default();
    let mut e = frame().gap(8.0).border_sides([0.0, 0.0, 1.0, 0.0], t.line);
    if s.time.back.as_deref() == Some(id) {
        let send = id.to_string();
        let input = text_input(&s.time.why, BODY)
            .key("time-why")
            .label("Why this week goes back")
            .placeholder("What is missing or wrong?", t.ink3)
            .color(t.ink)
            .on_edit(|s: &mut State| &mut s.time.why)
            .on_submit(move |s: &mut State, tx| {
                tx.instant();
                s.run(act(TimeAct::SendBack(send.clone())), tx);
            });
        let (not, back) = (TimeAct::Why(None), TimeAct::SendBack(id.into()));
        return e
            .child(badge(s, who))
            .child(input.grow(1.0).min_w(0.0))
            .child(button(t, Kind::Quiet, None, "Cancel", "", act(not)))
            .child(button(t, Kind::Secondary, None, "Send back", "", act(back)));
    }
    let days: [NaiveDate; 7] = {
        let from = c.from.unwrap_or(c.until);
        std::array::from_fn(|n| from + chrono::Days::new(n as u64))
    };
    let sum = s.sum_of(c);
    let look = row()
        .key("time-look")
        .grow(1.0)
        .w(0.0)
        .min_w(0.0)
        .h(28.0)
        .gap(8.0)
        .items_center()
        .radius(6.0)
        .hover_group()
        .role("button")
        .label(format!(
            "Look at {}, {}",
            s.time_who(who),
            span(days, s.today())
        ))
        .child(badge(s, who))
        .child(cut(s.time_who(who), MEDIUM, t.ink))
        .child(txt(span(days, s.today()), num(BODY), t.ink2))
        .child(txt(hours(sum.total()), num(MEDIUM), t.ink));
    let look = match width >= ROOMY && sum.billable > 0 {
        true => look.child(low(cut(
            format!("{} billable", hours(sum.billable)),
            num(META),
            t.ink3,
        ))),
        false => look,
    };
    e = e.child(focusable(
        look.on_press(on(act(TimeAct::Look(id.into())))),
        t,
    ));
    let back = act(TimeAct::Why(Some(id.into())));
    e.child(button(t, Kind::Quiet, None, "Send back", "", back))
        .child(button(
            t,
            Kind::Secondary,
            None,
            "Settle",
            "",
            act(TimeAct::Settle(id.into())),
        ))
}
/// A phrase becomes an entry, and without a time in it a timer.
fn add_line(s: &State, width: f32) -> El {
    let t = &s.t;
    let hint = match width {
        w if w < TIGHT => "New time",
        w if w < ROOMY => "New time: 1:30 yesterday Z-12",
        _ => "New time: 1:30 yesterday Z-12 call with the customer",
    };
    let input = text_input(&s.time.add, BODY)
        .key("time-add")
        .label("New time")
        .placeholder(hint, t.ink3)
        .color(t.ink)
        .on_edit(|s: &mut State| &mut s.time.add)
        .on_submit(|s: &mut State, tx| {
            tx.instant();
            s.run(act(TimeAct::Add), tx);
        });
    let mut e = row()
        .min_h(40.0)
        .px(16.0)
        .gap(10.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .child(ic(&icons::PLUS, 16.0, t.ink3))
        .child(input.grow(1.0).min_w(0.0));
    if !s.time.add.text.trim().is_empty() {
        e = e.children(caps(t, "ret", false));
    } else if !s.time.add.focused {
        e = e.children(caps(t, "N", false));
    }
    e
}

// ── The week ───────────────────────────────────────────────────────────────

fn frame() -> El {
    row().h(ROW).px(16.0).items_center()
}
/// The days, each one a press away.
fn days(s: &State, c: Columns) -> El {
    let t = &s.t;
    let week = s.time_week();
    let head = |text: &str, w: f32| {
        row()
            .w(w)
            .pr(6.0)
            .justify_end()
            .child(txt(text, META, t.ink3))
    };
    // The dates of the week stand above, so narrow columns name only the day.
    let short = if c.wide < DAY { "%a" } else { "%a %-d" };
    let all = c.days().map(|n| {
        let d = week[n];
        let (on_, today) = (n == c.day, c.today == Some(n));
        let ink = match (on_, today) {
            (true, _) | (_, true) => t.ink,
            _ => t.ink3,
        };
        let style = if today { num(META_M) } else { num(META) };
        let mut e = row()
            .w(c.wide)
            .h(24.0)
            .pr(6.0)
            .justify_end()
            .items_center()
            .radius(6.0);
        e = if on_ {
            e.fill(t.selected)
        } else {
            e.hover_fill(t.hover)
        };
        let e = e
            .key(format!("time-day-{n}"))
            .role("radio")
            .checked(on_)
            .label(d.format("%A, %B %-d").to_string())
            .child(txt(d.format(short).to_string(), style, ink))
            .on_press(on(act(TimeAct::Day(d))));
        focusable(e, t)
    });
    let mut e = frame()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .child(el().grow(1.0).min_w(0.0))
        .children(all);
    if c.week {
        e = e.child(head("Total", TOTAL));
    }
    if c.paid {
        e = e
            .child(head("Billable", PAID))
            .child(head("Amount", AMOUNT));
    }
    e
}
fn number_cell(minutes: i64, w: f32, style: TextStyle, ink: Color) -> El {
    let text = if minutes == 0 {
        String::new()
    } else {
        hours(minutes)
    };
    row()
        .w(w)
        .pr(6.0)
        .justify_end()
        .child(txt(text, num(style), ink))
}
fn line(s: &State, l: &Line, c: Columns) -> El {
    let t = &s.t;
    let (style, ink) = if l.whole {
        (MEDIUM, t.ink)
    } else {
        (BODY, t.ink2)
    };
    let mut e = frame().border_sides([0.0, 0.0, 1.0, 0.0], t.line);
    e = e.child(subject(s, l, c));
    for n in c.days() {
        e = e.child(if c.team {
            number_cell(l.cells[n], c.wide, style, ink)
        } else {
            typed_cell(s, l, n, c)
        });
    }
    ends(s, e, l, c, style, ink)
}
/// The columns after the days.
fn ends(s: &State, e: El, l: &Line, c: Columns, style: TextStyle, ink: Color) -> El {
    let t = &s.t;
    let mut e = e;
    if c.week {
        e = e.child(number_cell(
            l.total(),
            TOTAL,
            MEDIUM,
            if l.total() == 0 { t.ink3 } else { t.ink },
        ));
    }
    if c.paid {
        e = e
            .child(number_cell(l.billable, PAID, style, ink))
            .child(worth(t, &l.cents, style, ink));
    }
    e
}
/// Two currencies stand below each other. More are named under the pointer, no number is cut.
fn worth(t: &Tokens, cents: &BTreeMap<String, i64>, style: TextStyle, ink: Color) -> El {
    let all: Vec<String> = cents.iter().map(|(name, n)| money(*n, name)).collect();
    let e = col().w(AMOUNT).pr(6.0).items_end();
    match all.len() {
        0 => e,
        1 => e.child(txt(&all[0], num(style), ink)),
        2 => e.children(all.iter().map(|x| txt(x, num(META.lh(16.0)), ink))),
        n => e
            .child(txt(format!("{n} currencies"), style, t.ink3))
            .help(all.join(", ")),
    }
}
/// How far the week of this person is.
fn state_of(s: &State, who: &str) -> Option<El> {
    let words = match s.week_of(who, s.time_week()[0])?.state {
        LockState::HandedIn => "Handed in",
        LockState::Settled => "Settled",
        LockState::Returned => "Sent back",
    };
    Some(low(cut(words, META, s.t.ink3)))
}
/// Hours that came after the days were closed stand beside the sum, never in it.
fn late(t: &Tokens, l: &Line) -> Option<El> {
    let text = format!("{} late", hours(l.late));
    let e = || {
        low(txt(text, num(META), t.needs.ink))
            .key("time-late")
            .help("These hours came after the days were closed. No sum has them.")
    };
    (l.late > 0).then(e)
}
fn waits(s: &State, n: usize) -> El {
    let t = &s.t;
    let words = if n == 1 { "week waits" } else { "weeks wait" };
    frame().child(txt(format!("{n} {words} for you"), BOLD, t.ink).role("heading"))
}
/// What a line is about.
fn subject(s: &State, l: &Line, c: Columns) -> El {
    let t = &s.t;
    let e = row()
        .grow(1.0)
        .w(0.0)
        .min_w(0.0)
        .pr(12.0)
        .gap(8.0)
        .items_center();
    if l.whole {
        return e
            .child(badge(s, &l.spot.who))
            .child(cut(s.time_who(&l.spot.who), MEDIUM, t.ink))
            .children(state_of(s, &l.spot.who))
            .children(late(t, l));
    }
    // The projects of a person stand under the name.
    let e = if c.team { e.pl(28.0) } else { e };
    let ink = if c.team { t.ink2 } else { t.ink };
    let name = s.time_name(&l.spot);
    if let Some(i) = s.db.issue(&l.spot.issue) {
        let e = e.key("subject").h(28.0).radius(6.0).hover_group();
        let e = e
            .child(issue_ring(t, i))
            .child(number(t, i, META, t.ink3))
            .child(cut(name, BODY, ink))
            .children(lock(t, i.private));
        let label = format!("Open {} {}", i.number(), i.title);
        return focusable(
            e.role("button")
                .label(label)
                .on_press(on(Act::Open(i.id.clone()))),
            t,
        );
    }
    let ink = if l.spot.project.is_empty() {
        t.ink3
    } else {
        ink
    };
    // Without a bead the name still stands where the others stand.
    let bead = s.db.project(&l.spot.project).map(|p| bead16(t, p.bead));
    e.child(bead.unwrap_or_else(|| el().size(16.0, 16.0)))
        .child(cut(name, BODY, ink))
}
/// Hours of one day on one thing. A press makes it a field.
fn typed_cell(s: &State, l: &Line, n: usize, c: Columns) -> El {
    let t = &s.t;
    let e = row()
        .w(c.wide)
        .h(28.0)
        .pr(6.0)
        .items_center()
        .justify_end()
        .radius(6.0);
    let here = |x: &(Spot, usize)| x.0 == l.spot && x.1 == n;
    let day = s.time_week()[n];
    let name = format!("{}, {}", s.time_name(&l.spot), day.format("%A"));
    if s.time.cell.as_ref().is_some_and(here) {
        let spot = l.spot.clone();
        let input = text_input(&s.time.amount, num(BODY))
            .key("time-cell")
            .label(name)
            .color(t.ink)
            .align(rune::Align::End)
            .on_edit(|s: &mut State| &mut s.time.amount)
            .on_submit(|s: &mut State, tx| {
                tx.instant();
                s.pointer = false;
                s.run(act(TimeAct::SaveCell), tx);
                tx.blur();
            })
            .on_focus_change(move |s: &mut State, there, tx| {
                // Somebody went on to something else. What they typed counts.
                if !there && s.time.cell == Some((spot.clone(), n)) {
                    s.run(act(TimeAct::SaveCell), tx);
                }
            });
        return e
            .fill(t.field)
            .border(1.0, t.accent.mark)
            .pl(4.0)
            .child(input.grow(1.0).min_w(0.0));
    }
    let minutes = l.cells[n];
    let style = if n == c.day { num(MEDIUM) } else { num(BODY) };
    let mut e = e.key(format!("cell-{n}"));
    if minutes > 0 {
        e = e.child(txt(
            hours(minutes),
            style,
            if n == c.day { t.ink } else { t.ink2 },
        ));
    }
    let label = match minutes {
        0 => format!("{name}, no time"),
        m => format!("{name}, {}", hours(m)),
    };
    if day > s.today() {
        return e.label(label);
    }
    let press = act(TimeAct::Cell(l.spot.clone(), n));
    focusable(
        e.hover_fill(t.hover)
            .role("button")
            .label(label)
            .on_press(on(press)),
        t,
    )
}
fn sum(s: &State, l: &Line, agents: bool, c: Columns) -> El {
    let t = &s.t;
    let name = if agents { "Agents" } else { "Total" };
    let (style, ink) = if agents {
        (BODY, t.ink3)
    } else {
        (MEDIUM, t.ink)
    };
    let mut words = row()
        .grow(1.0)
        .w(0.0)
        .min_w(0.0)
        .gap(8.0)
        .child(cut(name, style, ink));
    if !agents && l.billable > 0 && !c.paid {
        words = words.child(low(cut(
            format!("{} billable", hours(l.billable)),
            num(META),
            t.ink3,
        )));
    }
    if !agents {
        words = words.children(late(t, l));
    }
    let mut e = frame().child(words);
    for n in c.days() {
        e = e.child(number_cell(l.cells[n], c.wide, style, ink));
    }
    if !agents {
        return ends(s, e, l, c, style, ink);
    }
    if c.week {
        e = e.child(number_cell(l.total(), TOTAL, style, ink));
    }
    if c.paid {
        e = e.child(el().w(PAID + AMOUNT));
    }
    e
}

// ── The day ────────────────────────────────────────────────────────────────

/// What the chosen day comes to, people's time or the own work of agents.
fn day(s: &State, agent: bool) -> El {
    let t = &s.t;
    let (all, now) = (s.time_entries(agent), s.now());
    let title = match agent {
        true => "Agents".to_string(),
        false => s.time_day().format("%A, %B %-d").to_string(),
    };
    let note = match all.is_empty() {
        true => "Nothing yet".into(),
        false => {
            let in_sum = all.iter().filter(|w| !w.late);
            hours(in_sum.map(|w| w.minutes(now)).sum())
        }
    };
    row()
        .px(16.0)
        .pt(if agent { 16.0 } else { 28.0 })
        .pb(4.0)
        .gap(8.0)
        .items_center()
        .child(txt(title, BOLD, t.ink).role("heading"))
        .child(txt(note, num(BODY), t.ink3))
}
fn entry(s: &State, w: &Work, width: f32) -> El {
    let t = &s.t;
    let now = s.now();
    let mine = w.who == s.db.me && !w.locked;
    if s.time.fix.as_ref() == Some(&w.id) {
        return fix(s, w);
    }
    let (range, tight) = (width >= 340.0, width < TIGHT);
    let mut e = row()
        .h(ROW)
        .mx(8.0)
        .px(8.0)
        .gap(10.0)
        .items_center()
        .radius(6.0);
    if range {
        let end = w.end.map_or("now".into(), clock);
        let text = format!("{} to {end}", clock(w.start));
        e = e.child(txt(text, num(META), t.ink3).w(92.0));
    }
    if w.agent || s.time_team() {
        e = e.child(badge(s, if w.agent { &w.author } else { &w.who }));
    }
    let mut what = row().grow(1.0).w(0.0).min_w(0.0).gap(8.0).items_center();
    let issue = s.db.issue(&w.issue);
    let project = s.db.project(&w.project);
    let place = issue.is_some() || project.is_some();
    let note = !w.note.is_empty() && !(tight && place);
    // A long note leaves the name its room.
    let named = |name: &str| {
        let name = cut(name, MEDIUM, t.ink);
        if note { name.max_w(width * 0.4) } else { name }
    };
    if let Some(i) = issue {
        what = what
            .child(issue_ring(t, i))
            .child(number(t, i, META, t.ink3))
            .child(named(&i.title));
    } else if let Some(p) = project {
        what = what.child(bead16(t, p.bead)).child(named(&p.name));
    } else if w.note.is_empty() {
        what = what.child(cut("No project", BODY, t.ink3));
    }
    if note {
        what = what.child(cut(&w.note, BODY, t.ink2).grow(1.0).w(0.0));
    }
    e = e.child(what);
    if !tight && w.author != w.who && !w.agent {
        let by = s.time_who(&w.author);
        e = e.child(low(cut(format!("by {by}"), META, t.ink3)).max_w(140.0));
    }
    if w.billable && !tight {
        let worth = s.amount(w, now).filter(|_| width >= ROOMY);
        let text = worth.map_or("Billable".into(), |(cents, currency)| {
            money(cents, &currency)
        });
        e = e.child(low(txt(text, num(META), t.ink3)).label("Billable"));
    }
    if w.late {
        e = e.child(
            low(txt("Late", META, t.needs.ink))
                .help("It ended after this day was closed. No sum has it."),
        );
    }
    if w.locked {
        let (label, help) = match w.settled {
            true => ("Settled", "This day is settled"),
            false => ("Handed in", "This week is handed in"),
        };
        let mark = ic(&icons::LOCK, 12.0, t.ink3).role("image");
        e = e.child(mark.label(label).help(help));
    }
    if w.agent && mine && !tight {
        e = e.child(ghost(
            t,
            "Count as mine",
            t.ink2,
            act(TimeAct::Take(w.id.clone())),
        ));
    }
    let ink = if w.runs() && !w.agent {
        t.working.ink
    } else {
        t.ink
    };
    e = e.child(
        row()
            .w(44.0)
            .justify_end()
            .child(txt(hours(w.minutes(now)), num(MEDIUM), ink)),
    );
    e = e.child(match mine {
        true => icon_button(t, &icons::MORE, "More", act(TimeAct::More(w.id.clone())))
            .key(format!("time-more-{}", w.id)),
        false => el().size(28.0, 28.0),
    });
    let press = match (mine && !w.agent, issue) {
        (true, _) => act(TimeAct::Fix(w.id.clone())),
        (_, Some(i)) => Act::Open(i.id.clone()),
        _ => return e,
    };
    let name = issue
        .map(|i| i.title.clone())
        .or(project.map(|p| p.name.clone()));
    let label = format!(
        "{} {}",
        name.unwrap_or_else(|| w.note.clone()),
        hours(w.minutes(now))
    );
    let e = e
        .hover_fill(t.hover)
        .held(t.pressed)
        .role("button")
        .label(label);
    focusable(e.on_press(on(press)), t)
}
/// The entry as the words that would make it. They are changed in place.
fn fix(s: &State, w: &Work) -> El {
    let t = &s.t;
    let id = w.id.clone();
    let input = text_input(&s.time.words, BODY)
        .key("time-fix")
        .label("Change this entry")
        .color(t.ink)
        .on_edit(|s: &mut State| &mut s.time.words)
        .on_submit(|s: &mut State, tx| {
            tx.instant();
            s.pointer = false;
            s.run(act(TimeAct::SaveFix), tx);
            if s.time.fix.is_none() {
                tx.blur();
            }
        })
        .on_focus_change(move |s: &mut State, there, tx| {
            if !there && s.time.fix.as_ref() == Some(&id) {
                s.run(act(TimeAct::SaveFix), tx);
            }
        });
    row()
        .h(ROW)
        .mx(8.0)
        .pl(7.0)
        .pr(8.0)
        .gap(8.0)
        .items_center()
        .radius(6.0)
        .fill(t.field)
        .border(1.0, t.accent.mark)
        .child(input.grow(1.0).min_w(0.0))
        .children(caps(t, "ret", false))
}

// ── Elsewhere ──────────────────────────────────────────────────────────────

/// The running timer, always at the same place of the sidebar.
pub fn timer(s: &State, mini: bool) -> Option<El> {
    let t = &s.t;
    let w = s.running()?;
    let spent = hours(w.minutes(s.now()));
    let issue = s.db.issue(&w.issue);
    let spot = Spot {
        who: String::new(),
        project: w.project.clone(),
        issue: w.issue.clone(),
    };
    let name = match issue {
        Some(i) => format!("{} {}", i.number(), i.title),
        None if w.project.is_empty() && !w.note.is_empty() => w.note.clone(),
        None if w.project.is_empty() => "Timer".into(),
        None => s.time_name(&spot),
    };
    let to = issue.map_or(Act::Go(crate::state::Screen::Time), |i| {
        Act::Open(i.id.clone())
    });
    let stop = icon_button(t, &icons::STOP, "Stop timer", act(TimeAct::Stop(None)))
        .size(24.0, 24.0)
        .key("timer-stop");
    let words = txt(&spent, num(if mini { KEY } else { MEDIUM }), t.ink);
    let label = format!("{name}, {spent}");
    let open = |e: El| {
        focusable(
            e.key("timer-open")
                .radius(6.0)
                .hover_fill(t.hover)
                .role("button")
                .label(label.clone())
                .on_press(on(to.clone())),
            t,
        )
    };
    let frame = |e: El| e.key("timer").mb(6.0).radius(8.0).border(1.0, t.line2);
    Some(if mini {
        let e = open(
            row()
                .h(24.0)
                .w_full()
                .items_center()
                .justify_center()
                .child(words),
        );
        let e = e.help(name).help_side(Edge::Right);
        frame(col())
            .py(2.0)
            .items_center()
            .child(e)
            .child(stop.help_side(Edge::Right))
    } else {
        let e = row()
            .h(28.0)
            .px(6.0)
            .gap(8.0)
            .items_center()
            .grow(1.0)
            .w(0.0)
            .min_w(0.0);
        let mark = ic(&icons::CLOCK, 14.0, t.working.glyph);
        let e = open(
            e.child(mark)
                .child(cut(name, BODY, t.ink2).grow(1.0))
                .child(words),
        );
        frame(row())
            .h(34.0)
            .px(3.0)
            .gap(2.0)
            .items_center()
            .child(e)
            .child(stop)
    })
}

/// The words of the question whether a timer was forgotten.
pub fn doubt_words(s: &State, d: &Doubt) -> [String; 3] {
    let now = s.now();
    let w = s.running();
    let spent = hours(w.map_or(0, |w| w.minutes(now)));
    let text = match d.slept {
        _ if d.ahead => "The clock of this computer was ahead when your timer started.".into(),
        true => format!("The computer slept while your timer ran. It says {spent}."),
        false => format!("Your timer has been running for {spent}."),
    };
    let what = w.map(|w| {
        let project = w.project.clone();
        s.time_name(&Spot {
            who: String::new(),
            project,
            issue: w.issue.clone(),
        })
    });
    let there = d.end.with_timezone(&Local);
    let at = match there.date_naive() == s.today() {
        true => there.format("%H:%M"),
        false => there.format("%a %H:%M"),
    };
    let does = match d.ahead {
        true => "Say when it started".into(),
        false => format!("Stop at {at}"),
    };
    [text, what.unwrap_or_default(), does]
}
pub const KEEP: &str = "Keep running";
pub fn doubt(s: &State, d: &Doubt) -> El {
    let t = &s.t;
    let [.., stop] = doubt_words(s, d);
    if d.ahead {
        let say = act(TimeAct::Fix(d.id.clone()));
        return button(t, Kind::Secondary, None, &stop, "", say);
    }
    row()
        .gap(6.0)
        .items_center()
        .child(button(t, Kind::Quiet, None, KEEP, "", act(TimeAct::GoOn)))
        .child(button(
            t,
            Kind::Secondary,
            None,
            &stop,
            "",
            act(TimeAct::Stop(Some(d.end))),
        ))
}

/// Spent time on an issue. A press starts and stops the timer.
pub fn chip(s: &State, i: &Issue) -> El {
    let t = &s.t;
    let (people, agents) = s.spent_on_issue(&i.id);
    let runs = s.runs_on(&i.id);
    let text = match (people, runs) {
        (0, false) => "Start timer".into(),
        (m, _) => hours(m),
    };
    let ink = if runs { t.working.glyph } else { t.ink3 };
    let whose = if s.db.is_admin() { "Time" } else { "Your time" };
    let does = if runs {
        "Stop timer, T"
    } else {
        "Start timer, T"
    };
    let toggle = act(TimeAct::Toggle(Some(i.id.clone())));
    let mark = ic(&icons::CLOCK, 14.0, ink);
    let label = match people {
        0 => does.trim_end_matches(", T").to_string(),
        m => format!("{whose}: {}", hours(m)),
    };
    let e = super::inspector::prop_chip(s, "prop-Time".into(), label, mark, &text, toggle);
    let e = tip(e, does);
    if agents == 0 {
        return e;
    }
    let words = txt(format!("Agents {}", hours(agents)), num(META), t.ink3);
    row().gap(6.0).items_center().child(e).child(words)
}
/// The hours of a project in one line, for admins with what they are worth.
pub fn facts(s: &State, p: &Project) -> Option<El> {
    let t = &s.t;
    let (people, agents) = s.spent_on_project(&p.id);
    let after = s.late_on_project(&p.id);
    let budget = s.db.worth(&p.id).budget.map(i64::from).filter(|b| *b > 0);
    if people == 0 && agents == 0 && after == 0 && budget.is_none() {
        return None;
    }
    let near = budget.is_some_and(|b| people * 100 >= b * 80);
    let ink = if near { t.needs.ink } else { t.ink };
    let mut text = hours(people);
    if let Some(b) = budget {
        text = format!(
            "{text} of {} h, {} %",
            hours(b).trim_end_matches(":00"),
            people * 100 / b
        );
    } else if !s.db.is_admin() {
        text += " by you";
    }
    let mut e = row()
        .key("project-time")
        .gap(8.0)
        .items_center()
        .child(ic(
            &icons::CLOCK,
            14.0,
            if near { t.needs.glyph } else { t.ink2 },
        ))
        .child(txt(text, num(BODY), ink));
    let line = Line {
        late: after,
        ..Line::default()
    };
    e = e.children(late(t, &line));
    if agents > 0 {
        e = e.child(txt(format!("Agents {}", hours(agents)), num(BODY), t.ink3));
    }
    Some(e)
}
/// Whether the hours of this project are paid for, at which rate and up to how many.
pub fn terms(s: &State, p: &Project) -> Option<El> {
    if !s.db.is_admin() {
        return None;
    }
    let t = &s.t;
    let w = s.db.worth(&p.id);
    let (ink, edge) = if w.billable {
        (t.ink, t.accent.mark)
    } else {
        (t.ink3, t.line)
    };
    let switch = row()
        .key("project-billable")
        .h(26.0)
        .px(9.0)
        .gap(6.0)
        .items_center()
        .radius(6.0)
        .border(1.0, edge)
        .hover_fill(t.hover)
        .child(ic(&icons::CHECK, 14.0, ink))
        .child(txt("Billable", META_M, ink))
        .role("switch")
        .label("Billable")
        .checked(w.billable)
        .on_press(on(act(TimeAct::Paid(p.id.clone(), !w.billable))));
    let mut e = row()
        .flex_wrap()
        .mt(12.0)
        .gap(8.0)
        .items_center()
        .child(focusable(switch, t));
    if w.billable || w.budget.is_some() {
        e = e
            .child(term(s, p, true, &format!("{} an hour", w.currency)))
            .child(term(s, p, false, "hours budget"));
    }
    Some(e)
}
fn term(s: &State, p: &Project, rate: bool, unit: &str) -> El {
    let t = &s.t;
    let (edit, key, name) = match rate {
        true => (&s.time.rate, "project-rate", "Hourly rate"),
        false => (&s.time.budget, "project-budget", "Budget in hours"),
    };
    let id = p.id.clone();
    let input = text_input(edit, num(META_M))
        .key(key)
        .label(name)
        .placeholder("0", t.ink3)
        .color(t.ink)
        .align(rune::Align::End)
        .on_edit(move |s: &mut State| {
            if rate {
                &mut s.time.rate
            } else {
                &mut s.time.budget
            }
        })
        .on_submit(|_: &mut State, tx| tx.blur())
        .on_focus_change(move |s: &mut State, there, tx| {
            if !there {
                s.run(act(TimeAct::SaveWorth(id.clone())), tx);
            }
        });
    let e = row()
        .h(26.0)
        .px(9.0)
        .gap(6.0)
        .items_center()
        .radius(6.0)
        .fill(t.field);
    let e = e.border(1.0, if edit.focused { t.accent.mark } else { t.line2 });
    e.child(input.w(52.0)).child(txt(unit, META, t.ink3))
}
