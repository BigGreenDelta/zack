//! The Inbox's own state beyond the pile: the card opened in place, an armed answer, the
//! clarification steps, the free-text fields of a request card, the "Notiert" list and the
//! receipt that says where the last answer went. And the State actions behind them.

use crate::{
    State, Submitted,
    api::{Comment, Edit, InboxAction, InboxItem, InboxKind, Task},
    requests::{self, Choice, Field, Reply, RequestEdit, Secret, Side},
};
use rune::{TextEdit, Tx};
use std::collections::HashMap;

/// How long a swipe or arrow key keeps an answer that cannot be taken back armed.
const ARMED: f64 = 6.0;

/// What the card says after an answer went: where it went and what happens next.
#[derive(Clone, Debug)]
pub struct Receipt {
    /// The request it answered: when that comes back (undo), the receipt is no longer true.
    pub request: Option<String>,
    pub title: String,
    pub text: String,
    /// Still on its way to the server.
    pub sending: bool,
}

#[derive(Default)]
pub struct InboxUi {
    /// The card opened in place (Enter or a click): the whole text, who asked and why.
    pub open: Option<String>,
    /// The opened card's task in full, with its latest comments.
    pub detail: Option<(Task, Vec<Comment>)>,
    /// A card, the index of its choice that a key or swipe armed, and until when.
    pub armed: Option<(String, usize, f64)>,
    pub receipt: Option<Receipt>,
    /// The "Notiert" list is shown instead of the pile.
    pub notiert: bool,
    /// Clarifications chosen so far, by request id.
    pub picked: HashMap<String, Vec<String>>,
    /// The expanded free-text field of the top card.
    pub field: Option<(String, Field)>,
    pub reply: TextEdit,
    pub change: TextEdit,
    /// Masked, never kept: emptied (and wiped) the moment it is sent or the card changes.
    pub credential: TextEdit,
    /// Debug scenes only: three cards side by side.
    pub gallery: bool,
}

impl InboxUi {
    pub fn armed(&self, card: &str, index: usize, now: f64) -> bool {
        self.armed.as_ref().is_some_and(|(id, at, until)| id == card && *at == index && now <= *until)
    }

    pub fn picked(&self, item: &InboxItem) -> &[String] {
        item.request
            .as_ref()
            .and_then(|r| self.picked.get(&r.id))
            .map_or(&[], Vec::as_slice)
    }

    /// Forget everything typed or chosen on a card that is no longer on top.
    pub fn leave_card(&mut self) {
        self.close_field();
        self.armed = None;
        self.open = None;
        self.detail = None;
    }

    /// Close the card's free-text field and wipe what was typed: a cancelled credential is
    /// gone, not waiting to be sent when the field opens again. Whether one was open.
    pub fn close_field(&mut self) -> bool {
        self.reply.replace_text("");
        self.change.replace_text("");
        self.credential.replace_text("");
        self.field.take().is_some()
    }

    pub fn field_text(&mut self, field: Field) -> &mut TextEdit {
        match field {
            Field::Reply => &mut self.reply,
            Field::Change => &mut self.change,
            Field::Credential => &mut self.credential,
        }
    }
}

impl State {
    /// Whether `id` is still the card on top. Every press on a card's control checks it, so a
    /// press that began on one card never acts on the card that replaced it.
    pub fn on_card(&self, id: &str) -> bool {
        self.card().is_some_and(|card| card.id == id)
    }

    /// A click on answer `index` of card `id`, which showed `label`: done only when both still
    /// hold, and at once (a click is deliberate, nothing to arm).
    pub fn request_press(&mut self, id: &str, index: usize, label: &str, tx: &mut Tx) -> bool {
        let Some(item) = self.card().filter(|card| card.id == id).cloned() else { return false };
        let (choices, _) = self.request_choices(&item);
        match choices.get(index).filter(|choice| choice.label == label).cloned() {
            Some(choice) => self.run_choice(item, choice, tx),
            None => false,
        }
    }

    /// Enter on the pile: a question's recommended answer; on any other card, its details.
    pub fn inbox_enter(&mut self, tx: &mut Tx) -> bool {
        if let Some(item) = self.card().filter(|card| card.kind == InboxKind::Request).cloned() {
            let (choices, _) = self.request_choices(&item);
            if let Some(choice) = choices.into_iter().find(|choice| choice.recommended) {
                return self.run_choice(item, choice, tx);
            }
        }
        self.toggle_card(tx)
    }

    /// A notification's card on top of the pile, if it still waits there.
    pub fn bring_card(&mut self, id: &str) {
        self.inbox_ui.notiert = false;
        if self.model.inbox().iter().any(|card| card.id == id) {
            self.model.pile_order.retain(|other| other != id);
            self.model.pile_order.insert(0, id.to_string());
            self.model.unskip(id);
            self.inbox_top_changed();
        }
    }

    /// "Durchsehen": the drafts of one harvest become cards in the pile.
    pub fn review_harvest(&mut self, source: &str, tx: &mut Tx) {
        if !self.model.reviewing.iter().any(|s| s == source) {
            self.model.reviewing.push(source.to_string());
        }
        self.inbox_ui.notiert = false;
        self.inbox_top_changed();
        tx.blur();
    }

    fn me_id(&self) -> String {
        self.model.data.as_ref().map(|d| d.me.id.clone()).unwrap_or_default()
    }

    /// The top card's answers, when it is a request.
    pub fn request_choices(&self, item: &InboxItem) -> (Vec<Choice>, Vec<Field>) {
        requests::item_choices(item, &self.me_id(), self.inbox_ui.picked(item))
    }

    /// Choose the top card's answer `index` (keys 1 to 4 or a click on its row). A click does
    /// it at once; a key arms what cannot be taken back, as the round actions do.
    pub fn request_choose(&mut self, index: usize, by_key: bool, tx: &mut Tx) -> bool {
        let Some(item) = self.card().cloned().filter(|item| item.kind == InboxKind::Request) else {
            return false;
        };
        let (choices, _) = self.request_choices(&item);
        let Some(choice) = choices.get(index).cloned() else { return false };
        if by_key && choice.arm && !self.inbox_ui.armed(&item.id, index, tx.clock()) {
            self.inbox_ui.armed = Some((item.id.clone(), index, tx.clock() + ARMED));
            tx.wake_at(tx.clock() + ARMED + 0.05);
            return false;
        }
        self.run_choice(item, choice, tx)
    }

    /// → or ↓ (and their swipes) on a request card: the choice on that side.
    pub fn request_side(&mut self, side: Side, armed_first: bool, tx: &mut Tx) -> bool {
        let Some(item) = self.card().cloned().filter(|item| item.kind == InboxKind::Request) else {
            return false;
        };
        let (choices, _) = self.request_choices(&item);
        let Some(index) = choices.iter().position(|c| c.side == Some(side)) else { return false };
        if !armed_first {
            let choice = choices[index].clone();
            return self.run_choice(item, choice, tx);
        }
        self.request_choose(index, true, tx)
    }

    fn run_choice(&mut self, item: InboxItem, choice: Choice, tx: &mut Tx) -> bool {
        if self.pending.is_some() {
            return false;
        }
        if choice.step {
            if let (Some(request), Reply::Selections(picked)) = (&item.request, &choice.reply) {
                self.inbox_ui.picked.insert(request.id.clone(), picked.clone());
            }
            self.inbox_ui.armed = None;
            return false;
        }
        self.send_reply(item, choice.reply, tx);
        true
    }

    /// Send what is typed into one of the card's fields (Enter in the field).
    pub fn request_send(&mut self, field: Field, tx: &mut Tx) {
        let Some(item) = self.card().cloned().filter(|item| item.kind == InboxKind::Request) else {
            return;
        };
        // Only the field that is open on this card sends, and only to this card.
        if self.pending.is_some()
            || self.inbox_ui.field.as_ref().is_none_or(|(id, open)| *id != item.id || *open != field)
        {
            return;
        }
        let edit = self.inbox_ui.field_text(field);
        let reply = match field {
            Field::Credential => {
                if edit.text.is_empty() {
                    return;
                }
                // Moved out of the field, never copied; the field is wiped right away.
                let value = std::mem::take(&mut edit.text);
                edit.replace_text("");
                Reply::Credential(Secret::new(value))
            }
            Field::Reply | Field::Change => {
                let text = edit.text.trim().to_string();
                if text.is_empty() {
                    return;
                }
                edit.replace_text("");
                if field == Field::Change {
                    Reply::Verdict("change", Some(text))
                } else {
                    Reply::Text(text)
                }
            }
        };
        tx.blur();
        self.send_reply(item, reply, tx);
    }

    fn send_reply(&mut self, item: InboxItem, reply: Reply, tx: &mut Tx) {
        let title = item
            .request
            .as_ref()
            .map(|r| r.question.question.clone())
            .filter(|q| !q.is_empty())
            .or_else(|| item.task.as_ref().map(|t| t.title.clone()))
            .unwrap_or_else(|| "Anfrage".into());
        let edit = RequestEdit { item, reply };
        let text = edit.caption();
        let request = edit.request_id().map(str::to_string);
        self.inbox_ui.receipt = Some(Receipt { request, title, text: text.clone(), sending: true });
        self.inbox_ui.leave_card();
        if let Some(request) = edit.request_id() {
            self.inbox_ui.picked.remove(request);
        }
        self.submit(Edit::Request(Box::new(edit)), Submitted::Request(text), tx);
    }

    /// Show the free-text field of the top card (R) and put the caret in it.
    pub fn request_field(&mut self, field: Option<Field>, tx: &mut Tx) -> bool {
        let Some(item) = self.card().cloned().filter(|item| item.kind == InboxKind::Request) else {
            return false;
        };
        let (_, fields) = self.request_choices(&item);
        let Some(field) = field.or_else(|| fields.first().copied()).filter(|f| fields.contains(f)) else {
            return false;
        };
        if self.inbox_ui.field.as_ref().is_some_and(|(id, open)| *id != item.id || *open != field) {
            self.inbox_ui.close_field();
        }
        self.inbox_ui.field = Some((item.id.clone(), field));
        tx.focus_when_shown(field.key(), true);
        true
    }

    /// Enter or a click: open the top card in place, or close it again.
    pub fn toggle_card(&mut self, tx: &mut Tx) -> bool {
        let Some(item) = self.card().cloned() else { return false };
        if self.inbox_ui.open.as_deref() == Some(item.id.as_str()) {
            self.inbox_ui.open = None;
            return true;
        }
        self.inbox_ui.open = Some(item.id.clone());
        self.inbox_ui.detail = None;
        let task = item.task.clone().or_else(|| {
            let num = item.request.as_ref()?.task?;
            self.model.data.as_ref()?.tasks.iter().find(|t| t.num == num).cloned()
        });
        if let Some(task) = task {
            if let Some(mock) = &mut self.mock {
                if let Ok(detail) = crate::live::detail(mock, &task) {
                    self.inbox_ui.detail = Some(detail);
                }
            } else if let Some(worker) = &self.worker {
                worker.send(crate::live::Request::Detail(task));
            }
        }
        let _ = tx;
        true
    }

    /// The detail the worker loaded, when it belongs to the opened card.
    pub fn inbox_detail(&mut self, id: &str, result: &crate::api::Result<(Task, Vec<Comment>)>) {
        let Some(open) = self.inbox_ui.open.clone() else { return };
        let belongs = self.model.inbox().into_iter().find(|item| item.id == open).is_some_and(|item| {
            item.task.as_ref().is_some_and(|t| t.id == id)
                || item.request.as_ref().and_then(|r| r.task).is_some_and(|num| {
                    self.model.data.as_ref().is_some_and(|d| d.tasks.iter().any(|t| t.id == id && t.num == num))
                })
        });
        if belongs && let Ok(detail) = result {
            self.inbox_ui.detail = Some(detail.clone());
        }
    }

    /// O: the task behind the top card in the detail panel.
    pub fn open_card_task(&mut self, tx: &mut Tx) -> bool {
        let Some(item) = self.card().cloned() else { return false };
        let num = item.task.as_ref().map(|t| t.num).or_else(|| item.request.as_ref()?.task);
        match num {
            Some(num) => {
                self.open_task(num, tx);
                true
            }
            None => false,
        }
    }

    /// N: the pile or the "Notiert" list.
    pub fn toggle_records(&mut self, tx: &mut Tx) {
        self.inbox_ui.notiert = !self.inbox_ui.notiert;
        self.inbox_ui.leave_card();
        tx.blur();
    }

    /// "Alle festschreiben": keep every record at once, as one undoable step.
    pub fn keep_all_records(&mut self, tx: &mut Tx) {
        let items: Vec<InboxItem> = self.model.records().into_iter().cloned().collect();
        if items.is_empty() || self.pending.is_some() {
            return;
        }
        self.submit(Edit::Records(items), Submitted::None, tx);
    }

    /// One record's own action: keep it ("Festschreiben", or "Gelesen"), or discard the draft.
    pub fn record_action(&mut self, id: &str, keep: bool, tx: &mut Tx) {
        let Some(item) = self.model.records().into_iter().find(|item| item.id == id).cloned() else {
            return;
        };
        if self.pending.is_some() {
            return;
        }
        match (item.kind, keep) {
            (InboxKind::Draft, true) => self.submit(Edit::Inbox(item, InboxAction::Accept), Submitted::Inbox, tx),
            (InboxKind::Draft, false) => self.submit(Edit::Inbox(item, InboxAction::Drop), Submitted::Inbox, tx),
            (InboxKind::Request, _) => self.submit(
                Edit::Request(Box::new(RequestEdit { item, reply: Reply::Seen })),
                Submitted::None,
                tx,
            ),
            _ => self.submit(Edit::Inbox(item, InboxAction::Drop), Submitted::Inbox, tx),
        }
    }

    /// The pile changed under the top card: drop what belonged to the card that left.
    pub fn inbox_top_changed(&mut self) {
        // An answer taken back: its request waits again, so the receipt no longer holds.
        let back = self.inbox_ui.receipt.as_ref().filter(|r| !r.sending).and_then(|r| r.request.as_deref()).is_some_and(|request| {
            self.model.inbox().iter().any(|card| card.request.as_ref().is_some_and(|r| r.id == request))
        });
        if back {
            self.inbox_ui.receipt = None;
        }
        let top = self.card().map(|item| item.id.clone());
        let stale = |id: &Option<String>| id.is_some() && *id != top;
        if stale(&self.inbox_ui.open)
            || self.inbox_ui.field.as_ref().is_some_and(|(id, _)| Some(id) != top.as_ref())
            || self.inbox_ui.armed.as_ref().is_some_and(|(id, ..)| Some(id) != top.as_ref())
        {
            self.inbox_ui.leave_card();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{api::Api, mock::Mock};

    fn state() -> (State, Tx) {
        let mut state = State::new();
        let mut mock = Mock::new();
        crate::mock::inbox::fragen(&mut mock);
        state.model.replace(mock.snapshot().unwrap());
        state.mock = Some(mock);
        state.model.show(crate::state::Screen::Inbox);
        (state, Tx::default())
    }

    #[test]
    fn a_question_is_next_after_people_and_one_key_answers_it() {
        let (mut state, mut tx) = state();
        // People come before agents: Mara's card first, then the question that blocks an agent.
        assert_eq!(state.card().unwrap().from.as_deref(), Some("mara"));
        let id = state.card().unwrap().id.clone();
        state.model.skip(&id);
        let top = state.card().cloned().unwrap();
        assert_eq!(top.kind, InboxKind::Request);
        assert_eq!(top.request.as_ref().unwrap().id, "r1");
        let waiting = state.model.waiting();
        assert!(state.request_choose(1, true, &mut tx));
        assert_eq!(state.model.waiting(), waiting - 1);
        let receipt = state.inbox_ui.receipt.as_ref().unwrap();
        assert!(receipt.text.contains("arbeitet weiter"), "{}", receipt.text);
    }

    fn to_question(state: &mut State) {
        let id = state.card().unwrap().id.clone();
        state.model.skip(&id);
        assert_eq!(state.card().unwrap().id, "in-r1");
    }

    #[test]
    fn a_press_drawn_for_one_card_never_acts_on_the_next() {
        let (mut state, mut tx) = state();
        // Mara's card is on top; a press that began on the question (now behind it) or that
        // shows another label does nothing.
        assert!(!state.request_press("in-r1", 1, "Breit mit Seitenleiste", &mut tx));
        to_question(&mut state);
        assert!(!state.request_press("in-r1", 1, "Schmal, eine Spalte", &mut tx));
        assert_eq!(state.card().unwrap().id, "in-r1");
        // A field opened on another card sends nothing to this one.
        state.inbox_ui.field = Some(("in-74".into(), Field::Reply));
        state.inbox_ui.reply.replace_text("Falsche Karte");
        state.request_send(Field::Reply, &mut tx);
        assert_eq!(state.card().unwrap().id, "in-r1");
        assert!(state.request_press("in-r1", 1, "Breit mit Seitenleiste", &mut tx));
        assert_ne!(state.card().unwrap().id, "in-r1");
    }

    #[test]
    fn enter_sends_the_recommended_answer_and_opens_other_cards() {
        let (mut state, mut tx) = state();
        // Mara's assignment has no recommended answer: Enter opens it.
        assert!(state.inbox_enter(&mut tx));
        assert_eq!(state.inbox_ui.open.as_deref(), Some("in-74"));
        state.inbox_ui.leave_card();
        to_question(&mut state);
        assert!(state.inbox_enter(&mut tx));
        let receipt = state.inbox_ui.receipt.as_ref().unwrap();
        assert!(receipt.text.starts_with("„Breit mit Seitenleiste“"), "{}", receipt.text);
    }

    #[test]
    fn a_cancelled_or_left_credential_is_wiped() {
        let (mut state, mut tx) = state();
        while state.card().is_some_and(|c| c.id != "in-r4") {
            let id = state.card().unwrap().id.clone();
            state.model.skip(&id);
        }
        assert!(state.request_field(Some(Field::Credential), &mut tx));
        state.inbox_ui.credential.replace_text("s3cret-value");
        assert!(state.back(&mut tx), "Esc closes the field");
        assert!(state.inbox_ui.credential.text.is_empty());
        assert!(state.request_field(Some(Field::Credential), &mut tx));
        state.inbox_ui.credential.replace_text("s3cret-value");
        state.show(crate::state::Screen::Today, &mut tx);
        assert!(state.inbox_ui.credential.text.is_empty());
    }

    #[test]
    fn a_slot_delivery_takes_only_the_private_field_and_names_it() {
        let (state, _) = state();
        let card = state.model.inbox().into_iter().find(|c| c.id == "in-r5").cloned().unwrap();
        let (choices, fields) = state.request_choices(&card);
        assert!(choices.is_empty());
        assert_eq!(fields, vec![Field::Credential]);
        let edit = RequestEdit { item: card, reply: Reply::Credential(Secret::new("x".into())) };
        assert!(edit.caption().contains("„lantern-test“"), "{}", edit.caption());
    }

    #[test]
    fn taking_an_answer_back_drops_its_receipt() {
        let (mut state, mut tx) = state();
        to_question(&mut state);
        assert!(state.request_choose(1, true, &mut tx));
        assert!(state.inbox_ui.receipt.as_ref().is_some_and(|r| !r.sending));
        state.undo_last(&mut tx);
        assert!(state.model.inbox().iter().any(|c| c.id == "in-r1"));
        assert!(state.inbox_ui.receipt.is_none());
    }

    #[test]
    fn a_harvest_is_one_row_to_go_through_not_a_record_to_keep() {
        let (mut state, mut tx) = state();
        let harvests = state.model.harvests();
        assert_eq!(harvests.len(), 1);
        assert_eq!(harvests[0].1.len(), 2);
        assert!(state.model.records().iter().all(|r| r.id != "in-81" && r.id != "in-82"));
        let waiting = state.model.waiting();
        state.review_harvest("transkript-workshop", &mut tx);
        assert_eq!(state.model.waiting(), waiting + 2);
        assert!(state.model.harvests().is_empty());
    }

    #[test]
    fn a_notification_brings_its_card_to_the_top() {
        let (mut state, mut tx) = state();
        state.inbox_ui.notiert = true;
        state.go_to(crate::desktop::notification_target(None, None).or_card(Some("in-r3")), &mut tx);
        assert!(!state.inbox_ui.notiert);
        assert_eq!(state.card().unwrap().id, "in-r3");
    }

    #[test]
    fn records_are_not_in_the_pile_and_not_counted() {
        let (state, _) = state();
        let records = state.model.records();
        assert!(!records.is_empty());
        let pile = state.model.inbox();
        assert!(records.iter().all(|r| pile.iter().all(|p| p.id != r.id)));
        assert_eq!(state.model.waiting(), pile.len());
    }

    #[test]
    fn a_credential_leaves_the_field_when_it_is_sent() {
        let (mut state, mut tx) = state();
        // Bring the card that asks for a credential to the top.
        while state.card().is_some_and(|c| !state.request_choices(c).1.contains(&Field::Credential)) {
            let id = state.card().unwrap().id.clone();
            state.model.skip(&id);
        }
        assert!(state.request_field(Some(Field::Credential), &mut tx));
        state.inbox_ui.credential.replace_text("s3cret-value");
        state.request_send(Field::Credential, &mut tx);
        assert!(state.inbox_ui.credential.text.is_empty());
        assert!(!format!("{:?}", state.inbox_ui.receipt).contains("s3cret-value"));
    }

    #[test]
    fn an_approval_needs_a_second_key() {
        let (mut state, mut tx) = state();
        while state.card().is_some_and(|c| c.request.as_ref().is_none_or(|r| r.approval.is_none())) {
            let id = state.card().unwrap().id.clone();
            state.model.skip(&id);
        }
        let id = state.card().unwrap().id.clone();
        assert!(!state.request_side(Side::Right, true, &mut tx), "the first → only arms");
        assert_eq!(state.card().unwrap().id, id);
        assert!(state.request_side(Side::Right, true, &mut tx));
        assert_ne!(state.card().map(|c| c.id.clone()), Some(id));
    }
}

#[cfg(test)]
mod pile_tests {
    use crate::{State, api::{Api, InboxAction}, mock::Mock};
    use rune::Tx;

    #[test]
    fn an_undone_card_is_on_top_again() {
        // As the app starts: the first snapshot is the pile's order.
        let mut state = State::new();
        let mut mock = Mock::new();
        state.model = crate::state::Model::default();
        state.model.replace(mock.snapshot().unwrap());
        state.mock = Some(mock);
        state.model.show(crate::state::Screen::Inbox);
        let mut tx = Tx::default();
        let top = state.card().unwrap().id.clone();
        assert!(state.inbox_action(InboxAction::Accept, &mut tx));
        assert_ne!(state.card().map(|c| c.id.clone()), Some(top.clone()));
        state.undo_last(&mut tx);
        let order: Vec<_> = state.model.inbox().iter().map(|c| c.id.clone()).collect();
        assert_eq!(state.card().map(|c| c.id.clone()), Some(top), "{order:?} / {:?}", state.model.pile_order);
    }
}
