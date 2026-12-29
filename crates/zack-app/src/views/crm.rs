//! The customers of a team by stage, as a list and as a board, with the parts of the issue list: its
//! heads, its columns and its cards. What more than one page about customers draws stands here too.
use super::issues::{Head, ROOMY, blank_card, clamp, columns, layouts, lifts};
use super::widgets::*;
use super::{Room, crm_import, crm_merge, crm_record};
use crate::actions::{self, On};
use crate::icons;
use crate::model::{CrmKind, DealStage, RecordId, StageKind};
use crate::state::crm::{CrmAct, Sheet};
use crate::state::crm_field::{cash, stage_glyph};
use crate::state::crm_lists::{Do, Group, next_task};
use crate::state::{Act, Screen, State, ToastAct};
use crate::theme::Tokens;
use rune::{El, GrowthSpec, Tx, col, row, text_input};

/// The least width of an open column, as on the board of issues.
const COLUMN: f32 = 216.0;
/// How high a row is, and a card about, until it was seen.
const ROW: f32 = 36.0;
const CARD: f32 = 92.0;

fn act(a: Do) -> Act {
    Act::Crm(CrmAct::Lists(a))
}
pub(super) fn view(s: &State, room: Room) -> El {
    match s.screen {
        Screen::CrmImport => crm_import::view(s, room),
        Screen::CrmMerge => crm_merge::view(s, room),
        _ => {
            let tools = tools(s, room.list() >= ROOMY).into_iter().collect();
            let title = t!("crm_app.customers");
            let head = header(&s.t, title, vec![], tools).pr(10.0 + room.covered);
            let page = col().grow(1.0).min_h(0.0).child(head);
            page.child(list(s, room))
        }
    }
}
pub(super) fn sheet(s: &State, size: (f32, f32), sheet: &Sheet) -> El {
    match sheet {
        Sheet::Record(x) => crm_record::sheet(s, size, x),
        Sheet::Import(x) => crm_import::sheet(s, size, x),
        Sheet::Merge(x) => crm_merge::sheet(s, size, x),
    }
}
/// What stands at the end of the header, here and in a project. `words`: there is room for them.
pub(super) fn tools(s: &State, words: bool) -> Option<El> {
    let part = |i, name: &str, board| {
        let now = s.crm_board() == board;
        let ink = if now { s.t.ink } else { s.t.ink3 };
        let icon = Some(ic(i, 14.0, ink));
        (icon, name.to_string(), now, act(Do::Board(board)))
    };
    let parts = vec![
        part(&icons::LIST, t!("contacts.list"), false),
        part(&icons::BOARD, t!("contacts.board"), true),
    ];
    layouts(s, false, words, parts)
}
/// The line that adds one, and everybody below it. A project shows the same with only its own.
pub(super) fn list(s: &State, room: Room) -> El {
    let all = s.crm_list();
    let body = if all.iter().all(|g| g.rows.is_empty()) {
        scroll("crm-list").child(nothing_yet(s))
    } else if s.crm_board() {
        board(s, room.list(), &all)
    } else {
        rows(s, room.list())
    };
    let e = col().grow(1.0).min_h(0.0);
    e.child(add_line(s)).child(body).mr(room.covered)
}

/// One line of typing adds one, several pasted ones add one each.
fn add_line(s: &State) -> El {
    let t = &s.t;
    let local = &s.crm.lists;
    let input = text_input(&local.add, BODY)
        .key("crm-line")
        .label(t!("crm_app.new_customer"))
        .placeholder(t!("crm_table.add_contact_hint"), t.ink3)
        .color(t.ink)
        .wrap()
        .max_h(160.0)
        .on_edit(|s: &mut State| &mut s.crm.lists.add)
        .on_input_change(|s: &mut State, _| s.crm_add_typed())
        .on_submit(on(act(Do::Add)));
    let e = row()
        .min_h(ROW)
        .py(4.0)
        .px(16.0)
        .gap(10.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .child(ic(&icons::PLUS, 14.0, t.ink3))
        .child(input.grow(1.0).min_w(0.0));
    let typed = !local.add.text.trim().is_empty();
    if let Some((on, sure)) = local.already.as_ref().filter(|_| typed) {
        let name = s.db.record_name(on).unwrap_or_default();
        let there = t!("contacts.is_already_here", name = name);
        let there = cut(there, MEDIUM, t.needs.ink).key("crm-already");
        let anyway = (!sure).then(|| {
            let name = t!("crm_table.add_anyway");
            ghost(t, name, t.ink2, act(Do::AddAnyway)).key("crm-anyway")
        });
        let e = e.child(there.role("status")).children(anyway);
        let open = ghost(t, t!("actions.open"), t.ink2, act(Do::Add));
        return e.child(open).children(caps(t, "ret", false));
    }
    match (typed, local.add.focused) {
        (true, _) => e.children(caps(t, "ret", false)),
        (_, false) => e.children(caps(t, "N", false)),
        _ => e,
    }
}
fn nothing_yet(s: &State) -> El {
    let (title, why) = (
        t!("contacts.no_contacts_yet"),
        t!("crm_table.no_contacts_why"),
    );
    let bring = crm_import::offer(s).key("crm-empty-bring");
    empty(&s.t, title, why, Some(bring))
}

// ── The list and the board ─────────────────────────────────────────────────

/// Where a deal stands: how far it is, or how it ended.
pub(super) fn stage_ring(s: &State, stage: &DealStage) -> Option<El> {
    glyph(s, &stage_glyph(stage.kind, stage.probability))
}
fn head(s: &State, g: &Group) -> Head {
    let stage = s.crm_stage(&g.key);
    let mark = stage.and_then(|x| stage_ring(s, x));
    Head {
        key: format!("crm-group-{}", g.key),
        mark: mark.unwrap_or_else(|| ic(&icons::RING_BACKLOG, 14.0, s.t.ink3)),
        name: stage.map_or(t!("crm_table.without").into(), |x| x.name.to_string()),
        count: g.rows.len(),
        refuses: None,
        fold: act(Do::Fold(g.key.clone())),
    }
}
fn rows(s: &State, width: f32) -> El {
    let all = s.crm_list();
    let mut lines: Vec<(usize, Option<usize>)> = vec![];
    for (n, g) in all.iter().enumerate().filter(|(_, g)| !g.rows.is_empty()) {
        lines.push((n, None));
        if !s.crm_folded(&g.key) {
            lines.extend((0..g.rows.len()).map(|k| (n, Some(k))));
        }
    }
    let (keys, names) = (lines.clone(), all.clone());
    let body = col()
        .growth(GrowthSpec::default())
        .virtual_rows(
            lines.len(),
            ROW,
            move |_: &State, n| {
                let (g, k) = keys[n];
                match k {
                    Some(k) => format!("crm-{}", names[g].rows[k].id).into(),
                    None => format!("crm-head-{}", names[g].key).into(),
                }
            },
            move |s: &State, n| {
                let (g, k) = lines[n];
                match k {
                    Some(k) => line(s, &all[g].rows[k], width),
                    None => {
                        let folded = s.crm_folded(&all[g].key);
                        let head = head(s, &all[g]).group(s, None, 0.0, 16.0, folded);
                        col().pt(if n > 0 { 8.0 } else { 0.0 }).child(head)
                    }
                }
            },
        )
        .virtual_overscan(0.5, 0.25);
    let list = scroll("crm-list").role("listbox").pb(72.0);
    list.label(t!("crm_app.customers")).child(body)
}
/// The company and its first person. A deal of a company that has another one says its own name.
fn names(s: &State, r: &RecordId) -> (String, String) {
    let own = s.db.record_name(r).unwrap_or_default().to_string();
    let first = |kind| {
        let first = s.linked(r, kind).into_iter().next()?;
        s.db.record_name(&first).map(String::from)
    };
    match r.kind {
        CrmKind::Deal => (own, first(CrmKind::Company).unwrap_or_default()),
        CrmKind::Company => (own, first(CrmKind::Contact).unwrap_or_default()),
        _ => (own, String::new()),
    }
}
fn owner(s: &State, r: &RecordId) -> Option<El> {
    let data = s.record_data(r)?;
    let who = s.db.person_called(&data["owner"]);
    (!who.is_empty()).then(|| badge(s, &who))
}
/// What comes next, with its day.
fn next(s: &State, r: &RecordId) -> El {
    let e = row().gap(8.0).items_center();
    match next_task(&s.db, &r.id) {
        Some(i) => e
            .child(issue_ring(&s.t, i))
            .child(cut(&i.title, BODY, s.t.ink2).min_w(0.0).shrink())
            .children(i.due.as_ref().map(|d| due_text(s, d, META))),
        None => e.child(cut(t!("crm_table.no_next_step"), BODY, s.t.ink3)),
    }
}
fn line(s: &State, r: &RecordId, width: f32) -> El {
    let t = &s.t;
    let cur = s.crm_cur() == r.id;
    let (name, more) = names(s, r);
    let mut e = row()
        .h(ROW)
        .mx(8.0)
        .px(8.0)
        .pl(34.0)
        .gap(10.0)
        .items_center()
        .radius(6.0);
    if cur {
        e = e.fill(t.cursor);
    }
    let who = row().gap(8.0).items_center().grow(1.0).w(0.0).min_w(0.0);
    let who = who
        .child(cut(name, MEDIUM, t.ink).min_w(0.0).shrink())
        .children(lock(t, s.is_private(r)))
        .child(cut(more, BODY, t.ink3).min_w(0.0).shrink());
    e = e.child(who);
    if width >= ROOMY {
        e = e.child(next(s, r).grow(1.0).w(0.0).min_w(0.0));
    }
    e = e.child(row().w(20.0).children(owner(s, r)));
    e = e.children(cur.then(|| tick(t).key("tick")));
    interactive(s, e.role("option").held(t.pressed), r)
}
/// What a row and a card do.
fn interactive(s: &State, e: El, r: &RecordId) -> El {
    let (over, press) = (r.id.clone(), r.clone());
    let e = e
        .key(format!("crm-{}", r.id))
        .label(s.db.record_name(r).unwrap_or_default())
        .on_hover_change(move |s: &mut State, there, tx| {
            tx.instant();
            if there && s.ov.is_none() && s.lift.is_none() {
                s.crm_go_to(&over);
            }
        })
        .on_press(move |s: &mut State, tx: &mut Tx| {
            s.pointer = true;
            tx.instant();
            s.crm_go_to(&press.id);
            s.run_on_row(Act::Crm(CrmAct::Open(press.clone())), tx);
        })
        .focusable(false);
    actions::menu(e, On::Records(vec![r.clone()]))
}
fn board(s: &State, width: f32, all: &[Group]) -> El {
    let open = all.iter().filter(|g| !s.crm_folded(&g.key)).count();
    let room = width - 24.0 - 66.0 * (all.len() - open) as f32;
    let room = (room / open.max(1) as f32 - 8.0).max(COLUMN) - 36.0;
    let column = |(n, g): (usize, &Group)| {
        let mut e = col().key(format!("crm-column-{}", g.key)).radius(8.0);
        if s.crm.lists.aim.as_ref() == Some(&g.key) {
            e = e.fill(s.t.hover);
        }
        // Without a stage there is no deal to move there.
        if !g.key.is_empty() {
            e = takes(e, g.key.clone());
        }
        if s.crm_folded(&g.key) {
            return head(s, g).rail(&s.t, e);
        }
        let (keys, all) = (s.crm_list(), s.crm_list());
        let cards = col()
            .growth(GrowthSpec::default())
            .virtual_rows(
                g.rows.len(),
                CARD,
                move |_: &State, k| format!("crm-{}", keys[n].rows[k].id).into(),
                // The margin of the card becomes part of the row.
                move |s: &State, k| col().child(card(s, &all[n].rows[k], room)),
            )
            .virtual_overscan(0.5, 0.25);
        let cards = scroll(&format!("crm-cards-{}", g.key)).child(cards);
        let stage = s.crm_stage(&g.key);
        let folds = stage.is_none_or(|x| x.kind != StageKind::Open);
        head(s, g).column(&s.t, e, folds, cards)
    };
    columns("crm-board").children(all.iter().enumerate().map(column))
}
/// Lets a deal fall on `e`.
fn takes(e: El, stage: String) -> El {
    let over = stage.clone();
    e.accepts_payload(|s: &State, held| held.is::<String>() && s.lift.is_some())
        .on_payload_hover(move |s: &mut State, h, tx| {
            tx.instant();
            let aim = &mut s.crm.lists.aim;
            if !h.left() {
                *aim = Some(over.clone());
            } else if aim.as_ref() == Some(&over) {
                *aim = None;
            }
        })
        .on_payload_drop_as::<State, String>(move |s, id, _, tx| {
            s.pointer = true;
            tx.instant();
            s.run(act(Do::Drop(id.clone(), stage.clone())), tx);
        })
}
fn card(s: &State, r: &RecordId, room: f32) -> El {
    let t = &s.t;
    let (name, more) = names(s, r);
    let deal = s.db.deal(&r.id).filter(|_| r.kind == CrmKind::Deal);
    let sum = deal.and_then(|d| Some(cash(d.cents?, &d.currency)));
    let under: Vec<String> = [Some(more), sum].into_iter().flatten().collect();
    let under: Vec<&str> = under
        .iter()
        .map(|x| &**x)
        .filter(|x| !x.is_empty())
        .collect();
    let title = para(clamp(&name, room - 28.0, 2.0), MEDIUM, t.ink).max_lines(2);
    let first = row().gap(8.0).items_start();
    let first = first
        .child(title.grow(1.0).min_w(0.0))
        .children(owner(s, r));
    let e = blank_card(t)
        .gap(4.0)
        .child(first)
        .children((!under.is_empty()).then(|| cut(under.join(" · "), num(BODY), t.ink3)))
        .child(next(s, r));
    let edge = if s.crm_cur() == r.id {
        t.accent.mark
    } else {
        t.line
    };
    let e = e.border(1.0, edge);
    let e = match deal {
        Some(_) => lifts(s, e, &r.id),
        None => e,
    };
    interactive(s, e, r)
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
/// Two sheets that copy what stands beside them.
pub(super) fn copy_button(t: &Tokens, words: String) -> El {
    let e = row()
        .size(24.0, 24.0)
        .items_center()
        .justify_center()
        .radius(6.0)
        .hover_fill(t.hover)
        .child(ic(&icons::COPY, 14.0, t.ink3))
        .role("button")
        .label(t!("crm_bring.copy", words = words));
    focusable(tip(e, t!("inbox.copy")).on_press(copy_it(words)), t)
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
