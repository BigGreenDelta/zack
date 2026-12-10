use std::collections::BTreeSet;

#[derive(Default)]
pub struct Selection {
    pub ids: BTreeSet<u32>,
    pub anchor: Option<u32>,
}

pub enum Gesture {
    Open,
    Toggle,
    Range,
    All,
}

impl Selection {
    pub fn marked(&self, id: u32, cursor: bool) -> bool {
        if self.ids.is_empty() {
            cursor
        } else {
            self.ids.contains(&id)
        }
    }

    pub fn reconcile(&mut self, order: &[u32]) {
        let visible: BTreeSet<_> = order.iter().copied().collect();
        self.ids.retain(|id| visible.contains(id));
        self.anchor = self.anchor.filter(|id| visible.contains(id));
    }

    pub fn apply(&mut self, order: &[u32], id: u32, gesture: Gesture) {
        let Some(end) = order.iter().position(|num| *num == id) else {
            return;
        };
        match gesture {
            Gesture::Open => self.ids.clear(),
            Gesture::Toggle => {
                if !self.ids.remove(&id) {
                    self.ids.insert(id);
                }
            }
            Gesture::Range => {
                let start = order
                    .iter()
                    .position(|num| Some(*num) == self.anchor)
                    .unwrap_or(end);
                self.ids = order[start.min(end)..=start.max(end)]
                    .iter()
                    .copied()
                    .collect();
                self.anchor = Some(order[start]);
                return;
            }
            Gesture::All => self.ids = order.iter().copied().collect(),
        }
        self.anchor = Some(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gestures_use_visible_order() {
        let mut selection = Selection::default();
        for (gesture, id, expected) in [
            (Gesture::Open, 4, vec![]),
            (Gesture::Range, 7, vec![2, 4, 7]),
            (Gesture::Range, 2, vec![2, 4]),
            (Gesture::Toggle, 4, vec![2]),
            (Gesture::All, 2, vec![2, 4, 7, 9]),
        ] {
            selection.apply(&[4, 2, 7, 9], id, gesture);
            assert_eq!(selection.ids.iter().copied().collect::<Vec<_>>(), expected);
        }
        selection.reconcile(&[9, 4]);
        assert_eq!(selection.ids, [4, 9].into());
    }
}

use crate::{
    Screen, State,
    api::{Edit, Field, Status, Task},
};
use rune::{KeyEvent, Tx};
impl State {
    pub(crate) fn selection_rows(&self) -> Vec<&Task> {
        if self.trash_list_focused() {
            let mut rows: Vec<_> = self
                .lists
                .trash
                .as_ref()
                .and_then(|result| result.as_ref().ok())
                .into_iter()
                .flatten()
                .collect();
            rows.sort_by(|a, b| b.trashed_at.cmp(&a.trashed_at));
            return rows;
        }
        if self.model.screen == Screen::Team {
            let Some(data) = self.model.data.as_ref() else {
                return Vec::new();
            };
            let Some(person) = self
                .lists
                .team_owner
                .as_ref()
                .and_then(|owner| data.actors.iter().find(|p| &p.id == owner))
            else {
                return Vec::new();
            };
            return crate::views::pages::person_rows(data, person);
        }
        let tasks = self.model.tasks();
        if self.model.screen == Screen::Project
            && let (Some(data), Some(project)) = (&self.model.data, self.model.current_project())
        {
            let side =
                (project.tier.as_deref() == Some("produkt")).then(|| self.active_project_side());
            return std::iter::once(project)
                .chain(crate::views::projects::children(data, project))
                .flat_map(|group| {
                    tasks.iter().copied().filter(move |t| {
                        data.project(t).is_some_and(|p| p.id == group.id)
                            && side
                                .is_none_or(|side| t.side.as_deref().unwrap_or("produkt") == side)
                    })
                })
                .collect();
        }
        tasks
    }

    pub(crate) fn selection_order(&self) -> Vec<u32> {
        let tasks = self.selection_rows();
        if self.model.screen == Screen::Alle && self.model.board {
            crate::list_tools::BOARD
                .iter()
                .flat_map(|status| {
                    tasks
                        .iter()
                        .filter(move |t| t.status == *status)
                        .map(|t| t.num)
                })
                .collect()
        } else {
            tasks.iter().map(|t| t.num).collect()
        }
    }

    fn trash_list_focused(&self) -> bool {
        self.model.screen == Screen::Backlog && self.lists.trash_open && self.lists.trash_focused
    }

    pub fn press_task(&mut self, task: Task, tx: &mut Tx) {
        self.lists.trash_focused = task.status == Status::Trash;
        if self.model.screen == Screen::Project
            && self
                .model
                .current_project()
                .is_some_and(|p| p.tier.as_deref() == Some("produkt"))
        {
            self.projects.side = Some(if task.side.as_deref() == Some("sales") {
                "sales"
            } else {
                "produkt"
            });
        }
        let order = self.selection_order();
        let mods = tx.mods();
        let gesture = if mods.shift {
            Gesture::Range
        } else if mods.ctrl || mods.logo || mods.cmd {
            Gesture::Toggle
        } else {
            Gesture::Open
        };
        self.lists.selection.reconcile(&order);
        self.lists.selection.anchor = self
            .lists
            .selection
            .anchor
            .or_else(|| self.model.selected_task().map(|t| t.num));
        let open = matches!(gesture, Gesture::Open);
        self.lists.selection.apply(&order, task.num, gesture);
        if let Some(idx) = self.model.tasks().iter().position(|t| t.num == task.num) {
            self.model.selected = idx;
        }
        self.lists.board_selected = Some(task.num);
        if open {
            self.open_panel(task, tx);
        }
    }

    pub fn task_selection_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        if tx.text_focused()
            || (!self.model.screen.lists_tasks() && self.model.screen != Screen::Team)
            || (self.model.screen == Screen::Alle && self.model.graph)
            || (self.model.screen == Screen::Project
                && self.projects.tab != crate::views::projects::Tab::Tasks)
            || self.heute_routines_shown()
        {
            return false;
        }
        if self.model.screen == Screen::Backlog
            && let Some(focus) = tx.focused()
        {
            if let Some(num) = focus
                .strip_prefix("trash-open-")
                .and_then(|id| id.parse().ok())
            {
                self.lists.trash_focused = true;
                self.lists.board_selected = Some(num);
            } else if focus.starts_with("task-") {
                self.lists.trash_focused = false;
            }
        }
        if self.model.screen == Screen::Team
            && let Some(key) = tx.focused().and_then(|k| k.strip_prefix("team-"))
            && let Some(data) = &self.model.data
            && let Some(task) = data.tasks.iter().find(|t| t.id == key)
            && let Some(actor) = data.actor(task.assignee_id.as_deref(), task.assignee.as_deref())
        {
            self.lists.team_owner = Some(actor.owner_id.as_ref().unwrap_or(&actor.id).clone());
            self.lists.board_selected = Some(task.num);
        }
        let order = self.selection_order();
        self.lists.selection.reconcile(&order);
        let Some(first) = order.first().copied() else {
            return false;
        };
        let cursor = if (self.model.screen == Screen::Alle && self.model.board)
            || self.model.screen == Screen::Team
            || self.trash_list_focused()
        {
            self.lists.board_selected
        } else {
            self.model.selected_task().map(|t| t.num)
        }
        .unwrap_or(first);
        if crate::views::context::selection_shortcut(self, cursor, event, tx) {
            return true;
        }
        use crate::keys::hit;
        let all = hit(self, event, tx, "list.selectAll");
        let delta = if hit(self, event, tx, "list.extendDown") {
            1
        } else if hit(self, event, tx, "list.extendUp") {
            -1
        } else {
            0
        };
        let copy = hit(self, event, tx, "list.copySelection");
        if !all && delta == 0 && !copy {
            return false;
        }
        if copy {
            let origin = self.origin().unwrap_or_default();
            let tasks = self.selection_rows();
            let lines: Vec<_> = order
                .iter()
                .filter(|id| {
                    if self.lists.selection.ids.is_empty() {
                        **id == cursor
                    } else {
                        self.lists.selection.ids.contains(id)
                    }
                })
                .filter_map(|id| tasks.iter().find(|t| t.num == *id))
                .map(|t| format!("{} {} {origin}/?t={}", t.reference(), t.title, t.num))
                .collect();
            tx.copy(lines.join("\n"));
            return true;
        }
        let idx = order.iter().position(|id| *id == cursor).unwrap_or(0);
        let next = order[idx.saturating_add_signed(delta).min(order.len() - 1)];
        self.lists.selection.anchor.get_or_insert(cursor);
        self.lists.selection.apply(
            &order,
            next,
            if all { Gesture::All } else { Gesture::Range },
        );
        if let Some(i) = self.model.tasks().iter().position(|t| t.num == next) {
            self.model.selected = i;
        }
        self.lists.board_selected = Some(next);
        if let Some(task) = self.selection_rows().into_iter().find(|t| t.num == next) {
            let key = if self.trash_list_focused() {
                format!("trash-open-{}", task.num)
            } else if self.model.screen == Screen::Team {
                format!("team-{}", task.id)
            } else if self.model.screen == Screen::Alle && self.model.board {
                format!("board-{}", task.id)
            } else {
                task.row_key()
            };
            tx.scroll_into_view(key.clone());
            tx.focus_when_shown(key, true);
        }
        true
    }

    pub fn expand_selected_edit(&self, edit: Edit) -> Edit {
        if self.panel.is_some() || self.lists.selection.ids.len() < 2 {
            return edit;
        }
        let num = match &edit {
            Edit::Status(t, ..)
            | Edit::Restore(t, ..)
            | Edit::Assign(t, _)
            | Edit::Plan(t, _)
            | Edit::Update(t, Field::Side(_) | Field::Project(_))
            | Edit::Approve(t) => t.num,
            _ => return edit,
        };
        if !self.lists.selection.ids.contains(&num) {
            return edit;
        }
        let jobs = self
            .selection_rows()
            .into_iter()
            .filter(|t| self.lists.selection.ids.contains(&t.num))
            .map(|t| {
                Ok(match &edit {
                    Edit::Status(_, Status::Done, _) if t.status == Status::Review => {
                        Edit::Approve(t.clone())
                    }
                    Edit::Status(_, s, n) => Edit::Status(t.clone(), *s, n.clone()),
                    Edit::Restore(_, reason, status) => {
                        Edit::Restore(t.clone(), reason.clone(), *status)
                    }
                    Edit::Assign(_, v) => Edit::Assign(t.clone(), v.clone()),
                    Edit::Plan(_, v) => Edit::Plan(t.clone(), v.clone()),
                    Edit::Update(_, v) => Edit::Update(t.clone(), v.clone()),
                    Edit::Approve(_) => Edit::Approve(t.clone()),
                    _ => unreachable!(),
                })
            })
            .collect();
        Edit::Selection(jobs)
    }
}
