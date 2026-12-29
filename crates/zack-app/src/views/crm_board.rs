//! Records as cards. Deals have a column for each stage, contacts and companies one for each step of
//! the relationship.
use super::crm::stage_ring;
use super::crm_table::{act, held, is_late, pick};
use super::issues::{blank_card, clamp, columns};
use super::widgets::*;
use crate::actions::{self, On};
use crate::icons;
use crate::model::*;
use crate::state::State;
use crate::state::crm_field::{
    brief_cash, cash, name as field_name, option as option_name, points_at,
};
use crate::state::crm_lists::entry;
use crate::state::crm_lists::{Aim, Column, Do, List, Sum, currency_of, on_cards, only};
use crate::state::crm_rules::now;
use rune::{El, GrowthSpec, Tx, col, el, row};
use std::sync::Arc;
use zack_proto::crm_fields::Points;
use zack_proto::rules::{Record, Value as Is};

/// A folded column. The names of both ends fit in it.
const RAIL: f32 = 70.0;
/// The least width of an open column: five stages and both ends fit in a window of 1440.
const COLUMN: f32 = 196.0;
/// How high a card is about, until it was seen.
const CARD: f32 = 118.0;

pub(super) fn view(s: &State, width: f32, list: &Arc<List>) -> El {
    let rails = list.columns.iter().filter(|c| s.crm_folded(&c.key)).count();
    let open = list.columns.len() - rails;
    // The same shares as the layout below, so a title can be cut between words before it is drawn.
    let gaps = 8.0 * list.columns.len().saturating_sub(1) as f32;
    let room = width - 24.0 - gaps - rails as f32 * RAIL;
    let line = (room / open.max(1) as f32).max(COLUMN) - 8.0 - 28.0;
    // With two currencies there is no room for both sums in one line, in no column then.
    let tall = list.columns.iter().any(|c| c.sums.len() > 1);
    let all = list.columns.iter().enumerate();
    columns("crm-board").children(all.map(|(n, c)| column(s, list, n, c, line, tall)))
}

/// Sums one after the other, one for each currency.
fn added(sums: &[Sum], of: impl Fn(&Sum) -> i64) -> String {
    let all = sums.iter().map(|x| brief_cash(of(x), &x.currency));
    all.collect::<Vec<_>>().join(" + ")
}
fn column(s: &State, list: &Arc<List>, n: usize, c: &Column, line: f32, tall: bool) -> El {
    let t = &s.t;
    let ground = s.crm_ground();
    let stage = c.key.parse().ok().and_then(|id| ground.stage(id));
    let life = ground.find(list.of, "lifecycle");
    let name = match (stage, &life) {
        (Some(stage), _) => stage.name.to_string(),
        (None, Some(life)) if !c.key.is_empty() => option_name(life, &c.key),
        _ => t!("crm_table.without").to_owned(),
    };
    let folds = stage.is_some_and(|x| x.kind != StageKind::Open);
    let folded = s.crm_folded(&c.key);
    let count = c.rows.len();
    let deals = list.of == CrmKind::Deal;

    let to = c.key.clone();
    let mut e = col().key(format!("crm-column-{}", c.key)).radius(8.0);
    let aim = s.crm.lists.aim.as_ref();
    if aim.is_some_and(|a| a.column == c.key) {
        e = e.fill(t.hover);
    }
    let e = takes(e, move |_, _| Aim {
        column: to.clone(),
        beside: None,
    });
    let mark = stage.and_then(|x| stage_ring(s, x));
    let sum = added(&c.sums, |x| x.cents);
    let fold = on(act(Do::Fold(c.key.clone())));
    if folded {
        let rail = e
            .w(RAIL)
            .py(9.0)
            .gap(6.0)
            .items_center()
            .border(1.0, t.line)
            .hover_fill(t.hover)
            .children(mark)
            .child(cut(&name, META_M, t.ink2).max_w(RAIL - 4.0))
            .child(txt(zack_i18n::number(count), num(BODY), t.ink3))
            .child(ic(&icons::CHEV, 14.0, t.ink3))
            .self_start()
            .role("button")
            .label(t!("issues.show_column", name = name, count = count))
            .help(match sum.is_empty() {
                true => name.clone(),
                false => format!("{name}: {sum}"),
            })
            .on_press(fold);
        return focusable(rail, t);
    }
    let mut top = row()
        .h(28.0)
        .gap(8.0)
        .items_center()
        .children(mark)
        .child(cut(&name, MEDIUM, t.ink2))
        .child(txt(zack_i18n::number(count), num(BODY), t.ink3));
    if folds {
        top = top.child(gap()).child(ic(&icons::CHEV, 14.0, t.ink3));
    }
    let mut head = col().px(8.0).pb(6.0).child(top);
    if deals {
        // What the stage makes likely stands beside the sum. Of a closed one it is the sum again.
        let likely = added(&c.sums, |x| x.weighted);
        let likely = (!folds && !sum.is_empty()).then(|| t!("crm_table.weighted", sum = likely));
        let bar = || row().h(18.0).gap(6.0).items_center();
        let first = bar().child(cut(&sum, num(META), t.ink2));
        head = match tall {
            true => {
                let second = likely.map(|x| cut(x, num(META), t.ink3));
                head.child(first).child(bar().children(second))
            }
            false => {
                let beside = likely.map(|x| cut(format!("· {x}"), num(META), t.ink3));
                head.child(first.children(beside))
            }
        };
    }
    let head = match folds {
        false => head,
        true => focusable(
            head.role("button")
                .label(t!("issues.hide", name = zack_i18n::lower(&name)))
                .on_press(fold),
            t,
        ),
    };
    let (keys, all) = (list.clone(), list.clone());
    let mut chosen = s.crm_columns();
    chosen.retain(|c| ground.find(list.of, c).is_some_and(|f| on_cards(&f)));
    let at = move |list: &List, k: usize| list.columns.get(n)?.rows.get(k).copied();
    let cards = col()
        .growth(GrowthSpec::default())
        .virtual_rows(
            count,
            CARD,
            move |s: &State, k| {
                let id = at(&keys, k).map_or("", |n| keys.id(&s.db, n));
                // The card inside has the name that it is found by.
                format!("crm-place-{id}").into()
            },
            move |s: &State, k| {
                let record = at(&all, k).and_then(|n| Some((n, all.record(&s.db, n)?)));
                let card = record.map(|(n, r)| card(s, all.id(&s.db, n), r, line, &chosen));
                // The margin of the card becomes part of the row.
                col().children(card)
            },
        )
        .virtual_overscan(0.5, 0.25);
    let cards = scroll(&format!("crm-cards-{}", c.key)).child(cards);
    // Equal shares of the panel.
    e.w(0.0)
        .grow(1.0)
        .min_w(COLUMN)
        .min_h(0.0)
        .child(head)
        .child(cards)
}

/// Lets cards fall on `e`. `aim` says where they are then, given whether it is the lower half.
fn takes(e: El, aim: impl Fn(&State, bool) -> Aim + Clone + 'static) -> El {
    let over = aim.clone();
    e.accepts_payload(|s: &State, held| held.is::<String>() && s.lift.is_some())
        .on_payload_hover(move |s: &mut State, h, tx| {
            tx.instant();
            if h.left() {
                let mine = [over(s, false), over(s, true)];
                if s.crm.lists.aim.as_ref().is_some_and(|a| mine.contains(a)) {
                    s.crm.lists.aim = None;
                }
            } else if let Some(p) = h.point() {
                s.crm.lists.aim = Some(over(s, p.y > p.h / 2.0));
            }
        })
        .on_payload_drop_as::<State, String>(move |s, id, p, tx| {
            let aim = aim(s, p.y > p.h / 2.0);
            s.crm.lists.aim = None;
            s.crm_drop(&id, aim, tx);
        })
}
/// The thin line where it would land.
fn landing(s: &State, id: &str) -> Option<El> {
    let (at, below) = s.crm.lists.aim.as_ref()?.beside.as_ref()?;
    if at != id {
        return None;
    }
    let line = el().key("landing").h(2.0).radius(1.0).inert();
    let line = line.fill(s.t.accent.mark);
    let (top, bottom) = match below {
        true => (None, Some(-4.0)),
        false => (Some(-4.0), None),
    };
    Some(line.pin(Some(0.0), top, Some(0.0), bottom))
}

/// What a view shows besides, as chips. A press on one filters by it, and the next one no longer.
fn chips(s: &State, record: Record<'_>, chosen: &[String]) -> Option<El> {
    let t = &s.t;
    let ground = s.crm_ground();
    let others = entry::Look(&s.db);
    let seen = s.crm_seen(&ground, &others);
    let holds = now(s, record.kind()).map_or(&[][..], |r| &r.any);
    let mut all = vec![];
    for name in chosen {
        let Some(field) = ground.find(record.kind(), name) else {
            continue;
        };
        let keys: Vec<(String, String)> = match record.value(field, &seen) {
            Is::Key(k) => vec![(k.to_string(), option_name(&field, &k))],
            Is::Keys(all) => {
                let all = all.iter();
                all.map(|k| (k.to_string(), option_name(&field, k)))
                    .collect()
            }
            Is::Ids(all) => {
                let name = |id: &Id| points_at(&s.db, Points::Label, *id);
                let all = all.iter();
                all.filter_map(|id| Some((id.to_string(), name(id)?)))
                    .collect()
            }
            _ => vec![],
        };
        for (key, words) in keys {
            let rule = only(name, &key);
            let on_ = !holds.is_empty() && holds.iter().all(|g| g.all.contains(&rule));
            let chip = tag(t, &words);
            let chip = if on_ { chip.fill(t.accent.tint) } else { chip };
            all.push(
                chip.key(format!("crm-chip-{key}"))
                    .hover_fill(t.hover)
                    .role("button")
                    .checked(on_)
                    .label(t!(
                        "crm_table.only",
                        field = field_name(&field),
                        value = words
                    ))
                    .on_press(on(act(Do::Only(name.clone(), key))))
                    .focusable(false),
            );
        }
    }
    (!all.is_empty()).then(|| row().gap(4.0).flex_wrap().children(all))
}
fn card(s: &State, id: &str, record: Record<'_>, line: f32, chosen: &[String]) -> El {
    let t = &s.t;
    let local = &s.crm.lists;
    let of = record.kind();
    let (name, owner, column) = match record {
        Record::Contact(c) => (&*c.name, c.owner, c.lifecycle.map(|l| serde_json::json!(l))),
        Record::Company(c) => (&*c.name, c.owner, c.lifecycle.map(|l| serde_json::json!(l))),
        Record::Deal(d) => (&*d.name, d.owner, Some(serde_json::json!(d.stage))),
        Record::Task(_) => return el(),
    };
    let column = column.as_ref().and_then(|c| c.as_str()).unwrap_or_default();
    let who = s.db.person_of(owner);
    // Of the contacts hardly one has a next step. A mark on all of them would say nothing.
    let deal = of == CrmKind::Deal;
    let open = (deal && entry::unplanned(&s.db, id, record, s.today())).then(|| {
        let mark = ic(&icons::RING_BACKLOG, 13.0, t.ink3).role("image");
        tip(mark, t!("crm_table.no_next_step")).key(format!("crm-unplanned-{id}"))
    });
    let room = if owner.is_some() { line - 26.0 } else { line };
    let first = row()
        .gap(8.0)
        .items_start()
        .child(
            para(clamp(name, room, 2.0), MEDIUM, t.ink)
                .max_lines(2)
                .grow(1.0)
                .min_w(0.0),
        )
        .children(owner.map(|_| badge(s, &who)));
    let mut e = blank_card(t).gap(4.0).child(first);
    let about = match record {
        Record::Deal(d) => {
            let company = d.companies.iter().flatten().next();
            let company = company.and_then(|c| s.db.company(&c.to_string()));
            let sum = d.cents.map(|cents| cash(cents, currency_of(s, record)));
            (sum.is_some() || company.is_some()).then(|| {
                row()
                    .gap(6.0)
                    .items_center()
                    .children(sum.map(|x| txt(x, num(BODY), t.ink)))
                    .children(company.map(|c| cut(&*c.name, BODY, t.ink3)))
            })
        }
        Record::Contact(c) => {
            let first = c.companies.iter().flatten().next();
            let first = first.and_then(|c| s.db.company(&c.to_string()));
            // An older program wrote only the name of the company.
            let name = first.map(|c| &*c.name).or(c.company.as_deref());
            name.map(|c| row().child(cut(c, BODY, t.ink3)))
        }
        Record::Company(c) => {
            let domain = c.domain.as_deref();
            domain.map(|d| row().child(cut(d, BODY, t.ink3)))
        }
        Record::Task(_) => None,
    };
    let mut foot = vec![];
    if let Record::Deal(d) = record {
        if let Some(day) = d.close_on {
            let late = is_late(s, record, "close_on", day);
            let ink = if late { t.needs.ink } else { t.ink3 };
            let words = s.say_day(day);
            let e = row().gap(5.0).items_center();
            let e = e
                .child(ic(&icons::CALENDAR, 13.0, ink))
                .child(txt(&words, num(META), ink))
                .label(t!("crm_table.closes", day = words));
            foot.push(e);
        }
        let ground = s.crm_ground();
        if zack_proto::rules::stale(d, &ground.pipelines, s.now()) {
            let name = ground.find(of, "stale").map_or("", |f| field_name(&f));
            foot.push(row().child(txt(name, META, t.working.ink)));
        }
    }
    // It stands at the right end of the last of these lines, away from the title.
    let foot = (!foot.is_empty()).then(|| row().gap(10.0).items_center().children(foot));
    let mut lines: Vec<El> = about.into_iter().chain(foot).collect();
    if let Some(open) = open {
        let last = lines.pop().unwrap_or_else(row);
        lines.push(last.child(gap()).child(open));
    }
    e = e.children(lines);
    e = e.children(chips(s, record, chosen));
    // What comes next stands there only when something does.
    if let Some(next) = entry::next(&s.db, id, record) {
        let mark = match next.task {
            Some(task) => issue_ring(t, task),
            None => ic(&icons::CHEV, 14.0, t.ink3),
        };
        let day = next.day.map(|d| {
            let ink = if d < s.today() { t.needs.ink } else { t.ink3 };
            txt(s.say_day(d), num(META), ink)
        });
        let open = entry::open_tasks(&s.db, id);
        let more = open.saturating_sub(usize::from(next.task.is_some()));
        let more = (more > 0).then(|| {
            let e = txt(format!("+{more}"), num(META), t.ink3);
            tip(e, &tn!("crm_table.open_tasks", open))
        });
        let line = row()
            .gap(6.0)
            .items_center()
            .child(mark)
            .child(cut(next.title, META, t.ink2).grow(1.0).min_w(0.0))
            .children(day)
            .children(more);
        e = e.child(line);
    }
    let (cur, sel) = (s.crm_cur() == id, local.sel.contains(id));
    if sel {
        e = e.fill(t.accent.tint);
    }
    if !local.sel.is_empty() {
        let corner = pick(s, id, true).pin(None, Some(2.0), Some(0.0), None);
        e = e.child(corner);
    }
    let e = e
        .key(format!("crm-{id}"))
        .border(1.0, if cur { t.accent.mark } else { t.line })
        .children(landing(s, id))
        .label(name);
    // Beside another card only where the order is made by hand.
    let by_hand = of == CrmKind::Deal && s.crm_sort().is_empty();
    let (own, to) = (id.to_owned(), column.to_owned());
    let e = takes(e, move |_, low| Aim {
        column: to.clone(),
        beside: by_hand.then(|| (own.clone(), low)),
    });
    let e = held(s, e, id);
    let (over, press) = (id.to_owned(), id.to_owned());
    let e = e
        .on_hover_change(move |s: &mut State, there, tx| {
            tx.instant();
            if there && s.ov.is_none() && s.lift.is_none() {
                s.crm_go_to(&over);
            }
        })
        .on_press(move |s: &mut State, tx: &mut Tx| s.crm_press(&press, tx))
        .focusable(false);
    actions::menu(e, On::Records(vec![RecordId::new(of, id)]))
}
