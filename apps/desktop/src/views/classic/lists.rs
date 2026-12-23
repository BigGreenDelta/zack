//! Classic's lists: Heute, Aufgaben, Pinnwand and Backlog, each under its title, and the
//! two-line row they are made of. Filters, the board and the table are the shared ones.

use super::*;
use super::super::lists::{capsule, edges, to_backlog, tools, board};
use crate::api::{Edit, Priority, Status, Task};
use rune::ScrollSpec;

/// The lede's own strong weight: a number inside a line of facts.
const LEDE_STRONG: TextStyle = TextStyle::new(16.0, 600.0).lh(24.0);

pub fn view(state: &State, look: Look) -> El {
    let screen = state.model.screen;
    let tasks = state.model.tasks();
    let data = state.model.data.as_ref();
    let header = match screen {
        Screen::Today => {
            let done = data.map_or(0, |d| d.done.len());
            let progress = row().key("day-progress").gap(4.0)
                .child(label(done.to_string(), LEDE_STRONG, text_1()))
                .child(label(messages::desktop_lists_completed_total(done + tasks.len()), LEDE, text_2()));
            let mut facts = vec![bar::fact(long_date(today_date()))];
            facts.extend((done + tasks.len() > 0).then_some(progress));
            facts.extend(pulse::fact(state));
            facts.extend(time::today_time(state));
            // As on the web: one link swaps the day's tasks for the routines and back.
            let switch = if state.heute_routines_shown() {
                bar::text_link("heute-routinen", messages::desktop_lists_back_to_today(), |s, _| s.hide_heute_routines())
            } else {
                bar::text_link("heute-routinen", messages::desktop_lists_routines(), |s, tx| s.show_heute_routines(tx))
            };
            header_with(messages::nav_today(), Some(bar::meta(facts)), Some(
                row().gap(14.0).center_y().child(switch).child(capture::button()),
            ))
        }
        Screen::Pinnwand => header(
            messages::nav_pinboard(),
            Some(messages::desktop_lists_pinboard_count(tasks.len() as i64)),
            None,
        ),
        Screen::Backlog => header(
            messages::labels_status_backlog(),
            Some(messages::desktop_lists_backlog_count(tasks.len())),
            None,
        ),
        _ => header(
            messages::nav_tasks(),
            Some(messages::web_routes_task_count(if state.model.board {
                tasks.iter().filter(|task| crate::list_tools::BOARD.contains(&task.status)).count()
            } else { tasks.len() } as i64)),
            None,
        ),
    };
    let wide = screen == Screen::Alle && (state.model.board || state.model.table || state.model.graph);
    let max = if wide { 1180.0 } else { column() + 32.0 };
    let mut column = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(header)
        .children((screen == Screen::Today).then(|| areas::setup_link(state)).flatten());
    if screen == Screen::Alle {
        column = column.child(tools(state, look.width));
    }
    let list = if state.heute_routines_shown() {
        pages::scroller("heute-routinen-scroll").px(16.0)
            .child(asse_routines::page_view(state, false))
    } else if screen == Screen::Alle && state.model.graph {
        pages::scroller("alle-graph-scroll").px(16.0).child(graph::view(state, data.unwrap()))
    } else if screen == Screen::Alle && state.model.board {
        col().w_full().grow(1.0).min_h(0.0).gap(8.0)
            .child(board(state, &tasks))
            .child(row().w_full().px(16.0).pb(16.0).child(list_tools::board_done(state)))
    } else if screen == Screen::Alle && state.model.table {
        list_tools::table(state, &tasks, bar::room(look, max))
    } else {
        list(state, &tasks, look)
    };
    pages::page(look, &format!("{}-page", screen.key()), max, column.child(list))
}

fn list(state: &State, tasks: &[&Task], look: Look) -> El {
    let screen = state.model.screen;
    let mut list = col()
        .key(format!("{}-list", screen.key()))
        .role("list")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .gap(theme::roomy(2.0))
        .pb(48.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .scroll_fade(edges())
        .children((screen == Screen::Today).then(|| pulse::open(state)).flatten());
    if tasks.is_empty() {
        let caption = match screen {
            Screen::Today => messages::web_routes_today_empty(),
            Screen::Pinnwand => messages::desktop_lists_empty_pinboard(),
            Screen::Alle if state.model.filter.active() => messages::desktop_lists_filtered_empty(),
            _ => messages::desktop_lists_all_done(),
        };
        let mut message = empty(caption, "list-empty");
        if screen == Screen::Today && state.model.waiting() > 0 {
            message = message.child(ghost(
                "today-inbox", &messages::inbox_waiting(state.model.waiting() as i64),
                None, |s, tx| s.show(Screen::Inbox, tx),
            ));
        }
        list = list.child(message);
        if screen == Screen::Backlog {
            list = list.child(list_tools::trash(state));
        }
        return list.children((screen == Screen::Today).then(|| to_backlog(state)));
    }
    if screen == Screen::Alle {
        // The first row of each status carries the heading above it.
        let mut last = None;
        let keys = std::rc::Rc::new(tasks.iter().map(|task| {
            let group = state.model.group(task);
            let heading = (state.model.grouped() && last != Some(group)).then(|| {
                (state.model.group_title(group).to_string(), tasks.iter().filter(|t| state.model.group(t) == group).count(), last.is_some())
            });
            last = Some(group);
            (task.num, task.row_key(), heading)
        }).collect::<Vec<_>>());
        let keys_for_label = keys.clone();
        let selected = keys.get(state.model.selected).map(|(_, key, _)| key.as_str());
        return list.child(col().key("all-task-rows").w_full().gap(theme::roomy(2.0))
            .growth(rune::GrowthSpec::default())
            .virtual_selected_row(selected)
            .virtual_rows(keys.len(), theme::roomy(52.0) + 2.0,
                move |_: &State, index| keys_for_label[index].1.clone().into(),
                move |state: &State, index| {
                    let (num, _, heading) = &keys[index];
                    let data = state.model.data.as_ref().unwrap();
                    let row = data.tasks.iter().chain(&state.model.all_done)
                        .find(|task| task.num == *num)
                        .map_or_else(el, |task| task_row(state, task, index, look));
                    match heading {
                        Some((title, count, spaced)) => col().w_full()
                            .child(section(title, Some(*count)).pt(if *spaced { theme::roomy(18.0) } else { 0.0 }).h(if *spaced { theme::roomy(46.0) } else { theme::roomy(28.0) }))
                            .child(row),
                        None => row,
                    }
                },
            ));
    }
    let mut group = 0;
    for (index, task) in tasks.iter().enumerate() {
        let next = state.model.group(task);
        if next != group {
            group = next;
            let count = tasks.iter().filter(|t| state.model.group(t) == next).count();
            list = list.child(section(state.model.group_title(next), Some(count)));
        }
        list = list.child(task_row(state, task, index, look));
        if screen == Screen::Pinnwand {
            list = list.children(memo::player(state, task, "pinnwand").map(|player| row().pl(40.0).pb(8.0).child(player)));
        }
    }
    if screen == Screen::Backlog {
        list = list.child(list_tools::trash(state));
    }
    list.children((screen == Screen::Today).then(|| to_backlog(state)))
}

/// What stands under a row's title; `None` when there is nothing to say.
pub fn meta_line(state: &State, task: &Task, board: bool) -> Option<El> {
    let data = state.model.data.as_ref();
    let mut facts = Vec::new();
    if task.voice_file_id.is_some() {
        facts.push(icon(&icons::MIC, 13.0, text_3()).label(messages::desktop_lists_voice_note()));
    }
    // On its own page the project says nothing new; a subproject has its heading there.
    let own = state.model.screen == Screen::Project;
    if let Some(project) = data.filter(|_| !own).and_then(|d| d.project(task)) {
        let name = label(&project.name, META, text_2());
        let line = row().gap(7.0).center_y().min_w(if board { 0.0 } else { 40.0 }).shrink().child(bead(project_hue(data, project), 6.0));
        facts.push(if board {
            line.w_full().child(name.w(0.0).grow(1.0).min_w(0.0).wrap_anywhere())
        } else {
            line.child(name.truncate().min_w(0.0).shrink())
        });
        if task.side.as_deref() == Some("sales") {
            facts.push(label(messages::labels_side_sales(), EYEBROW, text_2()));
        }
    }
    if let Some(run) = state.active_runs.as_ref().and_then(|runs| runs.as_ref().ok())
        .and_then(|runs| runs.iter().find(|run| run.task == task.num && run.active)) {
        let agent = label(messages::desktop_lists_working_on_it(&run.handle), META, agent_ink());
        facts.push(if board { agent.w_full().wrap_anywhere() } else { agent.truncate().min_w(0.0) });
    }
    facts.extend(time::task_row_meta(state, task, board));
    if let Some(decision) = &task.decision {
        facts.push(label(&decision.label(), META, bernstein()).min_w(0.0).truncate());
    }
    let reason = task.blocker_text();
    let note = reason
        .as_deref()
        .map(|b| (b, bernstein()))
        .or_else(|| {
            (state.model.screen == Screen::Backlog || state.model.screen == Screen::Pinnwand)
                .then(|| task.preview.as_deref().filter(|p| !p.trim().is_empty()))
                .flatten()
                .map(|p| (p, text_3()))
        });
    if let Some((note, color)) = note.filter(|_| !board) {
        facts.push(label(note.lines().next().unwrap_or_default(), META, color).truncate().min_w(0.0).shrink_by(8.0));
    }
    (!facts.is_empty()).then(|| {
        let line = row().w_full().gap(8.0).center_y().min_w(0.0).children(facts);
        if board { line.flex_wrap() } else { line }
    })
}

pub fn task_row(state: &State, task: &Task, index: usize, look: Look) -> El {
    let screen = state.model.screen;
    let selected = state.lists.selection.marked(task.num, state.model.selected == index);
    let finishing = state.finishing(&task.id);
    let draft = task.status == Status::Draft;
    let urgent = task.priority == Priority::High && !finishing;
    let mut item = row()
        .key(task.row_key())
        .role("listitem")
        .label(&task.title)
        .focusable(true)
        .press_on_return()
        .focus_ring(2.0, 1.0, strom().alpha(0.7))
        .a11y_selected(selected)
        .w_full()
        .min_h(theme::roomy(52.0))
        .py(theme::roomy(6.0))
        // The ring stands exactly under the page's title.
        .pl(12.0)
        .pr(16.0)
        .gap(10.0)
        .center_y()
        .radius(14.0)
        // The keyboard's place is a tint; what is selected on purpose is lit.
        .fill(if selected { fill_1() } else { Color::TRANSPARENT })
        .hover_group()
        .hover_fill(fill_1())
        // The row answers on pointer-down, before the panel opens: a fill, never a shrink, as
        // rows are pressed dozens of times a day.
        .press_fill(fill_2())
        .motion(rune::tok::motion::SNAPPY);
    if state.lists.selection.ids.contains(&task.num) {
        item = lit(item);
    }
    // One light at the edge: ember for what burns, amber for what is stuck.
    if let Some(light) = task.blocker.is_some().then(bernstein).or(urgent.then(glut)) {
        item = item.child(el().pin(Some(0.0), Some(0.0), None, Some(0.0)).center_y()
            .child(el().size(3.0, 26.0).radius(2.0).fill(light)));
    }
    if finishing && !look.reduced {
        item = item.transition(Transition::asymmetric(
            Transition::identity(),
            Transition::opacity().combined(Transition::scale(0.98)),
        ));
    }
    let check_task = task.clone();
    let mut check = el()
        .key(format!("check-{}", task.id))
        .size(26.0, 26.0)
        .center()
        .radius(999.0)
        .child(
            ring(task, 18.0, finishing)
                .motion(rune::Spring::new(0.32, 0.35))
                .scale(if finishing { 1.12 } else { 1.0 }),
        );
    if !draft && screen != Screen::Pinnwand {
        check = check
            .role("button")
            .label(messages::desktop_lists_complete())
            .help(messages::desktop_lists_complete())
            .focusable(true)
            .press_on_return()
            .hover_fill(fill_2())
            .press_scale(0.9)
            .on_press_tx(move |state: &mut State, tx| state.finish_by_click(check_task.clone(), tx));
    }
    item = item.child(check);
    let title_color = if draft || finishing { text_2() } else { text_1() };
    let mut title = rune::text(&task.title).font(TITLE).color(title_color).wrap().max_lines(2);
    if finishing {
        title = title.strike(0, task.title.len(), Some(text_2()));
    }
    let mut heading = row().w_full().gap(6.0).center_y().min_w(0.0).child(title.min_w(0.0).shrink());
    if task.by_agent() {
        heading = heading.child(icon(&icons::BOT, 11.0, text_3()).label(messages::labels_weight_easy_hint()));
    }
    item = item.child(
        col()
            .grow(1.0)
            .min_w(0.0)
            .gap(2.0)
            .child(heading)
            .children(meta_line(state, task, false)),
    );
    // How heavy it is and what can be done with it show on hover and keyboard focus, before the
    // facts at the end, so those keep one edge.
    let mut tools = row().gap(4.0).center_y()
        // A product's columns are narrow: there the title needs the room more than the hours do.
        .children(time::tracked(state, task).filter(|_| screen != Screen::Project))
        .child(weight_bars(task.weight.as_deref(), text_2()).mr(4.0));
    if !finishing {
        tools = tools.children(time::task_row_timer_button(state, task));
    }
    if screen == Screen::Backlog {
        tools = tools.child(list_tools::backlog_actions(task));
    }
    let mut right = row().gap(12.0).center_y()
        .child(tools.group_opacity(if time::times(state, task) { 1.0 } else { 0.0 }, 1.0));
    // Under a status heading the row need not say it again.
    let said = state.model.by_status();
    if draft && !said {
        right = right.child(capsule(messages::labels_status_draft(), text_2()));
    }
    if task.status == Status::Review && !said {
        right = right.child(capsule(messages::desktop_lists_approval(), text_1()));
    }
    if screen == Screen::Backlog {
        if let Some(expiry) = task.expires_at {
            let days = expiry_days(expiry, chrono::Local::now());
            right = right.child(label(expiry_label(days), META, if days <= 1 { glut_ink() } else { text_2() }));
        }
    }
    if let Some((due, near)) = task.due_on.as_deref().and_then(due_label) {
        let late = task.due_on.as_deref().and_then(|day| day.get(..10)) < Some(crate::api::today().as_str());
        right = right.child(match (late, near) {
            (true, _) => label(due, META_STRONG, glut_ink()),
            (_, true) => label(due, META_STRONG, text_1()),
            _ => label(due, META, text_2()),
        });
    }
    if matches!(screen, Screen::Project | Screen::Alle) {
        let data = state.model.data.as_ref();
        right = right.child(avatar(
            data.and_then(|d| d.actor(task.assignee_id.as_deref(), task.assignee.as_deref())),
            22.0,
        ));
    }
    if screen == Screen::Pinnwand {
        let claim = task.clone();
        right = right.child(ghost(
            &format!("claim-{}", task.id),
            messages::desktop_lists_claim(),
            None,
            move |state: &mut State, tx| state.submit(Edit::Claim(claim.clone()), crate::Submitted::None, tx),
        ));
    }
    item = item.child(right);
    let opened = task.clone();
    let item = item.on_press_tx(move |state: &mut State, tx| {
        state.press_task(opened.clone(), tx);
    });
    context::task(task_drag::source(item, state, task), task)
}

