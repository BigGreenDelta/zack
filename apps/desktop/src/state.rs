use crate::i18n::messages;
use crate::api::{InboxAction, InboxItem, InboxKind, Priority, Project, Snapshot, Status, Task};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Screen {
    Today,
    Pinnwand,
    /// The start screen with the pile in front.
    Inbox,
    Backlog,
    Project,
    /// The start screen: everybody's open tasks beside the pile.
    #[default]
    Alle,
    Team,
    Verlauf,
    Wiki,
    Agents,
    Keys,
    Meetings,
    Projects,
    Zeit,
    Ideen,
    Asse,
}

impl Screen {
    /// The bar's four places, as the web's `shell/nav.ts`. Mod+1 to 4 are these.
    pub const NAV: [Screen; 4] = [Screen::Alle, Screen::Wiki, Screen::Projects, Screen::Verlauf];
    /// Reached from the start screen (Heute, Inbox), by the Team button, or from the menu with
    /// your name. Mod+5 to 9 go on counting here.
    pub const MORE: [Screen; 10] = [
        Screen::Today, Screen::Inbox, Screen::Team, Screen::Pinnwand, Screen::Zeit,
        Screen::Backlog, Screen::Ideen, Screen::Asse, Screen::Keys, Screen::Agents,
    ];
    /// The same two in Classic: its rail, and what it reaches through Heute, Team and "Mehr".
    pub const CLASSIC_NAV: [Screen; 8] = [
        Screen::Today, Screen::Inbox, Screen::Alle, Screen::Wiki,
        Screen::Pinnwand, Screen::Zeit, Screen::Projects, Screen::Team,
    ];
    pub const CLASSIC_MORE: [Screen; 6] = [
        Screen::Backlog, Screen::Agents, Screen::Verlauf, Screen::Ideen, Screen::Asse, Screen::Keys,
    ];

    /// Every place of a design, in the order Mod+1 to 9 count.
    pub fn places(classic: bool) -> impl Iterator<Item = Screen> {
        let (nav, more): (&'static [Screen], &'static [Screen]) =
            if classic { (&Self::CLASSIC_NAV, &Self::CLASSIC_MORE) } else { (&Self::NAV, &Self::MORE) };
        nav.iter().chain(more).copied()
    }

    /// What the menu with your name lists. Meetings shows only where its area is on.
    pub const MENU: [Screen; 8] = [
        Screen::Pinnwand, Screen::Backlog, Screen::Zeit, Screen::Ideen,
        Screen::Asse, Screen::Keys, Screen::Agents, Screen::Meetings,
    ];

    /// The place in Classic's rail that is lit while this screen shows.
    pub fn rail_place(self) -> Screen {
        match self {
            Self::Backlog => Self::Today,
            Self::Agents | Self::Verlauf => Self::Team,
            screen => screen,
        }
    }

    /// The place in the bar that is lit while this screen shows. The menu's screens light none.
    pub fn place(self) -> Option<Screen> {
        match self {
            Self::Alle | Self::Today | Self::Inbox => Some(Self::Alle),
            Self::Wiki => Some(Self::Wiki),
            Self::Projects | Self::Project => Some(Self::Projects),
            Self::Verlauf => Some(Self::Verlauf),
            _ => None,
        }
    }

    /// The start screen: the task list on the left, the pile on the right.
    pub fn start(self) -> bool {
        self.place() == Some(Self::Alle)
    }

    pub fn area(self) -> Option<&'static str> {
        match self {
            Self::Wiki => Some("wiki"),
            Self::Zeit => Some("time"),
            Self::Keys => Some("keys"),
            Self::Meetings => Some("meetings"),
            Self::Ideen => Some("ideas"),
            Self::Asse => Some("asse"),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Today => crate::i18n::messages::nav_today(),
            Self::Pinnwand => crate::i18n::messages::nav_pinboard(),
            Self::Inbox => crate::i18n::messages::nav_inbox(),
            Self::Backlog => crate::i18n::messages::nav_backlog(),
            Self::Project => crate::i18n::messages::rail_project(),
            Self::Alle => crate::i18n::messages::rail_all_tasks(),
            Self::Team => crate::i18n::messages::nav_team(),
            Self::Verlauf => crate::i18n::messages::nav_history(),
            Self::Wiki => crate::i18n::messages::nav_wiki(),
            Self::Agents => crate::i18n::messages::nav_agents(),
            Self::Keys => crate::i18n::messages::nav_keys(),
            Self::Meetings => crate::i18n::messages::nav_meetings(),
            Self::Projects => crate::i18n::messages::nav_projects(),
            Self::Ideen => crate::i18n::messages::nav_ideas(),
            Self::Zeit => crate::i18n::messages::nav_time(),
            Self::Asse => crate::i18n::messages::nav_aces(),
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
            Self::Keys => "schluessel",
            Self::Meetings => "meetings",
            Self::Projects => "projekte",
            Self::Ideen => "ideen",
            Self::Zeit => "zeit",
            Self::Asse => "asse",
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
            Self::Keys => "/schluessel",
            Self::Meetings => "/meetings",
            Self::Projects => "/projekte",
            Self::Ideen => "/ideen",
            Self::Zeit => "/zeit",
            Self::Asse => "/asse",
        }
    }

    /// Screens whose content is a selectable task list.
    pub fn lists_tasks(self) -> bool {
        matches!(
            self,
            Self::Today | Self::Pinnwand | Self::Backlog | Self::Project | Self::Alle | Self::Inbox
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

/// What a list of "Aufgaben" puts on top, as the web's `Sort`. By importance it is grouped by
/// status; the table sorts by its own headings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Order {
    #[default]
    Importance,
    Project,
    Due,
    Changed,
}

impl Order {
    pub const ALL: [Self; 4] = [Self::Importance, Self::Project, Self::Due, Self::Changed];

    pub fn label(self) -> &'static str {
        match self {
            Self::Importance => messages::web_views_sort_priority(),
            Self::Project => messages::desks_by_project(),
            Self::Due => messages::web_views_sort_due(),
            Self::Changed => messages::web_views_sort_changed(),
        }
    }
}

/// How the start screen's list is grouped by status, top to bottom. By project, a group is
/// `PROJECT` and the project's place among the projects; what has none comes last.
pub mod group {
    pub const NEED: u16 = 0;
    pub const DOING: u16 = 1;
    pub const REVIEW: u16 = 2;
    pub const OPEN: u16 = 3;
    pub const WAITS: u16 = 4;
    /// Classic lists drafts before the backlog and has no group for what waits.
    pub const CLASSIC_DRAFT: u16 = 4;
    pub const BACKLOG: u16 = 5;
    pub const DRAFT: u16 = 6;
    pub const DONE: u16 = 7;
    pub const PROJECT: u16 = 100;
    pub const NO_PROJECT: u16 = u16::MAX;

    /// Folded until somebody asks: what is put off, proposed or over.
    pub fn folds(group: u16) -> bool {
        (BACKLOG..PROJECT).contains(&group)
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
    pub order: Order,
    pub board: bool,
    pub graph: bool,
    /// Inbox cards put back with "Später", in the order they were skipped.
    pub skipped: Vec<String>,
    /// The pile's order as last shown, so a refresh never reorders the cards a person sees.
    pub pile_order: Vec<String>,
    /// Cards that joined the pile after its first order: the only ones the waiting line names.
    pub late: Vec<String>,
    pub table: bool,
    pub sort: Option<(crate::list_tools::Column, bool)>,
    pub all_done: Vec<Task>,
    /// The start screen's list is Heute, not everybody's: what stays beside the pile on Inbox.
    pub day: bool,
    /// Classic is on (`State::settle_view`): the Inbox has a page of its own, and Aufgaben goes
    /// by plain status.
    pub classic: bool,
    /// The folded groups that were opened.
    pub unfolded: std::collections::BTreeSet<u16>,
}

impl Model {
    /// The list on screen: the Inbox keeps the one that was open beside its pile.
    pub fn list(&self) -> Screen {
        match self.screen {
            screen if self.classic => screen,
            Screen::Inbox if self.day => Screen::Today,
            Screen::Inbox => Screen::Alle,
            screen => screen,
        }
    }

    /// Whether a list of tasks is on screen: Classic's Inbox has none beside its pile.
    pub fn lists_tasks(&self) -> bool {
        self.screen.lists_tasks() && !(self.classic && self.screen == Screen::Inbox)
    }

    /// "Aufgaben" shows its board, table or graph, which take the window's full width.
    pub fn full_width(&self) -> bool {
        self.screen == Screen::Alle && (self.board || self.table || self.graph)
    }

    pub fn tasks(&self) -> Vec<&Task> {
        let needed = self.needed();
        self.every_task(&needed).into_iter().filter(|task| !self.folded(self.group_with(task, &needed))).collect()
    }

    /// The groups of the start screen's list with how many tasks each holds, folded ones too.
    pub fn groups(&self) -> Vec<(u16, usize)> {
        let needed = self.needed();
        let mut groups: Vec<(u16, usize)> = Vec::new();
        for task in self.every_task(&needed) {
            let group = self.group_with(task, &needed);
            match groups.last_mut().filter(|(last, _)| *last == group) {
                Some((_, count)) => *count += 1,
                None => groups.push((group, 1)),
            }
        }
        groups
    }

    pub fn folded(&self, group: u16) -> bool {
        self.by_status() && !self.classic && group::folds(group) && !self.unfolded.contains(&group) && !self.asked_for(group)
    }

    /// A status filter shows its group: nobody asks for drafts to see them folded.
    fn asked_for(&self, group: u16) -> bool {
        self.filter.show_done && group == group::DONE
            || matches!(
                (self.filter.status, group),
                (Some(Status::Backlog), group::BACKLOG) | (Some(Status::Draft), group::DRAFT) | (Some(Status::Done), group::DONE)
            )
    }

    pub fn toggle_group(&mut self, group: u16) {
        self.keeping_selection(|model| {
            if !model.unfolded.remove(&group) {
                model.unfolded.insert(group);
            }
        });
    }

    /// The tasks a card of my pile is about: "Braucht dich". A bundle of drafts stands for
    /// proposals, not for tasks that wait.
    pub fn needed(&self) -> Vec<u32> {
        let Some(data) = self.data.as_ref().filter(|_| self.grouped() && !self.classic) else { return Vec::new() };
        // In the pile's own order, whatever card was brought to the top since.
        let mut cards: Vec<_> = data.items().filter(|item| !item.is_record() && !item.kind.is_time_kind() && !item.is_burst()).collect();
        cards.sort_by(|a, b| crate::requests::compare(a, b, data));
        cards.into_iter()
            .filter_map(|item| item.task.as_ref().map(|task| task.num).or_else(|| item.request.as_ref()?.task))
            .collect()
    }

    fn every_task(&self, needed: &[u32]) -> Vec<&Task> {
        let Some(data) = &self.data else {
            return Vec::new();
        };
        let list = self.list();
        let project_ids = self.project_family(data);
        let today = (list == Screen::Today).then(crate::api::today);
        let all_done = list == Screen::Alle && !(self.board && self.full_width())
            && (self.filter.show_done || self.filter.status == Some(Status::Done));
        // What I finished today closes the list, unless the filter already lists everything done.
        let done_today = self.by_status() && !self.classic && !all_done && self.filter.status.is_none();
        let mut tasks: Vec<_> = data
            .tasks
            .iter()
            .chain(self.all_done.iter().filter(|_| all_done))
            .chain(data.done.iter().filter(|task| done_today && !data.tasks.iter().any(|open| open.num == task.num)))
            .filter(|task| match list {
                Screen::Today => {
                    data.mine(task)
                        && matches!(task.status, Status::Todo | Status::Doing | Status::Review)
                        && task.planned_on.as_deref() <= today.as_deref()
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
                // By project, what is put off or only proposed stays out unless it is asked for.
                Screen::Alle => self.matches(data, task)
                    && (!self.by_project() || self.filter.status.is_some() || !matches!(task.status, Status::Backlog | Status::Draft)),
                _ => false,
            })
            .collect();
        if list == Screen::Backlog {
            // As the web Backlog: soonest to expire first, then tasks with a deadline, by date.
            tasks.sort_by_key(|task| (self.group_with(task, needed), task.due_on.clone(), task.expires_at, task.num));
        } else {
            tasks.sort_by_key(|task| {
                let group = self.group_with(task, needed);
                let card = (group == group::NEED && self.by_status()).then(|| needed.iter().position(|num| *num == task.num));
                (group, card, std::cmp::Reverse(task.priority), task.num)
            });
        }
        if list == Screen::Alle {
            use crate::list_tools::Column;
            let sort = match self.order {
                _ if self.table && self.full_width() => self.sort,
                Order::Importance | Order::Project => None,
                Order::Due => Some((Column::Due, false)),
                Order::Changed => Some((Column::Updated, true)),
            };
            if let Some(sort) = sort {
                tasks.sort_by(|a, b| crate::list_tools::compare(data, a, b, sort));
            }
        }
        tasks
    }

    /// Heute lists work first, then what waits for approval. The Backlog lists
    /// expiring tasks first, then those with a deadline. Aufgaben goes by status, what needs me first.
    pub fn group(&self, task: &Task) -> u16 {
        self.group_with(task, &self.needed())
    }

    pub fn group_with(&self, task: &Task, needed: &[u32]) -> u16 {
        match (self.list(), task.status) {
            (Screen::Backlog, _) if task.due_on.is_some() => 1,
            (Screen::Today, Status::Review) => 1,
            (Screen::Alle, status) if self.by_status() && self.classic => match status {
                Status::Doing => group::DOING,
                Status::Review => group::REVIEW,
                Status::Todo => group::OPEN,
                Status::Draft => group::CLASSIC_DRAFT,
                Status::Backlog => group::BACKLOG,
                _ => group::DONE,
            },
            (Screen::Alle, status) if self.by_status() => match status {
                Status::Done => group::DONE,
                _ if needed.contains(&task.num) => group::NEED,
                Status::Draft => group::DRAFT,
                Status::Backlog => group::BACKLOG,
                _ if task.stuck() => group::WAITS,
                Status::Doing => group::DOING,
                Status::Review => group::REVIEW,
                Status::Todo => group::OPEN,
                _ => group::DONE,
            },
            (Screen::Alle, _) if self.by_project() => {
                let data = self.data.as_ref();
                data.and_then(|data| data.project(task).and_then(|own| data.projects.iter().position(|p| p.id == own.id)))
                    .and_then(|at| u16::try_from(at).ok()?.checked_add(group::PROJECT))
                    .unwrap_or(group::NO_PROJECT)
            }
            _ => 0,
        }
    }

    /// Whether the list goes under status headings.
    pub fn by_status(&self) -> bool {
        self.grouped() && self.order == Order::Importance
    }

    /// Whether the list goes under the projects' names.
    pub fn by_project(&self) -> bool {
        self.grouped() && self.order == Order::Project
    }

    /// Whether the list has headings. Only there does it say what needs me.
    pub fn grouped(&self) -> bool {
        self.list() == Screen::Alle && !self.full_width() && matches!(self.order, Order::Importance | Order::Project)
    }

    /// The heading above a group of [`Self::group`].
    pub fn group_title(&self, group: u16) -> &str {
        if self.by_project() {
            let project = self.data.as_ref().and_then(|data| data.projects.get(usize::from(group.checked_sub(group::PROJECT)?)));
            return project.map_or(messages::desks_no_project(), |project| &project.name);
        }
        match (self.list(), group) {
            // Classic says the plain status.
            (Screen::Alle, group) if self.classic => match group {
                group::DOING => Status::Doing.label(),
                group::REVIEW => Status::Review.label(),
                group::OPEN => Status::Todo.label(),
                group::CLASSIC_DRAFT => Status::Draft.label(),
                group::BACKLOG => Status::Backlog.label(),
                _ => Status::Done.label(),
            },
            (Screen::Alle, group::NEED) => messages::desks_needs_you(),
            (Screen::Alle, group::DOING) => messages::labels_status_doing(),
            (Screen::Alle, group::OPEN) => messages::labels_status_todo(),
            (Screen::Alle, group::WAITS) => messages::desks_waiting_group(),
            (Screen::Alle, group::BACKLOG) => messages::labels_status_backlog(),
            (Screen::Alle, group::DRAFT) => messages::desks_drafts(),
            (Screen::Alle, group::DONE) if self.filter.show_done || self.filter.status.is_some() => messages::labels_status_done(),
            (Screen::Alle, group::DONE) => messages::desks_done_today(),
            (Screen::Backlog, _) => messages::desktop_app_due_group(),
            _ => messages::labels_status_review(),
        }
    }

    fn matches(&self, data: &Snapshot, task: &Task) -> bool {
        let f = &self.filter;
        ((self.board && self.full_width()) || f.status.is_none_or(|status| task.status == status))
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

    /// The pile: the cards the server says wait for this person (`role`), in the order a person
    /// is working in (`pile_order`), cards that arrived since behind them in the shared order,
    /// skipped cards at the back. A submitted week is drawn by the time area above the pile.
    pub fn inbox(&self) -> Vec<&InboxItem> {
        let Some(data) = &self.data else {
            return Vec::new();
        };
        let place = |item: &InboxItem| {
            self.pile_order.iter().position(|id| *id == item.id).unwrap_or(usize::MAX)
        };
        let pile = |item: &&InboxItem| !item.is_record() && !item.kind.is_time_kind();
        let mut cards: Vec<_> = data
            .items()
            .filter(pile)
            .filter(|item| !self.skipped.contains(&item.id))
            .collect();
        cards.sort_by(|a, b| {
            place(a).cmp(&place(b)).then_with(|| crate::requests::compare(a, b, data))
        });
        cards.extend(
            self.skipped
                .iter()
                .filter_map(|id| data.items().filter(pile).find(|item| &item.id == id)),
        );
        cards
    }

    /// An open request an agent waits on that arrived after the pile's first order (`late`) and
    /// sits behind a card it would sort before: behind one nobody waits on, or behind one with a
    /// later deadline. The quiet line above the pile names it and F brings it forward; nothing moves by
    /// itself. Not the card on top, not one put back with "Später". The earliest deadline first,
    /// as the web's `waitingBehind`.
    pub fn waiting_behind(&self) -> Option<&InboxItem> {
        let data = self.data.as_ref()?;
        let cards = self.inbox();
        cards
            .iter()
            .enumerate()
            .filter(|(index, card)| {
                crate::requests::waiting(card)
                    && self.late.contains(&card.id)
                    && !self.skipped.contains(&card.id)
                    && cards[..*index].iter().any(|ahead| crate::requests::compare(ahead, card, data).is_gt())
            })
            .map(|(_, card)| *card)
            .min_by(|a, b| crate::requests::compare(a, b, data))
    }

    /// Harvests, one row each under Notiert ("N Entwürfe von @agent"): the agent and its
    /// noted drafts, as the web's `batch`. Records, never in the pile or the count.
    pub fn harvests(&self) -> Vec<(String, Vec<&InboxItem>)> {
        let Some(data) = &self.data else { return Vec::new() };
        let mut rows: Vec<(String, Vec<&InboxItem>)> = Vec::new();
        for item in data.inbox.iter().filter(|item| item.is_record()) {
            let Some(agent) = crate::requests::harvest(item) else { continue };
            match rows.iter_mut().find(|(a, _)| *a == agent) {
                Some((_, items)) => items.push(item),
                None => rows.push((agent, vec![item])),
            }
        }
        rows
    }

    /// How many cards wait for the person: what the rail, the Dock badge and the header count.
    /// The server's answer for every row (`waitingCards` in `inbox-cards.ts`): the cards whose
    /// role is `blocker`, a submitted week included, plus those past the server's limit
    /// (`waitingCount`), exactly what the web, push and `prime` count.
    pub fn waiting(&self) -> usize {
        self.data.as_ref().map_or(0, |data| {
            data.inbox.iter().filter(|item| !item.is_record()).count() + data.waiting_left
        })
    }

    /// What blocks nobody ("Notiert"): grouped by sender, then project, oldest first. Time
    /// records are listed by the time area, harvests as one row each.
    pub fn records(&self) -> Vec<&InboxItem> {
        let Some(data) = &self.data else {
            return Vec::new();
        };
        let mut records: Vec<_> = data
            .inbox
            .iter()
            .filter(|item| {
                item.is_record() && !item.kind.is_time_kind() && crate::requests::harvest(item).is_none()
            })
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

    /// How many people and agents stand still until this task moves: those waiting on its card,
    /// and whoever holds a task it blocks.
    pub fn holds_up(&self, num: u32, cards: &[crate::desks::DeskCard]) -> usize {
        let Some(data) = &self.data else { return 0 };
        let mut stopped: Vec<&str> = cards
            .iter()
            .filter(|card| card.task == Some(num))
            .flat_map(|card| [card.from.as_deref(), card.to.as_deref()])
            .flatten()
            .chain(data.tasks.iter().filter(|task| task.blocked_by.contains(&num)).filter_map(|task| task.assignee.as_deref()))
            .filter(|handle| *handle != data.me.handle)
            .collect();
        stopped.sort_unstable();
        stopped.dedup();
        stopped.len()
    }

    pub fn show(&mut self, screen: Screen) {
        match screen {
            Screen::Today => self.day = true,
            Screen::Alle => self.day = false,
            _ => {}
        }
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
        // A burst keeps the key it was first seen with while its drafts are taken (the server
        // anchors a stream on its oldest draft), so it never jumps in the pile.
        if let Some(previous) = &self.data {
            for card in snapshot.inbox.iter_mut().filter(|card| card.is_burst()) {
                if let Some(old) = previous.inbox.iter().find(|old| {
                    old.is_burst() && old.rows.iter().any(|row| card.rows.iter().any(|new| new.id == row.id))
                }) {
                    card.id.clone_from(&old.id);
                }
            }
        }
        // A request a link opened (`link_card`) stays until it is listed, or until its by-id
        // read after this refresh (`State::snapshot`) finds it settled or gone.
        snapshot.linked = self
            .data
            .as_ref()
            .and_then(|previous| previous.linked.clone())
            // A noted question a link opened is still answered on its own card.
            .filter(|linked| !snapshot.inbox.iter().any(|new| new.card == linked.card && !new.is_record()));
        self.skipped.retain(|id| snapshot.items().any(|item| &item.id == id));
        self.restore(Some(snapshot));
        // Nothing moves under the hands: cards keep their place, new ones join the end. A card
        // that left keeps its place too, so one brought back by undo is on top again.
        let fresh: Vec<String> = self
            .inbox()
            .iter()
            .map(|item| item.id.clone())
            .filter(|id| !self.pile_order.contains(id))
            .collect();
        if !self.pile_order.is_empty() {
            self.late.extend(fresh.iter().cloned());
            self.late.retain(|id| self.data.as_ref().is_some_and(|d| d.inbox.iter().any(|item| &item.id == id)));
        }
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
    pub fn keeping_selection(&mut self, change: impl FnOnce(&mut Self)) {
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

    /// A request a link opened that waits but is not among the loaded cards (past the server's
    /// limit, say): the ordinary card, answered like any other. Returns its card id.
    pub fn link_card(&mut self, request: crate::requests::Request) -> String {
        let id = format!("link:{}", request.id);
        let item = InboxItem {
            id: id.clone(),
            kind: crate::api::InboxKind::Request,
            card: format!("request:{}", request.id),
            kind_name: "request".into(),
            from: request.from.clone(),
            from_kind: Some("agent".into()),
            created_at: Some(request.created_at.clone()),
            request: Some(Box::new(request)),
            ..InboxItem::default()
        };
        if let Some(data) = &mut self.data {
            data.linked = Some(item);
        }
        id
    }

    pub fn remove_card(&mut self, id: &str) {
        if let Some(data) = &mut self.data {
            data.inbox.retain(|item| item.id != id);
            data.linked = data.linked.take().filter(|item| item.id != id);
        }
        self.skipped.retain(|other| other != id);
    }

    /// A digest line settled in place: it shows as done at once, and the digest leaves the
    /// pile when no line is open any more (the server says so on the next refresh).
    pub fn settle_digest_line(&mut self, row: &str, line: &str) {
        let Some(data) = &mut self.data else { return };
        if let Some(digest) = data.inbox.iter_mut().find(|item| item.id == row).and_then(|item| item.digest.as_mut()) {
            if let Some(line) = digest.lines.iter_mut().find(|l| l.id == line) {
                line.resolved = true;
                line.resolution = Some(line.settled_as().into());
            }
        }
    }

    /// Some drafts of a burst were decided: they leave the card, which stays with the rest
    /// (and leaves when none is left).
    pub fn remove_rows(&mut self, card: &str, rows: &[String]) {
        let Some(data) = &mut self.data else { return };
        if let Some(item) = data.inbox.iter_mut().find(|item| item.id == card) {
            item.rows.retain(|row| !rows.contains(&row.id));
            if let Some(first) = item.rows.first().cloned() {
                item.task = first.task;
                item.from = first.from;
                return;
            }
        }
        self.remove_card(card);
    }
}

pub fn eyebrow(kind: InboxKind) -> &'static str {
    match kind {
        InboxKind::Assigned => messages::web_inbox_eyebrow_assigned(),
        InboxKind::Answer => messages::web_inbox_eyebrow_ask(),
        InboxKind::Draft => messages::web_inbox_eyebrow_draft(),
        InboxKind::Approval => messages::web_inbox_eyebrow_approval(),
        InboxKind::Expiry => messages::web_inbox_eyebrow_expiry(),
        InboxKind::Suggestion => messages::web_inbox_eyebrow_suggestion(),
        InboxKind::Mention => messages::web_inbox_eyebrow_mention(),
        InboxKind::TimeSubmitted => messages::web_inbox_week_eyebrow(),
        InboxKind::TimeRejected => messages::web_inbox_week_returned(),
        InboxKind::TimeReminder => messages::web_inbox_reminder_eyebrow(),
        InboxKind::TimeRunaway => messages::web_inbox_runaway_eyebrow(),
        InboxKind::TimeBudget => messages::web_inbox_budget_eyebrow(),
        InboxKind::Unknown | InboxKind::Notice => messages::web_inbox_notice_eyebrow(),
        InboxKind::Request => messages::inbox_link_eyebrow(),
        InboxKind::MemoryDigest => messages::web_inbox_memory_eyebrow(),
        InboxKind::KeyEnded => messages::web_inbox_key_ended_eyebrow(),
        InboxKind::AgentConnected => messages::web_inbox_agent_eyebrow(),
        InboxKind::DocChange => messages::web_inbox_doc_eyebrow(),
        InboxKind::Meeting => messages::web_inbox_meeting_eyebrow(),
        InboxKind::ExperimentDue => messages::web_inbox_eyebrow_experiment(),
        InboxKind::IdeaRevisit => messages::web_inbox_eyebrow_idea_revisit(),
        InboxKind::IdeaDraft | InboxKind::IdeaSuggestion => messages::web_inbox_eyebrow_idea_suggestion(),
    }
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
    fn today_only_lists_committed_work_through_today() {
        let mut model = Model::default();
        model.replace(snapshot(vec![
            task(1, Status::Draft, Priority::High),
            Task { planned_on: Some("2999-01-01".into()), ..task(2, Status::Todo, Priority::High) },
            Task { planned_on: Some(crate::api::today()), ..task(3, Status::Todo, Priority::Mid) },
            Task { planned_on: Some("2020-01-01".into()), ..task(4, Status::Doing, Priority::Mid) },
            task(5, Status::Review, Priority::Mid),
        ]));
        model.show(Screen::Today);
        assert_eq!(model.tasks().iter().map(|t| t.num).collect::<Vec<_>>(), vec![3, 4, 5]);
        model.show(Screen::Alle);
        assert_eq!(model.tasks().len(), 4, "the draft is folded");
        model.toggle_group(group::DRAFT);
        assert_eq!(model.tasks().len(), 5);
    }

    #[test]
    fn aufgaben_go_by_status_until_another_order_is_chosen() {
        let mut model = Model::default();
        model.replace(snapshot(vec![
            Task { due_on: Some("2026-12-02".into()), ..task(1, Status::Todo, Priority::High) },
            task(2, Status::Backlog, Priority::High),
            Task { due_on: Some("2026-12-09".into()), ..task(3, Status::Doing, Priority::Low) },
            task(4, Status::Todo, Priority::High),
        ]));
        model.show(Screen::Alle);
        let order = |model: &Model| model.tasks().iter().map(|t| t.num).collect::<Vec<_>>();
        assert_eq!(order(&model), [3, 1, 4], "the backlog is folded");
        assert_eq!(model.groups(), [(group::DOING, 1), (group::OPEN, 2), (group::BACKLOG, 1)]);
        model.toggle_group(group::BACKLOG);
        assert_eq!(order(&model), [3, 1, 4, 2]);
        model.order = Order::Due;
        assert_eq!(order(&model), [1, 3, 2, 4], "no day comes last");
        assert!(!model.by_status());
    }

    #[test]
    fn by_project_leaves_out_what_is_put_off() {
        let mut model = Model::default();
        let mut data = snapshot(vec![
            task(1, Status::Todo, Priority::Low),
            Task { project: Some("zwei".into()), ..task(2, Status::Todo, Priority::High) },
            Task { project: Some("eins".into()), ..task(3, Status::Doing, Priority::Low) },
            Task { project: Some("eins".into()), ..task(4, Status::Backlog, Priority::High) },
            Task { project: Some("eins".into()), ..task(5, Status::Draft, Priority::High) },
            Task { project: Some("eins".into()), ..task(6, Status::Todo, Priority::High) },
        ]);
        data.projects = ["eins", "zwei"].map(|slug| crate::api::Project { id: slug.into(), slug: slug.into(), name: slug.to_uppercase(), ..Default::default() }).into();
        model.replace(data);
        model.show(Screen::Alle);
        model.order = Order::Project;
        assert_eq!(model.tasks().iter().map(|t| t.num).collect::<Vec<_>>(), [6, 3, 2, 1]);
        let titles: Vec<_> = model.groups().into_iter().map(|(group, count)| (model.group_title(group).to_string(), count)).collect();
        assert_eq!(titles, [("EINS".to_string(), 2), ("ZWEI".into(), 1), (messages::desks_no_project().into(), 1)]);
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
        model.show(Screen::Today);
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
    fn what_needs_me_comes_first_and_what_is_blocked_waits() {
        let mut model = Model::default();
        let mut data = snapshot(vec![
            task(1, Status::Todo, Priority::Mid),
            Task { blocked_by: vec![1], assignee: Some("lea".into()), ..task(2, Status::Doing, Priority::High) },
            Task { blocker: Some("Kein Brennholz".into()), assignee: Some("lea".into()), ..task(3, Status::Todo, Priority::High) },
            task(4, Status::Doing, Priority::Low),
        ]);
        let card = |id: &str, num: u32, tasks: &[Task]| InboxItem {
            id: id.into(),
            kind: InboxKind::Assigned,
            task: tasks.iter().find(|task| task.num == num).cloned(),
            ..Default::default()
        };
        data.inbox = vec![card("a", 1, &data.tasks)];
        data.done = vec![task(9, Status::Done, Priority::Mid)];
        model.replace(data);
        assert_eq!(model.groups(), [(group::NEED, 1), (group::DOING, 1), (group::WAITS, 2), (group::DONE, 1)]);
        assert_eq!(model.tasks().iter().map(|t| t.num).collect::<Vec<_>>(), [1, 4, 2, 3]);
        assert_eq!(model.holds_up(1, &[]), 1, "one person holds what it blocks");
        // Beside the pile the list stays the one that was open.
        model.show(Screen::Today);
        model.show(Screen::Inbox);
        assert_eq!(model.list(), Screen::Today);
        model.show(Screen::Alle);
        model.show(Screen::Inbox);
        assert_eq!(model.list(), Screen::Alle);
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
            time_entry_id: None,
            request: None,
            ..Default::default()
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
