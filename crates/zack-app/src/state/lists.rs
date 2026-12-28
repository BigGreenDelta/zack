//! How the issue lists and boards are grouped and sorted, and the due date of an issue.
use super::*;
use chrono::{Datelike, Days, NaiveDate};

/// The field that groups or sorts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Status,
    Priority,
    Who,
    Project,
    Due,
}
impl By {
    pub const ALL: [(By, &str); 5] = [
        (By::Status, "Status"),
        (By::Priority, "Priority"),
        (By::Who, "Assignee"),
        (By::Project, "Project"),
        (By::Due, "Due date"),
    ];
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum When {
    Overdue,
    Week,
    Later,
    Never,
}
/// One group of a list, one column of a board. People and projects go by their ID.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    Status(St),
    Priority(u8),
    Who(String),
    Project(String),
    Due(When),
    Deadline,
    Planned,
    Carried,
}
impl Group {
    /// In the key of an element.
    pub fn key(&self) -> String {
        match self {
            Group::Status(st) => format!("{st:?}"),
            g => format!("{g:?}"),
        }
    }
    /// What an issue dropped here becomes. A stretch of time is no date.
    pub fn takes(&self, id: &str) -> Option<Act> {
        let ids = vec![id.to_string()];
        Some(match self {
            Group::Status(st) => Act::Status(ids, *st),
            Group::Priority(p) => Act::Priority(ids, *p),
            Group::Who(w) if !w.is_empty() => Act::Assign(ids, w.clone()),
            Group::Project(p) if !p.is_empty() => Act::Move(ids, p.clone()),
            Group::Due(When::Never) => Act::Due(ids, None),
            _ => return None,
        })
    }
}

impl State {
    /// My Issues and All Issues can be arranged. A project and a cycle stay as they are.
    fn arranged(&self) -> bool {
        matches!(self.screen, Screen::Issues | Screen::My)
    }
    fn group_by(&self) -> By {
        if self.arranged() {
            self.group
        } else {
            By::Status
        }
    }
    pub(super) fn today_group(&self, i: &Issue) -> Option<Group> {
        if self.db.me.is_empty() || i.who != self.db.me || i.draft || i.st == St::Done {
            return None;
        }
        let today = self.db.timeline.today;
        if i.due.as_ref().is_some_and(|d| d.day <= today) {
            return Some(Group::Deadline);
        }
        match i.planned.as_ref()?.day.cmp(&today) {
            std::cmp::Ordering::Less => Some(Group::Carried),
            std::cmp::Ordering::Equal => Some(Group::Planned),
            std::cmp::Ordering::Greater => None,
        }
    }
    pub fn group_of(&self, i: &Issue) -> Group {
        if self.screen == Screen::Today
            && let Some(group) = self.today_group(i)
        {
            return group;
        }
        match self.group_by() {
            By::Status => Group::Status(i.st),
            By::Priority => Group::Priority(i.prio),
            By::Who => Group::Who(self.db.person(&i.who).map_or("", |w| &w.id).into()),
            By::Project => Group::Project(self.db.project(&i.project).map_or("", |p| &p.id).into()),
            By::Due => Group::Due(match &i.due {
                None => When::Never,
                Some(d) => match d.day - self.db.timeline.today {
                    ..0 => When::Overdue,
                    0..7 => When::Week,
                    _ => When::Later,
                },
            }),
        }
    }
    pub fn group_name(&self, g: &Group) -> String {
        match g {
            Group::Deadline => "Due or overdue",
            Group::Planned => "Planned for today",
            Group::Carried => "Carried over",
            Group::Status(st) => st.name(),
            Group::Priority(p) => PRIORITY[*p as usize],
            Group::Who(w) if w.is_empty() => "Nobody",
            Group::Who(w) => self.db.name(w),
            Group::Project(p) => self.db.project(p).map_or("No project", |p| &p.name),
            Group::Due(When::Overdue) => "Overdue",
            Group::Due(When::Week) => "Next 7 days",
            Group::Due(When::Later) => "Later",
            Group::Due(When::Never) => "No due date",
        }
        .into()
    }
    /// Where the issues of the screen stand in the database, in the groups that are drawn. A person or
    /// a project without issues has no group.
    pub fn groups(&self) -> Vec<(Group, Vec<usize>)> {
        let d = &self.db;
        let all = d.issues.iter().enumerate();
        let mut pool: Vec<_> = all.filter(|(_, i)| self.shows(i)).collect();
        match self.sort {
            _ if !self.arranged() => {}
            By::Priority => pool.sort_by_key(|(_, i)| std::cmp::Reverse(i.prio)),
            By::Status => pool.sort_by_key(|(_, i)| i.st as u8),
            By::Who => pool.sort_by_cached_key(|(_, i)| d.name(&i.who).to_lowercase()),
            By::Project => pool.sort_by_cached_key(|(_, i)| {
                let p = d.project(&i.project);
                (p.is_none(), p.map(|p| p.name.to_lowercase()))
            }),
            By::Due => pool.sort_by_key(|(_, i)| i.due.as_ref().map_or(i32::MAX, |d| d.day)),
        }
        let some = matches!(self.group_by(), By::Who | By::Project);
        let nobody = std::iter::once(String::new());
        let all: Vec<Group> = match self.group_by() {
            _ if self.screen == Screen::Today => {
                vec![Group::Deadline, Group::Planned, Group::Carried]
            }
            By::Status => St::ORDER.map(Group::Status).into(),
            By::Priority => (0..5).rev().map(Group::Priority).collect(),
            By::Who => {
                let who = d.who.iter().map(|w| w.id.clone());
                who.chain(nobody).map(Group::Who).collect()
            }
            By::Project => {
                let projects = d.projects.iter().map(|p| p.id.clone());
                projects.chain(nobody).map(Group::Project).collect()
            }
            By::Due => [When::Overdue, When::Week, When::Later, When::Never]
                .map(Group::Due)
                .into(),
        };
        let mut lists: HashMap<Group, Vec<usize>> = HashMap::new();
        for (n, i) in pool {
            lists.entry(self.group_of(i)).or_default().push(n);
        }
        all.into_iter()
            .map(|g| {
                let list = lists.remove(&g).unwrap_or_default();
                (g, list)
            })
            .filter(|(_, list)| !some || !list.is_empty())
            .collect()
    }
    /// Shut, so its issues are not drawn. A board only folds Done.
    pub fn folded(&self, g: &Group) -> bool {
        self.fold.contains(g) && (!self.is_board() || *g == Group::Status(St::Done))
    }
    /// Issues in the order they are drawn.
    pub fn ordered(&self) -> Vec<&Issue> {
        let open = self.groups().into_iter().filter(|(g, _)| !self.folded(g));
        open.flat_map(|(_, list)| list)
            .map(|n| &*self.db.issues[n])
            .collect()
    }
    /// The IDs of [`State::ordered`].
    pub fn order(&self) -> Vec<String> {
        self.ordered().into_iter().map(|i| i.id.clone()).collect()
    }

    // ── Due date ───────────────────────────────────────────────────────────

    pub(super) fn due_on(&self, d: NaiveDate) -> Due {
        Due {
            label: d.format("%b %-d").to_string(),
            day: self.db.timeline.today + (d - self.today()).num_days() as i32,
        }
    }
    pub(super) fn day_items(&self, ids: &[String], p: Prop, now: Option<i32>) -> Vec<MenuItem> {
        let (clear, act) = if p == Prop::Plan {
            ("Clear plan", Act::Plan as fn(_, _) -> Act)
        } else {
            ("No due date", Act::Due as fn(_, _) -> Act)
        };
        let today = self.today();
        let monday = 7 - u64::from(today.weekday().num_days_from_monday());
        let item = |text: &str, on, act| MenuItem {
            glyph: Glyph::Icon(&icons::CALENDAR),
            text: text.into(),
            on,
            act,
        };
        let mut all: Vec<_> = [
            ("Today", 0),
            ("Tomorrow", 1),
            ("Monday", monday),
            ("In two weeks", 14),
        ]
        .into_iter()
        .map(|(text, n)| {
            let d = today + Days::new(n);
            let on = now == Some(self.db.timeline.today + n as i32);
            item(text, on, act(ids.to_vec(), Some(d)))
        })
        .collect();
        all.push(item("Other date…", false, Act::OtherDay(p, ids.to_vec())));
        all.push(item(clear, false, act(ids.to_vec(), None)));
        all
    }
    pub(super) fn set_plan(&mut self, ids: Vec<String>, to: Option<NaiveDate>) {
        let plan = to.map(|d| self.due_on(d));
        let verb = plan.as_ref().map_or_else(
            || "has no planned day".into(),
            |d| format!("is planned for {}", d.label),
        );
        let note = plan.as_ref().map_or_else(
            || "cleared the planned day".into(),
            |d| format!("planned this for {}", d.label),
        );
        let done = self.set(
            &ids,
            verb,
            |i| i.planned == plan,
            |_, _| note.clone(),
            |i| i.planned.clone_from(&plan),
        );
        for id in done {
            let r = self.remote(&id);
            self.send("issue.update", r, json!({"patch": {"planned_on": to}}));
        }
    }
    pub(super) fn set_due(&mut self, ids: Vec<String>, to: Option<NaiveDate>) {
        let due = to.map(|d| self.due_on(d));
        let verb = due
            .as_ref()
            .map_or("has no due date".into(), |d| format!("is due {}", d.label));
        let note = due.as_ref().map_or("removed the due date".into(), |d| {
            format!("set the due date to {}", d.label)
        });
        let day = due.as_ref().map(|d| d.day);
        let done = self.set(
            &ids,
            verb,
            |i| i.due.as_ref().map(|d| d.day) == day,
            |_, _| note.clone(),
            |i| i.due.clone_from(&due),
        );
        for id in done {
            let r = self.remote(&id);
            self.send(
                "issue.update",
                r,
                json!({"patch": {"due_on": to.map(|d| d.to_string())}}),
            );
        }
    }
}
