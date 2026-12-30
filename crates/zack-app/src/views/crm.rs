//! The customers: the head of their page, the line that adds one, and what a row and a card say. The
//! list, the board and all they do are the ones of the issues.
use super::issues::{ROOMY, TIGHT, age, blank_card, blank_row, clamp, end_card, end_row, grip};
use super::issues::{WORDS, chips, filter_button, layouts, rows_or_cards};
use super::widgets::*;
use super::{Room, crm_import};
use crate::icons;
use crate::model::{Customer, Deal, DealStage, Issue, St, StageKind};
use crate::state::crm_field::{cash, stage_glyph};
use crate::state::crm_lists::{Do, Tab};
use crate::state::{Act, Screen, State, ToastAct};
use crate::theme::Tokens;
use chrono::{DateTime, Local, Utc};
use rune::{Cx, El, Tx, col, row, text_input};
use zack_i18n::worded;

/// How high the line is that adds one. A row of the list is as high.
pub(super) const ROW: f32 = 36.0;
/// Grey words give their room to the name before it.
pub(super) const LATER: f32 = 1000.0;
/// From here on a row has room for the project as well.
const WIDE: f32 = 900.0;
/// Somebody a card has not heard from for so many days is worth a word.
const LONG: i64 = 14;

pub(super) fn view(s: &State, cx: &mut Cx<State>, room: Room) -> El {
    if s.screen == Screen::CrmImport {
        return crm_import::view(s, room);
    }
    let t = &s.t;
    let away = s.crm.lists.tab == Tab::Archive;
    let tab = |tab: Tab| {
        let on = s.crm_tab() == tab && s.crm.lists.view.is_empty();
        (tab.name().to_string(), on, Do::Tab(tab).into())
    };
    let mut tabs: Vec<_> = Tab::ALL.map(tab).into();
    let views = s.db.views.iter().filter(|v| v.filter.list.is_some());
    tabs.extend(views.map(|v| {
        let on = s.crm.lists.view == v.id;
        (v.name.clone(), on, Act::View(v.id.clone()))
    }));
    tabs.extend(away.then(|| tab(Tab::Archive)));
    // Beside an open customer there is room for the one that is on.
    if room.covered > 0.0 && room.list() < ROOMY {
        tabs.retain(|x| x.1);
    }
    // The tools give up their words before a tab leaves the strip.
    let tight = room.list() < ROOMY;
    let words = !tight && tabs_fit(&tabs, room.list() - WORDS);
    let mut end = vec![];
    if !away {
        end.push(filter_button(s, words));
        end.extend(tools(s, tight, words));
    }
    let more = icon_button(t, &icons::MORE, t!("contacts.more"), Do::More.into());
    end.push(more.key("crm-more"));
    let beside = match (words, room.covered > 0.0) {
        (true, _) => WORDS,
        (_, true) if tight => 200.0,
        (_, true) => 250.0,
        _ => 300.0,
    };
    let several = s.db.open_pipelines().count() > 1 && !away;
    let line = s.crm_line().filter(|_| several).map(|line| {
        let act = Do::Line(None).into();
        ghost(t, &line.name, t.ink2, act).key("crm-pipeline")
    });
    let left = room.list() - beside - if several { 120.0 } else { 0.0 };
    let title = txt(t!("crm_app.customers"), BOLD, t.ink).role("heading");
    let head = head(t).child(title).children(line);
    let head = head.children(tab_strip(t, tabs, left)).child(gap());
    let head = head.children(end).pr(10.0 + room.covered);
    let page = col().grow(1.0).min_h(0.0).child(head);
    if away {
        return page.child(archive(s).mr(room.covered));
    }
    let page = page.children(chips(s, room.covered));
    page.children(list(s, cx, room))
}
/// Whoever was archived, each with the way back.
fn archive(s: &State) -> El {
    let t = &s.t;
    let all = s.customers_away();
    if all.is_empty() {
        return empty(t, t!("crm_table.nobody_away"), "", None);
    }
    let rows = all.into_iter().map(|(r, name)| {
        let back = Do::Back(r.id.clone()).into();
        let back = button(t, Kind::Quiet, None, t!("projects.bring_back"), "", back);
        table_row(t)
            .gap(8.0)
            .child(cut(&name, MEDIUM, t.ink).grow(1.0))
            .child(back.key(format!("back-{}", r.id)))
    });
    let (outer, inner) = tables("archive");
    outer.child(inner.children(rows))
}
/// What stands at the end of the header, here and in a project. `words`: there is room for them.
pub(super) fn tools(s: &State, tight: bool, words: bool) -> Option<El> {
    let part = |i, name: &str, board| {
        let now = s.is_board() == board;
        let ink = if now { s.t.ink } else { s.t.ink3 };
        (
            Some(ic(i, 14.0, ink)),
            name.to_string(),
            now,
            Act::Board(board),
        )
    };
    let parts = vec![
        part(&icons::LIST, t!("contacts.list"), false),
        part(&icons::BOARD, t!("contacts.board"), true),
    ];
    layouts(s, tight, words, parts)
}
/// The line that adds one, and everybody below it. A project shows the same with only its own.
pub(super) fn list(s: &State, cx: &mut Cx<State>, room: Room) -> Vec<El> {
    if !s.has_customers() {
        return vec![
            add_line(s, room).mr(room.covered),
            nothing(s).mr(room.covered),
        ];
    }
    let line = (!s.is_board()).then(|| add_line(s, room).mr(room.covered));
    let list = scroll("issues").role("listbox");
    let list = list.label(t!("crm_app.customers"));
    line.into_iter()
        .chain(rows_or_cards(s, cx, room, list))
        .collect()
}

/// One line of typing adds one, several pasted ones add one each.
fn add_line(s: &State, room: Room) -> El {
    let e = row().min_h(ROW).py(4.0).px(16.0).gap(10.0).items_center();
    let e = e.border_sides([0.0, 0.0, 1.0, 0.0], s.t.line);
    adding(s, room.list(), e.child(ic(&icons::PLUS, 14.0, s.t.ink3)))
}
/// The same as the first card of a column, as long as somebody types in it.
pub(super) fn add_card(s: &State) -> Option<El> {
    let on = s.crm.lists.adding || !s.crm.lists.add.text.trim().is_empty();
    let e = blank_card(&s.t).border(1.0, s.t.accent.mark);
    on.then(|| adding(s, ROOMY, e.gap(6.0)))
}
fn adding(s: &State, room: f32, e: El) -> El {
    let t = &s.t;
    // Beside an open customer it stays one line.
    let hint = match room < TIGHT {
        true => t!("crm_app.new_customer"),
        false => t!("crm_table.add_hint"),
    };
    let local = &s.crm.lists;
    let input = text_input(&local.add, BODY)
        .key("crm-line")
        .label(t!("crm_app.new_customer"))
        .placeholder(hint, t.ink3)
        .color(t.ink)
        .wrap()
        .max_h(160.0)
        .on_edit(|s: &mut State| &mut s.crm.lists.add)
        .on_input_change(|s: &mut State, _| s.crm_add_typed())
        .on_focus_change(|s: &mut State, on, _| s.crm.lists.adding = on)
        .on_submit(on(Do::Add.into()));
    let e = e.child(input.grow(1.0).min_w(0.0));
    let typed = !local.add.text.trim().is_empty();
    if let Some((on, sure)) = local.already.as_ref().filter(|_| typed) {
        let name = s.db.record_name(on).unwrap_or_default();
        let there = t!("contacts.is_already_here", name = name);
        let there = cut(there, MEDIUM, t.needs.ink).key("crm-already");
        let anyway = (!sure).then(|| {
            let name = t!("crm_table.add_anyway");
            ghost(t, name, t.ink2, Do::AddAnyway.into()).key("crm-anyway")
        });
        let e = e.child(there.role("status")).children(anyway);
        return e.child(ghost(t, t!("actions.open"), t.ink2, Do::Add.into()));
    }
    match (typed, local.add.focused) {
        // A card is as wide as its column, and has no end to put a key at.
        _ if s.is_board() => e,
        (true, _) => e.children(caps(t, "ret", false)),
        (_, false) => e.children(caps(t, "N", false)),
        _ => e,
    }
}
/// The page without a row: nobody is there yet, or nobody of this tab.
pub(super) fn nothing(s: &State) -> El {
    if s.has_customers() {
        let clear = || link(&s.t, t!("issues.clear_filters"), s.t.ink2, Act::ClearFilter);
        let clear = (!s.asked().is_empty()).then(clear);
        return empty(&s.t, t!("crm_table.none_here"), "", clear);
    }
    let bring = crm_import::offer(s).key("crm-empty-bring");
    let why = t!("crm_table.no_customers_why");
    empty(&s.t, t!("crm_table.no_customers"), why, Some(bring))
}

// ── A row and a card ───────────────────────────────────────────────────────

/// Where a deal stands: how far it is, or how it ended. A dashed ring for none.
pub(super) fn stage_ring(s: &State, stage: Option<&DealStage>) -> El {
    let ring = stage.and_then(|x| glyph(s, &stage_glyph(&s.db, x)));
    ring.unwrap_or_else(|| super::widgets::ring(&s.t, St::Backlog))
}
/// The name of a stage while somebody writes another one, where it stands.
pub(super) fn stage_name(s: &State, stage: &str) -> Option<El> {
    let t = &s.t;
    let (id, edit) = s.crm.lists.naming.as_ref()?;
    let input = text_input(edit, MEDIUM)
        .key("crm-stage")
        .label(t!("crm_rules.stage"))
        .placeholder(t!("crm_stage.new"), t.ink3)
        .color(t.ink)
        .on_edit(|s: &mut State| match &mut s.crm.lists.naming {
            Some((_, edit)) => edit,
            None => &mut s.crm.lists.add,
        })
        .on_submit(on(Do::Named.into()))
        .on_focus_change(|s: &mut State, there, tx| {
            if !there {
                s.run(Do::Named.into(), tx);
            }
        });
    // The words stay where the name stood.
    let edge = field(t, input, edit.focused).min_h(24.0).h(24.0).pl(6.0);
    let edge = edge.pr(6.0).mx(-7.0).radius(6.0).min_w(110.0);
    (id.to_string() == stage).then_some(edge)
}
/// The grey words behind the name: which deal it is, if there is another one, and the person.
fn more(s: &State, c: &Customer) -> Vec<String> {
    let open = |d: &Deal| {
        s.db.deal_stage(d)
            .is_some_and(|x| x.kind == StageKind::Open)
    };
    let several = c.firm.zip(c.deal).is_some_and(|(firm, own)| {
        let all = s.db.deals_of(&firm.id);
        all.iter().any(|d| d.id != own.id && open(d))
    });
    let deal = c.deal.filter(|d| several && d.name != c.name()).map(|d| {
        let name = d.name.strip_prefix(c.name()).unwrap_or(&d.name);
        name.trim_start_matches([',', ' ', ':', '-']).to_owned()
    });
    let person = c.person().map(|p| p.name.clone());
    deal.into_iter().chain(person).collect()
}
/// How many more steps are open behind the first.
fn further(s: &State, steps: &[&Issue]) -> Option<El> {
    let more = steps.len().checked_sub(1).filter(|n| *n > 0)?;
    let e = txt(format!("+{more}"), num(META), s.t.ink3);
    Some(low(e).label(tn!("crm_table.more_steps", more)))
}
fn label(s: &State, c: &Customer, steps: &[&Issue]) -> String {
    let step = steps.first().map(|i| i.title.clone());
    let step = step.unwrap_or_else(|| t!("crm_table.no_next_step").into());
    let name = [c.name().to_string()].into_iter();
    let stage = c.stage.map(|x| x.name.to_string());
    let all: Vec<_> = name.chain(more(s, c)).chain(stage).chain([step]).collect();
    all.join(", ")
}
fn private(s: &State, c: &Customer) -> Option<El> {
    lock(&s.t, s.db.is_private_customer(&c.main()))
}
/// A row of the list.
pub(super) fn line(s: &State, c: &Customer, width: f32) -> El {
    let t = &s.t;
    let main = c.main();
    let steps = c.steps(&s.db);
    let who = row().gap(8.0).items_center().grow(1.0).w(0.0).min_w(0.0);
    let who = who
        .child(cut(c.name(), MEDIUM, t.ink))
        .children(private(s, c))
        .child(cut(more(s, c).join(" · "), BODY, t.ink3).shrink_by(LATER));
    let mut e = blank_row(s, &main.id).child(who);
    let next = steps.first();
    let due = next.and_then(|i| i.due.as_ref().map(|d| due_text(s, d, META)));
    if width >= ROOMY {
        let step = row().gap(8.0).items_center().grow(1.0).w(0.0).min_w(0.0);
        e = e.child(match next {
            Some(i) => step
                .child(issue_ring(t, i))
                .child(cut(&i.title, BODY, t.ink2))
                .children(further(s, &steps))
                .child(gap())
                .children(due),
            None => step.child(cut(t!("crm_table.no_next_step"), BODY, t.ink3)),
        });
    } else if width >= TIGHT {
        e = e.children(due);
    }
    if width >= WIDE && s.crm_project().is_none() {
        let p = s.db.project(&c.project(&s.db));
        let p = p.map(|p| [bead(t, p.bead), low(cut(&p.name, META, t.ink3))]);
        let e_ = row().w(92.0).gap(7.0).items_center();
        e = e.child(e_.children(p.into_iter().flatten()));
    }
    if width >= TIGHT {
        let owner = c.owner(&s.db);
        let owner = (!owner.is_empty()).then(|| badge(s, &owner));
        e = e.child(row().w(18.0).children(owner));
        let last = c.last(&s.db, s.now());
        let e_ = age(t, &s.since(last));
        let full = |at: DateTime<Utc>| {
            let day = at.with_timezone(&Local).format("%b %-d, %Y").to_string();
            t!("crm_table.last_contact", at = worded(&day))
        };
        e = e.child(match last {
            Some(at) => e_.help(full(at)),
            None => e_,
        });
    }
    let name = c.name();
    let e = end_row(e, s, (&main.id, name), label(s, c, &steps));
    grip(s, e, &main.id, Some(name.into()))
}
/// A card of the board. `room` is what a line of it has.
pub(super) fn card(s: &State, c: &Customer, room: f32) -> El {
    let t = &s.t;
    let main = c.main();
    let steps = c.steps(&s.db);
    let sum = c.deal.and_then(|d| Some(cash(d.cents?, &d.currency)));
    // The name gives way, the amount does not.
    let under: Vec<String> = sum.into_iter().chain(more(s, c)).collect();
    let owner = c.owner(&s.db);
    let title = para(clamp(c.name(), room - 28.0, 2.0), MEDIUM, t.ink).max_lines(2);
    let first = row()
        .gap(8.0)
        .items_start()
        .child(title.grow(1.0).w(0.0).min_w(0.0))
        .children(private(s, c))
        .children((!owner.is_empty()).then(|| badge(s, &owner)));
    let step = row().mt(6.0).gap(8.0).items_start();
    let ring = |e| row().h(20.0).items_center().child(e);
    let step = match steps.first() {
        Some(i) => {
            // The day stands in front, so the words have the whole width.
            let day = i
                .due
                .as_ref()
                .map(|d| (worded(&d.label), d.day < s.db.timeline.today));
            let day = day.map(|(day, late)| (format!("{day} · "), late));
            let (day, late) = day.unwrap_or_default();
            let ink = if late { t.needs.ink } else { t.ink3 };
            let span = rune::Span::new(0, day.len()).color(ink);
            let words = rune::rich(format!("{day}{}", i.title), vec![span]);
            let words = words.font(BODY).color(t.ink2).wrap().max_lines(2);
            step.child(ring(issue_ring(t, i)))
                .child(words.grow(1.0).w(0.0).min_w(0.0))
                .children(further(s, &steps).map(ring))
        }
        None => step.child(cut(t!("crm_table.no_next_step"), BODY, t.ink3)),
    };
    let last = c
        .last(&s.db, s.now())
        .filter(|at| (s.now() - *at).num_days() >= LONG);
    let last = last.map(|at| worded(&s.since(Some(at))).into_owned());
    let last = last.map(|at| t!("crm_table.last_contact", at = at));
    let e = blank_card(t)
        .child(first)
        .children((!under.is_empty()).then(|| cut(under.join(" · "), BODY, t.ink3)))
        .child(step)
        .children(last.map(|x| cut(x, META, t.ink3).mt(4.0)));
    end_card(e, s, (&main.id, c.name()), label(s, c, &steps))
}

// ── What more than one page draws ──────────────────────────────────────────

/// A button that says what is chosen and opens the other choices.
pub(super) fn picker(t: &Tokens, key: String, icon: Option<El>, text: &str, act: Act) -> El {
    let e = row()
        .key(key)
        .h(28.0)
        .px(10.0)
        .gap(6.0)
        .items_center()
        .radius(6.0)
        .border(1.0, t.line2)
        .hover_fill(t.hover)
        .held(t.pressed)
        .max_w_full()
        .children(icon)
        .child(cut(text, MEDIUM, t.ink))
        .child(ic(&icons::DOWN, 12.0, t.ink3))
        .role("button")
        .label(text)
        .on_press(on(act));
    focusable(e, t)
}
/// Puts the words into the clipboard and says so.
pub(super) fn copy_it(words: String) -> impl Fn(&mut State, &mut Tx) + 'static {
    move |s, tx| {
        tx.copy(words.clone());
        s.say(t!("crm_bring.copied"), ToastAct::None);
    }
}
/// Something that went wrong or was done, with what can be done about it.
pub(super) fn callout(t: &Tokens, icon: El, words: &str, more: impl IntoIterator<Item = El>) -> El {
    row()
        .px(12.0)
        .py(8.0)
        .gap(10.0)
        .items_center()
        .flex_wrap()
        .radius(8.0)
        .border(1.0, t.line2)
        .fill(t.field)
        .child(icon)
        .child(para(words, BODY, t.ink).grow(1.0).w(0.0).min_w(200.0))
        .children(more)
        .role("status")
}
