//! Own fields, pipelines and what holds for all customers of a team.
use super::Room;
use super::widgets::*;
use crate::state::State;
use crate::state::crm_setup::Sheet;
use rune::{El, col};

pub fn view(s: &State, _: Room) -> El {
    let t = &s.t;
    let title = t!("crm_app.setup");
    col()
        .grow(1.0)
        .min_h(0.0)
        .child(header(t, title, vec![], vec![]))
        .child(empty(t, title, t!("crm_app.nothing_yet"), None))
}
/// A dialog of this screen.
pub(super) fn sheet(_: &State, _: (f32, f32), sheet: &Sheet) -> El {
    match *sheet {}
}
