//! The panel for filters: groups of conditions, and chips for the usual ones.
use crate::state::State;
use crate::state::crm_rules::Sheet;
use rune::El;

/// A dialog of this module.
pub(super) fn sheet(_: &State, _: (f32, f32), sheet: &Sheet) -> El {
    match *sheet {}
}
