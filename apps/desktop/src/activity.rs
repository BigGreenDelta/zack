use crate::{
    State, Submitted,
    api::{Edit, Field, InboxAction, InboxKind, Status, Undo},
    task_detail::Write,
};
use rune::Tx;

#[derive(Default)]
pub struct Activity {
    /// Undo receipts, oldest first, each with an id so a finished undo settles the receipt
    /// it was started for even when newer ones were added meanwhile.
    undo: Vec<(u64, Undo)>,
    next: u64,
    /// The receipt whose undo is on its way.
    running: Option<u64>,
    pub notice: Option<(String, bool)>,
    notice_receipt: Option<u64>,
    notice_until: Option<f64>,
    error: Option<(String, f64)>,
}

impl Edit {
    pub fn undo_caption(&self) -> Option<String> {
        let (num, action) = match self {
            Self::Area(_, name, enabled) => {
                return Some(format!("{name} {}", if *enabled { "eingeschaltet" } else { "ausgeschaltet" }));
            }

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
                    Status::Unknown => "Status geändert",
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
                    Field::Side("sales") => crate::i18n::messages::project_task_side_moved_sales(),
                    Field::Side(_) => crate::i18n::messages::project_task_side_moved_product(),
                }
                .into(),
            ),
            // Where the answer went and what happens next: the one who asked hears it.
            Self::Answer(task, answer) => (task.num, crate::requests::answered_task(task, answer)),
            Self::Comment(task, _) => (task.num, "Kommentiert".into()),
            Self::Suggestion(task, _, apply) => (
                task.num,
                if *apply { "Übernommen" } else { "Verworfen" }.into(),
            ),
            Self::Inbox(item, action) => {
                if let Some(idea) = &item.idea {
                    let action = match (item.kind, action) {
                        (InboxKind::ExperimentDue, InboxAction::Accept) => "Experiment geöffnet",
                        (InboxKind::ExperimentDue, InboxAction::Drop) => "Erledigt",
                        (InboxKind::IdeaRevisit, InboxAction::Accept) => "Idee wieder geöffnet",
                        (InboxKind::IdeaRevisit, InboxAction::Drop) => "Weiter geparkt",
                        (InboxKind::IdeaDraft, InboxAction::Accept) => "Idee übernommen (Funke)",
                        (InboxKind::IdeaDraft, InboxAction::Drop) => "Ideen-Vorschlag verworfen",
                        (InboxKind::IdeaSuggestion, InboxAction::Accept) => "Ideen-Vorschlag übernommen",
                        (InboxKind::IdeaSuggestion, InboxAction::Drop) => "Ideen-Vorschlag verworfen",
                        _ => return None,
                    };
                    return Some(format!("{action} · I-{}", idea.num));
                }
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
            Self::Plan(task, on) => (task.num, match on.as_deref().and_then(crate::views::due_label) {
                Some((day, _)) => format!("Eingeplant für {day}"),
                None => "Tagesplanung entfernt".into(),
            }),
            Self::Restore(task, _) => (task.num, "Zurückgeholt".into()),
            Self::Idea(edit) => return edit.caption.clone(),
            Self::Request(edit) if edit.reply.undoable() => return Some(edit.caption()),
            Self::Clear(..) => return Some("Gesehen".into()),
            Self::Drafts { approve, rows, .. } => {
                let count = rows.len();
                return Some(match (approve, count) {
                    (true, 1) => "Entwurf übernommen".into(),
                    (true, n) => format!("{n} Entwürfe übernommen"),
                    (false, 1) => "Entwurf verworfen".into(),
                    (false, n) => format!("{n} Entwürfe verworfen"),
                });
            }
            Self::Records(items) => {
                return Some(if items.len() == 1 {
                    "1 Eintrag festgeschrieben".into()
                } else {
                    format!("{} Einträge festgeschrieben", items.len())
                });
            }
            _ => return None,
        };
        Some(format!("{action} · Z-{num}"))
    }
}

impl State {
    pub fn notice(&mut self, message: impl Into<String>, undo: bool) {
        self.activity.notice = Some((message.into(), undo));
        self.activity.notice_receipt = None;
        self.activity.notice_until = None;
    }

    pub fn record_undo(&mut self, undo: Undo, caption: Option<String>) {
        self.activity.next += 1;
        let id = self.activity.next;
        self.activity.undo.push((id, undo.clone()));
        self.undo = Some(undo);
        if let Some(caption) = caption {
            self.notice(caption, true);
            self.activity.notice_receipt = Some(id);
        } else if self.activity.notice.as_ref().is_some_and(|(_, can_undo)| *can_undo) {
            self.activity.notice = None;
            self.activity.notice_receipt = None;
            self.activity.notice_until = None;
        }
    }

    /// The id of the newest undo entry.
    pub fn last_undo(&self) -> Option<u64> {
        self.activity.undo.last().map(|(id, _)| *id)
    }

    pub fn undo_last(&mut self, tx: &mut Tx) {
        if self.activity.running.is_some() {
            self.notice("Rückgängig läuft noch.", false);
            return;
        }
        if self.pending.is_some() {
            return;
        }
        let Some((id, undo)) = self.activity.undo.last().cloned() else {
            self.notice("Nichts zum Rückgängigmachen.", false);
            return;
        };
        self.activity.running = Some(id);
        let started = match undo {
            Undo::Wiki(action) => self.wiki_undo(action, tx),
            undo => {
                self.submit(Edit::Undo(undo), Submitted::Undo, tx);
                true
            }
        };
        if !started {
            self.activity.running = None;
        }
    }

    fn sync_undo(&mut self) {
        self.undo = self.activity.undo.last().map(|(_, undo)| undo.clone());
        if self.activity.notice_receipt.is_some()
            && self.activity.undo.last().map(|(id, _)| *id) != self.activity.notice_receipt
        {
            self.activity.notice = None;
            self.activity.notice_receipt = None;
            self.activity.notice_until = None;
        }
    }

    pub fn forget_reverted_event(&mut self, id: &str) {
        self.activity.undo.retain_mut(|(_, receipt)| match receipt {
            Undo::Remote { events, inverse } => {
                events.retain(|event| event != id);
                !events.is_empty() || inverse.is_some()
            }
            Undo::Wiki(action) => action.forget_event(id),
            Undo::Mock | Undo::ProjectMock(_) | Undo::GraphMock(_) | Undo::IdeasMock | Undo::AsseMock | Undo::TimeMock => true,
        });
        self.sync_undo();
    }

    /// The receipt the running undo was started for (the newest one when none runs); its id.
    fn settle_undo(&mut self, remaining: Option<Undo>, done: bool) -> Option<u64> {
        let remaining_was_some = remaining.is_some();
        let id = self.activity.running.take().or_else(|| self.activity.undo.last().map(|(id, _)| *id));
        if let Some(at) = self.activity.undo.iter().position(|(receipt, _)| Some(*receipt) == id) {
            match remaining.and_then(|undo| still_open(undo, &self.activity.undo[at].1)) {
                Some(undo) => self.activity.undo[at].1 = undo,
                None if remaining_was_some || done => {
                    self.activity.undo.remove(at);
                }
                None => {}
            }
        }
        self.sync_undo();
        id
    }

    /// An undo failed: its receipt stays, cut down to `remaining` when part of it went through.
    pub fn abandon_undo(&mut self, remaining: Option<Undo>) {
        self.settle_undo(remaining, false);
    }

    pub fn finish_undo(&mut self, remaining: Option<Undo>) {
        let id = self.settle_undo(remaining, true);
        // The answer was taken back: what its receipt said no longer holds, whatever the next
        // refresh brings.
        if id.is_some() && self.inbox_ui.receipt.as_ref().is_some_and(|r| r.undo == id) {
            self.inbox_ui.receipt = None;
        }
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

/// What an undo left to do, without the events pruned from its receipt meanwhile (reverted in
/// Verlauf while the undo ran); `None` when nothing is left.
fn still_open(mut remaining: Undo, receipt: &Undo) -> Option<Undo> {
    let left = match (&mut remaining, receipt) {
        (Undo::Wiki(action), Undo::Wiki(current)) => action.keep_events_of(current),
        (Undo::Remote { events, inverse }, Undo::Remote { events: current, .. }) => {
            events.retain(|event| current.contains(event));
            !events.is_empty() || inverse.is_some()
        }
        _ => true,
    };
    left.then_some(remaining)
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

#[cfg(test)]
#[test]
fn captionless_undo_dismisses_stale_undo_toast() {
    let mut state = State::new();
    let first = Undo::events(vec!["evt-win".into()]).unwrap();
    let second = Undo::events(vec!["evt-routine".into()]).unwrap();
    state.record_undo(first, Some("Erfolg festgehalten.".into()));
    assert_eq!(
        state.activity.notice,
        Some(("Erfolg festgehalten.".into(), true))
    );
    // A later write without its own caption pushes a newer undo target: the old toast must go.
    state.record_undo(second, None);
    assert_eq!(state.activity.notice, None);
    assert!(matches!(
        state.undo.as_ref(),
        Some(Undo::Remote { events, .. }) if events == &["evt-routine"]
    ));
}
