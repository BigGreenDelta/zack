use crate::{
    State, Submitted,
    api::{Edit, Field, InboxAction, InboxKind, Status, Undo},
    task_detail::Write,
};
use rune::Tx;

#[derive(Default)]
pub struct Activity {
    undo: Vec<Undo>,
    pub notice: Option<(String, bool)>,
    notice_until: Option<f64>,
    error: Option<(String, f64)>,
}

impl Edit {
    pub fn undo_caption(&self) -> Option<String> {
        let (num, action) = match self {
            Self::Status(task, status, _) => (
                task.num,
                match status {
                    Status::Done if task.weight.as_deref() == Some("big") => {
                        "Zur Freigabe geschickt"
                    }
                    Status::Done => "Erledigt",
                    Status::Doing => "Gestartet",
                    Status::Backlog => "In den Backlog",
                    Status::Trash => "In den Papierkorb",
                    Status::Review => "Zur Freigabe geschickt",
                    Status::Todo if task.status == Status::Doing => "Pausiert",
                    Status::Todo if task.status == Status::Done => "Wieder geöffnet",
                    Status::Todo => "In Heute geholt",
                    Status::Draft => "Entwurf",
                }
                .into(),
            ),
            Self::Approve(task) => (task.num, "Freigegeben".into()),
            Self::Reject(task) => (
                task.num,
                if task.status == Status::Draft {
                    "Verworfen"
                } else {
                    "Zurückgegeben"
                }
                .into(),
            ),
            Self::Claim(task) => (task.num, "Aufgabe genommen".into()),
            Self::Release(task) => (task.num, "Zurück an die Pinnwand".into()),
            Self::Assign(task, assignee) => (
                task.num,
                assignee.as_ref().map_or_else(
                    || "Zuweisung entfernt".into(),
                    |handle| format!("Zugewiesen an @{handle}"),
                ),
            ),
            Self::Block(task, _) => (task.num, "Blocker gesetzt".into()),
            Self::Unblock(task) => (task.num, "Blocker aufgehoben".into()),
            Self::Update(task, field) => (
                task.num,
                match field {
                    Field::Priority(_) => "Priorität geändert",
                    Field::Weight(_) => "Gewicht geändert",
                    Field::Due(_) => "Fälligkeit geändert",
                    Field::Project(_) => "Projekt geändert",
                }
                .into(),
            ),
            Self::Answer(task, _) => (task.num, "Beantwortet".into()),
            Self::Comment(task, _) => (task.num, "Kommentiert".into()),
            Self::Suggestion(task, _, apply) => (
                task.num,
                if *apply { "Übernommen" } else { "Verworfen" }.into(),
            ),
            Self::Inbox(item, action) => {
                let task = item.task.as_ref()?;
                let action = match (item.kind, action) {
                    (InboxKind::Expiry, InboxAction::Accept) => "Verlängert",
                    (InboxKind::Expiry, InboxAction::Drop) => "In den Papierkorb",
                    (InboxKind::Draft | InboxKind::Approval, InboxAction::Accept) => "Freigegeben",
                    (InboxKind::Suggestion, InboxAction::Accept) => "Übernommen",
                    (InboxKind::Draft | InboxKind::Suggestion, InboxAction::Drop) => "Verworfen",
                    (_, InboxAction::Accept) => "Angenommen",
                    (_, InboxAction::Later) => "Später",
                    (_, InboxAction::Pass(_)) => "Weitergegeben",
                    (_, InboxAction::Drop) => "Zurückgegeben",
                    (_, InboxAction::Answer(_)) => "Beantwortet",
                };
                (task.num, action.into())
            }
            Self::Panel(Write::Update(num, patch)) => {
                let caption = if patch.get("side").is_some() {
                    "Seite geändert"
                } else if patch.get("dueOn").is_some() {
                    "Fälligkeit geändert"
                } else if patch.get("options").is_some() {
                    "Antwortoptionen geändert"
                } else {
                    "Aufgabe geändert"
                };
                (*num, caption.into())
            }
            Self::Panel(Write::Link { task, remove, .. }) => (
                *task,
                if *remove {
                    "Verknüpfung entfernt"
                } else {
                    "Verknüpft"
                }
                .into(),
            ),
            Self::Extend(task) => (task.num, "Verlängert".into()),
            Self::Restore(task, _) => (task.num, "Zurückgeholt".into()),
            _ => return None,
        };
        Some(format!("{action} · Z-{num}"))
    }
}

impl State {
    pub fn notice(&mut self, message: impl Into<String>, undo: bool) {
        self.activity.notice = Some((message.into(), undo));
        self.activity.notice_until = None;
    }

    pub fn record_undo(&mut self, undo: Undo, caption: Option<String>) {
        self.activity.undo.push(undo.clone());
        self.undo = Some(undo);
        if let Some(caption) = caption {
            self.notice(caption, true);
        }
    }

    pub fn undo_last(&mut self, tx: &mut Tx) {
        if self.pending.is_some() {
            return;
        }
        if let Some(Undo::Wiki(action)) = self.undo.clone() {
            self.wiki_undo(action, tx);
        } else if let Some(undo) = self.undo.clone() {
            self.submit(Edit::Undo(undo), Submitted::Undo, tx);
        } else {
            self.notice("Nichts zum Rückgängigmachen.", false);
        }
    }

    pub fn forget_reverted_event(&mut self, id: &str) {
        self.activity.undo.retain_mut(|receipt| match receipt {
            Undo::Remote { events, inverse } => {
                events.retain(|event| event != id);
                !events.is_empty() || inverse.is_some()
            }
            Undo::Wiki(action) => action.forget_event(id),
            Undo::Mock | Undo::ProjectMock(_) | Undo::GraphMock(_) => true,
        });
        self.undo = self.activity.undo.last().cloned();
    }

    pub fn finish_undo(&mut self, remaining: Option<Undo>) {
        self.activity.undo.pop();
        if let Some(undo) = remaining {
            self.activity.undo.push(undo);
        }
        self.undo = self.activity.undo.last().cloned();
        if self.error.is_none() {
            self.notice("Rückgängig gemacht.", false);
        } else {
            self.activity.notice = None;
        }
        self.refresh_task_log();
    }

    pub fn poll_activity(&mut self, clock: f64, tx: &mut Tx) -> bool {
        let mut changed = false;
        if self.activity.notice.is_some() {
            let until = *self.activity.notice_until.get_or_insert(clock + 6.0);
            if clock >= until {
                self.activity.notice = None;
                changed = true;
            } else {
                tx.wake_at(until);
            }
        }
        if let Some(message) = &self.error {
            let until = match &self.activity.error {
                Some((previous, until)) if previous == message => *until,
                _ => {
                    let until = clock + 8.0;
                    self.activity.error = Some((message.clone(), until));
                    until
                }
            };
            if clock >= until {
                self.error = None;
                self.activity.error = None;
                changed = true;
            } else {
                tx.wake_at(until);
            }
        } else {
            self.activity.error = None;
        }
        changed
    }
}

#[cfg(test)]
#[test]
fn history_revert_prunes_only_the_matching_undo_event() {
    fn receipt(events: &[&str]) -> Undo {
        Undo::events(events.iter().map(|event| (*event).to_owned()).collect()).unwrap()
    }
    let mut state = State::new();
    state.record_undo(receipt(&["old"]), None);
    state.record_undo(receipt(&["sibling", "middle"]), None);
    state.record_undo(receipt(&["latest"]), None);
    state.finish_panel_write(Submitted::PanelRevert("latest".into()), false);
    assert!(
        matches!(state.undo.as_ref(), Some(Undo::Remote { events, .. }) if events == &["sibling", "middle"])
    );

    state.finish_panel_write(Submitted::PanelRevert("middle".into()), false);
    assert!(
        matches!(state.undo.as_ref(), Some(Undo::Remote { events, .. }) if events == &["sibling"])
    );
    state.finish_undo(None);
    assert!(matches!(state.undo.as_ref(), Some(Undo::Remote { events, .. }) if events == &["old"]));
}
