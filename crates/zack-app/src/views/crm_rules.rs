//! The panel for filters: groups of conditions, and chips for the usual ones. A list draws [`button`]
//! in its header and [`bar`] below it. The frame draws [`panel`] over its right side, and
//! `Room::covered` says how much of the list that takes.
use super::Room;
use super::overlays::{clear, close, dialog, foot, leave, typed_in};
use super::widgets::*;
use crate::icons;
use crate::state::crm_rules::{self as state, BUTTON, Choice, Do, FIELD, Said, Sheet};
use crate::state::{Act, State};
use crate::theme::Tokens;
use rune::{Align, El, ScrollSpec, Side as Edge, col, el, row, text_input};
use zack_proto::{CrmKind, Rule};

/// Width of the panel. A list keeps more beside it than beside an open record.
pub(super) const PANEL: f32 = 392.0;
/// The rows of a menu without scrolling.
const ROWS: f32 = 332.0;

/// "Filter" for the header of a list, with its word or without.
pub fn button(s: &State, words: bool) -> El {
    let t = &s.t;
    let act = || Act::from(Do::Fields(None, BUTTON.into()));
    let name = t!("actions.filter");
    match words {
        true => super::widgets::button(t, Kind::Quiet, Some(&icons::FILTER), name, "", act()),
        false => icon_button(t, &icons::FILTER, &format!("{name}, F"), act()),
    }
    .key(BUTTON)
}
fn hits(of: CrmKind, (n, all): (usize, usize)) -> String {
    match of {
        CrmKind::Contact => t!("crm_rules.hits_contact", n = n, all = all),
        CrmKind::Company => t!("crm_rules.hits_company", n = n, all = all),
        CrmKind::Deal => t!("crm_rules.hits_deal", n = n, all = all),
        CrmKind::Task => t!("crm_rules.hits_task", n = n, all = all),
    }
}
fn small(t: &Tokens, text: &str) -> El {
    txt(text, META, t.ink3)
}
fn quiet(t: &Tokens, text: &str, act: Do) -> El {
    super::widgets::button(t, Kind::Quiet, None, text, "", act.into())
}
/// What holds now, as chips. Nothing while a list shows what its view says, or everything.
pub fn bar(s: &State, room: Room) -> Option<El> {
    let of = state::on(s)?;
    let t = &s.t;
    let groups = s.rule_groups(of);
    let edited = s.rule_edited();
    let drawn = |g: usize, n: usize, rule: &Rule| state::says(rule) || edited == Some((g, n));
    let shown = groups.iter().enumerate();
    let shown = shown
        .flat_map(|(g, all)| all.all.iter().enumerate().map(move |(n, r)| (g, n, r)))
        .any(|(g, n, r)| drawn(g, n, r));
    if state::open(s) || !shown && !state::strayed(s, of) {
        return None;
    }
    let mut chips = vec![];
    for (g, group) in groups.iter().enumerate() {
        let rules = group.all.iter().enumerate();
        for (at, (n, rule)) in rules.filter(|(n, r)| drawn(g, *n, r)).enumerate() {
            if at == 0 && !chips.is_empty() {
                chips.push(small(t, t!("crm_rules.or")).key(format!("rules-or-{g}")));
            }
            chips.push(chip(s, of, (g, n), rule, edited == Some((g, n))));
        }
    }
    let add = Do::Fields(None, "rules-add".into());
    chips.push(icon_button(t, &icons::PLUS, t!("crm_rules.add"), add.into()).key("rules-add"));
    let count = txt(
        t!(
            "crm_rules.hits",
            n = state::hits(s, of).0,
            all = state::hits(s, of).1
        ),
        num(META),
        t.ink3,
    );
    let bar = row()
        .key("rules-bar")
        .min_h(40.0)
        .py(6.0)
        .pl(16.0)
        .pr(10.0 + room.covered)
        .gap(6.0)
        .flex_wrap()
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .children(chips)
        .child(count.ml(4.0))
        .child(gap());
    // They go to the next line together.
    let all = quiet(t, t!("crm_rules.all_filters"), Do::Panel).key("rules-all");
    let acts = row().flex_wrap().max_w_full().child(all);
    Some(bar.child(acts.children(keep(s, of)).key("rules-acts")))
}
/// What to do with a list that shows something else than its view.
fn keep(s: &State, of: CrmKind) -> Vec<El> {
    let t = &s.t;
    if !state::strayed(s, of) {
        return vec![];
    }
    let mut all = vec![];
    // Where the view says nothing, "Clear all" is the way back.
    if state::from_view(s, of) {
        all.push(quiet(t, t!("crm_rules.reset"), Do::Reset).key("rules-reset"));
    } else if state::now(s, of).is_some() && !state::open(s) {
        all.push(quiet(t, t!("crm_rules.clear"), Do::Clear).key("rules-clear"));
    }
    if state::now(s, of).is_some() {
        all.push(quiet(t, t!("crm_rules.save"), Do::Save).key("rules-save"));
    }
    if s.rules_view(of).is_some() {
        all.push(quiet(t, t!("crm_rules.update"), Do::Update).key("rules-update"));
    }
    all
}
fn chip(s: &State, of: CrmKind, (g, n): (usize, usize), rule: &Rule, edited: bool) -> El {
    let t = &s.t;
    let said = s.rule_said(of, rule).whole();
    let key = format!("rule-chip-{g}-{n}");
    let name = row()
        .h(20.0)
        .min_w(0.0)
        .shrink()
        .pl(8.0)
        .pr(4.0)
        .items_center()
        .radius(10.0)
        .hover_fill(t.hover)
        .child(cut(&said, META, t.ink2))
        .role("button")
        .label(t!("crm_rules.change", name = said))
        .on_press(on(Do::Edit(g, n, key.clone()).into()));
    let away = row()
        .size(22.0, 20.0)
        .items_center()
        .justify_center()
        .radius(10.0)
        .hover_fill(t.hover)
        .child(ic(&icons::X, 12.0, t.ink2))
        .role("button")
        .label(t!("crm_rules.remove", name = said))
        .on_press(on(Do::Remove(g, n).into()));
    let edge = if edited { t.accent.mark } else { t.line2 };
    row()
        .key(key)
        .h(22.0)
        .max_w_full()
        .items_center()
        .radius(11.0)
        .border(1.0, edge)
        .child(focusable(name, t))
        .child(focusable(away, t))
}

// ── The panel ──────────────────────────────────────────────────────────────

/// All groups below each other. In one group every filter has to fit, and one group is enough.
pub(super) fn panel(s: &State) -> Option<El> {
    let of = state::on(s).filter(|_| state::open(s))?;
    let t = &s.t;
    let mut top = head(t)
        .child(txt(t!("crm_rules.filters"), BOLD, t.ink).role("heading"))
        .child(cut(hits(of, state::hits(s, of)), num(META), t.ink3).key("rules-hits"))
        .child(gap());
    if s.rules_back(of) {
        let back = Do::Back.into();
        top = top.child(icon_button(t, &icons::UNDO, t!("crm_rules.back"), back).key("rules-back"));
    }
    let shut = t!("contacts.close_esc");
    let top = top.child(icon_button(t, &icons::X, shut, Do::Panel.into()));
    let groups = s.rule_groups(of);
    let mut body = scroll("rules-panel").px(16.0).pt(16.0).pb(24.0);
    for (g, all) in groups.iter().enumerate() {
        if g > 0 {
            let or = between(t, t!("crm_rules.or"));
            body = body.child(or.key(format!("rules-between-{g}")));
        }
        body = body.child(group(s, of, g, &all.all));
    }
    if groups.is_empty() {
        body = body.child(group(s, of, 0, &[]));
    } else if groups.len() < state::GROUPS {
        let next = groups.len();
        let key = format!("rules-add-{next}");
        let act = Do::Fields(Some(next), key.clone());
        body = body.child(between(t, t!("crm_rules.or"))).child(add(
            t,
            t!("crm_rules.add_group"),
            key,
            act,
        ));
    }
    let mut end = row()
        .px(10.0)
        .py(8.0)
        .gap(4.0)
        .flex_wrap()
        .items_center()
        .border_sides([1.0, 0.0, 0.0, 0.0], t.line);
    if state::now(s, of).is_some() {
        end = end.child(quiet(t, t!("crm_rules.clear"), Do::Clear).key("rules-clear"));
    }
    let keep = keep(s, of);
    let any = state::now(s, of).is_some() || !keep.is_empty();
    let end = any.then(|| end.child(gap()).children(keep));
    let parts = [top, body, end.unwrap_or_else(el)];
    let label = t!("crm_rules.filters").to_string();
    Some(super::inspector::drawer(s, "rules", label, parts).w(PANEL))
}
/// "or" between two groups, with a line on both sides.
fn between(t: &Tokens, text: &str) -> El {
    let line = || hair(t.line).grow(1.0).w(0.0);
    row()
        .py(10.0)
        .gap(10.0)
        .items_center()
        .child(line())
        .child(small(t, text))
        .child(line())
}
fn add(t: &Tokens, text: &str, key: String, act: Do) -> El {
    let e = row()
        .key(key)
        .h(32.0)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .radius(6.0)
        .hover_fill(t.hover)
        .held(t.pressed)
        .child(ic(&icons::PLUS, 14.0, t.ink3))
        .child(txt(text, BODY, t.ink2))
        .role("button")
        .label(text)
        .on_press(on(act.into()));
    focusable(e, t)
}
fn group(s: &State, of: CrmKind, g: usize, all: &[Rule]) -> El {
    let t = &s.t;
    let several = s.rule_groups(of).len() > 1;
    let mut e = col()
        .key(format!("rules-group-{g}"))
        .padding(4.0)
        .radius(8.0)
        .border(1.0, t.line2);
    if !all.is_empty() {
        let mut tools = row()
            .child(icon_button(
                t,
                &icons::COPY,
                t!("crm_rules.copy_group"),
                Do::CopyGroup(g).into(),
            ))
            .key(format!("rules-tools-{g}"));
        if several {
            let away = Do::DropGroup(g).into();
            tools = tools.child(icon_button(t, &icons::X, t!("crm_rules.drop_group"), away));
        }
        let name = small(t, &t!("crm_rules.group", n = g + 1));
        let head = row().h(28.0).pl(8.0).pr(2.0).items_center().child(name);
        e = e.child(
            head.child(gap())
                .child(tools)
                .key(format!("rules-head-{g}")),
        );
    }
    let edited = s.rule_edited();
    let drawn = all.iter().enumerate();
    let drawn = drawn.filter(|(n, r)| state::says(r) || edited == Some((g, *n)));
    for (at, (n, rule)) in drawn.enumerate() {
        if at > 0 {
            let and = small(t, t!("crm_rules.and")).px(8.0);
            e = e.child(and.key(format!("rules-and-{g}-{n}")));
        }
        let edited = edited == Some((g, n));
        e = e.child(line(s, (g, n), s.rule_said(of, rule), edited));
    }
    if all.len() < state::RULES {
        let key = format!("rules-add-{g}");
        let act = Do::Fields(Some(g), key.clone());
        e = e.child(add(t, t!("crm_rules.add"), key, act));
    }
    e
}
fn line(s: &State, (g, n): (usize, usize), said: Said, edited: bool) -> El {
    let t = &s.t;
    let key = format!("rule-{g}-{n}");
    let words = col()
        .grow(1.0)
        .w(0.0)
        .min_w(0.0)
        .child(cut(&said.field, MEDIUM, t.ink))
        .child(para(&said.rest, BODY, t.ink2));
    let change = row()
        .grow(1.0)
        .w(0.0)
        .min_w(0.0)
        .py(6.0)
        .pl(8.0)
        .child(words)
        .role("button")
        .label(t!("crm_rules.change", name = said.whole()))
        .on_press(on(Do::Edit(g, n, key.clone()).into()));
    let away = t!("crm_rules.remove", name = said.whole());
    let away = icon_button(t, &icons::X, &away, Do::Remove(g, n).into());
    let e = row()
        .key(key)
        .pr(2.0)
        .items_center()
        .radius(6.0)
        .child(focusable(change, t))
        .child(away);
    if edited {
        e.fill(t.selected)
    } else {
        e.hover_fill(t.hover)
    }
}

// ── The menus ──────────────────────────────────────────────────────────────

/// A dialog of this module.
pub(super) fn sheet(s: &State, size: (f32, f32), sheet: &Sheet) -> El {
    match sheet {
        Sheet::Field { anchor, .. } => menu(s, size, sheet, anchor, None),
        Sheet::Rule {
            group,
            rule,
            anchor,
        } => menu(s, size, sheet, anchor, Some((*group, *rule))),
        Sheet::Save => save(s, size),
    }
}
/// A field to type in, below it what fits, and what can be added to the question.
fn menu(
    s: &State,
    size: (f32, f32),
    sheet: &Sheet,
    anchor: &str,
    rule: Option<(usize, usize)>,
) -> El {
    let t = &s.t;
    let of = state::on(s);
    let title = match (of, rule) {
        (Some(of), Some((g, n))) => {
            let rule = s.rule_groups(of).get(g).and_then(|g| g.all.get(n));
            rule.map(|r| s.rule_said(of, r).field)
        }
        _ => None,
    };
    let rows = s.rule_rows(sheet);
    let mark = s.rule_mark(sheet, &rows);
    let mut e = col().key("rules-menu").w(320.0_f32.min(size.0 - 16.0));
    if let Some(title) = &title {
        e = e.child(cut(title, META, t.ink3).px(12.0).pt(8.0).key("rules-title"));
    }
    if let Some(hint) = s.rule_hint(sheet) {
        let name = title.clone().unwrap_or_else(|| hint.into());
        let input = text_input(&s.crm.rules.text, BODY)
            .key(FIELD)
            .label(name)
            .placeholder(clear(hint), t.ink3)
            .color(t.ink)
            .autofocus()
            .on_edit(|s: &mut State| &mut s.crm.rules.text)
            .on_input_change(|s: &mut State, _| state::typed_in(s));
        e = e.child(
            row()
                .key("rules-find")
                .h(38.0)
                .px(12.0)
                .items_center()
                .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
                .child(input.grow(1.0).min_w(0.0)),
        );
    }
    let list = if rows.is_empty() {
        let days = of.is_some() && s.rule_hint(sheet) == Some(t!("crm_rules.type_days"));
        let text = match days {
            true => t!("crm_rules.no_days"),
            false => t!("crm_rules.nothing"),
        };
        vec![para(text, BODY, t.ink3).px(8.0).py(6.0)]
    } else {
        let all = rows.iter().enumerate();
        all.flat_map(|(n, c)| {
            let line = c
                .line
                .then(|| hair(t.line).my(4.0).key(format!("rule-line-{n}")));
            line.into_iter().chain([choice(s, c, n, mark == Some(n))])
        })
        .collect()
    };
    let high = ROWS.min((size.1 - 280.0).max(160.0));
    e = e.child(
        col()
            .key("rules-rows")
            .padding(4.0)
            .max_h(high)
            .scroll(ScrollSpec::default())
            .role("listbox")
            .children(list),
    );
    if rule.is_none() && !state::open(s) {
        let text = t!("crm_rules.with_groups");
        let groups = row()
            .key("rules-groups")
            .h(32.0)
            .px(8.0)
            .gap(10.0)
            .items_center()
            .radius(6.0)
            .hover_fill(t.hover)
            .child(ic(&icons::PANEL, 16.0, t.ink3))
            .child(txt(text, BODY, t.ink2))
            .role("button")
            .label(text)
            .on_press(on(Do::Panel.into()));
        let foot = col().padding(4.0).child(focusable(groups, t));
        e = e.child(
            foot.key("rules-foot")
                .border_sides([1.0, 0.0, 0.0, 0.0], t.line),
        );
    }
    if let (Some((g, n)), Some(of)) = (rule, of) {
        let [not, empty] = s.rule_ways(g, n);
        let ways = [
            (not, t!("crm_rules.but_these"), Do::Not),
            (empty, t!("crm_rules.also_empty"), Do::OrEmpty),
        ];
        let ways = ways
            .into_iter()
            .filter_map(|(on_, text, act)| Some(way(t, on_?, text, act)));
        let ways: Vec<El> = ways.collect();
        if !ways.is_empty() {
            let line = [1.0, 0.0, 0.0, 0.0];
            e = e.child(
                col()
                    .key("rules-ways")
                    .padding(4.0)
                    .border_sides(line, t.line)
                    .children(ways),
            );
        }
        let count = txt(hits(of, state::hits(s, of)), num(META), t.ink3);
        e = e.child(
            row()
                .key("rules-count")
                .px(12.0)
                .py(8.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], t.line)
                .child(count)
                .role("status"),
        );
    }
    let e = motion::pop(s.pointer, e, motion::Corner::TopLeft);
    // To the right of the button stands something else, and its menu does not hang over it.
    let align = match anchor {
        BUTTON => Align::End,
        _ => Align::Start,
    };
    overlay(t, col().child(e))
        .raise()
        .role("menu")
        .label(title.unwrap_or_else(|| t!("actions.filter").into()))
        .modal_tx(true, close)
        .anchored(anchor.to_string(), Edge::Bottom, align, 4.0)
}
fn choice(s: &State, c: &Choice, n: usize, marked: bool) -> El {
    let t = &s.t;
    let e = row()
        .key(format!("rule-row-{n}"))
        .min_h(32.0)
        .w_full()
        .min_w(0.0)
        .px(8.0)
        .gap(10.0)
        .items_center()
        .radius(6.0);
    let e = if marked {
        e.fill(t.selected)
    } else {
        e.hover_fill(t.hover).held(t.pressed)
    };
    let note = (!c.note.is_empty()).then(|| cut(&c.note, META, t.ink3).max_w(130.0));
    let check = (c.on && !c.ticks).then(|| ic(&icons::CHECK, 14.0, t.ink3));
    let role = if c.ticks {
        "menuitemcheckbox"
    } else {
        "menuitem"
    };
    e.children(c.ticks.then(|| checkbox(t, c.on)))
        .children(glyph(s, &c.glyph))
        .child(cut(&c.text, BODY, t.ink).grow(1.0))
        .children(note)
        .children(check)
        .role(role)
        .checked(c.on)
        .label(&*c.text)
        // Typing goes on after a press.
        .preserve_focus_on_press(true)
        .on_press(on(Do::Row(n).into()))
}
fn way(t: &Tokens, on_: bool, text: &str, act: Do) -> El {
    let e = row()
        .key(format!("rules-way-{act:?}"))
        .h(32.0)
        .px(8.0)
        .gap(10.0)
        .items_center()
        .radius(6.0)
        .hover_fill(t.hover)
        .child(checkbox(t, on_))
        .child(txt(text, BODY, t.ink2))
        .role("checkbox")
        .checked(on_)
        .label(text)
        .preserve_focus_on_press(true)
        .on_press(on(act.into()));
    focusable(e, t)
}
fn save(s: &State, size: (f32, f32)) -> El {
    let t = &s.t;
    let form = &s.crm.rules;
    let name = typed_in(t, text_input(&form.name, SECTION))
        .key("rules-name")
        .label(t!("contacts.name_2"))
        .placeholder(clear(t!("linear-lists.name_of_the_view")), t.ink3)
        .color(t.ink)
        .autofocus()
        .on_edit(|s: &mut State| &mut s.crm.rules.name)
        .on_submit(on(Do::Named.into()));
    let who = [
        (t!("linear-lists.only_you"), true),
        (t!("linear-lists.everyone"), false),
    ];
    let who = who.map(|(text, private)| {
        let on_ = form.private == private;
        (None, text.to_string(), on_, Do::Private(private).into())
    });
    let body = col()
        .px(20.0)
        .pt(18.0)
        .pb(16.0)
        .gap(14.0)
        .child(name.mr(28.0))
        .child(row().child(segment(t, t!("linear-lists.who_sees_it"), who.into())))
        .children(
            state::on(s)
                .filter(|of| s.rules_kept_back(*of))
                .map(|_| para(t!("crm_rules.kept_back"), META, t.ink3).key("rules-kept-back")),
        );
    let text = t!("linear-lists.save_view");
    let done = Do::Named.into();
    let done = super::widgets::button(t, Kind::Primary, None, text, "ret", done);
    let bar = foot(s).child(done.key("rules-named"));
    let all = col().child(body).child(bar).child(leave(t));
    dialog(s, size, t!("crm_rules.save"), 460.0, all)
}
