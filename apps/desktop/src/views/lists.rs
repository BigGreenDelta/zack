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
    if theme::is_classic() {
        return classic::lists::view(state, look);
    }
    let screen = state.model.screen;
    let tasks = state.model.tasks();
    let data = state.model.data.as_ref();
    let page = |content: El| col().key(format!("{}-page", screen.key())).w_full().grow(1.0).min_h(0.0).child(content);
    let mut column = col().w_full().grow(1.0).min_h(0.0);
    if screen.start() {
        column = column.child(start_head(state, look))
            .children((state.model.list() == Screen::Today).then(|| super::areas::setup_link(state)).flatten());
    } else {
        column = column.child(match screen {
            Screen::Pinnwand => header(messages::nav_pinboard(), Some(messages::desktop_lists_pinboard_count(tasks.len() as i64)), None),
            _ => header(messages::labels_status_backlog(), Some(messages::desktop_lists_backlog_count(tasks.len())), None),
        });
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
        super::list_tools::table(state, &tasks, look.width)
    } else {
        list(state, &tasks, look)
    };
    page(column.child(list))
}

/// The top of the start screen: whose list this is, and how it is shown. Heute says how the day
/// stands in one line under it.
fn start_head(state: &State, look: Look) -> El {
    let day = state.model.list() == Screen::Today;
    let switch = |key: &str, caption: &str, on: bool, screen: Screen| {
        bar::segment(key, caption, screen.label(), on, move |state, tx| if state.model.screen != screen { state.show(screen, tx) })
    };
    let which = bar::segments(vec![
        switch("list-all", messages::desks_everything(), !day, Screen::Alle),
        task_drag::nav_target(switch("list-day", messages::desks_my_day(), day, Screen::Today), state, Screen::Today),
    ]);
    let mut line = row().key("start-head").w_full().h(52.0).min_h(52.0).pl(12.0).pr(10.0).gap(8.0).center_y().child(which);
    if let Some(person) = state.model.filter.person.as_deref().filter(|who| !day && state.model.data.as_ref().is_none_or(|data| data.me.handle != *who)) {
        // Whose tasks these are, and the way back to everybody's.
        let name = state.model.data.as_ref().and_then(|data| data.actor(None, Some(person))).map_or(person.to_string(), |actor| actor.display().to_string());
        line = line.child(
            row().key("list-person").role("button").label(messages::desks_show_all()).help(messages::desks_show_all()).focusable(true).press_on_return()
                .h(bar::CONTROL).pl(12.0).pr(8.0).gap(8.0).center_y().radius(999.0).apply(theme::capsule)
                .focus_ring(2.0, 2.0, strom().alpha(0.7))
                .on_press_tx(|state: &mut State, tx| {
                    state.model.filter.person = None;
                    state.model.clamp_selection();
                    state.close_side(tx);
                })
                .child(label(messages::desks_only_tasks_of(name), META_STRONG, text_1()).truncate().max_w(180.0))
                .child(icon(&icons::CLOSE, 11.0, text_2())),
        );
    }
    // Room for one more line of words: a new task starts where the list starts.
    let room = !day && look.width >= 780.0 && state.model.filter.person.is_none();
    line = line.child(if room { new_task_line() } else { el().grow(1.0).min_w(0.0) });
    if !day {
        return line.child(tools(state, look.width));
    }
    // As on the web: one link swaps the day's tasks for the routines and back.
    let routines = if state.heute_routines_shown() {
        bar::text_link("heute-routinen", messages::desktop_lists_back_to_today(), |s, _| s.hide_heute_routines())
    } else {
        bar::text_link("heute-routinen", messages::desktop_lists_routines(), |s, tx| s.show_heute_routines(tx))
    };
    let line = line.child(routines).child(super::capture::button());
    let data = state.model.data.as_ref();
    let (done, open) = (data.map_or(0, |d| d.done.len()), state.model.tasks().len());
    let progress = row().key("day-progress").gap(4.0)
        .child(label(done.to_string(), META_STRONG, text_1()))
        .child(label(messages::desktop_lists_completed_total(done + open), META, text_2()));
    let mut facts = vec![bar::fact(long_date(today_date()))];
    facts.extend((done + open > 0).then_some(progress));
    facts.extend(super::pulse::fact(state));
    facts.extend(super::time::today_time(state));
    col().w_full().child(line).child(col().w_full().px(16.0).pb(6.0).child(bar::meta(facts)))
}

/// "Neue Aufgabe, zum Beispiel: …": one click (or C) and the composer is open.
fn new_task_line() -> El {
    row().key("list-new-task").role("button").label(messages::shell_new_task()).focusable(true).press_on_return()
        .grow(1.0).min_w(0.0).h(bar::CONTROL).px(8.0).gap(9.0).center_y().radius(10.0)
        .hover_fill(fill_1()).focus_ring(2.0, 0.0, strom().alpha(0.7))
        .on_press_tx(|state: &mut State, tx| {
            state.play_user_sound(crate::preferences::Sound::Press);
            state.open_composer(tx);
        })
        .child(icon(&icons::PLUS, 14.0, text_2()))
        .child(label(messages::desks_new_task(), BODY, text_2()).truncate().min_w(0.0))
}

/// Rows fade softly where more of the list hides, above under the header and at the window's edge.
pub(super) fn edges() -> rune::ScrollFade {
    rune::ScrollFade::strength(16.0)
}

/// What a line of the start screen's list is.
enum Line {
    Group { group: u16, count: usize, first: bool },
    Task { num: u32, key: String, index: usize },
}

fn list(state: &State, tasks: &[&Task], look: Look) -> El {
    let shown = state.model.list();
    let day = shown == Screen::Today;
    let mut list = col()
        .key(format!("{}-list", shown.key()))
        .role("list")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .px(8.0)
        .pb(24.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .scroll_fade(edges())
        .children(day.then(|| super::pulse::open(state)).flatten());
    let groups = state.model.groups();
    if groups.is_empty() {
        let caption = match shown {
            Screen::Today => messages::web_routes_today_empty(),
            Screen::Pinnwand => messages::desktop_lists_empty_pinboard(),
            Screen::Alle if state.model.filter.active() => messages::desktop_lists_filtered_empty(),
            _ => messages::desktop_lists_all_done(),
        };
        list = list.child(empty(caption, "list-empty"));
        if shown == Screen::Backlog {
            list = list.child(super::list_tools::trash(state));
        }
        return list.children(day.then(|| to_backlog(state)));
    }
    if shown == Screen::Alle {
        let grouped = state.model.grouped();
        let mut lines = Vec::new();
        let mut index = 0;
        for (at, (group, count)) in groups.into_iter().enumerate() {
            if grouped {
                lines.push(Line::Group { group, count, first: at == 0 });
            }
            if !state.model.folded(group) {
                for task in &tasks[index..index + count] {
                    lines.push(Line::Task { num: task.num, key: task.row_key(), index });
                    index += 1;
                }
            }
        }
        let selected = lines.iter().find_map(|line| match line {
            Line::Task { key, index, .. } if *index == state.model.selected => Some(key.clone()),
            _ => None,
        });
        let lines = std::rc::Rc::new(lines);
        let keys = lines.clone();
        let needed = std::rc::Rc::new((state.model.needed(), state.desk_cards()));
        return list.child(col().key("all-task-rows").w_full()
            .growth(rune::GrowthSpec::default())
            .virtual_selected_row(selected.as_deref())
            .virtual_rows(lines.len(), theme::roomy(ROW),
                move |_: &State, index| match &keys[index] {
                    Line::Group { group, .. } => format!("group-{group}").into(),
                    Line::Task { key, .. } => key.clone().into(),
                },
                move |state: &State, at| match &lines[at] {
                    Line::Group { group, count, first } => group_head(state, *group, *count, *first),
                    Line::Task { num, index, .. } => {
                        let data = state.model.data.as_ref().unwrap();
                        let holds = needed.0.contains(num).then(|| state.model.holds_up(*num, &needed.1)).unwrap_or(0);
                        data.tasks.iter().chain(&state.model.all_done).chain(&data.done)
                            .find(|task| task.num == *num)
                            .map_or_else(el, |task| line_of(state, task, *index, look, needed.0.contains(num), holds))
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
            list = list.child(section(state.model.group_title(next), Some(count)).pt(theme::roomy(14.0)).h(theme::roomy(38.0)).px(8.0));
        }
        list = list.child(task_row(state, task, index, look));
        if shown == Screen::Pinnwand {
            list = list.children(super::memo::player(state, task, "pinnwand").map(|player| row().pl(40.0).pb(8.0).child(player)));
        }
    }
    if shown == Screen::Backlog {
        list = list.child(super::list_tools::trash(state));
    }
    list.children(day.then(|| to_backlog(state)))
}

/// A row on one line; a narrow pane needs a second.
const ROW: f32 = 42.0;
const ONE_LINE: f32 = 620.0;

/// "Braucht dich 4", and for what folds, a press that opens it.
fn group_head(state: &State, group: u16, count: usize, first: bool) -> El {
    use crate::state::group as g;
    let title = state.model.group_title(group);
    let ink = if group == g::NEED { glut_ink() } else { text_2() };
    let words = row().gap(7.0).center_y()
        .child(label(title, rune::TextStyle::new(14.0, 600.0).lh(19.0), ink))
        .child(label(count.to_string(), rune::TextStyle::new(14.0, 600.0).lh(19.0), ink));
    let line = row().w_full().h(theme::roomy(30.0)).px(6.0).center_y().radius(9.0).child(words);
    let line = if g::folds(group) {
        let open = !state.model.folded(group);
        line.key(format!("fold-{group}")).role("button").label(title).expanded(open).focusable(true).press_on_return()
            .hover_fill(fill_1()).focus_ring(2.0, 0.0, strom().alpha(0.7))
            .on_press_tx(move |state: &mut State, _| state.model.toggle_group(group))
            .gap(6.0)
            .child(icon(&icons::CHEVRON, 11.0, text_3()).rotate(if open { std::f32::consts::FRAC_PI_2 } else { 0.0 }))
    } else {
        line
    };
    col().w_full().px(8.0).pt(if first { 0.0 } else { theme::roomy(10.0) }).child(line)
}

/// The foot of today's list, as on the web: what was put off is one link away.
pub(super) fn to_backlog(state: &State) -> El {
    let link = bar::text_link("today-backlog", messages::nav_later_open_backlog(), |s, tx| s.show(Screen::Backlog, tx));
    col().key("today-foot").w_full().px(16.0).pt(16.0).gap(8.0)
        .child(el().w_full().h(1.0).fill(line()))
        .child(row().w_full().justify_end()
            // A held task lands here too: put off for later.
            .child(task_drag::nav_target(link, state, Screen::Backlog)))
}

/// What a row says besides its title, shortest first to go when the room is short.
fn facts(state: &State, task: &Task, board: bool) -> Vec<El> {
    let data = state.model.data.as_ref();
    let list = state.model.list();
    let mut facts = Vec::new();
    if task.voice_file_id.is_some() {
        facts.push(icon(&icons::MIC, 13.0, text_3()).label(messages::desktop_lists_voice_note()));
    }
    facts.extend(super::time::task_row_meta(state, task, board));
    if let Some(run) = state.active_runs.as_ref().and_then(|runs| runs.as_ref().ok())
        .and_then(|runs| runs.iter().find(|run| run.task == task.num && run.active)) {
        let agent = label(messages::desktop_lists_working_on_it(&run.handle), META, agent_ink());
        facts.push(if board { agent.w_full().wrap_anywhere() } else { agent.truncate().min_w(0.0).shrink_by(3.0) });
    }
    if let Some(decision) = &task.decision {
        facts.push(label(&decision.label(), META, bernstein()).min_w(0.0).truncate().shrink_by(2.0));
    }
    let reason = task.blocker_text();
    let preview = || matches!(list, Screen::Backlog | Screen::Pinnwand)
        .then(|| task.preview.as_deref().filter(|p| !p.trim().is_empty()))
        .flatten();
    if let Some(note) = reason.as_deref().or_else(preview).filter(|_| !board) {
        facts.push(label(note.lines().next().unwrap_or_default(), META, text_2()).truncate().min_w(0.0).shrink_by(8.0));
    }
    // On its own page and under its name the project says nothing new; a subproject has its heading there.
    if let Some(project) = data.filter(|_| list != Screen::Project && !state.model.by_project()).and_then(|d| d.project(task)) {
        let name = label(&project.name, META, text_2());
        facts.push(if board { name.wrap_anywhere() } else { name.truncate().max_w(150.0).min_w(0.0).shrink_by(4.0) });
        if task.side.as_deref() == Some("sales") {
            facts.push(label(messages::labels_side_sales(), META, text_2()));
        }
    }
    facts
}

pub fn task_row(state: &State, task: &Task, index: usize, look: Look) -> El {
    if theme::is_classic() {
        return classic::lists::task_row(state, task, index, look);
    }
    line_of(state, task, index, look, false, 0)
}

/// One task: its ring, its title, what matters about it and whose it is. `needs` marks a row
/// under "Braucht dich", `holds` how many stand still until it moves.
fn line_of(state: &State, task: &Task, index: usize, look: Look, needs: bool, holds: usize) -> El {
    let list = state.model.list();
    let selected = state.lists.selection.marked(task.num, state.model.selected == index);
    let done = task.status == Status::Done;
    let finishing = state.finishing(&task.id) || done;
    let draft = task.status == Status::Draft;
    let urgent = task.priority == Priority::High && !finishing;
    let one_line = look.width >= ONE_LINE;
    let mut item = row()
        .key(task.row_key())
        .role("listitem")
        .label(&task.title)
        .focusable(true)
        .press_on_return()
        .focus_ring(2.0, -1.0, strom().alpha(0.7))
        .a11y_selected(selected)
        .w_full()
        .min_h(theme::roomy(if one_line { ROW } else { 50.0 }))
        .py(theme::roomy(3.0))
        .pl(10.0)
        .pr(12.0)
        .gap(10.0)
        .center_y()
        .radius(12.0)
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
    // One light at the edge for what burns.
    if urgent {
        item = item.child(el().pin(Some(0.0), Some(0.0), None, Some(0.0)).center_y()
            .child(el().size(3.0, 20.0).radius(2.0).fill(glut())));
    }
    if finishing && !done && !look.reduced {
        item = item.transition(Transition::asymmetric(
            Transition::identity(),
            Transition::opacity().combined(Transition::scale(0.98)),
        ));
    }
    let check_task = task.clone();
    let mark = if needs && !finishing {
        el().size(19.0, 19.0).radius(9.5).border(1.8, glut())
    } else {
        ring(task, 19.0, finishing)
    };
    let mut check = el()
        .key(format!("check-{}", task.id))
        .size(26.0, 26.0)
        .center()
        .radius(999.0)
        .child(mark.motion(rune::Spring::new(0.32, 0.35)).scale(if finishing && !done { 1.12 } else { 1.0 }));
    if !draft && !done && list != Screen::Pinnwand {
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
    let mut title = rune::text(&task.title).font(STRONG.lh(20.0)).color(title_color);
    title = if one_line { title.truncate() } else { title.wrap().max_lines(2) };
    if finishing {
        title = title.strike(0, task.title.len(), Some(text_2()));
    }
    let mut heading = row().gap(6.0).center_y().min_w(0.0).child(title.min_w(0.0).shrink());
    if task.by_agent() {
        heading = heading.child(icon(&icons::BOT, 12.0, text_3()).label(messages::labels_weight_easy_hint()));
    }
    let mut about = facts(state, task, false);
    if holds > 0 {
        about.push(label(messages::desks_holds_up(holds as i64), META_STRONG, glut_ink()));
    }
    if one_line {
        // The title gives way last: the facts share what it leaves, up to half the row.
        item = item.child(heading.shrink_by(0.4)).child(el().grow(1.0).min_w(8.0))
            .child(row().gap(12.0).center_y().min_w(0.0).shrink().max_w(look.width * 0.5).children(about));
    } else {
        item = item.child(col().grow(1.0).w(0.0).min_w(0.0).gap(1.0).child(heading.w_full())
            .children((!about.is_empty()).then(|| row().w_full().gap(8.0).center_y().min_w(0.0).children(about))));
    }
    // How heavy it is and what can be done with it show on hover and keyboard focus, before the
    // facts at the end, so those keep one edge.
    let mut tools = row().gap(4.0).center_y()
        // A product's columns are narrow: there the title needs the room more than the hours do.
        .children(super::time::tracked(state, task).filter(|_| list != Screen::Project))
        .child(weight_bars(task.weight.as_deref(), text_2()).mr(4.0));
    if !finishing {
        tools = tools.children(super::time::task_row_timer_button(state, task));
    }
    if list == Screen::Backlog {
        tools = tools.child(super::list_tools::backlog_actions(task));
    }
    let mut right = row().gap(10.0).center_y();
    // They lie over the row's facts, so nothing keeps room for what is not there.
    right = if super::time::times(state, task) {
        right.child(tools)
    } else {
        right.child(el().w(0.0).h(28.0).child(
            row().pin(None, Some(0.0), Some(0.0), Some(0.0)).center_y().px(6.0).radius(9.0).fill(popover()).child(tools).group_opacity(0.0, 1.0),
        ))
    };
    // Under a status heading the row need not say it again.
    let said = state.model.by_status() && !needs;
    if draft && !said {
        right = right.child(capsule(messages::labels_status_draft(), text_2()));
    }
    if task.status == Status::Review && !said {
        right = right.child(capsule(messages::desktop_lists_approval(), text_1()));
    }
    if list == Screen::Backlog {
        if let Some(expiry) = task.expires_at {
            let days = expiry_days(expiry, chrono::Local::now());
            right = right.child(label(expiry_label(days), META, if days <= 1 { glut_ink() } else { text_2() }));
        }
    }
    if let Some((due, near)) = task.due_on.as_deref().and_then(due_label).filter(|_| !done) {
        let late = task.due_on.as_deref().and_then(|day| day.get(..10)) < Some(crate::api::today().as_str());
        right = right.child(match (late, near) {
            (true, _) => label(due, META_STRONG, glut_ink()),
            (_, true) => label(due, META_STRONG, text_1()),
            _ => label(due, META, text_2()),
        });
    }
    if matches!(list, Screen::Project | Screen::Alle) {
        let data = state.model.data.as_ref();
        right = right.child(avatar(
            data.and_then(|d| d.actor(task.assignee_id.as_deref(), task.assignee.as_deref())),
            24.0,
        ));
    }
    if list == Screen::Pinnwand {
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
pub(super) fn tools(state: &State, width: f32) -> El {
    let wide = width >= 640.0;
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
    let line = if theme::is_classic() { bar::toolbar("alle-tools").px(16.0) } else { row().key("alle-tools").gap(2.0).center_y() };
    let mut line = line.child(bar::quiet(bar::menu("alle-view", open, false, None, move |_| {
        views.iter().map(|(key, id, caption, on)| {
            let key = *key;
            Item::new(*caption, move |s, tx| s.alle_view(key, tx)).shortcut(id).checked(*on)
        }).collect()
    }), false));
    if model.graph {
        return line;
    }
    let me = data.map(|d| d.me.handle.clone());
    let mine = me.is_some() && f.person == me;
    // The chip beside the switch already says whose tasks these are; a narrow list has "Meine" in
    // the filter.
    let named = f.person.is_some() && !mine;
    line = if width < 480.0 || (named && !wide) { line } else { line.child(
        bar::quiet(bar::control("alle-mine", messages::web_views_mine(), mine), mine)
            .checked(mine)
            .on_press_tx(move |s: &mut State, _| {
                s.model.filter.person = me.clone().filter(|_| !mine);
                s.model.clamp_selection();
            })
            .child(label(messages::web_views_mine(), META_STRONG, if mine { text_1() } else { text_2() })),
    ) };
    if !model.table && !(named && !wide) {
        // A list by importance stands under its states; only the board has no headings to offer.
        let named = |model: &crate::state::Model, order| match order {
            Order::Importance if !model.board && !model.classic => messages::desks_by_state(),
            order => order.label(),
        };
        let order = if model.board && model.order == Order::Project { Order::Importance } else { model.order };
        let caption = match order {
            Order::Importance | Order::Due | Order::Changed if wide && (model.classic || order != Order::Importance) => messages::web_views_sort_by(order.label()),
            order => named(model, order).to_string(),
        };
        line = line.child(bar::quiet(bar::menu("alle-order", &caption, false, None, move |state| {
            Order::ALL.into_iter().filter(|order| !state.model.board || *order != Order::Project).map(|order| {
                Item::new(named(&state.model, order), move |s, _| {
                    let selected = s.model.selected_task().map(|task| task.id);
                    s.model.order = order;
                    s.model.selected = selected.and_then(|id| s.model.tasks().iter().position(|t| t.id == id)).unwrap_or(0);
                }).checked(state.model.order == order)
            }).collect()
        }), false));
    }
    let set = filters(state).into_iter().filter(|(pick, _, value)| value.is_some() && !matches!(pick, Pick::FilterPerson)).count();
    let caption = if set > 0 { format!("{} · {set}", messages::web_views_filter()) } else { messages::web_views_filter().into() };
    line.child(bar::quiet(bar::menu("alle-filter", &caption, set > 0, None, |state| {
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
    }), set > 0))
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

pub(super) fn board(state: &State, tasks: &[&Task]) -> El {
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
            .gap(theme::roomy(8.0))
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
                    .padding(theme::roomy(12.0))
                    .gap(theme::roomy(8.0))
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
                    .child(if theme::is_classic() {
                        col().w(0.0).grow(1.0).children(classic::lists::meta_line(state, task, true))
                    } else {
                        row().w(0.0).grow(1.0).gap(8.0).center_y().flex_wrap().children(facts(state, task, true))
                    })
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
