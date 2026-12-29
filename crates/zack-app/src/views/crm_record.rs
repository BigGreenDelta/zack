//! The page of one contact, company or deal, and the same beside a list.
use super::Room;
use super::inspector::drawer;
use super::widgets::*;
use crate::icons;
use crate::model::RecordId;
use crate::state::crm::CrmAct;
use crate::state::crm_record::Sheet;
use crate::state::{Act, State};
use rune::{El, col, el};

pub fn view(s: &State, _: Room) -> El {
    let t = &s.t;
    let name = s.crm.on.as_ref().and_then(|r| s.db.record_name(r));
    let name = name.unwrap_or_default();
    col()
        .grow(1.0)
        .min_h(0.0)
        .child(header(t, name, vec![], vec![]))
        .child(empty(t, name, t!("crm_app.nothing_yet"), None))
}
/// The record beside the list. `None` once it is gone.
pub fn peek(s: &State, r: &RecordId) -> Option<El> {
    let t = &s.t;
    let name = s.db.record_name(r)?;
    let head = head(t)
        .child(cut(name, BOLD, t.ink).role("heading"))
        .child(gap())
        .child(icon_button(
            t,
            &icons::X,
            t!("contacts.close_esc"),
            Act::Crm(CrmAct::Close),
        ));
    let body = scroll("record-peek").child(empty(t, name, t!("crm_app.nothing_yet"), None));
    Some(drawer(s, "record", name.into(), [head, body, el()]))
}
/// A dialog of this page.
pub(super) fn sheet(_: &State, _: (f32, f32), sheet: &Sheet) -> El {
    match *sheet {}
}
