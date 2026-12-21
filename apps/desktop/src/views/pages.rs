use crate::i18n::messages;
use super::*;
use crate::api::{Actor, Status, Task};
use rune::{ScrollSpec, TextStyle};

pub(super) fn page(key: &str, max: f32, content: El) -> El {
    col()
        .key(key)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(28.0)
        .items_center()
        .child(col().w_full().max_w(max).grow(1.0).min_h(0.0).child(content))
}

pub(super) fn scroller(key: &str) -> El {
    col()
        .key(key)
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .pb(96.0)
        .scroll(ScrollSpec { stick_bottom: false })
}

/// The title size of Team's top bar: smaller than a page title, the tabs sit beside it.
const BAR_TITLE: rune::TextStyle = rune::TextStyle::new(26.0, 650.0).lh(32.0).tracking(-0.7);

/// Team's three tabs (`Leute | Agents | Verlauf`), as on the web's `TeamTabs`.
pub(crate) fn team_tabs(current: Screen) -> El {
    let tab = |key: &str, caption: &str, help: &str, screen: Screen| {
        super::agents_connect::segment(key, caption, help, current == screen, move |s, tx| {
            if s.model.screen != screen {
                s.show(screen, tx);
            }
        })
    };
    super::agents_connect::segments(vec![
        tab("team-tab-people", messages::nav_people(), messages::nav_team_hint(), Screen::Team),
        tab("team-tab-agents", messages::nav_agents(), messages::nav_agents_hint(), Screen::Agents),
        tab("team-tab-history", messages::nav_history(), messages::nav_history_hint(), Screen::Verlauf),
    ])
    .key("team-tabs")
}

/// The top bar Team, Agents and Verlauf share: the title, the tabs, then what sits on the right.
pub(crate) fn team_bar(current: Screen, right: Vec<El>) -> El {
    row()
        .key("team-bar")
        .w_full()
        .px(8.0)
        .pb(16.0)
        .gap(16.0)
        .center_y()
        .child(label(messages::nav_team(), BAR_TITLE, text_1()))
        .child(team_tabs(current))
        .child(el().grow(1.0))
        .children(right)
}

fn tally(count: usize, word: &str, width: f32) -> El {
    let quiet = count == 0;
    row()
        .w(width)
        .gap(5.0)
        .center_y()
        .justify_end()
        // i18n-ignore: OpenType tabular numerals feature
        .child(label(count.to_string(), TextStyle::new(13.5, 600.0).lh(18.0).features("'tnum' 1"), if quiet { text_3() } else { text_1() }))
        .child(label(word, META, if quiet { text_3() } else { text_2() }))
}

pub fn team(state: &State, look: Look) -> El {
    let Some(data) = state.model.data.as_ref() else { return el() };
    let doing = data.tasks.iter().filter(|t| t.status == Status::Doing).count();
    let review = data.tasks.iter().filter(|t| t.status == Status::Review).count();
    let free = data.tasks.iter().filter(|t| matches!(t.status, Status::Todo | Status::Doing | Status::Review)
        && t.assignee.is_none() && t.assignee_id.is_none()).count();
    let summary = messages::desktop_lists_team_summary(doing, free, review);
    let people: Vec<&Actor> = data
        .actors
        .iter()
        .filter(|a| !a.agent() && a.disabled_at.is_none())
        .collect();
    let mut roster = col().key("team-roster").w_full();
    for (index, person) in people.iter().enumerate() {
        if index > 0 {
            roster = roster.child(el().w_full().h(1.0).fill(line()));
        }
        roster = roster.child(person_row(state, person, look));
    }
    let right = vec![
        // Kept apart from the tabs and capped, so a long summary truncates instead of crowding them.
        label(summary, META, text_2()).truncate().min_w(0.0).max_w(320.0).shrink().pl(8.0),
    ]
    .into_iter()
    .chain(super::invites::button(state))
    .chain(std::iter::once(browser_button()))
    .collect();
    page(
        "team",
        900.0,
        col()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(team_bar(Screen::Team, right))
            .child(scroller("team-grid").gap(20.0)
                .children(super::invites::section(state))
                .child(roster)
                .children(state.area_on("runner").then(|| super::task_detail::run_section(state, state.active_runs.as_ref(), true)).flatten())),
    )
}

fn mine<'a, 'b>(
    tasks: &'a [Task],
    actor: &'b Actor,
) -> impl Iterator<Item = &'a Task> + use<'a, 'b> {
    tasks.iter().filter(move |t| {
        t.assignee_id.as_deref() == Some(actor.id.as_str())
            || t.assignee.as_deref() == Some(actor.handle.as_str())
    })
}

fn team_groups<'a>(tasks: &[&'a Task]) -> [(&'static str, Color, Vec<&'a Task>, usize); 4] {
    let pick = |test: fn(&Task) -> bool| tasks.iter().copied().filter(|task| test(task)).collect();
    [
        (
            messages::desktop_lists_now(),
            text_2(),
            pick(|t| t.status == Status::Doing && t.blocker.is_none()),
            4,
        ),
        (
            messages::desktop_lists_up_next(),
            text_2(),
            pick(|t| t.status == Status::Todo && t.blocker.is_none()),
            3,
        ),
        (
            messages::desktop_lists_blocked(),
            bernstein(),
            pick(|t| t.blocker.is_some()),
            3,
        ),
        (
            messages::labels_status_review(),
            glut(),
            pick(|t| t.status == Status::Review && t.blocker.is_none()),
            3,
        ),
    ]
}

pub(crate) fn person_rows<'a>(data: &'a crate::api::Snapshot, person: &Actor) -> Vec<&'a Task> {
    let tasks: Vec<_> = mine(&data.tasks, person).collect();
    let mut rows: Vec<_> = team_groups(&tasks)
        .into_iter()
        .flat_map(|(_, _, rows, limit)| rows.into_iter().take(limit))
        .collect();
    for agent in data
        .actors
        .iter()
        .filter(|a| a.agent() && a.owner_id.as_deref() == Some(person.id.as_str()))
    {
        rows.extend(mine(&data.tasks, agent).find(|task| task.status == Status::Doing));
    }
    rows
}

fn task_line(state: &State, person: &Actor, task: &Task, note: Option<(&str, Color)>) -> El {
    let data = state.model.data.as_ref();
    let opened = task.clone();
    let owner = person.id.clone();
    let mut title = row().gap(8.0).center_y().min_w(0.0).grow(1.0);
    if task.priority == crate::api::Priority::High {
        title = title.child(el().size(3.0, 16.0).radius(2.0).fill(glut()).shadow(0.0, 8.0, glut().alpha(0.6)));
    }
    title = title.child(label(&task.title, STRONG, text_1()).truncate().min_w(0.0));
    let mut line = col()
        .key(format!("team-{}", task.id))
        .role("button")
        .label(&task.title)
        .focusable(true)
        .press_on_return()
        .w_full()
        .py(6.0)
        .px(8.0)
        .gap(2.0)
        .radius(10.0)
        .hover_fill(fill_1())
        .a11y_selected(state.lists.selection.ids.contains(&task.num))
        .fill(if state.lists.selection.ids.contains(&task.num) {
            strom().alpha(0.13)
        } else {
            Color::TRANSPARENT
        })
        .on_press_tx(move |s: &mut State, tx| {
            s.lists.team_owner = Some(owner.clone());
            s.press_task(opened.clone(), tx)
        })
        .child(
            row()
                .w_full()
                .gap(10.0)
                .center_y()
                .child(title)
                .children(data.and_then(|d| d.project(task)).map(|p| {
                    row()
                        .gap(6.0)
                        .center_y()
                        .child(bead(project_hue(data, p), 6.0))
                        .child(label(&p.name, META, text_2()))
                })),
        );
    if let Some((note, color)) = note {
        line = line.child(label(note, META, color).truncate());
    }
    super::context::task(task_drag::source(line, state, task), task)
}

fn person_row(state: &State, person: &Actor, _look: Look) -> El {
    let Some(data) = state.model.data.as_ref() else { return el() };
    let tasks: Vec<&Task> = mine(&data.tasks, person).collect();
    let open = tasks.iter().filter(|t| t.status != Status::Backlog).count();
    let doing = tasks.iter().filter(|t| t.status == Status::Doing && t.blocker.is_none()).count();
    let blocked = tasks.iter().filter(|t| t.blocker.is_some()).count();
    let agents: Vec<&Actor> = data
        .actors
        .iter()
        .filter(|a| a.agent() && a.disabled_at.is_none() && a.owner_id.as_deref() == Some(person.id.as_str()))
        .collect();
    let id = person.id.clone();
    let expanded = (person.id == data.me.id) != state.lists.team_toggled.contains(&person.id);
    let toggle_id = id.clone();
    let mut agent_mark = row().w(44.0).gap(4.0).center_y().justify_end();
    if !agents.is_empty() {
        agent_mark = agent_mark
            .help(messages::nav_agents())
            .child(icon(&icons::SPARK, 12.0, text_2()))
            // i18n-ignore: OpenType tabular numerals feature
            .child(label(agents.len().to_string(), TextStyle::new(13.5, 500.0).lh(18.0).features("'tnum' 1"), text_2()));
    }
    let head = row()
        .key(format!("person-row-{id}"))
        .role("button")
        .label(person.display())
        .expanded(expanded)
        .focusable(true)
        .press_on_return()
        .w_full()
        .h(52.0)
        .px(10.0)
        .gap(12.0)
        .center_y()
        .radius(12.0)
        .hover_fill(fill_1())
        .focus_ring(2.0, 1.0, strom().alpha(0.7))
        .on_press_tx(move |s: &mut State, _| {
            if !s.lists.team_toggled.remove(&toggle_id) {
                s.lists.team_toggled.insert(toggle_id.clone());
            }
        })
        .child(avatar(Some(person), 28.0))
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .gap(8.0)
                .center_y()
                .child(label(&person.name, STRONG, text_1()).truncate().min_w(0.0).shrink())
                .child(label(format!("@{}", person.handle), META, text_2()).truncate()),
        )
        .child(tally(doing, crate::i18n::messages::server_slack_doing(), 104.0))
        .child(tally(blocked, crate::i18n::messages::server_slack_blocked(), 100.0))
        .child(tally(open, crate::i18n::messages::shell_open(), 76.0))
        .child(agent_mark)
        .child(icon(&icons::CHEVRON, 12.0, text_2()).rotate(if expanded { std::f32::consts::FRAC_PI_2 } else { 0.0 }));
    let mut block = col().w_full().child(head);
    if expanded {
        let mut body = col().key(format!("person-tasks-{id}")).w_full().pl(50.0).pr(10.0).pb(12.0).gap(1.0)
            .children(super::time::person_timer(state, &person.handle).map(|timer| row().pl(8.0).pb(4.0).child(timer)));
        let mut any = false;
        for (title, _, list, limit) in team_groups(&tasks) {
            if list.is_empty() {
                continue;
            }
            any = true;
            body = body.child(label(title, EYEBROW, text_2()).pl(8.0).pt(8.0).pb(2.0));
            for task in list.iter().take(limit) {
                let note = task.blocker.as_deref().map(|b| (b, text_2()));
                body = body.child(task_line(state, person, task, note));
            }
            if list.len() > limit {
                body = body.child(label(messages::desktop_lists_more_people_tasks(list.len() - limit), META, text_2()).pl(8.0));
            }
        }
        if !any {
            body = body.child(label(messages::desktop_lists_nothing_open(), META, text_2()).pl(8.0).pt(6.0));
        }
        if !agents.is_empty() {
            body = body.child(label(messages::nav_agents(), EYEBROW, text_2()).pl(8.0).pt(10.0).pb(2.0));
        }
        for agent in agents {
            let work: Vec<&Task> = mine(&data.tasks, agent).collect();
            let current = work.iter().find(|t| t.status == Status::Doing);
            let mut line = col().key(format!("team-agent-{}", agent.id)).w_full().gap(0.0).child(
                row()
                    .w_full()
                    .h(28.0)
                    .px(8.0)
                    .gap(8.0)
                    .center_y()
                    .child(icon(&icons::SPARK, 12.0, text_2()))
                    .child(label(&agent.handle, MONO.lh(18.0), text_1()))
                    .child(el().grow(1.0))
                    // Count and word as two labels with a fixed gap, so it never reads "1offen".
                    .child(tally(work.len(), crate::i18n::messages::shell_open(), 76.0)),
            );
            line = match current {
                Some(task) => line.child(col().w_full().pl(20.0).child(task_line(state, person, task, None))),
                None => line.child(label(messages::desktop_lists_waiting_for_work(), META, text_2()).pl(28.0).pb(4.0)),
            };
            let line = task_drag::target(line, state, task_drag::Target::person(agent));
            body = body.child(super::agents::context_menu(line, agent));
        }
        block = block.child(body);
    }
    let live_id = id.clone();
    let block = task_drag::target(block, state, task_drag::Target::person(person));
    super::context::with_checked_menu(
        block.key(format!("person-{id}")).label(person.display()),
        move |s| s.model.data.as_ref().is_some_and(|data| {
            data.actors.iter().any(|actor| actor.id == live_id && !actor.agent())
        }),
        move |_| super::context::references(id.clone(), "/team".into()).into(),
    )
}
