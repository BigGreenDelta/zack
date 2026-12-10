use super::*;
use crate::api::{Actor, Edit, Project, Snapshot, Status, Task};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Payload(u32);

const PREVIEW_WIDTH: f32 = 300.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Today,
    Backlog,
    Pinboard,
    Project(String),
    Person(String),
    Status(Status),
    Side(&'static str),
}

#[derive(Default)]
pub(crate) struct TaskDrag {
    held: Option<Payload>,
    over: Option<Target>,
    grab_x: f32,
}

#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    Inert,
    Refuse(String),
    Plan,
    Release,
    Assign(Option<String>),
    Project,
    Status(Status),
    Side,
}

impl Target {
    pub(super) fn nav(screen: Screen) -> Option<Self> {
        match screen {
            Screen::Today => Some(Self::Today),
            Screen::Backlog => Some(Self::Backlog),
            Screen::Pinnwand => Some(Self::Pinboard),
            _ => None,
        }
    }

    pub(super) fn project(project: &Project) -> Self {
        Self::Project(project.slug.clone())
    }

    pub(super) fn person(actor: &Actor) -> Self {
        Self::Person(actor.id.clone())
    }
}

fn closed_reason(status: Status) -> Option<&'static str> {
    use crate::i18n::messages as m;
    match status {
        Status::Draft => Some(m::task_drag_approve_first()),
        Status::Done => Some(m::task_drag_reopen_first()),
        Status::Review => Some(m::task_drag_review_first()),
        _ => None,
    }
}

fn verdict(data: &Snapshot, task: &Task, target: &Target, today: &str) -> Verdict {
    use crate::i18n::messages as m;
    if matches!(task.status, Status::Trash | Status::Unknown) {
        return Verdict::Inert;
    }
    let unassigned = task.assignee_id.is_none() && task.assignee.is_none();
    let pinnable = matches!(task.status, Status::Todo | Status::Backlog | Status::Doing);
    match target {
        Target::Today => {
            if let Some(reason) = closed_reason(task.status) {
                Verdict::Refuse(reason.into())
            } else if data.mine(task) {
                if task.status != Status::Backlog && task.planned_on.as_deref().unwrap_or(today) == today {
                    Verdict::Inert
                } else {
                    Verdict::Plan
                }
            } else if unassigned {
                Verdict::Plan
            } else {
                let actor = data.actor(task.assignee_id.as_deref(), task.assignee.as_deref());
                let handle = actor.map(|a| a.handle.as_str()).or(task.assignee.as_deref()).unwrap_or("?");
                Verdict::Refuse(m::task_drag_held_by(handle))
            }
        }
        Target::Pinboard => {
            if let Some(reason) = closed_reason(task.status) {
                Verdict::Refuse(reason.into())
            } else if !pinnable || unassigned {
                Verdict::Inert
            } else if data.mine(task) {
                Verdict::Release
            } else {
                Verdict::Assign(None)
            }
        }
        Target::Project(slug) => {
            if data.projects.iter().any(|p| &p.slug == slug)
                && data.project(task).is_none_or(|p| &p.slug != slug)
            {
                Verdict::Project
            } else {
                Verdict::Inert
            }
        }
        Target::Person(id) => {
            let Some(actor) = data.actor(Some(id), None).filter(|a| a.disabled_at.is_none()) else {
                return Verdict::Inert;
            };
            if task.assignee_id.as_deref() == Some(id) || task.assignee.as_deref() == Some(&actor.handle) {
                Verdict::Inert
            } else if actor.agent() && task.weight.as_deref() == Some("hard") {
                Verdict::Refuse(m::task_drag_hard_needs_person().into())
            } else if actor.agent() && task.weight.as_deref() == Some("big") && unassigned && pinnable {
                Verdict::Refuse(m::task_drag_big_needs_person().into())
            } else {
                Verdict::Assign(Some(actor.handle.clone()))
            }
        }
        Target::Backlog if task.status != Status::Backlog => Verdict::Status(Status::Backlog),
        Target::Status(status) if task.status != *status => Verdict::Status(*status),
        Target::Side(side) if task.side.as_deref().unwrap_or("produkt") != *side => Verdict::Side,
        _ => Verdict::Inert,
    }
}

fn lookup(state: &State, payload: Payload) -> Option<(&Snapshot, &Task)> {
    let data = state.model.data.as_ref().filter(|data| !data.me.agent())?;
    let task = data.tasks.iter().chain(&state.model.all_done)
        .find(|task| task.num == payload.0)?;
    Some((data, task))
}

fn liftable(state: &State, task: &Task) -> bool {
    state.pending.is_none()
        && !state.finishing(&task.id)
        && !matches!(task.status, Status::Trash | Status::Unknown)
        && state.model.data.as_ref().is_some_and(|data| !data.me.agent())
}

fn decision(state: &State, task: &Task, data: &Snapshot, target: &Target, today: &str) -> Verdict {
    if !liftable(state, task)
        || matches!(target, Target::Side(side) if super::projects::task_move_target(state, task) != Some(*side))
    {
        return Verdict::Inert;
    }
    verdict(data, task, target, today)
}

fn hover_decision<'a>(state: &'a State, source: &'a Task, data: &Snapshot, target: &Target, today: &str) -> (&'a Task, Verdict) {
    let source_verdict = decision(state, source, data, target, today);
    if state.lists.selection.ids.contains(&source.num)
        && state.lists.selection.ids.len() > 1
        && matches!(source_verdict, Verdict::Inert | Verdict::Refuse(_))
    {
        for task in state.selection_rows().into_iter().filter(|task| state.lists.selection.ids.contains(&task.num)) {
            let verdict = decision(state, task, data, target, today);
            if !matches!(verdict, Verdict::Inert | Verdict::Refuse(_)) {
                return (task, verdict);
            }
        }
    }
    (source, source_verdict)
}

fn hint(data: &Snapshot, task: &Task, target: &Target, decision: Verdict) -> Option<String> {
    use crate::i18n::messages as m;
    Some(match decision {
        Verdict::Inert => return None,
        Verdict::Refuse(text) => text,
        Verdict::Plan => m::task_drag_plan_today().into(),
        Verdict::Release | Verdict::Assign(None) => m::web_tasks_back_to_pinboard().into(),
        Verdict::Assign(Some(ref handle)) => m::task_drag_assign_to(
            data.actor(None, Some(handle)).map_or(handle.as_str(), |actor| &actor.name),
        ),
        Verdict::Project => {
            let Target::Project(slug) = target else { return None };
            m::task_drag_move_to(&data.projects.iter().find(|p| &p.slug == slug)?.name)
        }
        Verdict::Status(status) => match task.status {
            Status::Draft => m::task_drag_confirm_to(status.label()),
            Status::Done => m::task_drag_reopen_to(status.label()),
            _ if *target == Target::Backlog => m::web_tasks_to_backlog().into(),
            _ => m::task_drag_move_to(status.label()),
        },
        Verdict::Side => {
            let Target::Side(side) = target else { return None };
            m::task_drag_move_to(if *side == "sales" {
                m::project_task_side_sales()
            } else {
                m::project_task_side_product()
            })
        }
    })
}

pub(super) fn source(element: El, state: &State, task: &Task) -> El {
    if !liftable(state, task) {
        return element;
    }
    let payload = Payload(task.num);
    let element = if state.task_drag.held == Some(payload) {
        let opacity = if super::projects::task_move_target(state, task).is_some() { 0.0 } else { 0.4 };
        element.opacity(opacity).instant_changes()
    } else {
        element
    };
    let title = task.title.clone();
    element
        .on_drag_payload(move |state: &State| {
            let (_, task) = lookup(state, payload)?;
            liftable(state, task).then(|| rune::DragPayload::new(payload))
        })
        .drag_ghost_offset(0.0, 40.0)
        .drag_preview(move |state: &State| {
            let mut preview = col().w(PREVIEW_WIDTH).padding(10.0).gap(4.0).radius(12.0)
                .fill(hex("#222638")).border(1.0, line_strong())
                .child(label(&title, META_STRONG, text_1()).truncate());
            if state.lists.selection.ids.len() > 1 && state.lists.selection.ids.contains(&payload.0) {
                preview = preview.child(label(messages::task_selection_count(state.lists.selection.ids.len()), META, text_2()));
            }
            if let Some((data, task)) = lookup(state, payload)
                && let Some(target) = &state.task_drag.over
            {
                if matches!(target, Target::Today | Target::Backlog | Target::Pinboard | Target::Project(_)) {
                    // Rune's custom preview keeps the grab point. At the left rail, put the
                    // compact card to the right of that point so the caption stays in view.
                    preview = preview.offset(state.task_drag.grab_x.clamp(0.0, PREVIEW_WIDTH) + 12.0, 0.0);
                }
                let (task, decision) = hover_decision(state, task, data, target, &today_date().to_string());
                let color = if matches!(decision, Verdict::Refuse(_)) { bernstein() } else { text_2() };
                if let Some(text) = hint(data, task, target, decision) {
                    preview = preview.child(label(text, META, color).wrap());
                }
            }
            preview
        })
        .on_payload_drag_start(move |state: &mut State, _, tx| {
            state.task_drag.held = Some(payload);
            state.task_drag.grab_x = tx.active_app_drag().map_or(0.0, |drag| drag.grab_offset()[0]);
        })
        .on_payload_drag_end(|state: &mut State, _, _| {
            state.task_drag = TaskDrag::default();
        })
}

pub(super) fn side_slot(state: &State, num: u32, side: &'static str) -> bool {
    state.task_drag.held == Some(Payload(num))
        && state.task_drag.over == Some(Target::Side(side))
        && lookup(state, Payload(num)).is_some_and(|(data, task)| {
            decision(state, task, data, &Target::Side(side), "") == Verdict::Side
        })
}

pub(super) fn target(element: El, state: &State, target: Target) -> El {
    let mut element = element;
    if state.task_drag.over.as_ref() == Some(&target)
        && let Some((data, task)) = state.task_drag.held.and_then(|payload| lookup(state, payload))
        && !matches!(
            hover_decision(state, task, data, &target, &today_date().to_string()).1,
            Verdict::Inert | Verdict::Refuse(_)
        )
    {
        element = element.fill(strom().alpha(0.20)).border(1.0, strom().alpha(0.72));
    }
    let hover_target = target.clone();
    element
        // The innermost matching target consumes the payload even for an inert or refused drop.
        .on_payload_hover(move |state: &mut State, hover, _| {
            if hover.left() {
                if state.task_drag.over.as_ref() == Some(&hover_target) {
                    state.task_drag.over = None;
                }
            } else if hover.entered() {
                state.task_drag.over = Some(hover_target.clone());
            }
        })
        .on_payload_drop_as(move |state: &mut State, payload: &Payload, _, tx| {
            land(state, *payload, &target, tx);
        })
}

fn group_job(task: &Task, decision: Verdict, target: &Target, today: &str) -> Result<Option<Edit>, String> {
    let edit = match (decision, target) {
        (Verdict::Refuse(reason), _) => return Err(reason),
        (Verdict::Plan, _) => Edit::Plan(task.clone(), Some(today.into())),
        (Verdict::Assign(handle), _) => Edit::Assign(task.clone(), handle),
        (Verdict::Release, _) => Edit::Release(task.clone()),
        (Verdict::Status(Status::Done), _) if task.status == Status::Review => Edit::Approve(task.clone()),
        (Verdict::Status(status), _) => Edit::Status(task.clone(), status, None),
        (Verdict::Project, Target::Project(slug)) => Edit::Update(task.clone(), crate::api::Field::Project(Some(slug.clone()))),
        (Verdict::Side, Target::Side(side)) => Edit::Update(task.clone(), crate::api::Field::Side(side)),
        _ => return Ok(None),
    };
    Ok(Some(edit))
}

pub(crate) fn drop_selection(state: &mut State, num: u32, target: &Target, tx: &mut Tx) -> bool {
    if state.lists.selection.ids.len() < 2 || !state.lists.selection.ids.contains(&num) {
        return false;
    }
    let Some(data) = &state.model.data else { return true };
    let today = today_date().to_string();
    let mut rows = state.selected_targets(num);
    if rows.iter().any(|task| !liftable(state, task)) { return true; }
    if matches!(target, Target::Status(Status::Done)) { rows.reverse(); }
    let jobs = rows.iter().map(|task| {
        (task.num, group_job(task, decision(state, task, data, target, &today), target, &today))
    }).collect();
    state.submit(Edit::Selection(jobs), crate::Submitted::None, tx);
    true
}

fn land(state: &mut State, payload: Payload, target: &Target, tx: &mut Tx) {
    if drop_selection(state, payload.0, target, tx) { return; }
    let Some((data, task)) = lookup(state, payload) else { return };
    let today = today_date().to_string();
    let task = task.clone();
    let mut submitted = crate::Submitted::None;
    let edit = match decision(state, &task, data, target, &today) {
        Verdict::Inert => return,
        Verdict::Refuse(reason) => {
            state.notice(reason, false);
            return;
        }
        Verdict::Plan => Edit::Plan(task, Some(today)),
        Verdict::Release => Edit::Release(task),
        Verdict::Assign(handle) => Edit::Assign(task, handle),
        Verdict::Project => {
            let Target::Project(slug) = target else { return };
            let Some(project) = data.projects.iter().find(|p| &p.slug == slug) else { return };
            let caption = crate::i18n::messages::task_drag_moved_to_project(&project.name);
            submitted = crate::Submitted::TaskDrop(crate::i18n::messages::desktop_app_task_drop_undo(caption, task.reference()));
            Edit::Update(task, crate::api::Field::Project(Some(slug.clone())))
        }
        Verdict::Status(status) => {
            if matches!(target, Target::Status(_)) {
                state.lists.board_selected = Some(task.num);
            }
            if status == Status::Done && task.status == Status::Review {
                Edit::Approve(task)
            } else {
                if status == Status::Done {
                    let done = crate::i18n::messages::labels_status_done();
                    submitted = crate::Submitted::TaskDrop(crate::i18n::messages::desktop_app_task_drop_undo(done, task.reference()));
                }
                Edit::Status(task, status, None)
            }
        }
        Verdict::Side => {
            if let Target::Side(side) = target {
                state.move_project_task(task.num, side, false, tx);
            }
            return;
        }
    };
    state.submit(edit, submitted, tx);
}

pub(super) fn nav_target(element: El, state: &State, screen: Screen) -> El {
    match Target::nav(screen) {
        Some(destination) => target(element, state, destination),
        None => element,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Pending, Submitted, api::Api};

    fn task(data: &Snapshot, num: u32) -> &Task {
        data.tasks.iter().chain(&data.done).find(|task| task.num == num).unwrap()
    }

    #[test]
    fn today_and_pinboard_distinguish_ownership_status_and_schedule() {
        let data = crate::mock::Mock::new().snapshot().unwrap();
        let today = "2026-12-09";
        let mut mine = task(&data, 48).clone();
        assert_eq!(verdict(&data, &mine, &Target::Today, today), Verdict::Inert);
        mine.planned_on = Some("2026-12-10".into());
        assert_eq!(verdict(&data, &mine, &Target::Today, today), Verdict::Plan);
        assert_eq!(verdict(&data, task(&data, 37), &Target::Today, today), Verdict::Plan);
        assert_eq!(verdict(&data, task(&data, 57), &Target::Today, today), Verdict::Plan);
        let colleague = task(&data, 44);
        assert_eq!(
            verdict(&data, colleague, &Target::Today, today),
            Verdict::Refuse(crate::i18n::messages::task_drag_held_by("jonas"))
        );
        assert_eq!(verdict(&data, &mine, &Target::Pinboard, today), Verdict::Release);
        assert_eq!(verdict(&data, colleague, &Target::Pinboard, today), Verdict::Assign(None));
        assert_eq!(verdict(&data, task(&data, 57), &Target::Pinboard, today), Verdict::Inert);
        for status in [Status::Draft, Status::Review, Status::Done] {
            mine.status = status;
            for target in [Target::Today, Target::Pinboard] {
                assert_eq!(
                    verdict(&data, &mine, &target, today),
                    Verdict::Refuse(closed_reason(status).unwrap().into())
                );
            }
        }
    }

    #[test]
    fn changes_land_on_the_requested_status_project_or_assignee() {
        let data = crate::mock::Mock::new().snapshot().unwrap();
        let mut draft = task(&data, 53).clone();
        assert_eq!(verdict(&data, &draft, &Target::Backlog, ""), Verdict::Status(Status::Backlog));
        assert_eq!(verdict(&data, &draft, &Target::Status(Status::Doing), ""), Verdict::Status(Status::Doing));
        let project = Target::Project("firma".into());
        assert_eq!(verdict(&data, &draft, &project, ""), Verdict::Project);
        assert_eq!(verdict(&data, task(&data, 57), &project, ""), Verdict::Inert);
        draft.status = Status::Trash;
        assert_eq!(verdict(&data, &draft, &project, ""), Verdict::Inert);
        let agent = Target::Person("claude-robin".into());
        let human = Target::Person("jonas".into());
        assert_eq!(verdict(&data, task(&data, 47), &agent, ""), Verdict::Inert);
        assert_eq!(verdict(&data, task(&data, 48), &human, ""), Verdict::Assign(Some("jonas".into())));
        assert_eq!(
            verdict(&data, task(&data, 48), &agent, ""),
            Verdict::Refuse(crate::i18n::messages::task_drag_hard_needs_person().into())
        );
        let mut free = task(&data, 57).clone();
        free.weight = Some("big".into());
        assert_eq!(
            verdict(&data, &free, &agent, ""),
            Verdict::Refuse(crate::i18n::messages::task_drag_big_needs_person().into())
        );
        free.weight = Some("easy".into());
        assert_eq!(verdict(&data, &free, &agent, ""), Verdict::Assign(Some("claude-robin".into())));
    }

    #[test]
    fn selected_drop_keeps_successes_and_undo_restores_them_together() {
        let mut state = State::new();
        let mut mock = crate::mock::Mock::new();
        let before = mock.snapshot().unwrap();
        state.model.data = Some(before.clone());
        state.model.screen = Screen::Alle;
        state.mock = Some(mock);
        state.lists.selection.ids = [37, 44, 59].into();
        let mut tx = Tx::default();
        land(&mut state, Payload(37), &Target::Today, &mut tx);
        let after = state.model.data.as_ref().unwrap();
        assert_eq!(task(after, 37).planned_on, Some(today_date().to_string()));
        assert_eq!(task(after, 59).planned_on, Some(today_date().to_string()));
        assert_eq!(task(after, 44).planned_on, task(&before, 44).planned_on);
        assert!(state.activity.notice.as_ref().unwrap().0.contains("1"));
        state.undo_last(&mut tx);
        for id in [37, 44, 59] {
            assert_eq!(
                task(state.model.data.as_ref().unwrap(), id).planned_on,
                task(&before, id).planned_on
            );
        }
        assert!(state.last_undo().is_none());
    }

    #[test]
    fn three_rows_keep_source_order_on_the_board_and_the_project_side() {
        let mut state = State::new();
        let mut mock = crate::mock::Mock::new();
        let project = mock.data.projects.iter().find(|p| p.tier.as_deref() == Some("produkt")).unwrap().clone();
        for row in mock.data.tasks.iter_mut().take(3) {
            row.project_id = Some(project.id.clone());
            row.project = Some(project.slug.clone());
            row.side = Some("produkt".into());
            row.status = Status::Todo;
        }
        let ids = mock.data.tasks.iter().take(3).map(|t| t.num).collect();
        state.model.data = mock.snapshot().ok();
        state.mock = Some(mock);
        state.model.show_project(&project.slug);
        state.projects.side = Some("produkt");
        state.lists.selection.ids = ids;
        let source: Vec<_> = state.selection_order().into_iter().filter(|n| state.lists.selection.ids.contains(n)).collect();
        assert_eq!(source.len(), 3);
        let mut tx = Tx::default();
        land(&mut state, Payload(source[1]), &Target::Side("sales"), &mut tx);
        state.projects.side = Some("sales");
        assert_eq!(state.selection_order().into_iter().filter(|n| source.contains(n)).collect::<Vec<_>>(), source);
        state.model.screen = Screen::Alle;
        state.model.board = true;
        state.lists.selection.ids = source.iter().copied().collect();
        land(&mut state, Payload(source[1]), &Target::Status(Status::Done), &mut tx);
        // The mock appends completed tasks; the server returns the latest first.
        let newest: Vec<_> = state.model.data.as_ref().unwrap().done.iter().rev()
            .filter(|t| source.contains(&t.num)).map(|t| t.num).collect();
        assert_eq!(newest, source);
    }

    #[test]
    fn planning_unassigned_work_claims_it_and_one_undo_restores_both_fields() {
        let mut state = State::new();
        let mut mock = crate::mock::Mock::new();
        state.model.data = mock.snapshot().ok();
        state.mock = Some(mock);
        let mut tx = Tx::default();
        land(&mut state, Payload(59), &Target::Today, &mut tx);
        let data = state.model.data.as_ref().unwrap();
        let planned = task(data, 59);
        assert!(data.mine(planned));
        assert_eq!(planned.status, Status::Todo);
        assert_eq!(planned.planned_on, Some(today_date().to_string()));
        assert!(state.last_undo().is_some());
        state.undo_last(&mut tx);
        let restored = task(state.model.data.as_ref().unwrap(), 59);
        assert_eq!(restored.status, Status::Backlog);
        assert_eq!(restored.assignee_id, None);
        assert_eq!(restored.planned_on, None);
        assert!(state.last_undo().is_none());
    }

    #[test]
    fn releasing_a_planned_task_clears_the_day_and_undo_restores_it() {
        let mut mock = crate::mock::Mock::new();
        let data = mock.snapshot().unwrap();
        let date = "2026-12-09".to_owned();
        mock.edit(Edit::Plan(task(&data, 37).clone(), Some(date.clone()))).unwrap();
        let planned = mock.snapshot().unwrap();
        let release = mock.edit(Edit::Release(task(&planned, 37).clone())).unwrap();
        let released = mock.snapshot().unwrap();
        assert_eq!(task(&released, 37).planned_on, None);
        mock.edit(Edit::Undo(release.undo.unwrap())).unwrap();
        assert_eq!(task(&mock.snapshot().unwrap(), 37).planned_on, Some(date.clone()));
        // Unassigning someone else's planned task clears the day the same way.
        let planned = mock.snapshot().unwrap();
        let unassign = mock.edit(Edit::Assign(task(&planned, 37).clone(), None)).unwrap();
        assert_eq!(task(&mock.snapshot().unwrap(), 37).planned_on, None);
        mock.edit(Edit::Undo(unassign.undo.unwrap())).unwrap();
        assert_eq!(task(&mock.snapshot().unwrap(), 37).planned_on, Some(date));
    }

    #[test]
    fn the_source_is_locked_during_the_write_and_failure_releases_it() {
        let mut state = State::new();
        let data = crate::mock::Mock::new().snapshot().unwrap();
        let original = task(&data, 57).clone();
        state.mock = None;
        state.model.data = Some(data.clone());
        state.pending = Some(Pending {
            before: Some(data),
            submitted: Submitted::None,
            finish_sound: None,
            caption: None,
        });
        state.model.move_task(&original.id, Status::Backlog);
        assert!(!liftable(&state, &original));
        let error = || crate::api::ApiError::local("Write failed");
        state.finish(Err(error()), Err(error()), &mut Tx::default());
        let restored = task(state.model.data.as_ref().unwrap(), 57);
        assert!(liftable(&state, restored));
        assert_eq!(restored.status, Status::Todo);
        assert_eq!(state.error.as_deref(), Some("Write failed"));
        assert!(state.last_undo().is_none());
    }
}
