use crate::api::{InboxAction, InboxItem, InboxKind, Priority, Project, Snapshot, Status, Task};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Screen {
    #[default]
    Today,
    Pinnwand,
    Inbox,
    Backlog,
    Project,
    Alle,
    Team,
    Verlauf,
    Wiki,
    Agents,
    Projects,
    Zeit,
}

impl Screen {
    pub const NAV: [Screen; 5] = [Screen::Today, Screen::Pinnwand, Screen::Inbox, Screen::Backlog, Screen::Zeit];
    pub const MORE: [Screen; 6] = [Screen::Alle, Screen::Team, Screen::Verlauf, Screen::Wiki, Screen::Agents, Screen::Projects];

    pub fn area(self) -> Option<&'static str> {
        match self {
            Self::Wiki => Some("wiki"),
            Self::Zeit => Some("time"),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Today => "Heute",
            Self::Pinnwand => "Pinnwand",
            Self::Inbox => "Inbox",
            Self::Backlog => "Backlog",
            Self::Project => "Projekt",
            Self::Alle => "Alle Aufgaben",
            Self::Team => "Team",
            Self::Verlauf => "Verlauf",
            Self::Wiki => "Wiki",
            Self::Agents => "Agents",
            Self::Projects => "Projekte",
            Self::Zeit => "Zeit",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Today => "today",
            Self::Pinnwand => "pinnwand",
            Self::Inbox => "inbox",
            Self::Backlog => "backlog",
            Self::Project => "project",
            Self::Alle => "alle",
            Self::Team => "team",
            Self::Verlauf => "verlauf",
            Self::Wiki => "wiki",
            Self::Agents => "agents",
            Self::Projects => "projekte",
            Self::Zeit => "zeit",
        }
    }

    /// The matching page of the web app, for "Im Browser öffnen".
    pub fn path(self) -> &'static str {
        match self {
            Self::Today => "/",
            Self::Pinnwand => "/pinnwand",
            Self::Inbox => "/inbox",
            Self::Backlog => "/backlog",
            Self::Project => "/projekte",
            Self::Alle => "/alle",
            Self::Team => "/team",
            Self::Verlauf => "/verlauf",
            Self::Wiki => "/wiki",
            Self::Agents => "/agents",
            Self::Projects => "/projekte",
            Self::Zeit => "/zeit",
        }
    }

    /// Screens whose content is a selectable task list.
    pub fn lists_tasks(self) -> bool {
        matches!(
            self,
            Self::Today | Self::Pinnwand | Self::Backlog | Self::Project | Self::Alle
        )
    }
}

/// The filters of "Alle Aufgaben". `None` shows everything.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub person: Option<String>,
    pub project: Option<String>,
    pub weight: Option<&'static str>,
    pub priority: Option<Priority>,
    pub tag: Option<String>,
    pub status: Option<Status>,
    pub show_done: bool,
    pub tier: Option<String>,
}

impl Filter {
    pub fn active(&self) -> bool {
        *self != Self::default()
    }
}

#[derive(Default)]
pub struct Model {
    pub data: Option<Snapshot>,
    pub screen: Screen,
    pub selected: usize,
    /// The project whose list `Screen::Project` shows.
    pub project: Option<String>,
    pub filter: Filter,
    pub board: bool,
    pub graph: bool,
    /// Inbox cards put back with "Später", in the order they were skipped.
    pub skipped: Vec<String>,
    /// The pile's order as last shown, so a refresh never reorders the cards a person sees.
    pub pile_order: Vec<String>,
    pub table: bool,
    pub sort: Option<(crate::list_tools::Column, bool)>,
    pub all_done: Vec<Task>,
}

impl Model {
    pub fn tasks(&self) -> Vec<&Task> {
        let Some(data) = &self.data else {
            return Vec::new();
        };
        let project_ids = self.project_family(data);
        let mut tasks: Vec<_> = data
            .tasks
            .iter()
            .chain(self.all_done.iter().filter(|_| self.screen == Screen::Alle && !self.board
                && (self.filter.show_done || self.filter.status == Some(Status::Done))))
            .filter(|task| match self.screen {
                Screen::Today => {
                    data.mine(task)
                        && matches!(
                            task.status,
                            Status::Todo | Status::Doing | Status::Draft | Status::Review
                        )
                }
                // Like the web Backlog: the whole team's, unassigned work included.
                Screen::Backlog => task.status == Status::Backlog,
                Screen::Pinnwand => {
                    task.assignee.is_none()
                        && task.assignee_id.is_none()
                        && matches!(task.status, Status::Todo | Status::Backlog | Status::Doing)
                }
                Screen::Project => data
                    .project(task)
                    .is_some_and(|p| project_ids.contains(&p.id.as_str())),
                Screen::Alle => self.matches(data, task),
                _ => false,
            })
            .collect();
        if self.screen == Screen::Backlog {
            // As the web Backlog: soonest to expire first, then tasks with a deadline, by date.
            tasks.sort_by_key(|task| (self.group(task), task.due_on.clone(), task.expires_at, task.num));
        } else {
            tasks.sort_by_key(|task| (self.group(task), std::cmp::Reverse(task.priority), task.num));
        }
        if self.screen == Screen::Alle && self.table {
            if let Some(sort) = self.sort {
                tasks.sort_by(|a, b| crate::list_tools::compare(data, a, b, sort));
            }
        }
        tasks
    }

    /// Heute lists work first, then what waits for approval, then drafts. The Backlog lists
    /// expiring tasks first, then those with a deadline.
    pub fn group(&self, task: &Task) -> u8 {
        match (self.screen, task.status) {
            (Screen::Backlog, _) if task.due_on.is_some() => 1,
            (Screen::Today, Status::Review) => 1,
            (Screen::Today, Status::Draft) => 2,
            _ => 0,
        }
    }

    /// The heading above a group of [`Self::group`].
    pub fn group_title(&self, group: u8) -> &'static str {
        match (self.screen, group) {
            (Screen::Backlog, _) => "Mit Termin",
            (_, 1) => "Wartet auf Freigabe",
            _ => "Entwürfe, warten auf dich",
        }
    }

    fn matches(&self, data: &Snapshot, task: &Task) -> bool {
        let f = &self.filter;
        (self.board || f.status.is_none_or(|status| task.status == status))
        && f.tier.as_ref().is_none_or(|tier| data.project(task).is_some_and(|p| p.tier.as_ref() == Some(tier)))
        && f.person.as_ref().is_none_or(|handle| {
            if handle == "__none" { return task.assignee_id.is_none() && task.assignee.is_none(); }
            data.actor(task.assignee_id.as_deref(), task.assignee.as_deref())
                .is_some_and(|a| &a.handle == handle)
        }) && f.project.as_ref().is_none_or(|slug| {
            data.project(task).is_some_and(|p| {
                &p.slug == slug
                    || p.parent_id.as_ref().is_some_and(|parent| {
                        data.projects.iter().any(|q| &q.id == parent && &q.slug == slug)
                    })
            })
        }) && f
            .weight
            .is_none_or(|w| task.weight.as_deref().unwrap_or("easy") == w)
            && f.priority.is_none_or(|p| task.priority == p)
            && f.tag.as_ref().is_none_or(|tag| {
                task.tags.as_ref().is_some_and(|tags| tags.contains(tag))
            })
    }

    /// The current project and its subprojects.
    fn project_family<'a>(&self, data: &'a Snapshot) -> Vec<&'a str> {
        let Some(slug) = &self.project else {
            return Vec::new();
        };
        let Some(root) = data.projects.iter().find(|p| &p.slug == slug) else {
            return Vec::new();
        };
        std::iter::once(root.id.as_str())
            .chain(
                data.projects
                    .iter()
                    .filter(|p| p.parent_id.as_deref() == Some(root.id.as_str()))
                    .map(|p| p.id.as_str()),
            )
            .collect()
    }

    pub fn current_project(&self) -> Option<&Project> {
        let slug = self.project.as_ref()?;
        self.data.as_ref()?.projects.iter().find(|p| &p.slug == slug)
    }

    pub fn selected_task(&self) -> Option<Task> {
        self.tasks().get(self.selected).map(|t| (*t).clone())
    }

    /// The inbox in display order: skipped cards wait at the back.
    /// Whether "Neue Aufgabe" floats over the content: on task lists, not on the board.
    pub fn floats_pill(&self) -> bool {
        self.screen.lists_tasks() && !(self.screen == Screen::Alle && self.board)
    }

    /// The pile: blockers only, in the order a person is working in (`pile_order`), cards
    /// that arrived since behind them in the shared order, skipped cards at the back.
    pub fn inbox(&self) -> Vec<&InboxItem> {
        let Some(data) = &self.data else {
            return Vec::new();
        };
        let place = |item: &InboxItem| {
            self.pile_order.iter().position(|id| *id == item.id).unwrap_or(usize::MAX)
        };
        let mut cards: Vec<_> = data
            .inbox
            .iter()
            .filter(|item| !item.kind.is_time_kind())
            .filter(|item| !self.skipped.contains(&item.id) && !crate::requests::is_record(item, data))
            .collect();
        cards.sort_by(|a, b| {
            place(a).cmp(&place(b)).then_with(|| crate::requests::compare(a, b, data))
        });
        cards.extend(self.skipped.iter().filter_map(|id| {
            data.inbox
                .iter()
                .find(|item| &item.id == id && !item.kind.is_time_kind() && !crate::requests::is_record(item, data))
        }));
        cards
    }

    /// Harvests, one row each under Notiert ("N Vorschläge aus der Ernte"): the source and its
    /// drafts. Records, never in the pile or the count, opened or not.
    pub fn harvests(&self) -> Vec<(String, Vec<&InboxItem>)> {
        let Some(data) = &self.data else { return Vec::new() };
        let mut rows: Vec<(String, Vec<&InboxItem>)> = Vec::new();
        for item in data.inbox.iter().filter(|item| crate::requests::is_record(item, data)) {
            let Some(source) = crate::requests::harvest(item) else { continue };
            match rows.iter_mut().find(|(s, _)| s == source) {
                Some((_, items)) => items.push(item),
                None => rows.push((source.to_string(), vec![item])),
            }
        }
        rows
    }

    /// How many cards wait for a person: what the rail, the Dock badge and the header count.
    pub fn waiting(&self) -> usize {
        self.inbox().len()
    }

    /// What agents noted for their own work, and what needs nothing from anyone ("Notiert"):
    /// grouped by sender, then project, oldest first.
    pub fn records(&self) -> Vec<&InboxItem> {
        let Some(data) = &self.data else {
            return Vec::new();
        };
        let mut records: Vec<_> = data
            .inbox
            .iter()
            .filter(|item| crate::requests::is_record(item, data) && crate::requests::harvest(item).is_none())
            .collect();
        records.sort_by(|a, b| {
            let group = |item: &InboxItem| {
                (
                    crate::requests::sender(item, data).name().to_string(),
                    item.task.as_ref().and_then(|t| t.project.clone()).unwrap_or_default(),
                )
            };
            group(a).cmp(&group(b)).then_with(|| a.created_at.cmp(&b.created_at)).then_with(|| a.id.cmp(&b.id))
        });
        records
    }

    pub fn unskip(&mut self, id: &str) {
        self.skipped.retain(|other| other != id);
    }

    pub fn skip(&mut self, id: &str) {
        self.skipped.retain(|other| other != id);
        self.skipped.push(id.into());
    }

    pub fn select(&mut self, delta: isize) {
        self.selected = self.selected.saturating_add_signed(delta);
        self.clamp_selection();
    }

    pub fn clamp_selection(&mut self) {
        self.selected = self.selected.min(self.tasks().len().saturating_sub(1));
    }

    pub fn show(&mut self, screen: Screen) {
        if self.screen != screen {
            self.screen = screen;
            self.selected = 0;
        }
    }

    pub fn show_project(&mut self, slug: &str) {
        self.project = Some(slug.into());
        self.screen = Screen::Project;
        self.selected = 0;
    }

    pub fn replace(&mut self, mut snapshot: Snapshot) {
        if let Some(previous) = &self.data {
            let cached: std::collections::HashMap<_, _> = previous
                .tasks
                .iter()
                .filter(|task| task.body.is_some())
                .map(|task| (&task.id, task))
                .collect();
            for task in &mut snapshot.tasks {
                if task.body.is_none() {
                    if let Some(old) = cached
                        .get(&task.id)
                        .filter(|old| old.updated_at == task.updated_at)
                    {
                        task.body.clone_from(&old.body);
                    }
                }
            }
        }
        self.skipped
            .retain(|id| snapshot.inbox.iter().any(|item| &item.id == id));
        self.restore(Some(snapshot));
        // Nothing moves under the hands: cards keep their place, new ones join the end. A card
        // that left keeps its place too, so one brought back by undo is on top again.
        let fresh: Vec<String> = self
            .inbox()
            .iter()
            .map(|item| item.id.clone())
            .filter(|id| !self.pile_order.contains(id))
            .collect();
        self.pile_order.extend(fresh);
        if self.pile_order.len() > 2000 {
            self.pile_order.drain(..self.pile_order.len() - 2000);
        }
    }

    /// Swaps the data (a rollback, say) and keeps the selected task selected by id.
    pub fn restore(&mut self, data: Option<Snapshot>) {
        self.keeping_selection(|model| model.data = data);
    }

    /// Runs `change` and keeps the same task selected even when rows above it come or go. When
    /// the selected task itself leaves the list, the row that takes its place is selected.
    fn keeping_selection(&mut self, change: impl FnOnce(&mut Self)) {
        let selected = self.tasks().get(self.selected).map(|t| t.id.clone());
        change(self);
        if let Some(index) =
            selected.and_then(|id| self.tasks().iter().position(|task| task.id == id))
        {
            self.selected = index;
        }
        self.clamp_selection();
    }

    /// The workspace and project lists have independent limits. Keep project rows
    /// absent from the workspace snapshot available to the same selection and edit paths.
    pub fn include_project_tasks(&mut self, tasks: Vec<Task>) {
        self.keeping_selection(|model| {
            if let Some(data) = &mut model.data {
                let known: std::collections::HashSet<_> = data.tasks.iter().map(|task| task.id.clone()).collect();
                data.tasks.extend(tasks.into_iter().filter(|task| !known.contains(&task.id)));
            }
        });
    }

    pub fn update_task(&mut self, id: &str, change: impl FnOnce(&mut Task)) {
        self.keeping_selection(|model| {
            if let Some(task) = model
                .data
                .as_mut()
                .and_then(|d| d.tasks.iter_mut().find(|t| t.id == id))
            {
                change(task);
            }
        });
    }

    pub fn move_task(&mut self, id: &str, status: Status) {
        self.update_task(id, |task| task.status = status);
    }

    pub fn remove_card(&mut self, id: &str) {
        if let Some(data) = &mut self.data {
            data.inbox.retain(|item| item.id != id);
        }
        self.skipped.retain(|other| other != id);
    }
}

/// Whether "Später" only moves the card to the back (nothing changes on the server).
pub fn skips(item: &InboxItem) -> bool {
    !matches!(item.kind, InboxKind::Assigned | InboxKind::Answer) || item.task.is_none()
}

pub fn eyebrow(kind: InboxKind) -> &'static str {
    match kind {
        InboxKind::Assigned => "Neu für dich",
        InboxKind::Answer => "Frage an dich",
        InboxKind::Draft => "Entwurf",
        InboxKind::Approval => "Freigabe",
        InboxKind::Expiry => "Backlog",
        InboxKind::Suggestion => "Vorschlag",
        InboxKind::Mention => "Erwähnung",
        InboxKind::TimeSubmitted => "Woche freigeben",
        InboxKind::TimeRejected => "Woche zurückgegeben",
        InboxKind::TimeReminder => "Timer-Erinnerung",
        InboxKind::TimeRunaway => "Timer läuft zu lange",
        InboxKind::TimeBudget => "Projektbudget",
        InboxKind::Unknown => "Unbekannt",
        InboxKind::Request => "Anfrage",
    }
}

/// The button text for a card's action, or `None` when the card has no such action.
pub fn inbox_label(item: &InboxItem, action: &InboxAction) -> Option<&'static str> {
    use InboxAction::{Accept, Drop, Later, Pass};
    use InboxKind::*;
    // A request's answers come from the request itself (`requests::choices`); here only
    // "Später" is generic.
    if item.kind == Request {
        return matches!(action, Later).then_some("Später");
    }
    if item.task.is_none() {
        return matches!(action, Drop).then_some("Gelesen");
    }
    Some(match (item.kind, action) {
        (_, Later) => "Später",
        (Assigned | Answer, Accept) => "Annehmen",
        (Assigned | Answer | Draft, Pass(_)) => "Weitergeben …",
        (Assigned | Answer | Approval, Drop) => "Zurückgeben",
        (Draft | Approval, Accept) => "Freigeben",
        (Draft | Suggestion, Drop) => "Verwerfen",
        (Expiry, Accept) => "Verlängern",
        (Expiry, Drop) => "Weg damit",
        (Suggestion, Accept) => "Übernehmen",
        (Mention, Accept) => "Öffnen",
        (Mention, Drop) => "Gelesen",
        (Answer, InboxAction::Answer(index))
            if item
                .task
                .as_ref()
                .and_then(|task| task.options.as_ref())
                .is_some_and(|options| *index < options.len()) =>
        {
            "Antworten"
        }
        _ => return None,
    })
}

/// The status a card's action moves its task to, for the optimistic update.
pub fn inbox_status(kind: InboxKind, action: &InboxAction) -> Option<Status> {
    use InboxAction::{Accept, Drop, Later};
    use InboxKind::*;
    Some(match (kind, action) {
        (Draft, Accept) | (Approval, Drop) => Status::Todo,
        (Approval, Accept) => Status::Done,
        (Assigned | InboxKind::Answer, Later) => Status::Backlog,
        (Expiry | Draft, Drop) => Status::Trash,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(num: u32, status: Status, priority: Priority) -> Task {
        Task {
            id: num.to_string(),
            num,
            status,
            priority,
            assignee_id: Some("me".into()),
            ..Task::default()
        }
    }

    fn snapshot(tasks: Vec<Task>) -> Snapshot {
        Snapshot {
            me: crate::api::Actor {
                id: "me".into(),
                handle: "me".into(),
                ..Default::default()
            },
            tasks,
            ..Snapshot::default()
        }
    }

    #[test]
    fn priority_selection_and_rollback() {
        let snapshot = snapshot(vec![
            task(1, Status::Todo, Priority::Mid),
            task(2, Status::Doing, Priority::High),
            task(3, Status::Backlog, Priority::High),
            task(4, Status::Todo, Priority::Low),
        ]);
        let mut model = Model::default();
        model.replace(snapshot.clone());
        assert_eq!(
            model.tasks().iter().map(|t| t.num).collect::<Vec<_>>(),
            vec![2, 1, 4]
        );
        model.select(1);
        model.move_task("1", Status::Done);
        assert_eq!(model.selected, 1);
        model.replace(snapshot);
        assert_eq!(model.tasks().len(), 3);
        model.show(Screen::Backlog);
        assert_eq!(model.tasks()[0].num, 3);
    }

    #[test]
    fn pinnwand_shows_unassigned_open_tasks_only() {
        let mut free = task(5, Status::Todo, Priority::Mid);
        free.assignee_id = None;
        let mut done = task(6, Status::Done, Priority::Mid);
        done.assignee_id = None;
        let mut model = Model::default();
        model.replace(snapshot(vec![free, done, task(7, Status::Todo, Priority::Mid)]));
        model.show(Screen::Pinnwand);
        assert_eq!(model.tasks().iter().map(|t| t.num).collect::<Vec<_>>(), vec![5]);
    }

    #[test]
    fn skipped_cards_move_to_the_back() {
        let card = |id: &str| InboxItem {
            id: id.into(),
            kind: InboxKind::Draft,
            task: None,
            comment_id: None,
            from: None,
            from_kind: None,
            comment: None,
            patch: None,
            created_at: None,
            also: Vec::new(),
            title: None,
            time_week_id: None,
            week: None,
            week_actor: None,
            week_note: None,
            time_entry_id: None,
            request: None,
        };
        let mut model = Model::default();
        let mut data = snapshot(vec![]);
        data.inbox = vec![card("a"), card("b"), card("c")];
        model.replace(data);
        model.skip("a");
        assert_eq!(
            model.inbox().iter().map(|i| i.id.as_str()).collect::<Vec<_>>(),
            vec!["b", "c", "a"]
        );
    }

}
