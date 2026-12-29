//! Two records that are the same. The pairs that look alike, both beside each other with what the one
//! that stays will look like, one button, and a way back.
use super::Room;
use super::widgets::*;
use crate::icons;
use crate::model::{CrmKind, Db, RecordId};
use crate::state::crm::CrmAct;
use crate::state::crm_merge::Sheet;
use crate::state::crm_merge::{Do, Pair, Why, choices, compare, does, moving, ready};
use crate::state::{Act, State};
use crate::theme::Tokens;
use rune::{Color, El, TextStyle, col, row, text_input};

const NARROW: f32 = 640.0;
const WIDTH: f32 = 920.0;

fn glyph(kind: CrmKind) -> &'static rune::Icon {
    match kind {
        CrmKind::Contact => &icons::USERS,
        CrmKind::Company => &icons::COMPANY,
        CrmKind::Deal => &icons::DEAL,
        CrmKind::Task => &icons::TASK,
    }
}
/// The second word about a record, which tells two of one name apart.
fn about(db: &Db, r: &RecordId) -> String {
    let id = &r.id;
    match r.kind {
        CrmKind::Contact => db.contact(id).map_or(String::new(), |c| {
            let both = [&c.email, &c.company];
            let both = both.into_iter().filter(|s| !s.is_empty());
            both.cloned().collect::<Vec<_>>().join(" · ")
        }),
        CrmKind::Company => db.company(id).map_or(String::new(), |c| {
            let both = c.domain.iter().chain(c.city.iter());
            both.cloned().collect::<Vec<_>>().join(" · ")
        }),
        CrmKind::Deal => db.deal(id).map_or(String::new(), |d| {
            let cents = d.cents.map(|c| crate::state::time::money(c, &d.currency));
            cents.unwrap_or_default()
        }),
        CrmKind::Task => String::new(),
    }
}
fn name(db: &Db, r: &RecordId) -> String {
    db.record_name(r).unwrap_or_default().to_owned()
}

/// "Already there", below the line in which somebody writes down a new record.
pub(super) fn already(s: &State, r: &RecordId) -> Option<El> {
    let t = &s.t;
    let found = s.db.record_name(r)?.to_owned();
    let words = t!("crm_bring.already", name = found);
    let open = ghost(
        t,
        t!("actions.open"),
        t.ink,
        Act::Crm(CrmAct::Open(r.clone())),
    );
    Some(
        row()
            .key("crm-already")
            .min_h(28.0)
            .px(8.0)
            .gap(8.0)
            .items_center()
            .child(ic(&icons::WARN, 12.0, t.needs.ink))
            .child(cut(words, META, t.ink2))
            .child(open)
            .role("status"),
    )
}

pub fn view(s: &State, room: Room) -> El {
    let t = &s.t;
    let narrow = room.list().min(WIDTH) < NARROW;
    let here = &s.crm.merge;
    let mut tools = vec![];
    if here.first.is_some() {
        let back = button(
            t,
            Kind::Quiet,
            None,
            t!("crm_bring.all_pairs"),
            "",
            does(Do::Back),
        );
        tools.push(back.key("merge-back"));
    }
    let failed = here.failed.clone().map(|why| {
        row()
            .key("merge-failed")
            .px(12.0)
            .py(8.0)
            .gap(10.0)
            .items_center()
            .radius(8.0)
            .border(1.0, t.line2)
            .fill(t.field)
            .child(ic(&icons::WARN, 14.0, t.needs.ink))
            .child(para(why, BODY, t.ink).grow(1.0).w(0.0).min_w(0.0))
            .role("status")
    });
    let body = match (&here.first, &here.other) {
        (Some(a), Some(b)) => both(s, a, b, narrow),
        (Some(a), None) => find(s, a, narrow),
        _ => {
            let mut all = done(s);
            all.extend(pairs(s, narrow));
            all
        }
    };
    let inner = col()
        .w_full()
        .max_w(WIDTH)
        .px(16.0)
        .pt(16.0)
        .pb(64.0)
        .gap(16.0)
        .children(failed)
        .children(body);
    col()
        .grow(1.0)
        .min_h(0.0)
        .child(header(t, t!("crm_bring.merge_title"), vec![], tools))
        .child(scroll("merge").child(inner))
}

/// What the last merge did, and the way back.
fn done(s: &State) -> Vec<El> {
    let t = &s.t;
    let Some(done) = &s.crm.merge.done else {
        return vec![];
    };
    let kept = name(&s.db, &done.kept);
    let words = match done.undone {
        true => t!("crm_bring.both_back").to_owned(),
        false => t!("crm_bring.merged", gone = done.gone, kept = kept),
    };
    let open = button(
        t,
        Kind::Secondary,
        None,
        t!("actions.open"),
        "",
        Act::Crm(CrmAct::Open(done.kept.clone())),
    );
    let undo = (done.event.is_some() && !s.crm.merge.busy()).then(|| {
        button(
            t,
            Kind::Secondary,
            None,
            t!("crm_bring.undo"),
            "",
            does(Do::Undo),
        )
        .key("merge-undo")
    });
    vec![
        row()
            .key("merge-done")
            .px(12.0)
            .py(8.0)
            .gap(10.0)
            .items_center()
            .flex_wrap()
            .radius(8.0)
            .border(1.0, t.line2)
            .fill(t.field)
            .child(ic(&icons::TICK, 14.0, t.done.glyph))
            .child(para(words, BODY, t.ink).grow(1.0).min_w(200.0).w(0.0))
            .child(open)
            .children(undo)
            .role("status"),
    ]
}

fn why(why: &Why) -> String {
    match why {
        Why::Mail(m) => t!("crm_bring.same_mail", value = m),
        Why::Domain(d) => t!("crm_bring.same_domain", value = d),
        Why::Name => t!("crm_bring.same_name").into(),
    }
}
fn pair(s: &State, n: usize, p: &Pair, narrow: bool) -> El {
    let t = &s.t;
    let db = &s.db;
    let (a, b) = (name(db, &p.a), name(db, &p.b));
    let one = |words: &str, sub: String| {
        col()
            .min_w(0.0)
            .child(cut(words, MEDIUM, t.ink))
            .child(cut(sub, META, t.ink3))
    };
    let (first, second) = (one(&a, about(db, &p.a)), one(&b, about(db, &p.b)));
    // Beside each other, or above each other where a name would not fit.
    let two = match narrow {
        true => vec![
            col()
                .grow(1.0)
                .w(0.0)
                .min_w(0.0)
                .gap(4.0)
                .child(first)
                .child(second),
        ],
        false => vec![first.grow(1.0).w(0.0), second.grow(1.0).w(0.0)],
    };
    let reason = why(&p.why);
    let e = row()
        .key(format!("merge-pair-{n}"))
        .min_h(48.0)
        .px(8.0)
        .py(4.0)
        .gap(12.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .hover_fill(t.hover)
        .held(t.pressed)
        .child(ic(glyph(p.a.kind), 14.0, t.ink3))
        .children(two)
        .children((!narrow).then(|| row().w(220.0).child(cut(&reason, META, t.ink2))))
        .child(ic(&icons::RIGHT, 12.0, t.ink3))
        .role("button")
        .label(format!("{a}, {b}: {reason}"))
        .on_press(on(does(Do::Pair(p.a.clone(), p.b.clone()))));
    focusable(e, t)
}
fn pairs(s: &State, narrow: bool) -> Vec<El> {
    let t = &s.t;
    let found = &s.crm.merge.pairs;
    if found.is_empty() {
        let none = empty(
            t,
            t!("crm_bring.no_pairs"),
            t!("crm_bring.no_pairs_text"),
            None,
        );
        return vec![none.key("merge-none")];
    }
    let rows = found.iter().enumerate();
    let rows = rows.map(|(n, p)| pair(s, n, p, narrow));
    let title = tn!("crm_bring.pairs", found.len());
    vec![
        col()
            .key("merge-pairs")
            .child(table_title(t, &title))
            .children(rows),
    ]
}

/// Which one is the same as this one?
fn find(s: &State, first: &RecordId, narrow: bool) -> Vec<El> {
    let t = &s.t;
    let db = &s.db;
    let title = t!("crm_bring.merge_with", name = name(db, first));
    let edit = &s.crm.merge.find;
    let input = text_input(edit, BODY)
        .key("merge-find")
        .label(t!("crm_bring.find"))
        .placeholder(t!("crm_bring.find"), t.ink3)
        .color(t.ink)
        .on_edit(|s: &mut State| &mut s.crm.merge.find)
        .on_submit(|s: &mut State, tx| {
            let first = s.crm.merge.first.clone();
            let found = first.and_then(|f| choices(s, &f).into_iter().next());
            if let Some(found) = found {
                s.run(does(Do::Other(found)), tx);
            }
        });
    let found = choices(s, first);
    let typed = !edit.text.trim().is_empty();
    let none = (found.is_empty() && typed)
        .then(|| para(t!("crm_bring.nothing_found"), BODY, t.ink3).px(8.0));
    let likely = (!found.is_empty() && !typed)
        .then(|| txt(t!("crm_bring.looks_alike"), META, t.ink3).px(8.0));
    let rows = found.into_iter().enumerate().map(|(n, r)| {
        let words = name(db, &r);
        let sub = about(db, &r);
        let both = [cut(&words, MEDIUM, t.ink), cut(sub.clone(), META, t.ink3)];
        let both = match narrow {
            true => vec![col().grow(1.0).w(0.0).min_w(0.0).children(both)],
            false => {
                let [name, sub] = both;
                vec![name, gap(), sub]
            }
        };
        let e = row()
            .key(format!("merge-choice-{n}"))
            .min_h(40.0)
            .px(8.0)
            .py(4.0)
            .gap(10.0)
            .items_center()
            .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
            .hover_fill(t.hover)
            .held(t.pressed)
            .child(ic(glyph(r.kind), 14.0, t.ink3))
            .children(both)
            .role("button")
            .label(format!("{words}, {sub}"))
            .on_press(on(does(Do::Other(r))));
        focusable(e, t)
    });
    vec![
        txt(title, TITLE, t.ink).wrap().role("heading"),
        field(t, input, edit.focused),
        col()
            .gap(4.0)
            .children(likely)
            .children(none)
            .child(col().children(rows)),
    ]
}

/// One value in the table. Words wrap; an address or a link has no place to break, so it is cut and
/// shown whole on hover.
fn cell_of(v: &str, style: TextStyle, ink: Color) -> El {
    let e = match v.contains(' ') {
        true => para(v.to_owned(), style, ink),
        false => cut(v, style, ink).help_when_truncated(v.to_owned()),
    };
    e.grow(1.0).w(0.0).min_w(0.0)
}
/// The head of one side: whose values these are.
fn side(t: &Tokens, label: &str, words: &str) -> El {
    col()
        .min_w(0.0)
        .child(txt(label, META, t.ink3))
        .child(cut(words, MEDIUM, t.ink).help_when_truncated(words.to_owned()))
}
fn both(s: &State, keep: &RecordId, gone: &RecordId, narrow: bool) -> Vec<El> {
    let t = &s.t;
    let db = &s.db;
    let (a, b) = (name(db, keep), name(db, gone));
    let lines = compare(s, keep, gone);
    let title = t!("crm_bring.one_of_both");
    let swap = button(
        t,
        Kind::Secondary,
        None,
        t!("crm_bring.swap"),
        "",
        does(Do::Swap),
    )
    .key("merge-swap");
    let mut table = col().key("merge-table");
    let head = |w: f32| col().w(w).min_w(0.0);
    if !narrow {
        table = table.child(
            row()
                .min_h(44.0)
                .px(8.0)
                .gap(12.0)
                .items_end()
                .pb(6.0)
                .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
                .child(head(130.0))
                .child(side(t, t!("crm_bring.stays"), &a).grow(1.0).w(0.0))
                .child(side(t, t!("crm_bring.goes_in"), &b).grow(1.0).w(0.0))
                .child(side(t, t!("crm_bring.after"), &a).grow(1.0).w(0.0)),
        );
    } else {
        table = table.child(
            row()
                .px(8.0)
                .py(6.0)
                .gap(12.0)
                .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
                .child(side(t, t!("crm_bring.stays"), &a).grow(1.0).w(0.0))
                .child(side(t, t!("crm_bring.goes_in"), &b).grow(1.0).w(0.0)),
        );
    }
    for line in lines {
        let value = |v: &str, ink| {
            let v = match v.is_empty() {
                true => "—",
                false => v,
            };
            cell_of(v, BODY, ink)
        };
        // What differs from the one that stays is lost, so it is said in a quieter ink.
        let keep_ink = if line.keep == line.after {
            t.ink2
        } else {
            t.ink3
        };
        let gone_ink = if line.gone == line.after {
            t.ink2
        } else {
            t.ink3
        };
        let new = line.after != line.keep;
        let after = cell_of(&line.after, MEDIUM, t.ink);
        let e = match narrow {
            false => row()
                .min_h(36.0)
                .px(8.0)
                .py(8.0)
                .gap(12.0)
                .items_start()
                .child(txt(&line.name, META.lh(20.0), t.ink3).w(130.0).wrap())
                .child(value(&line.keep, keep_ink))
                .child(value(&line.gone, gone_ink))
                .child(after),
            true => {
                let differ = line.keep != line.gone;
                let old = differ.then(|| {
                    row()
                        .gap(12.0)
                        .child(value(&line.keep, t.ink3))
                        .child(value(&line.gone, t.ink3))
                });
                col()
                    .px(8.0)
                    .py(8.0)
                    .gap(2.0)
                    .child(txt(&line.name, META, t.ink3))
                    .child(row().child(after))
                    .children(old)
            }
        };
        let e = e
            .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
            .key(format!("merge-line-{}", line.name));
        // Taken from the other one.
        table = table.child(if new { e.fill(t.selected) } else { e });
    }
    let moves = moving(db, gone);
    let moves = (!moves.is_empty()).then(|| {
        let words = t!("crm_bring.moves", what = moves.join(", "));
        para(words, BODY, t.ink2).key("merge-moves")
    });
    let can = ready(s) && !s.crm.merge.busy();
    let go = match can {
        true => button(
            t,
            Kind::Primary,
            None,
            t!("crm_bring.merge"),
            "cmd ret",
            does(Do::Merge),
        ),
        false => row()
            .h(28.0)
            .px(10.0)
            .items_center()
            .radius(6.0)
            .fill(t.accent.solid)
            .opacity(0.45)
            .child(txt(t!("crm_bring.merge"), MEDIUM, t.on))
            .role("button")
            .label(t!("crm_bring.merge"))
            .disabled(true),
    };
    let waits = (!ready(s)).then(|| txt(t!("crm_bring.not_saved_yet"), META, t.ink3));
    vec![
        txt(title, TITLE, t.ink).wrap().role("heading"),
        para(t!("crm_bring.undo_later"), BODY, t.ink3),
        table,
    ]
    .into_iter()
    .chain(moves)
    .chain([row()
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .child(go.key("merge-go"))
        .child(swap)
        .children(waits)])
    .collect()
}
/// This module has no dialog.
pub(super) fn sheet(_: &State, _: (f32, f32), sheet: &Sheet) -> El {
    match *sheet {}
}
