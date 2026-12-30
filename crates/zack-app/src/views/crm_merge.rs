//! The small dialog that makes one of two: who is the same, who stays, and one button.
use super::overlays::{dialog, foot, leave};
use super::widgets::*;
use crate::model::{CrmKind, RecordId};
use crate::state::State;
use crate::state::crm_field::kind_icon;
use crate::state::crm_merge::{Do, choices, does, moving};
use rune::{El, col, row, text_input};

pub(super) fn sheet(s: &State, size: (f32, f32)) -> El {
    let t = &s.t;
    let here = &s.crm.merge;
    let both = here.keep.as_ref().zip(here.gone.as_ref());
    let title = t!("crm_bring.merge");
    let body = match both {
        Some((keep, gone)) => sure(s, keep, gone),
        None => find(s),
    };
    let failed = here.failed.as_ref();
    let failed = failed.map(|why| {
        para(why, META, t.needs.ink)
            .role("alert")
            .key("merge-failed")
    });
    let body = col()
        .px(20.0)
        .py(20.0)
        .gap(12.0)
        .child(txt(title, TITLE, t.ink).role("heading"))
        .children(body)
        .children(failed);
    let go = both.map(|_| {
        let go = button(t, Kind::Primary, None, title, "cmd ret", does(Do::Merge));
        let go = if here.busy() { go.opacity(0.45) } else { go };
        let swap = t!("crm_bring.swap");
        let swap = ghost(t, swap, t.ink2, does(Do::Swap)).key("merge-swap");
        foot(s).child(swap).child(gap()).child(go.key("merge-go"))
    });
    let all = col().child(body).children(go).child(leave(t));
    dialog(s, size, title, 440.0, all)
}
/// Somebody in a line, with the words that tell two of one name apart.
fn one(s: &State, r: &RecordId) -> El {
    let (t, db) = (&s.t, &s.db);
    let about = match r.kind {
        CrmKind::Contact => db.contact(&r.id).map(|c| [&*c.email, &*c.company]),
        _ => (db.company(&r.id)).map(|c| [&c.domain, &c.city].map(|x| x.as_deref().unwrap_or(""))),
    };
    let about: Vec<&str> = about
        .into_iter()
        .flatten()
        .filter(|x| !x.is_empty())
        .collect();
    let name = cut(db.record_name(r).unwrap_or_default(), BODY, t.ink);
    row()
        .min_h(32.0)
        .gap(8.0)
        .items_center()
        .child(ic(kind_icon(r.kind), 14.0, t.ink3))
        .child(name)
        .child(cut(about.join(" · "), META, t.ink3).shrink_by(super::crm::LATER))
}
/// Who is the same as this one?
fn find(s: &State) -> Vec<El> {
    let t = &s.t;
    let here = &s.crm.merge;
    let name = here.keep.as_ref().and_then(|r| s.db.record_name(r));
    let ask = t!("crm_bring.merge_with", name = name.unwrap_or_default());
    let input = text_input(&here.find, BODY)
        .key("merge-find")
        .label(t!("crm_bring.find"))
        .placeholder(t!("crm_bring.find"), t.ink3)
        .color(t.ink)
        .on_edit(|s: &mut State| &mut s.crm.merge.find)
        .on_submit(|s: &mut State, tx| {
            if let Some(found) = choices(s).into_iter().next() {
                s.run(does(Do::Other(found)), tx);
            }
        });
    let found = choices(s).into_iter().enumerate().map(|(n, r)| {
        let e = one(s, &r).key(format!("merge-choice-{n}")).px(8.0).mx(-8.0);
        let e = e.radius(6.0).hover_fill(t.hover).role("button");
        let e = e.label(s.db.record_name(&r).unwrap_or_default());
        focusable(e.on_press(on(does(Do::Other(r)))), t)
    });
    let input = field(t, input, here.find.focused);
    vec![para(ask, BODY, t.ink2), input, col().children(found)]
}
/// Who stays and who goes, and what comes along.
fn sure(s: &State, keep: &RecordId, gone: &RecordId) -> Vec<El> {
    let t = &s.t;
    let line = |word: &str, r: &RecordId| {
        let word = txt(word, META, t.ink3).w(92.0).min_w(92.0);
        row()
            .items_center()
            .child(word)
            .child(one(s, r).grow(1.0).w(0.0).min_w(0.0))
    };
    let stays = line(t!("crm_bring.stays"), keep);
    let moves = moving(&s.db, gone);
    let words = match moves.is_empty() {
        true => t!("crm_bring.merge_text").to_owned(),
        false => t!("crm_bring.merge_moves", what = moves),
    };
    let both = col()
        .child(stays)
        .child(line(t!("crm_bring.goes_in"), gone));
    vec![both, para(words, META, t.ink3)]
}
