use crate::i18n::messages;
use super::*;
use super::context::Item;
use crate::{
    Pick, Picker,
    api::{Edit, Priority, Status, Task},
    state::Order,
};
use rune::ScrollSpec;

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
            facts.extend(super::pulse::fact(state));
            facts.extend(super::time::today_time(state));
            // As on the web: one link swaps the day's tasks for the routines and back.
            let switch = if state.heute_routines_shown() {
                bar::text_link("heute-routinen", messages::desktop_lists_back_to_today(), |s, _| s.hide_heute_routines())
            } else {
                bar::text_link("heute-routinen", messages::desktop_lists_routines(), |s, tx| s.show_heute_routines(tx))
            };
            header_with(messages::nav_today(), Some(bar::meta(facts)), Some(
                row().gap(14.0).center_y().child(switch).child(super::capture::button()),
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
    let max = if wide { 1180.0 } else { COLUMN + 32.0 };
    let mut column = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(header)
        .children((screen == Screen::Today).then(|| super::areas::setup_link(state)).flatten());
    if screen == Screen::Alle {
        column = column.child(tools(state));
    }
    let list = if state.heute_routines_shown() {
        super::pages::scroller("heute-routinen-scroll").px(16.0)
            .child(super::asse_routines::page_view(state, false))
    } else if screen == Screen::Alle && state.model.graph {
        super::pages::scroller("alle-graph-scroll").px(16.0).child(super::graph::view(state, data.unwrap()))
    } else if screen == Screen::Alle && state.model.board {
        col().w_full().grow(1.0).min_h(0.0).gap(8.0)
            .child(board(state, &tasks))
            .child(row().w_full().px(16.0).pb(16.0).child(super::list_tools::board_done(state)))
    } else if screen == Screen::Alle && state.model.table {
        super::list_tools::table(state, &tasks, bar::room(look, max))
    } else {
        list(state, &tasks, look)
    };
    super::pages::page(look, &format!("{}-page", screen.key()), max, column.child(list))
}

/// The lede's own strong weight: a number inside a line of facts.
const LEDE_STRONG: rune::TextStyle = rune::TextStyle::new(16.0, 600.0).lh(24.0);

/// Rows fade softly where more of the list hides, above under the header and at the window's edge.
pub(super) fn edges() -> rune::ScrollFade {
    rune::ScrollFade::strength(16.0)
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
        .gap(2.0)
        .pb(48.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .scroll_fade(edges())
        .children((screen == Screen::Today).then(|| super::pulse::open(state)).flatten());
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
            list = list.child(super::list_tools::trash(state));
        }
        return list.children((screen == Screen::Today).then(|| to_backlog(state)));
    }
    if screen == Screen::Alle {
        // The first row of each status carries the heading above it.
        let mut last = None;
        let keys = std::rc::Rc::new(tasks.iter().map(|task| {
            let group = state.model.group(task);
            let heading = (state.model.by_status() && last != Some(group)).then(|| {
                (task.status.label(), tasks.iter().filter(|t| state.model.group(t) == group).count(), last.is_some())
            });
            last = Some(group);
            (task.num, task.row_key(), heading)
        }).collect::<Vec<_>>());
        let keys_for_label = keys.clone();
        let selected = keys.get(state.model.selected).map(|(_, key, _)| key.as_str());
        return list.child(col().key("all-task-rows").w_full().gap(2.0)
            .growth(rune::GrowthSpec::default())
            .virtual_selected_row(selected)
            .virtual_rows(keys.len(), 54.0,
                move |_: &State, index| keys_for_label[index].1.clone().into(),
                move |state: &State, index| {
                    let (num, _, heading) = &keys[index];
                    let data = state.model.data.as_ref().unwrap();
                    let row = data.tasks.iter().chain(&state.model.all_done)
                        .find(|task| task.num == *num)
                        .map_or_else(el, |task| task_row(state, task, index, look));
                    match heading {
                        Some((title, count, spaced)) => col().w_full()
                            .child(section(title, Some(*count)).pt(if *spaced { 18.0 } else { 0.0 }).h(if *spaced { 46.0 } else { 28.0 }))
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
            list = list.children(super::memo::player(state, task, "pinnwand").map(|player| row().pl(40.0).pb(8.0).child(player)));
        }
    }
    if screen == Screen::Backlog {
        list = list.child(super::list_tools::trash(state));
    }
    list.children((screen == Screen::Today).then(|| to_backlog(state)))
}

/// The foot of today's list, as on the web: what was put off is one link away.
fn to_backlog(state: &State) -> El {
    let link = bar::text_link("today-backlog", messages::nav_later_open_backlog(), |s, tx| s.show(Screen::Backlog, tx));
    col().key("today-foot").w_full().px(16.0).pt(16.0).gap(8.0)
        .child(el().w_full().h(1.0).fill(line()))
        .child(row().w_full().justify_end()
            // A held task lands here too: put off for later.
            .child(task_drag::nav_target(link, state, Screen::Backlog)))
}

/// What stands under a row's title; `None` when there is nothing to say.
fn meta_line(state: &State, task: &Task, board: bool) -> Option<El> {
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
    facts.extend(super::time::task_row_meta(state, task, board));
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
        .min_h(52.0)
        .py(6.0)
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
        heading = heading.child(icon(&icons::SPARK, 11.0, text_3()).label(messages::labels_weight_easy_hint()));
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
        .children(super::time::tracked(state, task).filter(|_| screen != Screen::Project))
        .child(weight_bars(task.weight.as_deref(), text_2()).mr(4.0));
    if !finishing {
        tools = tools.children(super::time::task_row_timer_button(state, task));
    }
    if screen == Screen::Backlog {
        tools = tools.child(super::list_tools::backlog_actions(task));
    }
    let mut right = row().gap(12.0).center_y()
        .child(tools.group_opacity(if super::time::times(state, task) { 1.0 } else { 0.0 }, 1.0));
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
    super::context::task(super::task_drag::source(item, state, task), task)
}

pub fn capsule(caption: &str, color: Color) -> El {
    el().h(22.0)
        .px(9.0)
        .center()
        .radius(999.0)
        .fill(contrast().alpha(0.08))
        .border(1.0, contrast().alpha(0.1))
        .child(label(caption, EYEBROW, color))
}

/// One row for every view of "Aufgaben", as on the web: the view, "Meine", the order and one
/// menu with everything a list can be narrowed by.
fn tools(state: &State) -> El {
    let model = &state.model;
    let f = &model.filter;
    let data = model.data.as_ref();
    let views = [
        ('l', "alle.list", messages::desktop_lists_list(), !model.board && !model.table && !model.graph),
        ('o', "alle.board", messages::desktop_lists_board(), model.board && !model.graph),
        ('e', "alle.table", messages::desktop_lists_table(), model.table && !model.graph),
        ('r', "alle.graph", messages::desktop_lists_graph(), model.graph),
    ];
    let open = views.iter().find(|view| view.3).unwrap_or(&views[0]).2;
    let mut line = bar::toolbar("alle-tools").px(16.0).child(bar::menu("alle-view", open, false, None, move |_| {
        views.iter().map(|(key, id, caption, on)| {
            let key = *key;
            Item::new(*caption, move |s, tx| s.alle_view(key, tx)).shortcut(id).checked(*on)
        }).collect()
    }));
    if model.graph {
        return line;
    }
    let me = data.map(|d| d.me.handle.clone());
    let mine = me.is_some() && f.person == me;
    line = line.child(
        bar::control("alle-mine", messages::web_views_mine(), mine)
            .checked(mine)
            .on_press_tx(move |s: &mut State, _| {
                s.model.filter.person = me.clone().filter(|_| !mine);
                s.model.clamp_selection();
            })
            .child(label(messages::web_views_mine(), META_STRONG, if mine { text_1() } else { text_2() })),
    );
    if !model.table {
        line = line.child(bar::menu("alle-order", messages::web_views_sort_by(model.order.label()).as_str(), false, None, |state| {
            Order::ALL.into_iter().map(|order| {
                Item::new(order.label(), move |s, _| {
                    let selected = s.model.selected_task().map(|task| task.id);
                    s.model.order = order;
                    s.model.selected = selected.and_then(|id| s.model.tasks().iter().position(|t| t.id == id)).unwrap_or(0);
                }).checked(state.model.order == order)
            }).collect()
        }));
    }
    let set = filters(state).into_iter().filter(|(pick, _, value)| value.is_some() && !(mine && matches!(pick, Pick::FilterPerson))).count();
    let caption = if set > 0 { format!("{} · {set}", messages::web_views_filter()) } else { messages::web_views_filter().into() };
    line.child(bar::menu("alle-filter", &caption, set > 0, None, |state| {
        let mut items: Vec<Item> = filters(state).into_iter().map(|(pick, caption, value)| {
            let item = Item::new(caption, move |s, _| s.picker = Some(Picker { pick: pick.clone(), selected: 0 }));
            match value {
                Some(value) => item.detail(value),
                None => item,
            }
        }).collect();
        if state.model.filter.active() {
            items.push(Item::new(messages::desktop_lists_reset(), |s, _| {
                s.model.filter = Default::default();
                s.model.clamp_selection();
            }).divided());
        }
        items
    }))
}

/// What a list can be narrowed by, each with what is chosen.
fn filters(state: &State) -> Vec<(Pick, &'static str, Option<String>)> {
    let f = &state.model.filter;
    let data = state.model.data.as_ref();
    let person = f.person.as_ref().map(|handle| match data.and_then(|d| d.actor(None, Some(handle))) {
        Some(actor) => actor.display().to_string(),
        None if handle == "__none" => messages::desktop_palette_nobody().into(),
        None => handle.clone(),
    });
    let project = f.project.as_ref().map(|slug| {
        data.and_then(|d| d.projects.iter().find(|p| &p.slug == slug))
            .map_or(slug.clone(), |p| p.name.clone())
    });
    let tier = f.tier.as_deref().map(|tier| match tier {
        "firma" => messages::labels_tier_company().into(), "produkt" => messages::labels_side_product().into(), _ => messages::labels_tier_consulting().into(),
    });
    let status = if f.show_done { Some(messages::nav_all().into()) } else { f.status.map(|status| status.label().into()) };
    let mut all = vec![
        (Pick::FilterPerson, messages::desktop_lists_person(), person),
        (Pick::FilterProject, messages::labels_field_project(), project),
        (Pick::FilterStatus, messages::desktop_lists_status(), status),
        (Pick::FilterPriority, messages::desktop_lists_priority(), f.priority.map(|p| p.label().to_string())),
        (Pick::FilterWeight, messages::labels_field_weight(), f.weight.map(|w| crate::api::weight_label(Some(w)).to_string())),
        (Pick::FilterTag, messages::desktop_lists_day(), f.tag.as_ref().map(|t| format!("#{t}"))),
        (Pick::FilterTier, messages::desktop_lists_tier(), tier),
    ];
    // The board's columns are the status, and a project already names its tier.
    all.retain(|(pick, ..)| !(state.model.board && matches!(pick, Pick::FilterStatus) || f.project.is_some() && matches!(pick, Pick::FilterTier)));
    all
}

fn board(state: &State, tasks: &[&Task]) -> El {
    let columns = [
        (Status::Backlog, messages::labels_status_backlog()),
        (Status::Todo, messages::labels_status_todo()),
        (Status::Doing, messages::labels_status_doing()),
        (Status::Review, messages::desktop_lists_approval()),
    ];
    let data = state.model.data.as_ref();
    let mut board = row()
        .key("alle-board")
        .scroll_x()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(16.0)
        .gap(12.0)
        .items_start();
    for (status, title) in columns {
        let cards: Vec<_> = tasks.iter().filter(|t| t.status == status).collect();
        let mut column = col()
            .key(format!("board-column-{status:?}"))
            .grow(1.0)
            .w(0.0)
            // Narrower than this a word no longer fits a line: the board scrolls sideways.
            .min_w(176.0)
            .h_full()
            .gap(8.0)
            .pb(16.0)
            .scroll(ScrollSpec { stick_bottom: false })
            .scroll_fade(rune::ScrollFade::strength(16.0))
            .child(
                row()
                    .h(28.0)
                    .gap(8.0)
                    .center_y()
                    .child(label(title, META_STRONG, text_2()))
                    .child(label(cards.len().to_string(), META, text_3())),
            );
        for task in cards {
            let opened = (*task).clone();
            let mut card = tile(
                col()
                    .key(format!("board-{}", task.id))
                    .role("button")
                    .label(&task.title)
                    .a11y_selected(state.lists.selection.marked(task.num, state.lists.board_selected == Some(task.num)))
                    .focusable(true)
                    .press_on_return()
                    .w_full()
                    .padding(12.0)
                    .gap(8.0)
                    .radius(14.0),
            )
            .hover_border(line_strong())
            .press_scale(0.98)
            .motion(rune::tok::motion::SNAPPY)
            .on_press_tx(move |state: &mut State, tx| {
                state.press_task(opened.clone(), tx);
            })
            .child(
                row()
                    .gap(8.0)
                    .items_start()
                    .child(ring(task, 14.0, false).mt(2.0))
                    .child(label(&task.title, META_STRONG, text_1()).wrap_anywhere().grow(1.0).min_w(0.0)),
            )
            .child(
                row()
                    .gap(8.0)
                    .center_y()
                    .child(col().w(0.0).grow(1.0).children(meta_line(state, task, true)))
                    .child(avatar(
                        data.and_then(|d| d.actor(task.assignee_id.as_deref(), task.assignee.as_deref())),
                        20.0,
                    )),
            );
            if let Some(reason) = task.blocker_text() {
                card = card.child(label(reason, META, bernstein()).w_full().wrap());
            }
            if state.lists.selection.marked(task.num, state.lists.board_selected == Some(task.num)) {
                card = lit(card);
            }
            if task.priority == Priority::High {
                card = card.border(1.0, glut().alpha(0.45));
            }
            let card = super::task_drag::source(card, state, task);
            column = column.child(super::context::task(card, task));
        }
        board = board.child(super::list_tools::target(column, state, status));
    }
    board
}
