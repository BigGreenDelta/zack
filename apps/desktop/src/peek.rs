//! The peek (Space), as the web's `tasks/TaskPeek.tsx`: a look at the selected task without
//! leaving the list. What the row knows shows at once; the description, the Stand and the
//! latest comments fill in. Space or Esc closes it, Enter opens the panel, X, H and B act.
use crate::{State, api::{Comment, Result, Status, Task}, keys};
use rune::{Key, KeyEvent, Tx};

pub const SHEET: &str = "task-peek";

pub struct Peek {
    task: Task,
    pub detail: Option<(Task, Vec<Comment>)>,
}

/// What the peek offers for a status, by the lists' own rules: only a backlog task moves to
/// today, a started one would pause.
pub fn actions(task: &Task) -> Vec<Status> {
    let backlog = task.status == Status::Backlog;
    [
        (Status::Done, task.offers_status(Status::Done)),
        (Status::Todo, backlog),
        (Status::Backlog, !backlog && task.offers_status(Status::Backlog)),
    ]
    .into_iter()
    .filter_map(|(status, offered)| offered.then_some(status))
    .collect()
}

/// Whether Space, pressed while `focused` has the keyboard, is meant for the list: on a row or
/// on nothing. A button, a tab or a field keeps it.
pub fn on_list(focused: Option<&str>) -> bool {
    focused.is_none_or(|key| {
        key == "zack" || (["task-", "board-", "trash-open-", "team-"].iter().any(|row| key.starts_with(row)) && !key.starts_with("team-tab-"))
    })
}

impl State {
    /// The peeked task as the list has it now, else as it was when Space was pressed.
    pub fn peeked(&self) -> Option<&Task> {
        let task = &self.peek.as_ref()?.task;
        Some(self.selection_rows().into_iter().find(|row| row.num == task.num).unwrap_or(task))
    }

    pub fn open_peek(&mut self, task: Task, tx: &mut Tx) {
        self.peek = Some(Peek { task: task.clone(), detail: None });
        tx.focus_when_shown(SHEET, false);
        if let Some(mock) = &mut self.mock {
            let result = crate::live::detail(mock, &task);
            self.peek_detail(&task.id, &result);
        } else if let Some(worker) = &self.worker {
            worker.send(crate::live::Request::Detail(task));
        }
    }

    /// Back to the list: the cursor and the scroll stay where they were.
    pub fn close_peek(&mut self, _: &mut Tx) {
        self.peek = None;
    }

    pub fn peek_detail(&mut self, id: &str, result: &Result<(Task, Vec<Comment>)>) {
        if let (Some(peek), Ok(detail)) = (self.peek.as_mut().filter(|peek| peek.task.id == id), result) {
            peek.detail = Some(detail.clone());
        }
    }

    pub fn peek_act(&mut self, status: Status, tx: &mut Tx) {
        let Some(task) = self.peeked().filter(|task| actions(task).contains(&status)).cloned() else { return };
        self.close_peek(tx);
        self.task_status(task, status, tx);
    }

    pub fn peek_open(&mut self, tx: &mut Tx) {
        let Some(task) = self.peeked().cloned() else { return };
        self.close_peek(tx);
        self.open_panel(task, tx);
    }

    /// Every plain key while the peek is open: its own act, the list's rest.
    pub fn peek_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        if self.peek.is_none() {
            return false;
        }
        let act = [("task.done", Status::Done), ("task.today", Status::Todo), ("task.backlog", Status::Backlog)]
            .into_iter()
            .find(|(id, _)| keys::pressed(event, id));
        if keys::pressed(event, "list.peek") {
            if !tx.key_repeat() { self.close_peek(tx); }
        } else if keys::pressed(event, "list.open") {
            // A focused button in the sheet takes Enter itself.
            if tx.focused().is_some_and(|key| key.starts_with("peek-")) {
                return false;
            }
            if !tx.key_repeat() { self.peek_open(tx); }
        } else if let Some((_, status)) = act {
            if !tx.key_repeat() { self.peek_act(status, tx); }
        } else {
            return matches!(event.key, Key::Text(_));
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Screen, State, api::Api, mock::Mock};
    use rune::Mods;

    fn space() -> KeyEvent {
        KeyEvent { key: Key::Text(" ".into()), mods: Mods::default() }
    }

    fn state() -> State {
        let mut state = State::new();
        let mut mock = Mock::new();
        state.model.data = mock.snapshot().ok();
        state.mock = Some(mock);
        state
    }

    /// The whole window with its keymap in front of what has focus, as `App::on_key_capture`.
    fn window(state: State) -> rune::Runtime<State> {
        let mut rt = rune::Runtime::new(
            state,
            |state: &State, cx: &mut rune::Cx<State>| {
                crate::views::root(state, cx).on_key_preview(|state: &mut State, event, tx| crate::capture(state, event, tx))
            },
            (1180.0, 760.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        rt.frame(0.5);
        rt
    }

    #[test]
    fn the_actions_follow_the_status_as_on_the_web() {
        let of = |status| actions(&Task { status, ..Task::default() });
        assert_eq!(of(Status::Todo), [Status::Done, Status::Backlog]);
        assert_eq!(of(Status::Doing), [Status::Done, Status::Backlog]);
        assert_eq!(of(Status::Backlog), [Status::Done, Status::Todo]);
        assert_eq!(of(Status::Done), []);
        assert_eq!(of(Status::Draft), []);
    }

    #[test]
    fn space_opens_and_closes_the_peek_and_the_list_stays_put() {
        let (mut state, mut tx) = (state(), Tx::default());
        for screen in [Screen::Today, Screen::Backlog, Screen::Pinnwand, Screen::Alle] {
            state.show(screen, &mut tx);
            state.model.select(1);
            let selected = state.model.selected_task().unwrap().num;
            assert!(crate::capture(&mut state, &space(), &mut tx), "{screen:?}");
            assert_eq!(state.peeked().map(|task| task.num), Some(selected));
            assert!(state.peek.as_ref().unwrap().detail.is_some());
            // The list's own keys rest.
            assert!(crate::capture(&mut state, &KeyEvent { key: Key::Text("j".into()), mods: Mods::default() }, &mut tx));
            assert_eq!(state.model.selected_task().unwrap().num, selected);
            assert!(crate::capture(&mut state, &space(), &mut tx));
            assert!(state.peek.is_none());
            assert_eq!(state.model.selected_task().unwrap().num, selected);
        }
        state.show(Screen::Inbox, &mut tx);
        // The list stands beside the pile there too, and Space is the list's.
        assert!(crate::capture(&mut state, &space(), &mut tx));
        assert!(state.peek.is_some());
    }

    #[test]
    fn enter_opens_the_panel_and_x_finishes_the_peeked_task() {
        let (mut state, mut tx) = (state(), Tx::default());
        let num = state.model.selected_task().unwrap().num;
        crate::capture(&mut state, &space(), &mut tx);
        crate::capture(&mut state, &KeyEvent { key: Key::Enter, mods: Mods::default() }, &mut tx);
        assert!(state.peek.is_none());
        assert_eq!(state.panel.take().map(|panel| panel.task.num), Some(num));
        crate::capture(&mut state, &space(), &mut tx);
        crate::capture(&mut state, &KeyEvent { key: Key::Text("x".into()), mods: Mods::default() }, &mut tx);
        assert!(state.peek.is_none());
        assert!(state.model.data.as_ref().unwrap().tasks.iter().all(|task| task.num != num));
    }

    fn types_a_space(state: State, field: &str, text: fn(&State) -> &str) {
        let mut rt = window(state);
        rt.click(field);
        for typed in ["a", " ", "b"] {
            rt.key(KeyEvent { key: Key::Text(typed.into()), mods: Mods::default() });
        }
        rt.frame(1.0);
        assert_eq!(text(&rt.state), "a b");
        assert!(rt.state.peek.is_none());
    }

    #[test]
    fn space_types_a_space_in_the_composer_over_a_list() {
        let mut state = state();
        state.open_composer(&mut Tx::default());
        types_a_space(state, "composer-input", |state| &state.title.text);
    }

    #[test]
    fn space_types_a_space_in_the_comment_of_an_open_task() {
        let mut state = state();
        state.open_task(48, &mut Tx::default());
        types_a_space(state, "comment-input", |state| &state.panel.as_ref().unwrap().input.text);
    }

    #[test]
    fn space_belongs_to_the_list_on_a_row_and_to_a_button_that_has_focus() {
        assert!(on_list(None) && on_list(Some("zack")) && on_list(Some("task-48")) && on_list(Some("team-48")));
        assert!(!on_list(Some("new-task")) && !on_list(Some("team-tab-people")) && !on_list(Some("view-board")));
        let mut rt = window(state());
        rt.key(KeyEvent { key: Key::Tab, mods: Mods::default() });
        rt.frame(0.6);
        rt.key(space());
        rt.frame(1.0);
        assert!(rt.state.peek.is_none());
    }

    #[test]
    fn escape_closes_the_peek_and_nothing_behind_it() {
        let mut state = state();
        state.lists.selection.ids.insert(48);
        assert!(crate::capture(&mut state, &space(), &mut Tx::default()));
        let mut rt = window(state);
        rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
        rt.frame(1.0);
        assert!(rt.state.peek.is_none());
        assert!(!rt.state.lists.selection.ids.is_empty());
    }
}
