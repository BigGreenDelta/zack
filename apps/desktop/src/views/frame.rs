//! The window's frame: the bar with the four places and the menu with your name, and where
//! panes stand between the bar and the desks.

use super::*;
use rune::{Align, ScrollSpec, Side};

/// The bar, and the band the window's own controls sit in.
pub const BAR: f32 = 60.0;
/// What a pane keeps to the window's edge, and to the pane beside it.
pub const MARGIN: f32 = 18.0;
pub const GAP: f32 = 16.0;
pub const PANE: f32 = 24.0;
const LENS: f32 = 16.0;

/// How wide the pile is beside a list.
pub fn pile_width(window: f32) -> f32 {
    (window * 0.331).clamp(344.0, 476.0)
}

fn place(state: &State, screen: Screen) -> El {
    let open = state.model.screen.place() == Some(screen);
    let slim = state.view().frame.slim;
    // The place is named for what is there: "Aufgaben", not "Alle".
    let caption = if screen == Screen::Alle { messages::nav_tasks() } else { screen.label() };
    let mut tab = row()
        .key(format!("nav-{}", screen.key()))
        .role("tab")
        .label(caption)
        .a11y_selected(open)
        .focusable(true)
        .press_on_return()
        .h(32.0)
        .px(if slim { 11.0 } else { 14.0 })
        .center()
        .radius(LENS)
        .press_scale(0.97)
        .motion(rune::tok::motion::SNAPPY)
        .focus_ring(2.0, 1.0, strom().alpha(0.7))
        .on_press_tx(move |state: &mut State, tx| {
            // "Aufgaben" opens with what was chosen to start with.
            state.show(if screen == Screen::Alle { state.start_screen() } else { screen }, tx);
        });
    if open {
        // The lens stands a little proud of the capsule, as a loupe lying on it.
        tab = tab.child(
            el().pin(Some(0.0), Some(-1.5), Some(0.0), Some(-1.5)).inert().children(theme::metal_lens(state.art.as_ref(), LENS + 1.5)),
        );
    } else {
        tab = tab.hover_fill(fill_1());
    }
    if let Some(id) = crate::keys::nav_id(screen) {
        let hint = crate::keys::hint(id);
        tab = tab.help(if slim { format!("{caption} · {hint}") } else { hint });
    }
    let ink = if open { text_1() } else { text_2() };
    let tab = tab.child(if slim { icon(label_for(screen), 17.0, ink) } else { label(caption, theme::STRONG.lh(20.0), ink) });
    if screen == Screen::Alle { task_drag::nav_target(tab, state, Screen::Today) } else { tab }
}

pub fn bar(state: &State, look: Look, insets: rune::ChromeInsets) -> El {
    let art = state.art.as_ref();
    let mut top = row()
        .key("bar")
        .w_full()
        .h(BAR)
        .min_h(BAR)
        .pl((insets.leading + 14.0).max(22.0))
        .pr((insets.trailing + 8.0).max(MARGIN))
        .gap(18.0)
        .center_y()
        .window_drag()
        .child(theme::wordmark(art, 112.0));
    if state.model.data.is_some() {
        let places = Screen::NAV.iter().filter(|screen| state.screen_visible(**screen)).map(|screen| place(state, *screen));
        top = top.child(theme::pane(
            row().key("places").role("tablist").h(40.0),
            Glass::Pane,
            20.0,
            look.blur,
            [row().h(40.0).px(4.0).center_y().children(places)],
        ));
    }
    top = top.child(el().grow(1.0).min_w(0.0));
    let Some(data) = &state.model.data else { return top };
    let wide = look.window >= 1080.0;
    let mut right = row().gap(2.0).center_y().children(update::chip(state, look.window)).child(tool("new-task", messages::shell_new_task(), "newTask", &icons::PLUS, |state, tx| {
        state.play_user_sound(crate::preferences::Sound::Press);
        state.open_composer(tx);
    }));
    right = right.children(time::shell_timer(state, wide));
    // Without the question beside the tasks, how many wait stands here, and the way to them.
    if !state.view().frame.pile {
        let waiting = state.model.waiting();
        let caption = if waiting > 0 { messages::rail_inbox_waiting(waiting) } else { messages::nav_inbox().into() };
        let inbox = tool("nav-inbox", &caption, "nav.inbox", &icons::INBOX, |state, tx| state.show(Screen::Inbox, tx));
        let inbox = if state.model.screen == Screen::Inbox { inbox.fill(fill_2()) } else { inbox };
        right = right.child(inbox.children((waiting > 0).then(|| {
            el().pin(None, Some(1.0), Some(0.0), None).min_w(16.0).h(16.0).px(4.0).center().radius(8.0).fill(text_1()).inert()
                .child(label(waiting.to_string(), TextStyle::new(10.5, 650.0), ink()))
        })));
    }
    right = right.child(tool("search", messages::shell_search(), "palette", &icons::SEARCH, State::open_palette));
    right = right.child(tool("view-open", messages::view_title(), "view", &icons::VIEW, State::toggle_view_panel)
        // Whoever is typing goes on typing.
        .preserve_focus_on_press(true));
    top.child(right.child(me(state, data, wide, update::in_bar(state, look.window))))
}

fn tool(key: &str, caption: &str, shortcut: &str, glyph: &'static Icon, press: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    round(key, caption, glyph, press).size(36.0, 36.0).radius(12.0).help(format!("{caption} · {}", crate::keys::hint(shortcut)))
}

/// Your name, which opens everything that has no place in the bar. A dot says an update waits
/// where the bar has no room to say it.
fn me(state: &State, data: &crate::api::Snapshot, wide: bool, in_bar: bool) -> El {
    let open = state.shell.menu;
    let elsewhere = Screen::MENU.contains(&state.model.screen);
    let mut button = row()
        .key("menu-open")
        .role("button")
        .label(&data.me.name)
        .help(messages::desks_places())
        .expanded(open)
        .focusable(true)
        .press_on_return()
        .h(36.0)
        .pl(6.0)
        .pr(if wide { 12.0 } else { 6.0 })
        .ml(4.0)
        .gap(8.0)
        .center_y()
        .radius(12.0)
        .fill(if open || elsewhere { fill_2() } else { Color::TRANSPARENT })
        .hover_fill(fill_1())
        .press_scale(0.97)
        .motion(rune::tok::motion::SNAPPY)
        .focus_ring(2.0, 1.0, strom().alpha(0.7))
        .on_press_tx(State::toggle_menu)
        .child(theme::avatar(Some(&data.me), 24.0));
    if wide {
        button = button.child(label(&data.me.name, STRONG, text_1()).truncate().max_w(150.0));
    }
    if update::waits(state) && !in_bar {
        button = button.child(el().key("menu-update-dot").size(8.0, 8.0).radius(4.0).fill(glut()).pin(None, Some(4.0), Some(4.0), None));
    }
    button
}

/// The menu with your name: the places the bar does not show, the settings, the account
/// and an update that waits.
pub fn menu(state: &State, look: Look) -> Option<El> {
    if !state.shell.menu {
        return None;
    }
    let data = state.model.data.as_ref()?;
    // The team's button stands with the desks; without them its place is here.
    let team = (!state.view().frame.desks).then_some(Screen::Team);
    let places = team.into_iter().chain(Screen::MENU).filter(|screen| {
        // Meetings needs its area, and has no shortcut of its own.
        state.screen_visible(*screen) && (*screen != Screen::Meetings || data.me.role == "owner")
    });
    let mut list = col().w_full().gap(1.0);
    for screen in places {
        let hint = crate::keys::nav_id(screen).map(crate::keys::hint);
        let row = line(&format!("nav-{}", screen.key()), screen.label(), Some(label_for(screen)), hint, move |state, tx| {
            state.shell.menu = false;
            if screen == Screen::Team { state.open_room(tx) } else { state.show(screen, tx) }
        });
        list = list.child(if state.model.screen == screen { lit(row) } else { row });
    }
    let mut foot = col().w_full().gap(1.0).child(line("settings-open", messages::shell_settings(), Some(&icons::SETTINGS), Some(crate::keys::hint("settings.open")), |state, tx| {
        state.shell.menu = false;
        state.open_settings(tx);
    }));
    if state.config.is_some() {
        foot = foot.child(
            line("sign-out", messages::shell_sign_out(), Some(&icons::LOGOUT), None, |state, tx| state.sign_out(tx)).disabled(state.auth_busy()),
        );
        if state.sign_in.local_sign_out_available {
            foot = foot.child(
                col().w_full().px(10.0).py(6.0).gap(6.0)
                    .child(label(messages::shell_revoke_failed(), META, text_2()).wrap())
                    .child(ghost("sign-out-local", messages::shell_sign_out_locally(), None, |s: &mut State, tx| s.sign_out_locally(tx))),
            );
        }
    }
    let rule = || el().w_full().h(1.0).my(5.0).fill(line_color());
    let content = col()
        .w_full()
        .max_h((look.height - BAR - 24.0).max(200.0))
        .scroll(ScrollSpec { stick_bottom: false })
        .child(
            row().w_full().px(10.0).pt(6.0).pb(8.0).gap(10.0).center_y()
                .child(theme::avatar(Some(&data.me), 32.0))
                .child(col().min_w(0.0).grow(1.0)
                    .child(label(&data.me.name, STRONG, text_1()).truncate())
                    .child(label(format!("@{}", data.me.handle), META, text_2()).truncate())),
        )
        .children(update::notice(state).filter(|_| !update::in_bar(state, look.window)).map(|notice| col().w_full().px(4.0).pb(6.0).child(notice.w_full())))
        .child(list)
        .child(rule())
        .child(foot);
    Some(
        el().key("menu-layer")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .modal_trap()
            .on_escape(State::toggle_menu)
            .child(layer().key("menu-scrim").on_press_tx(State::toggle_menu))
            .child(floating_overlay(
                col().key("menu").role("menu").label(messages::desks_places()).w(286.0).padding(6.0).radius(18.0)
                    .anchored("menu-open", Side::Bottom, Align::End, 6.0),
            ).child(content)),
    )
}

fn line_color() -> Color {
    super::line()
}

fn line(key: &str, caption: &str, glyph: Option<&'static Icon>, hint: Option<String>, press: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    row()
        .key(key)
        .role("menuitem")
        .label(caption)
        .focusable(true)
        .press_on_return()
        .w_full()
        .h(34.0)
        .px(10.0)
        .gap(10.0)
        .center_y()
        .radius(11.0)
        .hover_fill(fill_1())
        .press_fill(fill_2())
        .focus_ring(2.0, -1.0, strom().alpha(0.7))
        .on_press_tx(press)
        .children(glyph.map(|glyph| icon(glyph, 16.0, text_2())))
        .child(label(caption, STRONG, text_1()).grow(1.0).truncate())
        .children(hint.map(|hint| label(hint, META, text_3())))
}

/// Everything a held task can be put on that is not on screen: today's list, the pinboard, the
/// backlog and every project. It lies over the right side of the page while something is held;
/// Classic has these places in its rail and at the foot of Heute.
pub fn shelf_for_held(state: &State, look: Look) -> Option<El> {
    if !state.task_drag.holding() || state.panel.is_some() || state.classic() {
        return None;
    }
    let data = state.model.data.as_ref()?;
    let slot = |key: String, caption: &str, lead: El| {
        row().key(key).label(caption).w_full().h(36.0).min_h(36.0).px(12.0).gap(10.0).center_y().radius(11.0)
            .border(1.0, line_color())
            .child(lead)
            .child(label(caption, STRONG, text_1()).truncate().grow(1.0).min_w(0.0))
    };
    let mut list = col().w_full().gap(4.0);
    for screen in [Screen::Today, Screen::Pinnwand, Screen::Backlog] {
        let lead = icon(label_for(screen), 15.0, text_2());
        list = list.child(task_drag::nav_target(slot(format!("drop-{}", screen.key()), screen.label(), lead), state, screen));
    }
    list = list.child(label(messages::nav_projects(), EYEBROW, text_2()).px(4.0).pt(8.0).pb(2.0));
    for project in &data.projects {
        let lead = theme::bead(project_hue(Some(data), project), 8.0);
        let name = if project.parent_id.is_some() { format!("› {}", project.name) } else { project.name.clone() };
        list = list.child(task_drag::target(slot(format!("project-{}", project.slug), &name, lead), state, task_drag::Target::project(project)));
    }
    let sheet = theme::overlay_sheet(
        col().key("held-task-targets").w(248.0).radius(20.0)
            .pin(None, Some(BAR), Some(MARGIN), None)
            .max_h((look.height - BAR - look.shelf - 4.0).max(160.0)),
    )
    .child(col().w_full().padding(10.0).scroll(ScrollSpec { stick_bottom: false }).child(list));
    Some(sheet)
}
