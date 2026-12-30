//! Properties in the inspector, and the window that changes them.
use super::inspector::{line, prop_chip, section};
use super::overlays::close;
use super::widgets::*;
use crate::icons;
use crate::model::*;
use crate::state::crm::CrmAct;
use crate::state::props::{Choice, Do, Has, Kind, Link, Mark, Sheet};
use crate::state::{Act, Overlay, Prop, State};
use crate::theme::Tokens;
use rune::{Align, El, Icon, ScrollSpec, Side as Edge, col, el, row, text_input};
use zack_i18n::worded;

fn open(kind: Kind, i: &Issue) -> Act {
    Act::Props(Do::Open(kind, vec![i.id.clone()]))
}

// ── In the inspector ───────────────────────────────────────────────────────

/// The row of chips under the title: only what is set, then a `+` with every property there is.
pub fn chips(s: &State, i: &Issue) -> El {
    let t = &s.t;
    let small = |g: &'static Icon| ic(g, 14.0, t.ink3);
    let menu = |p: Prop, g: El, l: &str| {
        let act = Act::PropMenu(p, vec![i.id.clone()]);
        prop_chip(s, format!("prop-{p:?}"), format!("{p:?}: {l}"), g, l, act)
    };
    let sheet = |key: &str, name: &str, g: El, l: &str, kind| {
        let name = format!("{name}: {l}");
        prop_chip(s, key.into(), name, g, l, open(kind, i))
    };
    let st = if i.canceled() {
        t!("state.canceled")
    } else {
        i.st.name()
    };
    let mut e = row()
        .flex_wrap()
        .gap(6.0)
        .child(menu(Prop::Status, issue_ring(t, i), st));
    if i.prio > 0 {
        let name = &worded(PRIORITY[usize::from(i.prio.min(4))]);
        e = e.child(menu(Prop::Priority, prio(t, i.prio), name));
    }
    if !i.who.is_empty() {
        e = e.child(menu(Prop::Who, badge(s, &i.who), s.db.name(&i.who)));
    }
    if let Some(p) = s.db.project(&i.project) {
        e = e.child(menu(Prop::Project, bead(t, p.bead), &p.name));
    }
    if let Some(r) = s.customer_of(i) {
        let l = s.db.record_name(&r).unwrap_or_default();
        let name = format!("{}: {l}", t!("customer.customer"));
        let act = Act::Crm(CrmAct::Open(r.clone()));
        let g = small(&icons::USERS);
        e = e.child(prop_chip(s, "prop-Customer".into(), name, g, l, act));
    }
    if let Some(d) = &i.planned {
        let text = t!("linear-edit.starts_3", a = worded(&d.label));
        let g = small(&icons::CLOCK);
        e = e.child(sheet(
            "prop-Planned",
            t!("overlays.start_date"),
            g,
            &text,
            Kind::Planned,
        ));
    }
    if let Some(d) = &i.due {
        let late = d.day < s.db.timeline.today && i.st != St::Done;
        let ink = if late { t.needs.ink } else { t.ink3 };
        let g = ic(&icons::CALENDAR, 14.0, ink);
        e = e.child(menu(Prop::Due, g, &worded(&d.label)));
    }
    if !i.labels.is_empty() {
        let names = i.labels.join(", ");
        let g = small(&icons::TAG);
        e = e.child(sheet(
            "prop-Labels",
            t!("linear-edit.labels"),
            g,
            &names,
            Kind::Labels,
        ));
    }
    let project = s.db.project(&i.project);
    let milestone = project.and_then(|p| p.milestones().find(|m| m.id == i.milestone));
    if let Some(m) = milestone {
        let g = small(&icons::MILESTONE);
        e = e.child(sheet(
            "prop-Milestone",
            t!("linear-edit.milestone"),
            g,
            &m.name,
            Kind::Milestone,
        ));
    }
    if let Some(c) = s.db.cycles.iter().find(|c| c.id == i.cycle) {
        let g = small(&icons::CYCLE);
        e = e.child(sheet(
            "prop-Cycle",
            t!("linear-edit.cycle"),
            g,
            &c.name,
            Kind::Cycle,
        ));
    }
    if !i.draft {
        e = e.children(super::time::chip(s, i));
        let plus = el()
            .size(26.0, 26.0)
            .radius(6.0)
            .items_center()
            .justify_center()
            .hover_fill(t.hover)
            .held(t.pressed)
            .child(ic(&icons::PLUS, 14.0, t.ink3))
            .key("prop-more")
            .role("button")
            .label(t!("linear-edit.all_properties"));
        let plus = tip(plus, t!("linear-edit.all_properties")).on_press(on(open(Kind::All, i)));
        e = e.child(focusable(plus, t));
    }
    let e = e.key("props");
    col().mt(14.0).gap(8.0).child(e).children(runs_out(s, i))
}

/// Backlog nobody confirms goes away. Said shortly before, not all the time.
fn runs_out(s: &State, i: &Issue) -> Option<El> {
    let t = &s.t;
    let text = match s.runs_out(i)? {
        0 => t!("linear-edit.canceled_today").to_string(),
        1 => t!("linear-edit.canceled_tomorrow").into(),
        n => t!("linear-edit.canceled_in_days", n = n),
    };
    let e = row()
        .key("runs-out")
        .gap(8.0)
        .items_center()
        .child(ic(&icons::CLOCK, 14.0, t.ink3))
        .child(txt(text, num(BODY), t.ink2));
    Some(if s.keeps_alive(i) {
        let act = Act::Props(Do::Keep(vec![i.id.clone()]));
        e.child(ghost(t, t!("linear-edit.keep_7_days"), t.ink, act).key("keep-issue"))
    } else {
        e
    })
}

/// The issues inside this one, and a line to add another.
pub fn children(s: &State, i: &Issue) -> Option<El> {
    let t = &s.t;
    let adding = s.props.adding.as_ref() == Some(&i.id);
    let begun = s.begun(&i.id).filter(|_| !i.draft);
    if i.subs.is_empty() && !adding && begun.is_none() {
        return None;
    }
    let mut subs: Vec<&Issue> = i.subs.iter().filter_map(|x| s.db.issue(x)).collect();
    // As they were written down. One without a number is the newest.
    subs.sort_by_key(|x| x.id.trim_start_matches("Z-").parse().unwrap_or(u32::MAX));
    let done = subs.iter().filter(|x| x.st == St::Done).count();
    let note = match subs.len() {
        0 => String::new(),
        n => t!("linear-edit.of", done = done, n = n),
    };
    // With a key each, the field below keeps the focus when a line comes in above it.
    let rows = subs.iter().map(|x| {
        line(s, &x.id)
            .key(format!("sub-{}", x.id))
            .child(issue_ring(t, x))
            .child(number(t, x, BODY, t.ink3))
            .child(cut(&x.title, BODY, t.ink))
            .child(gap())
            .children((!x.who.is_empty()).then(|| badge(s, &x.who)))
    });
    let e = section(s, t!("inspector.sub_issues"), &note)
        .key("children")
        .children(rows);
    if i.draft {
        return Some(e);
    }
    let id = i.id.clone();
    Some(e.child(if adding {
        let left = id.clone();
        let input = text_input(&s.props.sub, BODY)
            .key("sub-title")
            .label(t!("linear-edit.new_sub_issue"))
            .placeholder(t!("linear-edit.title_enter_adds_it"), t.ink3)
            .color(t.ink)
            .on_edit(|s: &mut State| &mut s.props.sub)
            .on_input_change(|s: &mut State, _| s.keep_begun())
            .on_submit(on(Act::Props(Do::AddSub(id))))
            .on_focus_change(move |s: &mut State, on, _| {
                let mine = s.props.adding.as_ref() == Some(&left);
                // Left empty, it steps back to the quiet line. Typed text stays.
                if !on && mine && s.props.sub.text.trim().is_empty() {
                    s.props.adding = None;
                }
            });
        field(t, input, s.props.sub.focused)
            .key("sub-field")
            .mt(4.0)
    } else {
        let e = row()
            .key("sub-add")
            .h(32.0)
            .mx(-8.0)
            .px(8.0)
            .gap(8.0)
            .items_center()
            .radius(6.0)
            .hover_fill(t.hover)
            .held(t.pressed)
            .child(ic(&icons::PLUS, 14.0, t.ink3))
            .role("button");
        // A title somebody began here waits where it was typed.
        let e = match begun {
            Some(title) => e
                .label(t!("linear-edit.go_on_with_not_added_yet", title = title))
                .child(cut(title, BODY, t.ink2))
                .child(gap())
                .child(txt(t!("linear-edit.not_added_yet"), META, t.ink3)),
            None => e.label(t!("linear-edit.add_sub_issue")).child(txt(
                t!("linear-edit.add_sub_issue"),
                BODY,
                t.ink3,
            )),
        };
        focusable(e.on_press(on(Act::Props(Do::Adding(id)))), t)
    }))
}

/// What it is to other issues. Each line opens the other one, and its cross takes the relation away.
pub fn relations(s: &State, i: &Issue) -> Option<El> {
    let t = &s.t;
    let me = || vec![i.id.clone()];
    let link = |link, from: Vec<String>, to: Vec<String>| {
        let remove = true;
        Do::Relate {
            link,
            from,
            to,
            remove,
        }
    };
    let all_of = |ids: &[String]| -> Vec<&Issue> {
        let found = ids.iter().filter_map(|x| s.db.issue(x));
        found.collect()
    };
    // What it says, then who.
    let mut all: Vec<(&'static Icon, &str, &Issue, Do)> = vec![];
    if let Some(x) = s.db.issue(&i.parent) {
        let act = Do::Parent(me(), String::new());
        all.push((&icons::SUB, t!("linear-edit.part_of"), x, act));
    }
    for x in s.db.blockers(&i.id) {
        let act = link(Link::Blocks, vec![x.id.clone()], me());
        all.push((&icons::BLOCK, t!("inspector.blocked_by"), x, act));
    }
    for x in all_of(&i.blocks) {
        let act = link(Link::Blocks, me(), vec![x.id.clone()]);
        all.push((&icons::RIGHT, t!("inspector.blocks"), x, act));
    }
    for x in all_of(&i.relates) {
        let act = link(Link::Relates, me(), vec![x.id.clone()]);
        all.push((&icons::LINK, t!("linear-edit.relates_to_2"), x, act));
    }
    if let Some(x) = s.db.issue(&i.duplicate) {
        let act = link(Link::Duplicate, me(), vec![x.id.clone()]);
        all.push((&icons::COPY, t!("linear-edit.duplicate_of_2"), x, act));
    }
    for x in s.db.issues.iter().filter(|x| x.duplicate == i.id) {
        let act = link(Link::Duplicate, vec![x.id.clone()], me());
        all.push((&icons::COPY, t!("wiki.duplicate"), x, act));
    }
    if all.is_empty() {
        return None;
    }
    let rows = all.into_iter().map(|(g, word, x, act)| {
        let name = t!("linear-edit.remove", word = word, a = x.called());
        let e = line(s, &x.id)
            .pr(2.0)
            .hover_group()
            .child(
                row()
                    .w(112.0)
                    .gap(6.0)
                    .items_center()
                    .child(ic(g, 14.0, t.ink3))
                    .child(cut(word, BODY, t.ink3)),
            )
            .child(issue_ring(t, x))
            .child(number(t, x, BODY, t.ink3))
            .child(cut(&x.title, BODY, t.ink).grow(1.0));
        if i.draft {
            return e;
        }
        // Quiet until somebody is at the line, by pointer or by key.
        let away = icon_button(t, &icons::X, &name, Act::Props(act));
        e.child(away.group_opacity(0.0, 1.0))
    });
    Some(
        section(s, t!("inspector.relations"), "")
            .key("relations")
            .children(rows),
    )
}

// ── The window ─────────────────────────────────────────────────────────────

/// The rows without scrolling, under a field.
const ROWS: f32 = 332.0;
/// And without one: enough for every property.
const ALL: f32 = 580.0;

/// A list to choose from under the thing it changes, with a field when typing helps.
pub fn sheet(s: &State, size: (f32, f32), x: &Sheet) -> El {
    let t = &s.t;
    let list = s.sheet_rows(x);
    let chosen = s.sheet_pick(x, &list);
    // The selection and the open issue can be two different ones, so it says which it is for.
    let whom = match x.kind {
        // A label is the same for all issues.
        Kind::Rename(_) => None,
        _ => Some(cut(s.what(&x.ids), num(META), t.ink3).max_w(150.0)),
    };
    let typing = x.field();
    // A window with a field keeps its width while the rows change with every letter.
    let wide: f32 = match x.kind {
        Kind::Parent | Kind::BlockedBy | Kind::Blocks | Kind::Relates | Kind::Duplicate => 380.0,
        Kind::All | Kind::Customer => 320.0,
        _ => 280.0,
    };
    let mut e = col().key("props-sheet").w(wide.min(size.0 - 16.0));
    if let Some(key) = typing {
        let input = text_input(&s.props.find, BODY)
            .key(key)
            .label(x.title())
            .placeholder(x.hint(), t.ink3)
            .color(t.ink)
            .autofocus()
            .on_edit(|s: &mut State| &mut s.props.find)
            .on_input_change(|s: &mut State, _| {
                // The best hit is the one Enter takes.
                if let Some(Overlay::Props(x)) = &mut s.ov {
                    x.sel = None;
                }
            });
        e = e.child(
            row()
                .h(40.0)
                .px(12.0)
                .gap(8.0)
                .items_center()
                .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
                .child(input.grow(1.0).min_w(0.0))
                .children(whom),
        );
    } else {
        e = e.child(
            row()
                .px(12.0)
                .pt(10.0)
                .pb(2.0)
                .gap(8.0)
                .child(cut(x.title(), META, t.ink3).grow(1.0))
                .children(whom),
        );
    }
    let rows = if list.is_empty() {
        vec![para(nothing(s, x), BODY, t.ink3).px(8.0).py(6.0)]
    } else {
        let rows = list.iter().enumerate().flat_map(|(n, c)| {
            let sel = chosen.as_ref() == Some(&c.id);
            let line = c.line.then(|| hair(t.line).my(4.0));
            let digit = (typing.is_none() && n < 9).then_some(n + 1);
            line.into_iter().chain([choice(s, x, c, sel, digit)])
        });
        rows.collect()
    };
    let high = if typing.is_some() { ROWS } else { ALL };
    // The head, the field and the foot need their room as well.
    let high = high.min((size.1 - 250.0).max(160.0));
    // While somebody types it keeps the height it opened with, or it would jump at the lower edge.
    let low = match typing {
        Some(_) if !s.props.find.text.is_empty() => s.rows_for(x, "").len() as f32 * 32.0 + 8.0,
        _ => 0.0,
    };
    let e = e.child(
        col()
            .key("choices")
            .padding(4.0)
            .max_h(high)
            .min_h(low.min(high))
            .scroll(ScrollSpec::default())
            .children(rows),
    );
    let e = motion::pop(s.pointer, e, motion::Corner::TopLeft);
    let beside = match x.anchor.as_str() {
        "capsule" => 8.0,
        _ => 4.0,
    };
    overlay(t, col().child(e))
        .raise()
        .role("menu")
        .label(format!("{}, {}", x.title(), s.what(&x.ids)))
        .modal_tx(true, close)
        .anchored(below(&x.anchor), Edge::Bottom, Align::Start, beside)
}

/// Says what to do when there is nothing to choose.
fn nothing(s: &State, x: &Sheet) -> &'static str {
    let typed = !s.props.find.text.trim().is_empty();
    match x.kind {
        Kind::Planned => t!("linear-edit.no_day_in_that_try_friday"),
        Kind::Labels => t!("linear-edit.no_labels_yet_type_a_name"),
        Kind::Customer => t!("customer.none_yet"),
        Kind::Rename(_) => t!("linear-edit.type_the_new_name"),
        _ if typed => t!("linear-edit.no_issue_like_that"),
        _ => t!("linear-edit.nothing_to_choose"),
    }
}

fn choice(s: &State, x: &Sheet, c: &Choice, sel: bool, digit: Option<usize>) -> El {
    let t = &s.t;
    let mark = match &c.mark {
        Mark::None => None,
        // One width for every icon, so the names stand in one line.
        Mark::Glyph(g) => glyph(s, g).map(|g| row().w(18.0).justify_center().child(g)),
        Mark::Issue(id) => s.db.issue(id).map(|i| {
            row()
                .gap(8.0)
                .items_center()
                .child(issue_ring(t, i))
                .child(number(t, i, BODY, t.ink3))
        }),
        // As wide as an icon, so the names stand in one line.
        Mark::Tick => Some(row().w(16.0).justify_center().child(match c.has {
            Has::Some => half(t),
            has => checkbox(t, has == Has::All),
        })),
    };
    let ticks = matches!(c.mark, Mark::Tick);
    let mark = mark.map(|m| if c.off { m.opacity(0.5) } else { m });
    // A reason is a sentence. It stands below, or it would leave no room for the name.
    let below = c.off && c.note.len() > 24;
    let ink = if c.off { t.ink3 } else { t.ink };
    let mut e = row().w_full().min_w(0.0);
    e = e.px(8.0).gap(10.0).items_center().radius(6.0);
    e = if below { e.py(6.0) } else { e.h(32.0) };
    e = match (c.off, sel) {
        (true, _) => e,
        (_, true) => e.fill(t.selected),
        _ => e.hover_fill(t.hover).held(t.pressed),
    };
    e = e.children(mark);
    e = if below {
        let text = col().grow(1.0).w(0.0).min_w(0.0);
        let text = text.child(cut(&c.text, BODY, ink));
        e.child(text.child(para(&c.note, META, t.ink3)))
    } else {
        let note = (!c.note.is_empty()).then(|| cut(&c.note, num(META), t.ink3).max_w(160.0));
        e.child(cut(&c.text, BODY, ink)).child(gap()).children(note)
    };
    if c.has == Has::All && !ticks {
        e = e.child(ic(&icons::CHECK, 14.0, t.ink3));
    } else if let Some(n) = digit.filter(|_| !c.off) {
        e = e.child(txt(n.to_string(), num(KEY), t.ink3));
    }
    if ticks {
        let act = Act::Props(Do::Open(Kind::Rename(c.id.clone()), x.ids.clone()));
        let more = icon_button(
            t,
            &icons::MORE,
            &t!("linear-edit.rename_f2", a = c.text),
            act,
        );
        e = e.pr(2.0).hover_group().child(more.group_opacity(0.0, 1.0));
    }
    let label = match c.note.is_empty() {
        true => c.text.clone(),
        false => format!("{}, {}", c.text, c.note),
    };
    let role = match ticks {
        true => "menuitemcheckbox",
        false => "menuitem",
    };
    let e = e
        .key(format!("choice-{}", c.id))
        .role(role)
        .label(label)
        .checked(c.has == Has::All);
    match c.off {
        true => e.disabled(true),
        // Typing goes on after a press.
        false => e
            .preserve_focus_on_press(true)
            .on_press(on(Act::Props(Do::Run(c.id.clone())))),
    }
}
/// Some of the issues have it: the same box with a dash.
fn half(t: &Tokens) -> El {
    el().size(14.0, 14.0)
        .radius(4.0)
        .items_center()
        .justify_center()
        .fill(t.accent.solid)
        .child(el().size(8.0, 1.5).radius(0.75).fill(t.on))
}
