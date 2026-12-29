//! The lists of contacts, companies and deals.
use super::widgets::*;
use super::{Room, crm_rules};
use crate::state::crm_lists::Sheet;
use crate::state::{Screen, State};
use rune::{El, col};

pub fn view(s: &State, room: Room) -> El {
    let t = &s.t;
    let title = match s.screen {
        Screen::Companies => t!("crm_app.companies"),
        Screen::Deals => t!("crm_app.deals"),
        _ => t!("crm_app.contacts"),
    };
    col()
        .grow(1.0)
        .min_h(0.0)
        .child(header(t, title, vec![], vec![crm_rules::button(s, true)]).pr(10.0 + room.covered))
        .children(crm_rules::bar(s, room))
        .child(empty(
            t,
            title,
            t!("crm_app.nothing_yet"),
            Some(super::crm_import::offer(s)),
        ))
}
/// A dialog of this screen.
pub(super) fn sheet(_: &State, _: (f32, f32), sheet: &Sheet) -> El {
    match *sheet {}
}
