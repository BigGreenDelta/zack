//! The customers: the head of their page, the line that adds one, and what a row and a card say. The
//! list, the board and all they do are the ones of the issues.
use super::issues::{ROOMY, TIGHT, age, blank_card, blank_row, clamp, end_card, end_row, grip};
use super::issues::{layouts, rows_or_cards};
use super::widgets::*;
use super::{Room, crm_import, crm_merge};
use crate::icons;
use crate::model::{Customer, Deal, DealStage, Issue, StageKind};
use crate::state::crm::{CrmAct, Sheet};
use crate::state::crm_field::{cash, stage_glyph};
use crate::state::crm_lists::{Do, Tab};
use crate::state::{Act, Screen, State, ToastAct};
use crate::theme::Tokens;
use rune::{Cx, El, Tx, col, row, text_input};

/// How high the line is that adds one. A row of the list is as high.
pub(super) const ROW: f32 = 36.0;
/// Grey words give their room to the name before it.
pub(super) const LATER: f32 = 1000.0;
/// From here on a row has room for the project as well.
const WIDE: f32 = 900.0;
/// Somebody a card has not heard from for so many days is worth a word.
const LONG: i64 = 14;

pub(super) fn view(s: &State, cx: &mut Cx<State>, room: Room) -> El {
    match s.screen {
        Screen::CrmImport => return crm_import::view(s, room),
        Screen::CrmMerge => return crm_merge::view(s, room),
        _ => {}
    }
    let tab = |tab: Tab| {
        let act = Act::Crm(CrmAct::Lists(Do::Tab(tab)));
        (tab.name().to_string(), s.crm_tab() == tab, act)
    };
    let mut tabs: Vec<_> = Tab::ALL.map(tab).into();
    // Beside an open customer there is room for the one that is on.
    if room.covered > 0.0 && room.list() < ROOMY {
        tabs.retain(|x| x.1);
    }
    let tools = tools(s, room.list() >= WIDE).into_iter().collect();
    let beside = if room.covered > 0.0 { 190.0 } else { 280.0 };
    let left = room.list() - beside;
    let head = header_in(&s.t, t!("crm_app.customers"), tabs, tools, left);
    let page = col().grow(1.0).min_h(0.0);
    let page = page.child(head.pr(10.0 + room.covered));
    page.children(list(s, cx, room))
}
pub(super) fn sheet(s: &State, size: (f32, f32), sheet: &Sheet) -> El {
    match sheet {
        Sheet::Import(x) => crm_import::sheet(s, size, x),
        Sheet::Merge(x) => crm_merge::sheet(s, size, x),
    }
}
/// What stands at the end of the header, here and in a project. `words`: there is room for them.
pub(super) fn tools(s: &State, words: bool) -> Option<El> {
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
    layouts(s, false, words, parts)
}
/// The line that adds one, and everybody below it. A project shows the same with only its own.
pub(super) fn list(s: &State, cx: &mut Cx<State>, room: Room) -> Vec<El> {
    if !s.has_customers() {
        return vec![add_line(s).mr(room.covered), nothing(s).mr(room.covered)];
    }
    let line = (!s.is_board()).then(|| add_line(s).mr(room.covered));
    let list = scroll("issues").role("listbox");
    let list = list.label(t!("crm_app.customers"));
    line.into_iter()
        .chain(rows_or_cards(s, cx, room, list))
        .collect()
}

/// One line of typing adds one, several pasted ones add one each.
fn add_line(s: &State) -> El {
    let e = row().min_h(ROW).py(4.0).px(16.0).gap(10.0).items_center();
    let e = e.border_sides([0.0, 0.0, 1.0, 0.0], s.t.line);
    adding(s, e.child(ic(&icons::PLUS, 14.0, s.t.ink3)))
}
/// The same as the first card of a column, as long as somebody types in it.
pub(super) fn add_card(s: &State) -> Option<El> {
    let on = s.crm.lists.adding || !s.crm.lists.add.text.trim().is_empty();
    let e = blank_card(&s.t).border(1.0, s.t.accent.mark);
    on.then(|| adding(s, e.gap(6.0)))
}
fn adding(s: &State, e: El) -> El {
    let t = &s.t;
    let local = &s.crm.lists;
    let input = text_input(&local.add, BODY)
        .key("crm-line")
        .label(t!("crm_app.new_customer"))
        .placeholder(t!("crm_table.add_hint"), t.ink3)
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
        return empty(&s.t, t!("crm_table.none_here"), "", None);
    }
    let bring = crm_import::offer(s).key("crm-empty-bring");
    let why = t!("crm_table.no_customers_why");
    empty(&s.t, t!("crm_table.no_customers"), why, Some(bring))
}

// ── A row and a card ───────────────────────────────────────────────────────

/// Where a deal stands: how far it is, or how it ended. A dashed ring for none.
pub(super) fn stage_ring(s: &State, stage: Option<&DealStage>) -> El {
    let ring = stage.and_then(|x| glyph(s, &stage_glyph(&s.db, x)));
    ring.unwrap_or_else(|| ic(&icons::RING_BACKLOG, 14.0, s.t.ink3))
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
        let last = c.contacted().map(|at| at.to_rfc3339());
        e = e.child(age(t, &last.unwrap_or_default()));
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
            let due = i.due.as_ref().map(|d| due_text(s, d, META));
            let words = para(&i.title, BODY, t.ink2).max_lines(2);
            step.child(ring(issue_ring(t, i)))
                .child(words.grow(1.0).w(0.0).min_w(0.0))
                .children(further(s, &steps).map(ring))
                .children(due.map(ring))
        }
        None => step.child(cut(t!("crm_table.no_next_step"), BODY, t.ink3)),
    };
    let last = c
        .contacted()
        .filter(|at| (s.now() - *at).num_days() >= LONG);
    let last = last.map(|at| zack_i18n::worded(&ago(&at.to_rfc3339())).into_owned());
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
