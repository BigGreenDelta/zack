//! Own fields, pipelines and what holds for all customers of a team.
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
