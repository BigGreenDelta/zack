//! The mock server's side of the pulse, snoozed cards and project health.
use super::*;
use crate::api::{health::Health, pulse::{Pulse, PulseTask}};

/// What the demo starts with: two tasks an agent finished overnight and healths set by hand.
pub fn seed(data: &mut Snapshot) {
    let ago = |hours| Some((Utc::now() - TimeDelta::hours(hours)).to_rfc3339());
    for (num, title, project, hours) in [
        (45, messages::desktop_mock_daily_rehearsal_plan(), "farnquadrat", 6),
        (40, messages::desktop_mock_daily_programme_rights(), "firma", 9),
    ] {
        data.done.push(Task {
            id: num.to_string(),
            num,
            title: title.into(),
            status: Status::Done,
            assignee_id: Some("claude-toni".into()),
            assignee: Some("claude-toni".into()),
            assignee_kind: Some("agent".into()),
            creator_id: Some("toni".into()),
            creator: Some("toni".into()),
            creator_kind: Some("human".into()),
            project_id: Some(project.into()),
            project: Some(project.into()),
            weight: Some("easy".into()),
            updated_at: ago(hours),
            ..Task::default()
        });
    }
    for (slug, health, text) in [("farnquadrat", Health::AtRisk, None), ("tonregal", Health::OffTrack, Some(messages::desktop_mock_daily_status_tonregal()))] {
        if let Some(project) = data.projects.iter_mut().find(|project| project.slug == slug) {
            project.standing.health = Some(health);
            project.standing.health_source = "manual".into();
            if let Some(text) = text {
                project.status_text = Some(text.into());
                project.status_at = ago(30);
                project.status_by = Some("toni".into());
            }
        }
    }
}

/// The automatic reading, as the server's `withHealth`: one blocked or overdue task is a risk,
/// two put the project off track. A health set by hand stays.
pub fn read_health(data: &mut Snapshot) {
    let today = crate::api::today();
    for project in &mut data.projects {
        let open = || data.tasks.iter().filter(|task| {
            task.project_id.as_deref() == Some(project.id.as_str())
                && matches!(task.status, Status::Backlog | Status::Todo | Status::Doing | Status::Review)
        });
        let blocked = open().filter(|task| task.blocked()).count();
        let overdue = open().filter(|task| task.due_on.as_ref().is_some_and(|due| *due < today)).count();
        project.standing.blocked_count = blocked;
        project.standing.overdue_count = overdue;
        if !project.standing.manual() {
            project.standing.health_source = "auto".into();
            project.standing.health = Some(match blocked.max(overdue) {
                0 => Health::OnTrack,
                1 => Health::AtRisk,
                _ => Health::OffTrack,
            });
        }
    }
}

impl Mock {
    pub(super) fn pulse(&self) -> Pulse {
        let since = Utc::now() - TimeDelta::hours(24);
        let recent = |at: &Option<String>| at.as_deref().and_then(parse_time).is_some_and(|at| at >= since);
        let completed_by_agents = self.data.done.iter()
            .filter(|task| task.assignee_kind.as_deref() == Some("agent") && recent(&task.updated_at))
            .map(|task| PulseTask { num: task.num, title: task.title.clone(), by_handle: task.assignee.clone(), at: task.updated_at.clone() })
            .collect();
        // The offer waited for the rehearsal plan.
        let unblocked = self.data.tasks.iter()
            .filter(|task| task.num == 55 && !matches!(task.status, Status::Done | Status::Trash))
            .map(|task| PulseTask { num: task.num, title: task.title.clone(), by_handle: None, at: Some((Utc::now() - TimeDelta::hours(6)).to_rfc3339()) })
            .collect();
        Pulse { completed_by_agents, unblocked, ..Pulse::default() }
    }

    /// Every row of the card leaves, until it is woken.
    pub(super) fn snooze(&mut self, item: InboxItem) -> Outcome {
        let ids = item.row_ids();
        let (away, left) = std::mem::take(&mut self.data.inbox).into_iter().partition(|row| ids.contains(&row.id));
        self.data.inbox = left;
        self.snoozed = [std::mem::take(&mut self.snoozed), away].concat();
        Outcome { undo: Some(Undo::Wake(Box::new(item))), ..Outcome::default() }
    }

    pub(super) fn wake(&mut self, item: &InboxItem) -> Outcome {
        let ids = item.row_ids();
        let (back, away) = std::mem::take(&mut self.snoozed).into_iter().partition(|row| ids.contains(&row.id));
        self.snoozed = away;
        self.data.inbox = [std::mem::take(&mut self.data.inbox), back].concat();
        Outcome::default()
    }

    /// The scene of a task handed over with a Stand.
    pub fn hand_over(&mut self, num: u32) {
        if let Some(task) = self.data.tasks.iter_mut().find(|task| task.num == num) {
            task.stand = Some(Stand {
                goal: messages::desktop_mock_daily_stand_goal().into(),
                done: messages::desktop_mock_daily_stand_done().into(),
                next: messages::desktop_mock_daily_stand_next().into(),
                where_: messages::desktop_mock_daily_stand_where().into(),
                open: messages::desktop_mock_daily_stand_open().into(),
                current: true,
                taken_over_at: None,
                at: Some((Utc::now() - TimeDelta::hours(2)).to_rfc3339()),
            });
        }
    }
}

/// "Freitag 14 Uhr", "fri 2pm", "morgen": the day as the demo's date fields read it, then a time.
pub fn moment(text: &str) -> Option<DateMatch> {
    let words = text.trim().to_lowercase();
    let words = words.strip_suffix("uhr").unwrap_or(&words).trim_end(); // i18n-ignore: phrase recognised by the demo parser
    if let Some((day, last)) = words.rsplit_once(' ') {
        let (digits, noon) = last.strip_suffix("pm").map_or((last.trim_end_matches("am"), 0), |hour| (hour, 12));
        let (hour, minute) = digits.split_once(':').unwrap_or((digits, "0"));
        if let (Ok(hour), Ok(minute)) = (hour.parse::<u32>(), minute.parse::<u32>())
            && let Some(found) = date_words(day)
        {
            return Some(DateMatch { time: Some(format!("{:02}:{minute:02}", hour % 24 + if hour < 12 { noon } else { 0 })), ..found });
        }
    }
    date_words(words)
}
