//! The lists of contacts, companies and deals, and the board.
use super::crm::Field;
use super::*;
use crate::sync::No;
use rune::KeyEvent;

#[derive(Clone, Debug)]
pub enum Do {}
/// The dialogs of this module.
#[derive(Clone, Debug, PartialEq)]
pub enum Sheet {}
/// What this module remembers.
#[derive(Default)]
pub struct Local {}

pub(super) fn act(_: &mut State, act: Do) {
    match act {}
}
/// Somebody came here.
pub(super) fn opened(_: &mut State) {}
/// Starts a new record of this kind. The list of it is on screen.
pub(super) fn add(_: &mut State, _: CrmKind) {}
/// What else can be done with these records, for Cmd K, a right-click and the keys.
pub(crate) fn rows(_: &State, _: &[RecordId]) -> Vec<actions::Row> {
    vec![]
}
/// What a view of this list keeps besides its rules, as `crm.save` names it: `columns`, `sort`,
/// `layout` and `pipeline`. The panel for filters asks it when somebody saves a view there.
pub(super) fn shape(_: &State, _: CrmKind) -> Value {
    Value::Null
}
/// The list on screen was saved as this view. Its rules are in the panel already.
pub(super) fn kept(_: &mut State, _: CrmKind, _view: &str) {}
/// News or a change: what is shown may be another one now, or gone.
pub(super) fn follow(_: &mut State) {}
/// True: the key is used up. `typing`: a field has the caret and would get it next.
pub(super) fn key(_: &mut State, _: &KeyEvent, _typing: bool, _: &mut Tx) -> bool {
    false
}
/// A key while a dialog of this module is open. Escape closes it before this is asked.
pub(super) fn sheet_key(_: &mut State, sheet: &Sheet, _: &KeyEvent, _: &mut Tx) -> bool {
    match *sheet {}
}
/// Whether the caret stands in a field of this dialog.
pub(super) fn writes(_: &State, sheet: &Sheet) -> bool {
    match *sheet {}
}
/// The text fields on screen: a name, the ID of what each belongs to, and whether the caret is there.
pub(super) fn fields(_: &State) -> Vec<Field<'_>> {
    vec![]
}
/// The key of the row under the cursor, so that it stays in sight.
pub(super) fn row(_: &State) -> Option<String> {
    None
}
/// What a command is about: what is selected, else the row under the cursor.
pub(super) fn meant(_: &State) -> Option<On> {
    None
}
/// The scroll panes around that row, from the outside in.
pub(super) fn panes(_: &State) -> Vec<String> {
    vec![]
}
/// Somebody leaves a field that is edited in place: it saves what was typed.
pub(super) fn commit(_: &mut State) {}
/// Text that is typed and not saved. Null for none.
pub(super) fn draft(_: &State) -> Value {
    Value::Null
}
/// The same text in the next window.
pub(super) fn bring_back(_: &mut State, _: Value) {}
/// The server answered [`State::crm_ask`].
pub(super) fn answered(_: &mut State, _key: &str, _: Result<Value, No>) {}
