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
use zack_i18n::{short_weekday, worded};
use zack_proto::LockState;
use zack_proto::parts::Part;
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
    // German says the month behind the day, so there it stands at both.
    let same = a.month() == b.month() && zack_i18n::now() == 0;
    let end = match (same, b.year() == today.year()) {
        (true, true) => "%-d",
        (true, false) => "%-d, %Y",
        (false, true) => "%b %-d",
        (false, false) => "%b %-d, %Y",
    };
    let day = |d: NaiveDate, how: &str| worded(&d.format(how).to_string()).into_owned();
    t!("time.span", from = day(a, "%b %-d"), to = day(b, end))
}
/// "Monday, Dec 21".
fn whole_day(d: NaiveDate) -> String {
    let (name, day) = (d.format("%A").to_string(), d.format("%b %-d").to_string());
    format!("{}, {}", worded(&name), worded(&day))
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
    if lines.is_empty() && agents.total() + agents.late == 0 && weeks.is_empty() {
        let (title, hint) = match (&s.time.only, c.team) {
            (Only::All, true) => (t!("time.no_time_in_this_week"), t!("time.it_shows_up_here")),
            (_, true) => (
                t!("time.no_time_in_this_week"),
                t!("time.another_may_have_some"),
            ),
            _ => (
                t!("time.no_time_in_this_week"),
                t!("time.press_t_on_an_issue"),
            ),
        };
        body = body.child(empty(&s.t, title, hint, None));
    } else {
        let mut parts = vec![];
        if !weeks.is_empty() {
            parts.push(Piece::Waits(weeks.len()));
            parts.extend(weeks.into_iter().map(Piece::Week));
        }
        parts.push(Piece::Days);
        parts.extend(lines.into_iter().map(Piece::Line));
        parts.push(Piece::Sum(s.time_total(false), false));
        if agents.total() + agents.late > 0 {
            parts.push(Piece::Sum(agents, true));
        }
        for agent in [false, true] {
            let all = s.time_entries(agent);
            if !all.is_empty() || !agent {
                parts.push(Piece::Day(agent));
            }
            parts.extend(all.iter().map(|w| Piece::Entry(w.id.clone())));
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
enum Piece {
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
fn list(parts: Vec<Piece>, c: Columns, width: f32) -> El {
    let parts = Rc::new(parts);
    let of = parts.clone();
    let key = |p: &Piece| match p {
        Piece::Waits(_) => "time-waits".into(),
        Piece::Week(id) => format!("time-week-{id}"),
        Piece::Days => "time-days".into(),
        Piece::Line(l) => format!("time-line-{}", l.key()),
        Piece::Sum(_, agent) => format!("time-sum-{agent}"),
        Piece::Day(agent) => format!("time-list-{agent}"),
        Piece::Entry(id) => format!("time-{id}"),
    };
    col()
        .key("time-list")
        .growth(GrowthSpec::default())
        .virtual_rows(
            parts.len(),
            ROW,
            move |_: &State, n| of.get(n).map(key).unwrap_or_default().into(),
            move |s: &State, n| match parts.get(n) {
                Some(Piece::Waits(n)) => waits(s, *n),
                Some(Piece::Week(id)) => waiting(s, id, width),
                Some(Piece::Days) => days(s, c),
                Some(Piece::Line(l)) => line(s, l, c),
                Some(Piece::Sum(l, agent)) => sum(s, l, *agent, c),
                Some(Piece::Day(agent)) => day(s, *agent),
                Some(Piece::Entry(id)) => {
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
    let (step, before, after) = match c.week {
        true => (
            TimeAct::Turn as fn(i64) -> TimeAct,
            t!("time.previous_week"),
            t!("time.next_week"),
        ),
        false => (
            TimeAct::Step as fn(i64) -> TimeAct,
            t!("time.previous_day"),
            t!("time.next_day"),
        ),
    };
    let words = match c.week {
        true => span(s.time_week(), s.today()),
        false => worded(&s.time_day().format("%a, %b %-d").to_string()).into_owned(),
    };
    let mut e = head(t)
        .pr(10.0 + room.covered)
        .child(txt(t!("time.time"), BOLD, t.ink).role("heading"))
        .child(el().size(1.0, 16.0).ml(6.0).mr(2.0).fill(t.line2))
        .child(icon_button(t, &icons::CHEVL, before, act(step(-1))))
        .child(txt(words, num(MEDIUM), t.ink).key("time-span"))
        .child(icon_button(t, &icons::CHEV, after, act(step(1))));
    if s.time_day() != s.today() {
        e = e.child(ghost(t, t!("time.today"), t.ink2, act(TimeAct::Today)));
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
        let filter = icon_button(
            t,
            &icons::FILTER,
            t!("time.filter"),
            act(TimeAct::FilterMenu),
        );
        let filter = filter.key("time-filter");
        e = e.child(if on_ { filter.fill(t.selected) } else { filter });
    }
    let files = icon_button(
        t,
        &icons::ARROWDOWN,
        t!("time.import_or_export"),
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
            t!("time.whose_time"),
            vec![part(t!("time.mine"), false), part(t!("time.team"), true)],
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
        Tried::Asked(_) => (t!("time.asking_the_server").into(), t.ink3),
        Tried::Failed(why) => (why.clone(), t.needs.ink),
        Tried::Not if open => (t!("time.say_who_everybody_is").into(), t.ink3),
        Tried::Not => (t!("time.answer_what_is_open").into(), t.ink3),
    };
    let import = button(
        t,
        Kind::Primary,
        None,
        t!("time.import"),
        "",
        act(TimeAct::Bring),
    );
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
            t!("time.cancel"),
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
            let day = bring::date(date, first)
                .map(|d| worded(&d.format("%b %-d").to_string()).into_owned());
            (
                None,
                day.unwrap_or_default(),
                found.day_first == Some(first),
                act(TimeAct::DayFirst(first)),
            )
        };
        e = e.child(ask(&t!("time.which_day_is", date = date)).child(segment(
            t,
            t!("time.which_day_it_is"),
            vec![part(true), part(false)],
        )));
    }
    if found.asks_zone {
        let input = text_input(&s.time.zone, BODY)
            .key("time-zone")
            .label(t!("time.time_zone_of_this_file"))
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
        e = e.child(ask(t!("time.in_which_time_zone")).child(input));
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
            let (whose, ink) = match &n.whose {
                Whose::Open => (t!("time.choose_who_this_is").into(), t.needs.ink),
                Whose::Out => (t!("time.left_out").into(), t.ink3),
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
                .child(txt(tn!("time.entries", n.entries), num(META), t.ink3))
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
            t!("time.handed_in_and_waits").to_string(),
            Some(button(
                t,
                Kind::Quiet,
                None,
                t!("time.take_back"),
                "",
                act(TimeAct::TakeBack(c.id.clone())),
            )),
        ),
        Some((_, LockState::Settled)) => (t!("time.this_week_is_settled").into(), None),
        Some((c, LockState::Returned)) => {
            let text = match &*c.note {
                "" => t!("time.this_week_came_back").to_string(),
                note => t!("time.this_week_came_back_why", why = note),
            };
            (
                text,
                s.can_hand_in().then(|| hand(t!("time.hand_in_again"))),
            )
        }
        // While the week still goes on nobody has to think of it.
        None if s.can_hand_in() && s.today() >= monday + chrono::Days::new(4) => (
            t!("time.is_everything_in_this_week").into(),
            Some(hand(t!("time.hand_in_week"))),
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
            .label(t!("time.why_this_week_goes_back"))
            .placeholder(t!("time.what_is_missing_or_wrong"), t.ink3)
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
            .child(button(
                t,
                Kind::Quiet,
                None,
                t!("time.cancel"),
                "",
                act(not),
            ))
            .child(button(
                t,
                Kind::Secondary,
                None,
                t!("time.send_back"),
                "",
                act(back),
            ));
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
        .label(t!(
            "time.look_at",
            who = s.time_who(who),
            span = span(days, s.today())
        ))
        .child(badge(s, who))
        .child(cut(s.time_who(who), MEDIUM, t.ink))
        .child(txt(span(days, s.today()), num(BODY), t.ink2))
        .child(txt(hours(sum.total()), num(MEDIUM), t.ink));
    let look = match width >= ROOMY && sum.billable > 0 {
        true => look.child(low(cut(
            t!("time.hours_billable", hours = hours(sum.billable)),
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
    e.child(button(t, Kind::Quiet, None, t!("time.send_back"), "", back))
        .child(button(
            t,
            Kind::Secondary,
            None,
            t!("time.settle"),
            "",
            act(TimeAct::Settle(id.into())),
        ))
}
/// A phrase becomes an entry, and without a time in it a timer.
fn add_line(s: &State, width: f32) -> El {
    let t = &s.t;
    let hint = match width {
        w if w < TIGHT => t!("time.new_time"),
        w if w < ROOMY => t!("time.new_time_short"),
        _ => t!("time.new_time_long"),
    };
    let input = text_input(&s.time.add, BODY)
        .key("time-add")
        .label(t!("time.new_time"))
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
    if s.time.add.text.trim().is_empty() && !s.time_recent().is_empty() {
        let again = act(TimeAct::AgainMenu);
        let again = icon_button(t, &icons::PLAY, t!("time.start_again"), again);
        e = e.child(again.key("time-again"));
    }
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
    let all = c.days().map(|n| {
        let d = week[n];
        let (on_, today) = (n == c.day, c.today == Some(n));
        let ink = match (on_, today) {
            (true, _) | (_, true) => t.ink,
            _ => t.ink3,
        };
        let style = if today { num(META_M) } else { num(META) };
        let short = match c.wide < DAY {
            true => short_weekday(d),
            false => format!("{} {}", short_weekday(d), d.day()),
        };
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
            .label(whole_day(d))
            .child(txt(short, style, ink))
            .on_press(on(act(TimeAct::Day(d))));
        focusable(e, t)
    });
    let mut e = frame()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .child(el().grow(1.0).min_w(0.0))
        .children(all);
    if c.week {
        e = e.child(head(t!("time.total"), TOTAL));
    }
    if c.paid {
        e = e
            .child(head(t!("time.billable"), PAID))
            .child(head(t!("time.amount"), AMOUNT));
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
            .child(txt(t!("time.currencies", count = n), style, t.ink3))
            .help(all.join(", ")),
    }
}
/// How far the week of this person is.
fn state_of(s: &State, who: &str) -> Option<El> {
    let words = match s.week_of(who, s.time_week()[0])?.state {
        LockState::HandedIn => t!("time.handed_in"),
        LockState::Settled => t!("time.settled"),
        LockState::Returned => t!("time.sent_back"),
    };
    Some(low(cut(words, META, s.t.ink3)))
}
/// Hours that came after the days were closed stand beside the sum, never in it.
fn late(t: &Tokens, l: &Line) -> Option<El> {
    let text = t!("time.hours_late", hours = hours(l.late));
    let e = || {
        low(txt(text, num(META), t.needs.ink))
            .key("time-late")
            .help(t!("time.these_hours_came_after"))
    };
    (l.late > 0).then(e)
}
fn waits(s: &State, n: usize) -> El {
    let t = &s.t;
    frame().child(txt(tn!("time.weeks_wait", n), BOLD, t.ink).role("heading"))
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
            // There is no room for both beside a name, and late hours need somebody.
            .children(state_of(s, &l.spot.who).filter(|_| l.late == 0))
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
        let label = t!(
            "time.open_issue_title",
            number = i.number(),
            title = i.title
        );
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
    let name = format!(
        "{}, {}",
        s.time_name(&l.spot),
        worded(&day.format("%A").to_string())
    );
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
        0 => t!("time.cell_no_time", name = name),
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
    let name = if agents {
        t!("time.agents")
    } else {
        t!("time.total")
    };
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
            t!("time.hours_billable", hours = hours(l.billable)),
            num(META),
            t.ink3,
        )));
    }
    words = words.children(late(t, l));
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
        true => t!("time.agents").to_string(),
        false => whole_day(s.time_day()),
    };
    let note = match all.is_empty() {
        true => t!("time.nothing_yet").into(),
        false => {
            let in_sum = all.iter().filter(|w| !w.late);
            hours(in_sum.map(|w| w.minutes(now)).sum())
        }
    };
    let after = all.iter().filter(|w| w.late);
    let after = Line {
        late: after.map(|w| w.minutes(now)).sum(),
        ..Line::default()
    };
    row()
        .px(16.0)
        .pt(if agent { 16.0 } else { 28.0 })
        .pb(4.0)
        .gap(8.0)
        .items_center()
        .child(txt(title, BOLD, t.ink).role("heading"))
        .child(txt(note, num(BODY), t.ink3))
        .children(late(t, &after))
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
        let end = w.end.map_or(t!("time.now").into(), clock);
        let text = t!("time.span", from = clock(w.start), to = end);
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
        what = what.child(cut(t!("time.no_project"), BODY, t.ink3));
    }
    if note {
        what = what.child(cut(&w.note, BODY, t.ink2).grow(1.0).w(0.0));
    }
    e = e.child(what);
    if !tight && w.author != w.who && !w.agent {
        let by = s.time_who(&w.author);
        e = e.child(low(cut(t!("time.by_who", who = by), META, t.ink3)).max_w(140.0));
    }
    if w.billable && !tight {
        let worth = s.amount(w, now).filter(|_| width >= ROOMY);
        let text = worth.map_or(t!("time.billable").into(), |(cents, currency)| {
            money(cents, &currency)
        });
        e = e.child(low(txt(text, num(META), t.ink3)).label(t!("time.billable")));
    }
    if w.late {
        e = e.child(low(txt(t!("time.late"), META, t.needs.ink)).help(t!("time.it_ended_after")));
    }
    if w.locked {
        let (label, help) = match w.settled {
            true => (t!("time.settled"), t!("time.this_day_is_settled")),
            false => (t!("time.handed_in"), t!("time.this_week_is_handed_in")),
        };
        let mark = ic(&icons::LOCK, 12.0, t.ink3).role("image");
        e = e.child(mark.label(label).help(help));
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
    if !tight && !s.time_team() {
        // What runs and what an agent did cannot start again. The room stays, so all hours stand below
        // each other.
        e = e.child(match w.runs() || w.agent {
            true => el().size(28.0, 28.0),
            false => {
                let again = act(TimeAct::Again(w.id.clone()));
                icon_button(t, &icons::PLAY, t!("time.start_again"), again)
                    .key(format!("time-again-{}", w.id))
            }
        });
    }
    e = e.child(match mine {
        true => icon_button(
            t,
            &icons::MORE,
            t!("time.more"),
            act(TimeAct::More(w.id.clone())),
        )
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
        .label(t!("time.change_this_entry"))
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
        None if w.project.is_empty() => t!("time.timer").into(),
        None => s.time_name(&spot),
    };
    let to = issue.map_or(Act::Go(crate::state::Screen::Time), |i| {
        Act::Open(i.id.clone())
    });
    let stop = icon_button(
        t,
        &icons::STOP,
        t!("time.stop_timer"),
        act(TimeAct::Stop(None)),
    )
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
        _ if d.ahead => t!("time.clock_was_ahead").into(),
        true => t!("time.the_computer_slept", spent = spent),
        false => t!("time.running_for", spent = spent),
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
        true => clock(d.end),
        false => format!("{} {}", short_weekday(there.date_naive()), clock(d.end)),
    };
    let does = match d.ahead {
        true => t!("time.say_when_it_started").into(),
        false => t!("time.stop_at", at = at),
    };
    [text, what.unwrap_or_default(), does]
}
pub fn keep() -> &'static str {
    t!("time.keep_running")
}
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
        .child(button(t, Kind::Quiet, None, keep(), "", act(TimeAct::GoOn)))
        .child(button(
            t,
            Kind::Secondary,
            None,
            &stop,
            "",
            act(TimeAct::Stop(Some(d.end))),
        ))
}

/// The timer in the head of an open issue. While it runs it says since when.
pub fn toggle(s: &State, i: &Issue) -> Option<El> {
    let t = &s.t;
    let runs = s.runs_on(&i.id);
    if i.draft || s.off(Part::Time) && !runs {
        return None;
    }
    let press = act(TimeAct::Toggle(Some(i.lasting().into())));
    let Some(w) = s.running().filter(|_| runs) else {
        let e = icon_button(t, &icons::CLOCK, t!("time.start_timer_key"), press);
        return Some(e.key("issue-timer"));
    };
    let spent = hours(w.minutes(s.now()));
    let e = row()
        .h(28.0)
        .px(6.0)
        .gap(6.0)
        .items_center()
        .radius(6.0)
        .hover_fill(t.hover)
        .child(ic(&icons::CLOCK, 14.0, t.working.glyph))
        .child(txt(&spent, num(MEDIUM), t.ink))
        .role("button")
        .label(format!("{}, {spent}", t!("time.stop_timer")))
        .on_press(on(press));
    Some(focusable(tip(e, t!("time.stop_timer_key")), t).key("issue-timer"))
}

/// Spent time on an issue. A press starts and stops the timer.
pub fn chip(s: &State, i: &Issue) -> Option<El> {
    let t = &s.t;
    let (people, agents) = s.spent_on_issue(&i.id);
    let runs = s.runs_on(&i.id);
    // Without any time on it the clock in the head of the issue is enough.
    if s.off(Part::Time) || people + agents == 0 {
        return None;
    }
    let text = match (people, runs) {
        (0, false) => t!("time.start_timer").into(),
        (m, _) => hours(m),
    };
    let ink = if runs { t.working.glyph } else { t.ink3 };
    let whose = if s.db.is_admin() {
        t!("time.time")
    } else {
        t!("time.your_time")
    };
    let does = if runs {
        t!("time.stop_timer_key")
    } else {
        t!("time.start_timer_key")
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
        return Some(e);
    }
    let words = txt(
        t!("time.agents_hours", hours = hours(agents)),
        num(META),
        t.ink3,
    );
    Some(row().gap(6.0).items_center().child(e).child(words))
}
/// The hours of a project in one line, for admins with what they are worth.
pub fn facts(s: &State, p: &Project) -> Option<El> {
    let t = &s.t;
    let (people, agents) = s.spent_on_project(&p.id);
    let (after, agents_after) = s.late_on_project(&p.id);
    let budget = s.db.worth(&p.id).budget.map(i64::from).filter(|b| *b > 0);
    let none = people + agents + after + agents_after == 0 && budget.is_none();
    if none || s.off(Part::Time) {
        return None;
    }
    let near = budget.is_some_and(|b| people * 100 >= b * 80);
    let ink = if near { t.needs.ink } else { t.ink };
    let mut text = hours(people);
    if let Some(b) = budget {
        text = t!(
            "time.of_budget",
            hours = text,
            budget = hours(b).trim_end_matches(":00"),
            percent = people * 100 / b
        );
    } else if !s.db.is_admin() {
        text = t!("time.hours_by_you", hours = text);
    }
    let mut e = row()
        .flex_wrap()
        .key("project-time")
        .flex_wrap()
        .shrink()
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .child(ic(
            &icons::CLOCK,
            14.0,
            if near { t.needs.glyph } else { t.ink2 },
        ))
        .child(txt(text, num(BODY), ink));
    let beside = |late| Line {
        late,
        ..Line::default()
    };
    e = e.children(late(t, &beside(after)));
    if agents + agents_after > 0 {
        e = e.child(txt(
            t!("time.agents_hours", hours = hours(agents)),
            num(BODY),
            t.ink3,
        ));
        e = e.children(late(t, &beside(agents_after)));
    }
    Some(e)
}
/// Whether the hours of this project are paid for, at which rate and up to how many.
pub fn terms(s: &State, p: &Project) -> Option<El> {
    if !s.db.is_admin() || s.off(Part::Time) {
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
        .child(txt(t!("time.billable"), META_M, ink))
        .role("switch")
        .label(t!("time.billable"))
        .checked(w.billable)
        .on_press(on(act(TimeAct::Paid(p.id.clone(), !w.billable))));
    let mut e = row()
        .flex_wrap()
        .mt(4.0)
        .gap(8.0)
        .items_center()
        .child(focusable(switch, t));
    if w.billable || w.budget.is_some() {
        e = e
            .child(term(s, p, true, &t!("time.an_hour", currency = w.currency)))
            .child(term(s, p, false, t!("time.hours_budget")));
    }
    Some(e)
}
fn term(s: &State, p: &Project, rate: bool, unit: &str) -> El {
    let t = &s.t;
    let (edit, key, name) = match rate {
        true => (&s.time.rate, "project-rate", t!("time.hourly_rate")),
        false => (&s.time.budget, "project-budget", t!("time.budget_in_hours")),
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
