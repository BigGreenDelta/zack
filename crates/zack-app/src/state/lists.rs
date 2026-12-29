//! How the issue lists and boards are grouped and sorted, and the due date of an issue.
use super::*;
use chrono::{Datelike, Days, NaiveDate};
use zack_i18n::worded;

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
}
impl Group {
    /// In the key of an element.
    pub fn key(&self) -> String {
        match self {
            Group::Status(st) => format!("{st:?}"),
            g => format!("{g:?}"),
        }
    }
}

impl State {
    /// What an issue dropped on this column becomes, or why it cannot be dropped there. A stretch of
    /// time is no date.
    pub fn takes(&self, on: &Group, id: &str) -> Result<Act, &'static str> {
        let ids = vec![id.to_string()];
        let Some(i) = self.db.issue(id) else {
            return Err(t!("lists.not_here"));
        };
        if let Group::Status(st) = on
            && i.st != *st
        {
            // A question or a blocker is only for work that goes on.
            if i.stored.plain() == St::Done && st.writes() != Some(Stored::Todo) {
                return Err(t!("lists.todo_first"));
            }
            if st
                .writes()
                .is_some_and(|to| i.stored != to && !self.db.takes(i, to))
            {
                return Err(t!("lists.still_blocked"));
            }
        }
        Ok(match on {
            Group::Status(st) => Act::Status(ids, *st),
            Group::Priority(p) => Act::Priority(ids, *p),
            Group::Who(w) if i.private && *w != self.db.me => return Err(t!("widgets.private")),
            Group::Who(w) if !w.is_empty() => Act::Assign(ids, w.clone()),
            Group::Project(p) if !p.is_empty() => Act::Move(ids, p.clone()),
            Group::Due(When::Never) => Act::Due(ids, None),
            _ => return Err(t!("lists.not_here")),
        })
    }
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
    pub fn group_of(&self, i: &Issue) -> Group {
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
            Group::Status(st) => st.name(),
            Group::Priority(p) => return worded(PRIORITY[*p as usize]).into(),
            Group::Who(w) if w.is_empty() => t!("lists.nobody"),
            Group::Who(w) => self.db.name(w),
            Group::Project(p) => self
                .db
                .project(p)
                .map_or(t!("lists.no_project"), |p| &p.name),
            Group::Due(When::Overdue) => t!("lists.overdue"),
            Group::Due(When::Week) => t!("lists.next_7_days"),
            Group::Due(When::Later) => t!("lists.later"),
            Group::Due(When::Never) => t!("lists.no_due_date"),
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
    pub(super) fn due_items(&self, ids: &[String], now: Option<NaiveDate>) -> Vec<MenuItem> {
        let today = self.today();
        let monday = 7 - u64::from(today.weekday().num_days_from_monday());
        let item = |text: &str, on, act| MenuItem {
            glyph: Glyph::Icon(&icons::CALENDAR),
            text: text.into(),
            on,
            act,
        };
        let mut all: Vec<_> = [
            (t!("contacts.today"), 0),
            (t!("lists.tomorrow"), 1),
            (t!("lists.monday"), monday),
            (t!("lists.in_two_weeks"), 14),
        ]
        .into_iter()
        .map(|(text, n)| {
            let d = today + Days::new(n);
            item(text, now == Some(d), Act::Due(ids.to_vec(), Some(d)))
        })
        .collect();
        all.push(item(
            t!("lists.other_date"),
            false,
            Act::OtherDay(ids.to_vec()),
        ));
        all.push(item(
            t!("lists.no_due_date"),
            false,
            Act::Due(ids.to_vec(), None),
        ));
        all
    }
    pub(super) fn set_due(&mut self, ids: Vec<String>, to: Option<NaiveDate>) {
        let due = to.map(|d| self.due_on(d));
        let verb = due
            .as_ref()
            .map_or(t!("lists.has_no_due_date").into(), |d| {
                t!("lists.is_due", label = worded(&d.label))
            });
        let note = due
            .as_ref()
            .map_or(t!("lists.removed_the_due_date").into(), |d| {
                t!("lists.set_the_due_date_to", label = worded(&d.label))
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
