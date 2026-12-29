//! The lists of contacts, companies and deals: tabs of views, a table whose first column stays, cells
//! that are changed where they stand, and the dialogs of all that. The board is in `crm_board`.
use super::issues::{TIGHT, layouts, lifts};
use super::motion::Held as _;
use super::overlays::{clear, dialog, foot, leave, typed_in};
use super::widgets::*;
use super::{Room, crm_board, crm_rules};
use crate::actions::{self, On};
use crate::icons;
use crate::model::*;
use crate::state::crm::CrmAct;
use crate::state::crm_lists::entry::{self, Choice, Entry, Look, cash, field_name, picks, several};
use crate::state::crm_lists::{Do, For, Held, List, Sheet, currency_of};
use crate::state::crm_rules::{Do as Filter, now, strayed};
use crate::state::{Act, Screen, State};
use rune::{Align, El, GrowthSpec, Phase, Side as Edge, TextEdit, Tx, col, el, row, text_input};
use std::rc::Rc;
use std::sync::Arc;
use zack_i18n::worded;
use zack_proto::CrmLayout;
use zack_proto::crm_fields::{Holds, Known, Points};
use zack_proto::rules::{Record, Value as Is};

/// A row with the line below it.
const ROW: f32 = 37.0;
const HEAD: f32 = 32.0;
/// The box at the left of the first column.
const BOX: f32 = 36.0;
/// From here on the tools of the header have their names.
const NAMED: f32 = 1080.0;

pub(super) fn act(a: Do) -> Act {
    Act::Crm(CrmAct::Lists(a))
}

pub fn view(s: &State, room: Room) -> El {
    let list = s.crm_list();
    let width = room.list();
    let board = s.crm_board();
    let all = match list.of {
        CrmKind::Contact => s.db.contacts.len(),
        CrmKind::Company => s.db.companies.len(),
        _ => s.db.deals.len(),
    };
    let body = if all == 0 {
        scroll("crm-table").child(nothing_yet(s, list.of))
    } else if board && !list.columns.is_empty() {
        crm_board::view(s, width, &list)
    } else if list.rows.is_empty() {
        scroll("crm-table").child(nothing_fits(s))
    } else {
        table(s, width, list.clone())
    };
    col()
        .grow(1.0)
        .min_h(0.0)
        .child(top(s, width, &list).mr(room.covered))
        .child(tabs(s, width).mr(room.covered))
        .children(crm_rules::bar(s, room))
        .child(add_line(s, width).mr(room.covered))
        .child(body.mr(room.covered))
        .children(offered(s))
        .children((!s.crm.lists.sel.is_empty()).then(|| bulk(s, list.of, width, room.covered)))
}

// ── The header ─────────────────────────────────────────────────────────────

fn title(of: CrmKind) -> &'static str {
    match of {
        CrmKind::Company => t!("crm_app.companies"),
        CrmKind::Deal => t!("crm_app.deals"),
        _ => t!("crm_app.contacts"),
    }
}
fn new_words(of: CrmKind) -> &'static str {
    match of {
        CrmKind::Company => t!("crm_app.new_company"),
        CrmKind::Deal => t!("crm_app.new_deal"),
        _ => t!("crm_app.new_contact"),
    }
}
/// What it is, how many there are and what they are worth.
fn top(s: &State, width: f32, list: &List) -> El {
    let t = &s.t;
    // Half a sum is a wrong one, so a sum without room is left out.
    let room = width - if width < TIGHT { 250.0 } else { 460.0 };
    let mut said = list.rows.len().to_string();
    for sum in &list.sums {
        let more = format!("{said} · {}", cash(sum.cents, &sum.currency));
        if rune::text::measure(&more, &[], num(META), None).0 > room {
            break;
        }
        said = more;
    }
    let find = text_input(&s.crm.lists.find, BODY)
        .key("crm-find")
        .label(t!("phone.search"))
        .placeholder(t!("phone.search"), t.ink3)
        .color(t.ink)
        .on_edit(|s: &mut State| &mut s.crm.lists.find)
        .on_input_change(|s: &mut State, _| s.crm_found());
    let on = s.crm.lists.find.focused;
    let find = row()
        .h(28.0)
        .w(if width < TIGHT { 120.0 } else { 200.0 })
        .px(8.0)
        .gap(6.0)
        .items_center()
        .radius(6.0)
        .fill(t.field)
        .border(1.0, if on { t.accent.mark } else { t.line2 })
        .child(ic(&icons::SEARCH, 14.0, t.ink3))
        .child(find.grow(1.0).min_w(0.0));
    let new = act_new(list.of);
    let new = match width < 640.0 {
        true => icon_button(t, &icons::PLUS, &format!("{}, N", new_words(list.of)), new),
        false => button(
            t,
            Kind::Primary,
            Some(&icons::PLUS),
            new_words(list.of),
            "N",
            new,
        ),
    };
    head(t)
        .pr(16.0)
        .border_sides([0.0; 4], t.line)
        .child(txt(title(list.of), BOLD, t.ink).role("heading"))
        .child(
            cut(said, num(META), t.ink3)
                .key("crm-sums")
                .min_w(0.0)
                .shrink(),
        )
        .child(gap())
        .child(find)
        .child(new.key("crm-new"))
}
fn act_new(of: CrmKind) -> Act {
    Act::Crm(CrmAct::New(of))
}
/// A tool of the header: its icon, and its name where there is room.
fn tool(s: &State, key: &str, icon: &'static rune::Icon, name: &str, words: bool, a: Do) -> El {
    match words {
        true => button(&s.t, Kind::Quiet, Some(icon), name, "", act(a)).key(key),
        false => icon_button(&s.t, icon, name, act(a)).key(key),
    }
}
fn tabs(s: &State, width: f32) -> El {
    let t = &s.t;
    let words = width >= NAMED;
    let board = s.crm_board();
    let mut tools: Vec<El> = vec![];
    let lines = s.db.open_pipelines().count();
    if s.crm_kind() == CrmKind::Deal && lines > 1 {
        let line = s.crm_pipeline();
        let name = line.map_or(t!("crm_table.all_pipelines"), |p| &p.name);
        let e = row()
            .key("crm-pipeline")
            .h(28.0)
            .max_w(if words { 180.0 } else { 110.0 })
            .px(8.0)
            .gap(6.0)
            .items_center()
            .radius(6.0)
            .hover_fill(t.hover)
            .child(cut(name, MEDIUM, t.ink2))
            .child(ic(&icons::DOWN, 12.0, t.ink3))
            .role("button")
            .label(name)
            .on_press(on(act(Do::PipelineMenu)));
        tools.push(focusable(e, t));
    }
    tools.push(crm_rules::button(s, words));
    let sort = s.crm_sort().first();
    let ground = s.crm_ground();
    let sorted = sort.and_then(|x| ground.find(s.crm_kind(), &x.field));
    // The order that is on says itself what it is.
    let name = sorted.map_or(t!("actions.sort"), |f| field_name(&f));
    let icon = match sort.map(|x| x.down == Some(true)) {
        None => &icons::SORT,
        Some(true) => &icons::ARROWDOWN,
        Some(false) => &icons::ARROWUP,
    };
    tools.push(tool(s, "crm-sort", icon, name, words, Do::SortMenu));
    // On a board it is what the cards show besides.
    if !board || !s.crm_column_offers().is_empty() {
        let name = match board {
            true => t!("crm_table.on_cards"),
            false => t!("crm_table.columns"),
        };
        tools.push(tool(
            s,
            "crm-columns",
            &icons::SLIDERS,
            name,
            words,
            Do::Columns,
        ));
    }
    let part = |i, name: &str, layout| {
        let now = board == (layout == CrmLayout::Board);
        let ink = if now { t.ink } else { t.ink3 };
        let a = act(Do::Layout(layout));
        (Some(ic(i, 14.0, ink)), name.to_string(), now, a)
    };
    let parts = vec![
        part(&icons::LIST, t!("contacts.list"), CrmLayout::List),
        part(&icons::BOARD, t!("contacts.board"), CrmLayout::Board),
    ];
    tools.extend(layouts(s, false, words, parts));

    let now = s.crm_tab();
    let all = s.crm_tabs().into_iter();
    let all: Vec<_> = all
        .map(|(id, name)| (name.to_owned(), id == now, act(Do::Tab(id.into()))))
        .collect();
    let used = match (words, tools.len()) {
        (true, n) => 150.0 + 104.0 * (n as f32 - 1.0),
        (false, n) => 72.0 + 34.0 * (n as f32 - 1.0),
    };
    let left = (width - 32.0 - used - 76.0).max(96.0);
    let [_, strip] = tab_strip(t, all, left);
    let mut views = vec![strip.ml(-9.0)];
    // Another filter has its own row for that.
    let strayed = strayed(s, s.crm_kind());
    if s.crm_changed() && !strayed {
        let name = t!("linear-lists.save_view");
        let save = match width < 640.0 {
            true => icon_button(t, &icons::CHECK, name, act(Do::TabMenu)),
            false => ghost(t, name, t.ink2, act(Do::TabMenu)),
        };
        views.push(save.key("crm-view-menu"));
    } else if s.crm_view().is_some() {
        let name = t!("linear-lists.this_view");
        let more = icon_button(t, &icons::MORE, name, act(Do::TabMenu));
        views.push(more.key("crm-view-menu"));
    }
    if !s.crm_changed() && !strayed {
        let name = t!("crm_table.new_view");
        let new = Filter::Save.into();
        views.push(icon_button(t, &icons::PLUS, name, new).key("crm-view-new"));
    }
    row()
        .h(40.0)
        .px(16.0)
        .gap(4.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .children(views)
        .child(gap())
        .children(tools)
}

/// One line of typing adds one, several pasted ones add one each.
fn add_line(s: &State, width: f32) -> El {
    let t = &s.t;
    let of = s.crm_kind();
    let local = &s.crm.lists;
    let hint = match (width < TIGHT + 100.0, of) {
        (true, of) => new_words(of),
        (_, CrmKind::Company) => t!("crm_table.add_company_hint"),
        (_, CrmKind::Deal) => t!("crm_table.add_deal_hint"),
        _ => t!("crm_table.add_contact_hint"),
    };
    let input = text_input(&local.add, BODY)
        .key("crm-line")
        .label(new_words(of))
        .placeholder(hint, t.ink3)
        .color(t.ink)
        .wrap()
        .max_h(160.0)
        .on_edit(|s: &mut State| &mut s.crm.lists.add)
        .on_input_change(|s: &mut State, _| s.crm_add_typed())
        .on_submit(on(act(Do::Add)));
    let mut e = row()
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
        e = e.child(
            cut(there, MEDIUM, t.needs.ink)
                .key("crm-already")
                .role("status"),
        );
        if !sure {
            let name = t!("crm_table.add_anyway");
            e = e.child(ghost(t, name, t.ink2, act(Do::AddAnyway)).key("crm-anyway"));
        }
        let open = button(
            t,
            Kind::Secondary,
            None,
            t!("actions.open"),
            "ret",
            act(Do::Add),
        );
        return e.child(open);
    }
    if typed {
        e = e.children(caps(t, "ret", false));
    } else if !local.add.focused {
        e = e.children(caps(t, "N", false));
    }
    if typed || local.add.focused {
        let name = t!("crm_table.more_fields");
        // The caret stays where it is, or the line would jump under the pointer.
        let more =
            icon_button(t, &icons::MORE, name, act(Do::Longer)).preserve_focus_on_press(true);
        e = e.child(more.key("crm-longer"));
    }
    e
}

// ── Nothing there ──────────────────────────────────────────────────────────

fn nothing_yet(s: &State, of: CrmKind) -> El {
    let t = &s.t;
    let (title, body) = match of {
        CrmKind::Company => (
            t!("crm_table.no_companies"),
            t!("crm_table.no_companies_why"),
        ),
        CrmKind::Deal => (t!("crm_table.no_deals"), t!("crm_table.no_deals_why")),
        _ => (
            t!("contacts.no_contacts_yet"),
            t!("crm_table.no_contacts_why"),
        ),
    };
    let add = button(t, Kind::Primary, None, new_words(of), "N", act_new(of));
    let bring = Act::Go(Screen::CrmImport);
    let bring = button(
        t,
        Kind::Secondary,
        None,
        t!("crm_table.bring_in"),
        "",
        bring,
    );
    let both = row()
        .gap(8.0)
        .flex_wrap()
        .justify_center()
        .child(add.key("crm-empty-add"))
        .child(bring.key("crm-empty-bring"));
    empty(t, title, body, Some(both))
}
fn nothing_fits(s: &State) -> El {
    let t = &s.t;
    let found = !s.crm.lists.find.text.trim().is_empty();
    let more = (found || now(s, s.crm_kind()).is_some()).then(|| {
        let name = t!("crm_table.show_all");
        button(t, Kind::Secondary, None, name, "", act(Do::ShowAll)).key("crm-show-all")
    });
    let body = match found {
        true => t!("crm_table.nothing_found"),
        false => t!("crm_table.nothing_in_view"),
    };
    empty(t, t!("crm_table.nothing_here"), body, more)
}

// ── The table ──────────────────────────────────────────────────────────────

/// The names of the columns with their widths, for the rows.
type Columns = Rc<[(String, f32)]>;

fn columns(s: &State, width: f32) -> Columns {
    let all = s.crm_columns().into_iter().enumerate().map(|(n, c)| {
        let mut wide = s.crm_wide(&c);
        if n == 0 {
            // Next to the column that stays there is always room for another one.
            wide = wide.min((width * 0.62).max(150.0)) + BOX;
        }
        (c, wide)
    });
    all.collect()
}
fn table(s: &State, width: f32, list: Arc<List>) -> El {
    let columns = columns(s, width);
    let wide = columns.iter().map(|c| c.1).sum::<f32>().max(width);
    let (keys, cells) = (list.clone(), columns.clone());
    let of = list.rows.len();
    let rows = col()
        .key("crm-rows")
        .w(wide)
        .growth(GrowthSpec::default())
        .virtual_rows(
            of,
            ROW,
            move |s: &State, n| {
                let id = keys.rows.get(n).map_or("", |n| keys.id(&s.db, *n));
                format!("crm-{id}").into()
            },
            move |s: &State, n| {
                let at = list.rows.get(n).copied();
                let record = at.and_then(|n| Some((n, list.record(&s.db, n)?)));
                record.map_or_else(el, |(n, r)| line(s, list.id(&s.db, n), r, &cells, wide))
            },
        )
        .scroll_anchor_off_top()
        .virtual_overscan(0.5, 0.25)
        .virtual_row_set_pos(move |n| Some((n + 1, Some(of))));
    col()
        .key("crm-table")
        .grow(1.0)
        .min_h(0.0)
        .min_w(0.0)
        .scroll_xy()
        // A row that is brought into view stops below the header and beside the first column.
        .scroll_margin(HEAD)
        .role("grid")
        .label(title(s.crm_kind()))
        .pb(72.0)
        .child(heads(s, &columns, wide))
        .child(rows)
}
/// The color below a cell that covers others: never see-through.
fn ground(s: &State, e: El) -> El {
    let t = &s.t;
    match t.glass() {
        true => e.fill(t.panel_solid),
        false => e.fill(t.group),
    }
}
fn heads(s: &State, columns: &Columns, wide: f32) -> El {
    let t = &s.t;
    let of = s.crm_kind();
    let known = s.crm_ground();
    let sort = s.crm_sort().first();
    let held = s.crm.lists.held;
    let widths: Rc<[f32]> = columns.iter().map(|c| c.1).collect();
    let all = columns.iter().enumerate().map(|(n, (name, w))| {
        let field = known.find(of, name);
        let words = field.map_or("", |f| field_name(&f));
        let right = field.is_some_and(|f| number(f.holds()));
        let mut e = row()
            .key(format!("crm-head-{name}"))
            .w(*w)
            // The line below stays in sight.
            .h(HEAD - 1.0)
            .items_center()
            .hover_fill(t.hover);
        if n == 0 {
            e = e.child(pick_all(s));
        }
        let mut inner = row().grow(1.0).min_w(0.0).px(8.0).gap(4.0).items_center();
        if right {
            inner = inner.justify_end();
        }
        inner = inner.child(cut(words, META_M, t.ink3));
        let on = sort.filter(|x| *x.field == **name);
        if let Some(on) = on {
            let down = on.down == Some(true);
            let icon = if down {
                &icons::ARROWDOWN
            } else {
                &icons::ARROWUP
            };
            inner = inner.child(ic(icon, 12.0, t.ink2));
        }
        let e = e.child(inner).child(edge(s, name, *w, n));
        let e = held_head(s, e, held, n);
        let e = drags(
            e,
            name.clone(),
            n,
            widths.clone(),
            field.is_some_and(|f| f.sorts()),
        );
        let menu = act(Do::HeadMenu(name.clone()));
        let e = e
            .on_secondary_press(move |s: &mut State, _, tx: &mut Tx| {
                s.pointer = true;
                tx.instant();
                s.run(menu.clone(), tx);
            })
            .role("columnheader")
            .label(words);
        match n {
            0 => ground(s, e).sticky_left(0.0).paint_order(2),
            _ => e,
        }
    });
    let all: Vec<El> = all.collect();
    ground(s, row())
        .key("crm-heads")
        .w(wide)
        .h(HEAD)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .sticky_top(0.0)
        .paint_order(3)
        .children(all)
}
fn number(holds: Holds) -> bool {
    matches!(holds, Holds::Money | Holds::Number | Holds::Percent)
}
/// How a header looks while one is in the hand: itself, and the place where it would go.
fn held_head(s: &State, e: El, held: Option<Held>, n: usize) -> El {
    let t = &s.t;
    let Some(h) = held else { return e };
    if h.column == n {
        let e = e.fill(t.selected).opacity(if h.away { 0.35 } else { 0.8 });
        return match h.away {
            true => e.help(t!("crm_table.let_go_to_hide")),
            false => e,
        };
    }
    if h.to != n || h.away {
        return e;
    }
    let line = el().w(2.0).fill(t.accent.mark).inert();
    let right = h.to > h.column;
    let (left, right) = match right {
        true => (None, Some(-1.0)),
        false => (Some(-1.0), None),
    };
    e.child(line.pin(left, Some(4.0), right, Some(4.0)))
}
/// A press sorts, a drag to the side moves the column, and one that is pulled out of the header goes.
fn drags(e: El, name: String, n: usize, widths: Rc<[f32]>, sorts: bool) -> El {
    /// So far below, the column is let go for good.
    const AWAY: f32 = 56.0;
    e.on_drag(move |s: &mut State, d, tx: &mut Tx| {
        let far = d.dx.abs() > 4.0 || d.dy.abs() > 4.0;
        let end = d.phase == Phase::Up;
        if n > 0 && (far || s.crm.lists.held.is_some()) {
            // The middle of the column decides where it goes.
            let left = |n: usize| widths[..n].iter().sum::<f32>();
            let middle = left(n) + widths[n] / 2.0 + d.dx;
            let to = (1..widths.len()).rfind(|k| left(*k) <= middle).unwrap_or(1);
            s.crm.lists.held = Some(Held {
                column: n,
                to,
                dx: d.dx,
                away: d.dy > AWAY,
            });
        }
        if !end {
            return;
        }
        let held = s.crm.lists.held.take();
        if d.cancelled || d.escaped {
            return;
        }
        s.pointer = true;
        tx.instant();
        match held {
            Some(h) if h.away => s.run(act(Do::Column(name.clone())), tx),
            Some(h) if h.to != n => s.run(act(Do::ColumnTo(name.clone(), h.to)), tx),
            None if sorts && !far => s.run(act(Do::Sort(name.clone())), tx),
            _ => {}
        }
    })
}
/// The right edge of a header makes its column wider or narrower.
fn edge(s: &State, name: &str, wide: f32, n: usize) -> El {
    let name = name.to_owned();
    let wide = if n == 0 { wide - BOX } else { wide };
    let key = format!("crm-edge-{name}");
    row()
        .key(key)
        .pin(None, Some(0.0), Some(-1.0), Some(0.0))
        .w(9.0)
        .justify_end()
        .items_center()
        .hover_group()
        .cursor(rune::Cursor::ResizeEw)
        .child(
            el().w(1.0)
                .h(16.0)
                .fill(s.t.line2)
                .group_fill(s.t.accent.mark),
        )
        .on_drag(move |s: &mut State, d, tx: &mut Tx| {
            if d.phase == Phase::Down {
                d.data = wide;
            }
            let back = d.cancelled || d.escaped;
            s.set_crm_wide(&name, if back { d.data } else { d.data + d.dx });
            tx.instant();
            if d.phase == Phase::Up {
                s.keep_crm_wide();
            }
        })
}
/// The box above all boxes.
fn pick_all(s: &State) -> El {
    let t = &s.t;
    let (some, all) = (s.crm.lists.sel.len(), s.crm_list().rows.len());
    let e = row()
        .key("crm-pick-all")
        .w(BOX)
        .h(HEAD)
        .items_center()
        .justify_center()
        .hover_group()
        .child(checkbox(t, some > 0 && some == all))
        .role("checkbox")
        .checked(some > 0 && some == all)
        .label(t!("crm_table.select_all"))
        .on_press(on(act(Do::PickAll)));
    focusable(e, t)
}

fn line(s: &State, id: &str, record: Record<'_>, columns: &Columns, wide: f32) -> El {
    let t = &s.t;
    let of = record.kind();
    let known = s.crm_ground();
    let others = Look(&s.db);
    // The record and what it is read with live as long as this row is built.
    let seen = s.crm_seen(&known, &others);
    let local = &s.crm.lists;
    let (cur, sel) = (s.crm_cur() == id, local.sel.contains(id));
    let open = s.peeked().is_some_and(|r| r.id == id);
    let over = |e: El| match (sel, cur || open) {
        (true, _) => e.fill(t.accent.tint),
        (_, true) => e.fill(t.cursor),
        _ => e,
    };
    let currency = match record {
        Record::Company(_) => None,
        _ => Some(currency_of(s, record)),
    };
    let first = columns.first().map_or(0.0, |c| c.1);
    let cells = columns.iter().enumerate().map(|(n, (name, w))| {
        let mut e = row()
            .key(format!("cell-{id}-{name}"))
            .w(*w)
            .h(ROW - 1.0)
            .items_center();
        let Some(field) = known.find(of, name) else {
            return e;
        };
        if n == 0 {
            e = e.child(pick(s, id, cur || sel || !local.sel.is_empty()));
        }
        let typing = local.cell.as_ref();
        let typing = typing.filter(|c| c.on.id == id && c.entry.field == **name);
        let value = record.value(field, &seen);
        let money = currency.or_else(|| {
            let kind = match &**name {
                "won" => StageKind::Won,
                _ => StageKind::Open,
            };
            entry::largest(&s.db, id, kind).map(|x| x.0)
        });
        let money = money.unwrap_or(s.db.currency());
        let inner = row().grow(1.0).min_w(0.0).h(ROW - 1.0).items_center();
        let inner = match typing {
            Some(c) => inner.child(editor(s, &c.entry, &field)),
            None => {
                let right = if number(field.holds()) {
                    inner.justify_end()
                } else {
                    inner
                };
                right
                    .px(8.0)
                    .gap(6.0)
                    .child(shown(s, record, &field, &value, money))
            }
        };
        // Keys go from cell to cell, and there it stands.
        let here = cur && local.col_shown && local.col == n && typing.is_none() && !s.pointer;
        let inner = match here {
            true => inner.radius(4.0).border(1.0, t.accent.mark),
            false => inner,
        };
        let words = format!(
            "{}: {}",
            field_name(&field),
            s.crm_words(&field, &value, money)
        );
        e = e.child(inner).role("gridcell").label(words);
        if n > 0 && (here || typing.is_some()) {
            // The cell and as much room before it as the name covers. Brought into view as one,
            // the cell never stops below the name.
            let reach = el().key("crm-reach").inert();
            e = e.child(reach.pin(Some(-first), Some(0.0), Some(0.0), Some(0.0)));
        }
        if typing.is_none() {
            let (once, twice, column) = (id.to_owned(), id.to_owned(), name.clone());
            e = e
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    s.crm.lists.col = n;
                    s.crm_press(&once, tx);
                })
                .on_double_press(move |s: &mut State, tx: &mut Tx| {
                    s.crm_press_twice(&twice, &column, tx);
                })
                .focusable(false);
        }
        match n {
            // What scrolls below it does not shine through.
            0 => ground(s, row().w(*w).h(ROW - 1.0))
                .child(over(e))
                .sticky_left(0.0)
                .paint_order(1),
            _ => e,
        }
    });
    let cells: Vec<El> = cells.collect();
    let (hover, press) = (id.to_owned(), id.to_owned());
    let e = over(row())
        .w(wide)
        .h(ROW)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .role("row")
        .checked(sel)
        .children(cells)
        .on_hover_change(move |s: &mut State, on, tx| {
            tx.instant();
            if on && s.ov.is_none() && s.lift.is_none() && s.crm.lists.cell.is_none() {
                s.crm_go_to(&hover);
            }
        })
        .on_press(move |s: &mut State, tx: &mut Tx| s.crm_press(&press, tx))
        .focusable(false);
    actions::menu(e, On::Records(vec![RecordId::new(of, id)]))
}
/// The box that selects a row. The room around it takes the press as well.
pub(super) fn pick(s: &State, id: &str, shown: bool) -> El {
    let (t, sel) = (&s.t, s.crm.lists.sel.contains(id));
    let own = id.to_owned();
    let name = s.db.record_name(&RecordId::new(s.crm_kind(), id));
    let e = row()
        .key(format!("crm-pick-{id}"))
        .w(BOX)
        .h(ROW - 1.0)
        .items_center()
        .justify_center()
        .children(shown.then(|| checkbox(t, sel).key(format!("crm-box-{id}"))))
        .role("checkbox")
        .checked(sel)
        .label(t!("crm_table.select", name = name.unwrap_or_default()))
        .on_press(move |s: &mut State, tx: &mut Tx| {
            s.pointer = true;
            tx.instant();
            let own = own.clone();
            let a = if tx.mods().shift {
                Do::PickTo(own)
            } else {
                Do::Pick(own)
            };
            s.run(act(a), tx);
        });
    if shown {
        focusable(e, t)
    } else {
        e.focusable(false)
    }
}

// ── A value ────────────────────────────────────────────────────────────────

/// Where a deal stands: how far it is, or how it ended.
pub(super) fn stage_ring(s: &State, stage: &DealStage) -> El {
    match stage.kind {
        StageKind::Open => progress_ring(&s.t, stage.probability.into(), 100),
        StageKind::Won => stage_mark(&s.t, Stage::Won),
        StageKind::Lost => stage_mark(&s.t, Stage::Lost),
    }
}
/// The way of a deal through its open stages, as small steps.
fn steps(s: &State, stage: &DealStage) -> El {
    let t = &s.t;
    let ground = s.crm_ground();
    let mut lines = ground.pipelines.iter();
    let line = lines.find(|p| p.stages.iter().any(|x| x.id == stage.id));
    let open = line.into_iter().flat_map(|p| &p.stages);
    let open = open.filter(|x| x.kind == StageKind::Open);
    let open: Vec<_> = open.map(|x| x.id).collect();
    let Some(at) = open.iter().position(|id| *id == stage.id) else {
        return stage_ring(s, stage);
    };
    let wide = (44.0 / open.len() as f32 - 2.0).clamp(2.0, 8.0);
    let step = |n| {
        let ink = if n <= at { t.progress } else { t.plate };
        el().size(wide, 5.0).radius(1.5).fill(ink)
    };
    row()
        .gap(2.0)
        .items_center()
        .children((0..open.len()).map(step))
        .role("image")
        .label(t!("crm_table.step", n = at + 1, of = open.len()))
}
/// The closing day of a deal is late once it has passed and the deal is still open.
pub(super) fn is_late(s: &State, record: Record<'_>, field: &str, day: chrono::NaiveDate) -> bool {
    let waits = match (record, field) {
        (Record::Deal(d), "close_on") => {
            let stage = s.db.deal_stage(d);
            stage.is_some_and(|x| x.kind == StageKind::Open)
        }
        (_, field) => matches!(field, "next_task" | "next_on" | "due_on"),
    };
    waits && day < s.today()
}
/// A value as it stands in its cell. Also for other lists of records.
pub(super) fn shown(s: &State, r: Record<'_>, field: &Known, value: &Is, currency: &str) -> El {
    let t = &s.t;
    let name = field.name();
    if &*name == "name" || &*name == "title" {
        let hidden = match r {
            Record::Contact(c) => c.scope == zack_proto::Scope::Private,
            Record::Company(c) => c.scope == zack_proto::Scope::Private,
            Record::Deal(d) => d.scope == zack_proto::Scope::Private,
            Record::Task(_) => false,
        };
        let words = s.crm_words(field, value, currency);
        let e = row().gap(6.0).min_w(0.0).shrink().items_center();
        return e.child(cut(words, MEDIUM, t.ink)).children(lock(t, hidden));
    }
    let person = |id: &Id| {
        let who = s.db.person_of(Some(*id));
        let name = s.db.name(&who).to_owned();
        row()
            .gap(6.0)
            .min_w(0.0)
            .shrink()
            .items_center()
            .child(badge(s, &who))
            .child(cut(name, BODY, t.ink2))
    };
    match (field.holds(), value) {
        (_, v) if v.is_empty() => match (r, &*name) {
            // An older program wrote only the name of the company.
            (Record::Contact(c), "companies") => {
                cut(c.company.clone().unwrap_or_default(), BODY, t.ink3)
            }
            _ => el(),
        },
        (Holds::One(Points::Person), Is::Id(id)) => person(id),
        (Holds::One(Points::Stage), Is::Id(id)) => {
            let ground = s.crm_ground();
            let Some(stage) = ground.stage(*id) else {
                return el();
            };
            row()
                .gap(8.0)
                .min_w(0.0)
                .shrink()
                .items_center()
                .child(steps(s, stage))
                .child(cut(&*stage.name, BODY, t.ink2))
        }
        (Holds::Many(Points::Label), Is::Ids(_)) | (Holds::Choices, Is::Keys(_)) => {
            let words = s.crm_words(field, value, currency);
            let all = words.split(", ").map(|w| tag(t, w));
            row().gap(4.0).min_w(0.0).shrink().children(all)
        }
        (Holds::Choice, Is::Key(_)) => row()
            .min_w(0.0)
            .shrink()
            .child(tag(t, &s.crm_words(field, value, currency))),
        (Holds::Many(_), Is::Ids(all)) if all.len() > 1 => {
            let words = s.crm_words(field, &Is::Ids(&all[..1]), currency);
            row()
                .gap(6.0)
                .min_w(0.0)
                .shrink()
                .items_center()
                .child(cut(words, BODY, t.ink2))
                .child(txt(format!("+{}", all.len() - 1), num(META), t.ink3))
        }
        (_, Is::Day(day)) => {
            let ink = match is_late(s, r, &name, *day) {
                true => t.needs.ink,
                false => t.ink2,
            };
            cut(s.crm_words(field, value, currency), num(BODY), ink)
        }
        // How long ago says more than a day, as long as it is not when something began.
        (_, Is::Moment(at)) if matches!(&*name, "last" | "contacted") => {
            cut(worded(&s.since(Some(*at))), num(BODY), t.ink3)
        }
        (holds, _) => {
            let style = if number(holds) { num(BODY) } else { BODY };
            cut(s.crm_words(field, value, currency), style, t.ink2)
        }
    }
}

// ── Typing in a cell ───────────────────────────────────────────────────────

fn editor(s: &State, e: &Entry, field: &Known) -> El {
    let t = &s.t;
    let holds = field.holds();
    let hint = match (picks(holds), e.value.is_null()) {
        (true, false) if !several(holds) => {
            // What is there stands behind the caret until somebody types.
            let now = s.crm_offers().into_iter().find(|c| c.on);
            now.map_or_else(|| t!("phone.search").to_owned(), |c| c.text)
        }
        (true, _) => t!("phone.search").to_owned(),
        _ => field_name(field).to_owned(),
    };
    let own = s.crm.lists.cell.as_ref().map(|c| c.at());
    let own = own.unwrap_or_default();
    let input = text_input(&e.text, BODY)
        .key("crm-cell")
        .label(field_name(field))
        .placeholder(clear(&hint), t.ink3)
        .color(t.ink)
        .on_edit_opt(|s: &mut State| Some(&mut s.crm.lists.cell.as_mut()?.entry.text))
        .on_input_change(|s: &mut State, _| {
            if let Some(c) = &mut s.crm.lists.cell {
                (c.entry.at, c.entry.wrong) = (0, None);
            }
        })
        .on_focus_change(move |s: &mut State, there, tx| {
            // Somebody pressed somewhere else. What was typed is meant.
            if !there && s.ov.is_none() {
                tx.instant();
                s.leave_crm_cell(&own);
            }
        });
    let ink = if e.wrong.is_some() {
        t.needs.ink
    } else {
        t.accent.mark
    };
    row()
        .grow(1.0)
        .min_w(0.0)
        .h(ROW - 5.0)
        .px(7.0)
        .items_center()
        .radius(5.0)
        .fill(t.field)
        .border(1.0, ink)
        .child(input.grow(1.0).min_w(0.0))
}
/// What can be picked for the cell somebody types in, or why the words in it mean nothing.
fn offered(s: &State) -> Option<El> {
    let t = &s.t;
    let cell = s.crm.lists.cell.as_ref()?;
    let e = &cell.entry;
    let body = match e.wrong {
        Some(why) => col().child(para(why, BODY, t.needs.ink).px(8.0).py(6.0)),
        None => {
            let all = s.crm_offers();
            if all.is_empty() {
                return None;
            }
            offers(s, all, e.at, |at| Do::Take(at))
        }
    };
    let list = overlay(t, body.w(260.0).padding(4.0)).key("crm-offers");
    let anchor = format!("cell-{}-{}", cell.on.id, e.field);
    let list = solid(list).anchored(anchor, Edge::Bottom, Align::Start, 2.0);
    Some(list.paint_order(30))
}
fn offers(s: &State, all: Vec<Choice>, at: usize, take: impl Fn(usize) -> Do) -> El {
    let t = &s.t;
    let rows = all.into_iter().enumerate().map(|(n, c)| {
        let e = row().h(30.0).px(8.0).gap(10.0).items_center().radius(6.0);
        let e = match n == at {
            true => e.fill(t.selected),
            false => e.hover_fill(t.hover),
        };
        let e = e
            .children(glyph(s, &c.glyph))
            .child(cut(&c.text, BODY, t.ink).grow(1.0).min_w(0.0));
        let e = match c.on {
            true => e.child(ic(&icons::CHECK, 14.0, t.ink3)),
            false => e,
        };
        e.key(format!("crm-offer-{n}"))
            .role("option")
            .label(c.text)
            .checked(c.on)
            .preserve_focus_on_press(true)
            .on_press(on(act(take(n))))
    });
    pane("crm-offered")
        .max_h(280.0)
        .role("listbox")
        .children(rows)
}

// ── Several at once ────────────────────────────────────────────────────────

fn bulk(s: &State, of: CrmKind, width: f32, covered: f32) -> El {
    let t = &s.t;
    let all: Vec<_> = s
        .crm
        .lists
        .sel
        .iter()
        .map(|id| RecordId::new(of, &**id))
        .collect();
    let known = s.crm_ground();
    let small = width < TIGHT;
    let one = |icon, field: &'static str| {
        let name = known.find(of, field).map_or("", |f| field_name(&f));
        let a = act(Do::Ask(field, all.clone()));
        let e = match small {
            true => icon_button(t, icon, name, a),
            false => button(t, Kind::Quiet, None, name, "", a),
        };
        e.key(format!("crm-bulk-{field}"))
    };
    let mut bar = row()
        .key("crm-bulk")
        .h(44.0)
        .pl(14.0)
        .pr(8.0)
        .gap(4.0)
        .items_center()
        .role("toolbar")
        .label(t!("issues.selection"))
        .child(txt(t!("linear-lists.selected", n = all.len()), num(BOLD), t.ink).mr(6.0))
        .child(one(&icons::USER, "owner"));
    bar = match of {
        CrmKind::Deal => bar.child(one(&icons::DEAL, "stage")),
        _ => bar.child(one(&icons::SIGNAL, "lifecycle")),
    };
    if !s.db.labels.is_empty() {
        bar = bar.child(one(&icons::TAG, "labels"));
    }
    let gone = Act::Crm(CrmAct::Archive(all));
    let bar = bar
        .child(icon_button(t, &icons::ARCHIVE, t!("contacts.remove"), gone).key("crm-bulk-remove"))
        .child(icon_button(
            t,
            &icons::X,
            t!("issues.clear_selection_esc"),
            act(Do::Unpick),
        ));
    row()
        .pin(Some(0.0), None, Some(covered), Some(16.0))
        .justify_center()
        .raise()
        .child(sheen(t, solid(overlay(t, bar))))
}

// ── Dialogs ────────────────────────────────────────────────────────────────

/// A dialog of this screen.
pub(super) fn sheet(s: &State, size: (f32, f32), sheet: &Sheet) -> El {
    match sheet {
        Sheet::Form => form(s, size),
        Sheet::View => naming(s, size),
        Sheet::Columns => choose(s),
    }
}
/// A longer form for a new record, or what a stage needs before a deal can go there.
fn form(s: &State, size: (f32, f32)) -> El {
    let t = &s.t;
    let Some(form) = &s.crm.lists.form else {
        return el();
    };
    let kind = s.crm_form_kind();
    let known = s.crm_ground();
    let (title, why, done) = match &form.what {
        For::New(kind) => (new_words(*kind).to_owned(), None, t!("linear-edit.add")),
        For::Stage(to) => {
            let stage = to.stage.parse().ok().and_then(|id| known.stage(id));
            let stage = stage.map_or("", |x| &x.name);
            let first = to.ids.first().and_then(|id| s.db.deal(id));
            let what = match to.ids.len() {
                1 => first.map_or(String::new(), |d| d.name.clone()),
                n => tn!("crm_table.deals", n),
            };
            let title = t!("crm_table.move_to", stage = stage);
            (title, Some(what), t!("crm_table.move"))
        }
    };
    let entries = form.entries.iter().enumerate().filter_map(|(n, e)| {
        let field = known.find(kind, &e.field)?;
        Some(form_line(s, n, e, &field))
    });
    let entries: Vec<El> = entries.collect();
    let title = col()
        .mr(28.0)
        .child(txt(&title, SECTION, t.ink).role("heading"))
        .children(why.map(|w| cut(w, BODY, t.ink3)));
    let body = pane("crm-form")
        .px(20.0)
        .pt(18.0)
        .pb(16.0)
        .gap(12.0)
        .child(title)
        .children(entries);
    let done = button(t, Kind::Primary, None, done, "ret", act(Do::FormDone));
    let all = col()
        .child(body)
        .child(foot(s).child(done.key("crm-form-done")))
        .child(leave(t));
    dialog(s, size, t!("crm_table.form"), 480.0, all)
}
fn form_line(s: &State, n: usize, e: &Entry, field: &Known) -> El {
    let t = &s.t;
    let name = field_name(field);
    let picked = picks(field.holds());
    // What is picked stands in the field as words until somebody types over it.
    let now = match picked && !e.value.is_null() {
        true => s.crm_picked(field, &e.value),
        false => String::new(),
    };
    let input = text_input(&e.text, BODY)
        .key(format!("crm-form-{n}"))
        .label(name)
        .placeholder(clear(&now), if now.is_empty() { t.ink3 } else { t.ink })
        .color(t.ink)
        .on_edit_opt(move |s: &mut State| {
            let form = s.crm.lists.form.as_mut()?;
            Some::<&mut TextEdit>(&mut form.entries.get_mut(n)?.text)
        })
        .on_input_change(move |s: &mut State, _| {
            let form = s.crm.lists.form.as_mut();
            if let Some(e) = form.and_then(|f| f.entries.get_mut(n)) {
                (e.at, e.wrong) = (0, None);
            }
        });
    let focused = e.text.focused;
    let mut right = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(4.0)
        .child(super::widgets::field(t, input, focused));
    if let Some(why) = e.wrong {
        right = right.child(txt(why, META, t.needs.ink).role("alert"));
    }
    // Nobody is shown a list before asking for one, by typing or because there is nothing to type.
    let asked = picked || !e.text.text.trim().is_empty();
    if focused && asked {
        let all = s.crm_form_offers(n);
        if !all.is_empty() {
            right = right.child(offers(s, all, e.at, move |at| Do::FormTake(n, at)));
        }
    }
    row()
        .gap(12.0)
        .items_start()
        .child(
            row()
                .w(120.0)
                .h(36.0)
                .items_center()
                .child(cut(name, BODY, t.ink3)),
        )
        .child(right)
}
/// The name of a view and who sees it.
fn naming(s: &State, size: (f32, f32)) -> El {
    let t = &s.t;
    let naming = &s.crm.lists.naming;
    let name = typed_in(t, text_input(&naming.name, SECTION))
        .key("crm-view-name")
        .label(t!("contacts.name_2"))
        .placeholder(clear(t!("linear-lists.name_of_the_view")), t.ink3)
        .color(t.ink)
        .autofocus()
        .on_edit(|s: &mut State| &mut s.crm.lists.naming.name);
    let who = [
        (t!("linear-lists.everyone"), false),
        (t!("linear-lists.only_you"), true),
    ];
    let who = who.map(|(text, private)| {
        let on = naming.private == private;
        (None, text.to_string(), on, act(Do::ViewPrivate(private)))
    });
    let who = segment(t, t!("linear-lists.who_sees_it"), who.into());
    let body = col()
        .px(20.0)
        .pt(18.0)
        .pb(16.0)
        .gap(14.0)
        .child(name.mr(28.0))
        .child(row().child(who));
    let save = button(
        t,
        Kind::Primary,
        None,
        t!("phone.save"),
        "ret",
        act(Do::ViewNamed),
    );
    let all = col()
        .child(body)
        .child(foot(s).child(save.key("crm-view-save")))
        .child(leave(t));
    dialog(s, size, t!("linear-lists.edit_view_title"), 440.0, all)
}
/// Which columns there are. It hangs below its button, so the table changes in sight.
fn choose(s: &State) -> El {
    let t = &s.t;
    let find = text_input(&s.crm.lists.columns, BODY)
        .key("crm-columns-find")
        .label(t!("phone.search"))
        .placeholder(t!("phone.search"), t.ink3)
        .color(t.ink)
        .autofocus()
        .on_edit(|s: &mut State| &mut s.crm.lists.columns);
    let find = row()
        .h(36.0)
        .px(12.0)
        .gap(8.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .child(ic(&icons::SEARCH, 14.0, t.ink3))
        .child(find.grow(1.0).min_w(0.0));
    let all = s.crm_column_offers();
    let shown = all.iter().filter(|c| c.2).count();
    let rows = all.into_iter().enumerate().map(|(n, (name, words, on_))| {
        let e = row()
            .key(format!("crm-column-{name}"))
            .h(30.0)
            .px(8.0)
            .gap(10.0)
            .items_center()
            .radius(6.0)
            .hover_fill(t.hover)
            .held(t.pressed)
            // The first one that is hidden stands apart from those that are shown.
            .mt(if n == shown && n > 0 { 9.0 } else { 0.0 })
            .child(checkbox(t, on_))
            .child(cut(&words, BODY, t.ink).grow(1.0).min_w(0.0))
            .role("checkbox")
            .checked(on_)
            .label(words)
            .preserve_focus_on_press(true)
            .on_press(on(act(Do::Column(name))));
        focusable(e, t)
    });
    let rows = pane("crm-columns-list")
        .max_h(360.0)
        .padding(4.0)
        .children(rows);
    let e = col()
        .key("crm-columns-panel")
        .w(264.0)
        .child(find)
        .child(rows);
    overlay(t, e)
        .role("dialog")
        .label(t!("crm_table.choose_columns"))
        .modal_tx(true, super::overlays::close)
        .anchored("crm-columns", Edge::Bottom, Align::End, 4.0)
}

/// Lets a card be taken by the hand, together with everything that is selected with it.
pub(super) fn held(s: &State, e: El, id: &str) -> El {
    let n = s.crm.lists.with(id).len();
    let e = lifts(s, e, id);
    match n {
        1 => e,
        n => e.drag_preview_label(tn!("crm_table.records", n)),
    }
}
