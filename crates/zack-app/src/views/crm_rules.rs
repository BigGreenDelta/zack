//! The panel for filters: groups of conditions, and chips for the usual ones.
use crate::state::State;
use crate::state::crm_rules::Sheet;
use rune::El;

/// A dialog of this module.
pub(super) fn sheet(_: &State, _: (f32, f32), sheet: &Sheet) -> El {
    match *sheet {}
}
/// The button in the header of a list, with the panel that hangs on it. `words`: there is room for its
/// name. What it changes is [`State::crm_rules`] and [`State::set_crm_rules`].
pub(super) fn button(_: &State, _words: bool) -> Option<El> {
    None
}
