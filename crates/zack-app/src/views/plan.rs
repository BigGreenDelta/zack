//! What can be changed about a project where it stands, its milestones and cycles, and the small
//! forms for them.
use super::overlays::close;
use super::widgets::*;
use crate::actions::{self, On};
use crate::icons;
use crate::model::*;
use crate::state::plan::{Do, End, Part, Said, Sheet, Typing, brief};
use crate::state::{Act, State};
use rune::{Align, El, Side as Edge, TextEdit, TextStyle, col, el, row, text_input};

/// Text that can be pressed to change it. Its fill reaches 6 past the words on both sides.
fn press(s: &State, e: El, key: &str, name: String, act: Do) -> El {
    let e = e.px(6.0).mx(-6.0).radius(6.0).hover_fill(s.t.hover);
    focusable(
        e.key(key.to_string())
            .role("button")
            .label(name)
            .on_press(on(act.into())),
        &s.t,
    )
}

// ── The head of a project page ─────────────────────────────────────────────

fn typed(s: &State, key: &str, name: &str, hint: &str, style: TextStyle, ink: rune::Color) -> El {
    text_input(&s.plan.words, style)
        .key(key.to_string())
        .label(name.to_string())
        .placeholder(hint.to_string(), s.t.ink3)
        .color(ink)
        .wrap()
        .on_edit(|s: &mut State| &mut s.plan.words)
        .on_submit(|s: &mut State, tx| {
            tx.instant();
            s.commit_inspector();
            tx.blur();
        })
}
/// Name and goal. Each is a field from the moment somebody presses it.
pub fn title(s: &State, p: &Project) -> El {
    let t = &s.t;
    let typing = s.plan.typing.as_ref();
    let now = |x| typing.is_some_and(|(id, what)| *id == p.id && *what == x);
    let name = if now(Typing::Name) {
        typed(s, "plan-name", "Name", "Name", TITLE, t.ink)
    } else {
        let e = para(&p.name, TITLE, t.ink).shrink().min_w(0.0);
        let e = row().child(e.role("heading"));
        let label = format!("Name: {}", p.name);
        press(s, e, "plan-name-text", label, Do::Name(p.id.clone()))
    };
    const HINT: &str = "What is true when it is done?";
    let goal = if now(Typing::Goal) {
        typed(s, "plan-goal", "Goal", HINT, CONTEXT, t.ink2)
    } else {
        let (text, ink, label) = match p.goal.as_str() {
            "" => ("Add a goal", t.ink3, "Add a goal".to_string()),
            g => (g, t.ink2, format!("Goal: {g}")),
        };
        let e = row().child(para(text, CONTEXT, ink).shrink().min_w(0.0));
        press(s, e, "plan-goal-text", label, Do::Goal(p.id.clone())).self_start()
    };
    let color = row()
        .size(28.0, 28.0)
        .items_center()
        .justify_center()
        .radius(6.0)
        .hover_fill(t.hover)
        .child(bead(t, p.bead))
        .key("plan-color")
        .role("button")
        .label(format!("Color: {:?}", p.bead))
        .on_press(on(Do::ColorMenu(p.id.clone()).into()));
    let color = tip(focusable(color, t), "Color");
    let line = row()
        .gap(8.0)
        .ml(-8.0)
        .items_start()
        .child(color)
        .child(col().shrink().min_w(0.0).grow(1.0).child(row().child(name)));
    col().child(line).child(goal.mt(4.0))
}
/// Kind, lead, start and target.
pub fn facts(s: &State, p: &Project) -> [El; 3] {
    let t = &s.t;
    let fact = |e: El, key: &str, name: String, act: Do| {
        press(s, e.h(28.0).items_center(), key, name, act)
    };
    let kind = tier(&p.tier);
    let kind = fact(
        row().child(txt(kind, BODY, t.ink)),
        "plan-kind",
        format!("Kind: {kind}"),
        Do::KindMenu(p.id.clone()),
    );
    let (who, ink) = match p.lead.as_str() {
        "" => ("No lead", t.ink3),
        id => (s.db.name(id), t.ink),
    };
    let lead = row()
        .gap(8.0)
        .max_w(240.0)
        .child(badge(s, &p.lead))
        .child(cut(who, BODY, ink));
    let lead = fact(
        lead,
        "plan-lead",
        format!("Lead: {who}"),
        Do::LeadMenu(p.id.clone()),
    );
    let (start, target) = s.ends(p);
    let end = |d: Option<chrono::NaiveDate>, none: &str, key: &str, name: &str, end| {
        let (l, c) = match d {
            Some(d) => (s.say_day(d), t.ink2),
            None => (none.to_string(), t.ink3),
        };
        let e = row().child(txt(&l, num(BODY), c));
        fact(e, key, format!("{name}: {l}"), Do::Day(p.id.clone(), end))
    };
    let days = row()
        .gap(8.0)
        .items_center()
        .child(ic(&icons::CALENDAR, 14.0, t.ink2))
        .child(end(start, "No start", "plan-start", "Start", End::Start))
        .child(txt("to", BODY, t.ink3).mx(4.0))
        .child(end(
            target,
            "No target",
            "plan-target",
            "Target",
            End::Target,
        ));
    [kind, lead, days]
}

/// What opens the form for a new one, at the end of its list.
fn add(s: &State, key: &str, label: &str, act: Do) -> El {
    let t = &s.t;
    let plus = ic(&icons::PLUS, 12.0, t.ink3).group_color(t.ink);
    let e = row()
        .h(32.0)
        .gap(8.0)
        .items_center()
        .hover_group()
        .child(row().w(12.0).justify_center().child(plus))
        .child(txt(label, BODY, t.ink3).group_color(t.ink));
    press(s, e, key, label.to_string(), act).self_start()
}
/// The milestones of a project, each a row that opens what can be done with it.
pub fn milestones(s: &State, p: &Project) -> El {
    let t = &s.t;
    let today = s.db.timeline.today;
    let mut e = col().mt(24.0);
    if p.milestones().next().is_some() {
        e = e.child(txt("Milestones", BOLD, t.ink).mb(8.0).role("heading"));
    }
    for m in p.milestones() {
        let dated = !m.date.is_empty();
        let past = dated && m.day < today;
        let late = past && p.health == Health::Off;
        let date = match (dated, today - m.day) {
            (false, _) => "No day".to_string(),
            (_, 1) if late => format!("{}, 1 day late", m.date),
            (_, n) if late => format!("{}, {n} days late", m.date),
            _ => s.say_day(s.db.timeline.date(m.day)),
        };
        let ink = if past && !late { t.ink3 } else { t.ink };
        let line = row()
            .h(32.0)
            .gap(8.0)
            .items_center()
            .child(diamond(t, past && !late, 12.0))
            .child(cut(&m.name, BODY, ink))
            .child(gap())
            .child(txt(
                &date,
                num(BODY),
                if late { t.needs.ink } else { t.ink3 },
            ));
        let line = press(
            s,
            line,
            &format!("milestone-{}", m.id),
            format!("{}, {date}", m.name),
            Do::MilestoneMenu(m.id.clone()),
        );
        e = e.child(actions::menu(line, On::Milestone(m.id.clone())));
    }
    let new = Do::NewMilestone(p.id.clone());
    e.child(add(s, "new-milestone", "New milestone", new))
}
/// The cycles that belong to one project. Those of the workspace stand once, with all projects.
pub fn own_cycles(s: &State, p: &Project) -> El {
    let today = s.db.timeline.today;
    let mine = s.db.cycles.iter().filter(|c| c.project == p.id);
    let mut open: Vec<&Cycle> = mine.filter(|c| c.to >= today).collect();
    open.sort_by_key(|c| c.from);
    let over: Vec<&Cycle> = s.db.earlier();
    let over: Vec<&Cycle> = over.into_iter().filter(|c| c.project == p.id).collect();
    let mut e = col().mt(16.0);
    if !open.is_empty() || !over.is_empty() {
        let head = txt("Cycles", BOLD, s.t.ink).mb(8.0).role("heading");
        let rows = open.into_iter().map(|c| cycle_row(s, c, false, 6.0));
        let rows = rows.chain(earlier(s, over, false, 6.0));
        e = e.child(head).child(col().mx(-6.0).children(rows));
    }
    e.child(add(s, "own-cycle", "New cycle", Do::NewCycle(p.id.clone())))
}

// ── Cycles ─────────────────────────────────────────────────────────────────

fn done_of((done, all): (usize, usize)) -> String {
    match all {
        0 => "No issues".into(),
        n => format!("{done} of {n} done"),
    }
}
/// "1 day left", "7 days left", "last day".
pub fn days_left(n: i32) -> String {
    match n {
        ..=0 => "last day".into(),
        1 => "1 day left".into(),
        n => format!("{n} days left"),
    }
}
/// What opens the actions of a cycle, on its row or its title.
pub fn cycle_press(s: &State, c: &Cycle, e: El) -> El {
    let count = done_of(s.db.cycle_progress(&c.id));
    let e = focusable(
        e.key(format!("cycle-{}", c.id))
            .role("button")
            .label(format!("{}, {}, {count}", c.name, c.dates))
            .hover_fill(s.t.hover)
            .on_press(on(Do::CycleMenu(c.id.clone()).into())),
        &s.t,
    );
    actions::menu(e, On::Cycle(c.id.clone()))
}
fn cycle_row(s: &State, c: &Cycle, project: bool, pad: f32) -> El {
    let t = &s.t;
    let today = s.db.timeline.today;
    let mut e = row()
        .h(36.0)
        .px(pad)
        .gap(10.0)
        .items_center()
        .radius(6.0)
        .child(cut(&c.name, MEDIUM, t.ink));
    if let Some(p) = s.db.project(&c.project).filter(|_| project) {
        e = e
            .child(bead(t, p.bead))
            .child(cut(&p.name, BODY, t.ink3).ml(-2.0));
    }
    let when = match (c.from - today, c.to - today) {
        (_, left) if left < 0 => String::new(),
        (from, left) if from <= 0 => days_left(left),
        (1, _) => "starts tomorrow".into(),
        (n, _) => format!("starts in {n} days"),
    };
    let count = done_of(s.db.cycle_progress(&c.id));
    let e = e
        .child(cut(&c.dates, num(BODY), t.ink3))
        .child(gap())
        .child(cut(when, num(BODY), t.ink3))
        .child(
            row()
                .w(104.0)
                .justify_end()
                .child(txt(count, num(BODY), t.ink3)),
        );
    cycle_press(s, c, e)
}
/// The cycles that are over, newest first, folded to one line.
fn earlier(s: &State, over: Vec<&Cycle>, project: bool, pad: f32) -> Option<El> {
    let t = &s.t;
    if over.is_empty() {
        return None;
    }
    let open = s.plan.earlier;
    let head = row()
        .h(32.0)
        .px(pad)
        .gap(8.0)
        .items_center()
        .radius(6.0)
        .hover_fill(t.hover)
        .child(txt("Earlier", MEDIUM, t.ink2))
        .child(txt(over.len().to_string(), num(BODY), t.ink3))
        .child(gap())
        .child(ic(
            if open { &icons::DOWN } else { &icons::CHEV },
            12.0,
            t.ink3,
        ));
    let head = focusable(
        head.key("cycles-earlier")
            .role("button")
            .label(format!("Earlier, {}", over.len()))
            .expanded(open)
            .on_press(on(Do::Earlier.into())),
        t,
    );
    let rows = over.into_iter().filter(|_| open);
    let rows = rows.map(|c| cycle_row(s, c, project, pad));
    Some(col().mt(4.0).child(head).children(rows))
}
/// Under the running cycle: the others that run, what comes, and what is over.
pub fn other_cycles(s: &State) -> El {
    let t = &s.t;
    let today = s.db.timeline.today;
    let shown = s.db.cycle.as_ref().map(|c| c.id.as_str());
    let all = s.db.cycles.iter().filter(|c| Some(c.id.as_str()) != shown);
    let mut open: Vec<&Cycle> = all.filter(|c| c.to >= today).collect();
    open.sort_by_key(|c| (c.from, c.to));
    let (now, ahead): (Vec<&Cycle>, Vec<&Cycle>) = open.into_iter().partition(|c| c.from <= today);
    let part = |name: &str, l: Vec<&Cycle>| {
        (!l.is_empty()).then(|| {
            let name = txt(name, MEDIUM, t.ink2).role("heading");
            col()
                .mt(4.0)
                .child(row().h(32.0).px(8.0).items_center().child(name))
                .children(l.into_iter().map(|c| cycle_row(s, c, true, 8.0)))
        })
    };
    col()
        .px(8.0)
        .mt(8.0)
        .children(part("Also running", now))
        .children(part("Ahead", ahead))
        .children(earlier(s, s.db.earlier(), true, 8.0))
}

// ── Forms ──────────────────────────────────────────────────────────────────

fn input(
    s: &State,
    key: &str,
    name: &str,
    hint: &str,
    edit: &TextEdit,
    of: for<'a> fn(&'a mut State) -> &'a mut TextEdit,
) -> El {
    let e = text_input(edit, BODY)
        .key(key.to_string())
        .label(name.to_string())
        .placeholder(hint.to_string(), s.t.ink3)
        .color(s.t.ink)
        .on_edit(of)
        .on_submit(on(Do::Save.into()));
    field(&s.t, e, edit.focused)
}
/// The small form on the thing it changes: a title, a field, and what Enter will do.
pub fn sheet(s: &State, size: (f32, f32), x: &Sheet) -> El {
    let t = &s.t;
    let project = |id: &str| s.db.project(id).map(|p| p.name.clone()).unwrap_or_default();
    let (title, hint) = match x {
        Sheet::Day { end, .. } => match end {
            End::Start => ("Start", "friday"),
            End::Target => ("Target", "jan 30"),
        },
        Sheet::NewMilestone { .. } => ("New milestone", "Beta friday"),
        Sheet::Milestone { part, .. } => match part {
            Part::Name => ("Rename milestone", "Name"),
            Part::Day => ("Day of the milestone", "friday"),
        },
        Sheet::NewCycle { .. } => ("New cycle", "Name"),
        Sheet::Cycle { part, .. } => match part {
            Part::Name => ("Rename cycle", "Name"),
            Part::Day => ("Days of the cycle", "jan 4 to jan 17"),
        },
        Sheet::Sides { .. } => ("Change kind", ""),
    };
    let long = |d: chrono::NaiveDate| format!("{}, {}", d.format("%a"), s.say_day(d));
    let sides = matches!(x, Sheet::Sides { .. });
    let said = s.said(x);
    let (line, ok) = match (&said, x) {
        (_, Sheet::Sides { project, .. }) => (sided(s, project), true),
        (Said::No(why), _) => (why.clone(), false),
        (Said::Day(d), _) => (long(*d), true),
        (Said::Named(name, Some(d)), _) => (format!("{}, {}", brief(name), long(*d)), true),
        (Said::Named(..), Sheet::NewMilestone { .. }) => ("No day yet".into(), true),
        (Said::Named(..) | Said::Nothing, _) => (String::new(), true),
        (Said::Span(_, a, b), _) => {
            let n = (*b - *a).num_days() + 1;
            (format!("{} to {}, {n} days", long(*a), long(*b)), true)
        }
    };
    let wide = 320.0_f32.min(size.0 - 16.0);
    let mut e = col().key("plan-sheet").w(wide).padding(12.0).gap(8.0);
    e = e.child(txt(title, META_M, t.ink2).role("heading"));
    if !sides {
        e = e.child(input(s, "plan-input", title, hint, &s.plan.text, |s| {
            &mut s.plan.text
        }));
    }
    if let Sheet::NewCycle { project: id, own } = x {
        let (name, hint) = ("First and last day", "jan 4 to jan 17");
        e = e.child(input(s, "plan-days", name, hint, &s.plan.days, |s| {
            &mut s.plan.days
        }));
        if !id.is_empty() {
            let part = |l: String, v: bool| (None, l, *own == v, Do::Own(v).into());
            let mut name: String = project(id).chars().take(16).collect();
            if name.len() < project(id).len() {
                name = format!("{}…", name.trim_end());
            }
            let parts = vec![part(name, true), part("Whole workspace".into(), false)];
            e = e.child(row().child(segment(t, "Belongs to", parts)));
        }
    }
    let renames = matches!(
        x,
        Sheet::Milestone {
            part: Part::Name,
            ..
        } | Sheet::Cycle {
            part: Part::Name,
            ..
        }
    );
    if !line.is_empty() {
        let (style, ink) = match (sides, ok) {
            (true, _) => (BODY, t.ink),
            (_, true) => (META, t.ink3),
            _ => (META, t.needs.ink),
        };
        e = e.child(para(line, num(style), ink).key("plan-said"));
    } else if !renames {
        // The answer comes here with the first letter, and nothing jumps.
        e = e.child(el().h(META.line_height));
    }
    let set = match x {
        Sheet::Day { project, end } => s.db.project(project).is_some_and(|p| {
            let (a, b) = s.ends(p);
            if *end == End::Start { a } else { b }.is_some()
        }),
        Sheet::Milestone {
            id,
            part: Part::Day,
        } => s.milestone(id).is_some_and(|(_, m)| !m.date.is_empty()),
        _ => false,
    };
    let none = set.then(|| {
        let e = button(t, Kind::Quiet, None, "No day", "", Do::NoDay.into());
        e.key("plan-none")
    });
    let cancel = sides.then(|| {
        let e = button(t, Kind::Quiet, None, "Cancel", "", Act::CloseOverlay);
        e.key("plan-cancel")
    });
    let word = match x {
        Sheet::NewMilestone { .. } | Sheet::NewCycle { .. } => "Add",
        Sheet::Sides { .. } => "Clear and change",
        _ => "Save",
    };
    let mut save = button(t, Kind::Primary, None, word, "ret", Do::Save.into()).key("plan-save");
    if !ok {
        save = save.opacity(0.4).disabled(true);
    }
    let foot = row().gap(4.0).items_center();
    let foot = foot.children(none).child(gap()).children(cancel);
    let e = motion::pop(
        s.pointer,
        e.child(foot.child(save)),
        motion::Corner::TopLeft,
    );
    overlay(t, col().child(e))
        .raise()
        .role("dialog")
        .label(title)
        .modal_tx(true, close)
        .anchored(x.anchor(), Edge::Bottom, Align::Start, 4.0)
}
fn sided(s: &State, project: &str) -> String {
    match s.sided(project).len() {
        1 => "1 issue is marked Sales or Product. Clear it?".into(),
        n => format!("{n} issues are marked Sales or Product. Clear them?"),
    }
}
