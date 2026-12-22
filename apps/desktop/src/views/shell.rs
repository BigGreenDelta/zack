use crate::i18n::messages;
use super::*;
use rune::ScrollSpec;

pub fn help_scene(state: &mut State) {
    state.open_help(&mut Tx::default());
}

pub fn help(state: &State, look: Look, (width, height): (f32, f32)) -> El {
    // Read from the table, grouped and filtered as the web's `HelpOverlay`: a place whose area
    // is off takes its keys along.
    let shown = |id: &str| {
        crate::keys::nav_screen(id).is_none_or(|screen| state.screen_visible(screen))
            && (id != "time.toggle" || state.time_on())
            && (id != "idea.new" || state.ideas_on())
            && (!id.starts_with("wiki.") || state.area_on("wiki"))
    };
    let mut groups = col().w_full().gap(10.0);
    for group in crate::keys::Group::HELP {
        if group == crate::keys::Group::Wiki && !state.area_on("wiki") { continue; }
        let mut section_el = col()
            .key(format!("keys-{}", group.key()))
            .w_full()
            .gap(4.0)
            .child(section(group.title(), None).px(0.0));
        for id in crate::keys::ids().into_iter().filter(|id| shown(id)) {
            let Some(binding) = crate::keys::rows(id).next().filter(|b| b.group == group) else { continue };
            let mut caps = row().gap(4.0).center_y();
            for (index, cap) in crate::keys::caps(id).into_iter().enumerate() {
                if index > 0 { caps = caps.child(label("/", META, text_3())); }
                caps = caps.child(row().gap(3.0).children(cap.split(' ').map(|part| keycap(part))));
            }
            section_el = section_el.child(
                row()
                    .key(format!("key-{id}"))
                    .w_full()
                    .gap(12.0)
                    .center_y()
                    .child(label((binding.label)(), BODY, text_1()).grow(1.0).min_w(0.0).wrap())
                    .child(caps),
            );
        }
        groups = groups.child(section_el);
    }
    let footer = row()
        .w_full()
        .gap(4.0)
        .center_y()
        .flex_wrap()
        .child(label(messages::desktop_shortcuts_draft_help(), META, text_2()))
        .child(keycap(&crate::keys::hint("task.assign")))
        .child(label(messages::desktop_shortcuts_draft_approve(), META, text_2()))
        .child(keycap(&crate::keys::hint("task.done")))
        .child(label(messages::desktop_shortcuts_draft_discard_help(), META, text_2()));
    let sheet = theme::overlay_sheet(
        col()
            .key("keyboard-help")
            .role("dialog")
            .label(messages::desktop_shortcuts_help())
            .w((width - 24.0).clamp(0.0, 576.0))
            .max_h((height - 40.0).clamp(0.0, 650.0))
            .min_h(0.0)
            .padding(20.0)
            .gap(12.0)
            .radius(24.0),
    )
    .child(
        row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child(label(messages::desktop_shortcuts_help(), PANEL, text_1()).grow(1.0))
            .child(round(
                "help-close",
                messages::common_close(),
                &icons::CLOSE,
                |state, tx| {
                    state.shell.help = false;
                    tx.blur();
                },
            )),
    )
    .child(
        col()
            .key("shortcut-scroll")
            .w_full()
            .min_h(0.0)
            .shrink()
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(groups),
    )
    .child(footer);
    sheets::dismissible_scrim("help-overlay", |s, tx| { s.shell.help = false; tx.blur(); }).child(
        col()
            .pin(Some(12.0), Some(20.0), Some(12.0), Some(20.0))
            .center()
            .child(sheets::rise(sheet, look, 16.0)),
    )
}

/// The narrow rail keeps the five daily places, as on the web; "Mehr" unfolds the others.
const DAILY: [Screen; 5] = [Screen::Today, Screen::Inbox, Screen::Alle, Screen::Wiki, Screen::Projects];
const REST: [Screen; 7] = [Screen::Pinnwand, Screen::Zeit, Screen::Team, Screen::Ideen, Screen::Asse, Screen::Keys, Screen::Agents];

pub fn compact_rail(state: &State, look: Look, insets: rune::ChromeInsets) -> El {
    let mut top = col()
        .w_full()
        .gap(4.0)
        .items_center()
        .child(el().w_full().h(insets.height.max(18.0)).window_drag())
        .child(round(
            "rail-toggle",
            crate::i18n::messages::rail_expand(),
            &icons::SIDEBAR,
            State::toggle_rail,
        ))
        .child(round(
            "search",
            crate::i18n::messages::shell_search(),
            &icons::SEARCH,
            State::open_palette,
        ));
    let place = |screen: Screen| {
        let caption = if screen == Screen::Inbox {
            let count = state.model.waiting();
            if count > 0 {
                crate::i18n::messages::rail_inbox_waiting(count)
            } else {
                crate::i18n::messages::nav_inbox().into()
            }
        } else {
            screen.label().into()
        };
        let button = round(
            &format!("nav-{}", screen.key()),
            &caption,
            label_for(screen),
            move |state, tx| state.show(screen, tx),
        );
        let button = if state.model.screen.rail_place() == screen { lit(button) } else { button };
        task_drag::nav_target(button, state, screen)
    };
    let shown = |screens: &[Screen]| screens.iter().copied().filter(|screen| state.screen_visible(*screen)).collect::<Vec<_>>();
    top = top.children(shown(&DAILY).into_iter().map(place));
    let rest = shown(&REST);
    let open = state.shell.tools_open;
    let more = round("rail-tools", crate::i18n::messages::shell_more(), &icons::MORE, |state, _| {
        state.shell.tools_open = !state.shell.tools_open;
    })
    .expanded(open);
    let more = if !open && rest.contains(&state.model.screen.rail_place()) { lit(more) } else { more };
    let mut projects = col()
        .key("rail-projects")
        .grow(1.0)
        .min_h(0.0)
        .shrink()
        .w_full()
        .items_center()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .gap(2.0);
    if open {
        projects = projects.children(rest.into_iter().map(place));
    }
    if let Some(data) = &state.model.data {
        if open {
            projects = projects.child(round("rail-new-project", crate::i18n::messages::shell_new_project(), &icons::PLUS, State::new_project_from_rail));
        }
        for project in &data.projects {
            let slug = project.slug.clone();
            // Each by its own light: a column of folders says nothing.
            let button = el()
                .key(format!("project-{slug}"))
                .role("button")
                .label(&project.name)
                .help(&project.name)
                .focusable(true)
                .press_on_return()
                .size(32.0, 28.0)
                .center()
                .radius(999.0)
                .hover_fill(fill_2())
                .focus_ring(2.0, 1.0, strom().alpha(0.7))
                .on_press_tx(move |state: &mut State, tx| state.show_project(&slug, tx))
                .child(bead(project_hue(Some(data), project), 9.0));
            let open = state.model.screen == Screen::Project && state.model.project.as_deref() == Some(project.slug.as_str());
            let button = task_drag::target(if open { lit(button) } else { button }, state, task_drag::Target::project(project));
            projects = projects.child(projects::context_menu(button, project));
        }
    }
    clear(
        col()
            .key("rail")
            .w(super::COMPACT_RAIL)
            .min_w(super::COMPACT_RAIL)
            .h_full()
            .items_center()
            .gap(6.0)
            .pb(8.0),
        look.vibrancy,
    )
    .child(top.child(more))
    .child(projects)
    .children(super::time::compact_timer(state))
    .child(
        theme::orb(state.art.as_ref(), 32.0)
            .key("rail-new-task")
            .role("button")
            .label(crate::i18n::messages::shell_new_task())
            .help(crate::i18n::messages::shell_new_task())
            .focusable(true)
            .press_on_return()
            .press_scale(0.94)
            .focus_ring(2.0, 2.0, strom().alpha(0.7))
            .on_press_tx(|state: &mut State, tx: &mut Tx| {
                state.play_user_sound(crate::preferences::Sound::Press);
                state.open_composer(tx);
            })
            .child(icon(&icons::PLUS, 16.0, on_chrome())),
    )
    .child(super::chat_button(state))
    .child(round("settings-open", crate::i18n::messages::shell_settings(), &icons::SETTINGS, State::open_settings))
    .children(
        state
            .config
            .as_ref()
            .map(|_| round("sign-out", crate::i18n::messages::shell_sign_out(), &icons::LOGOUT, State::sign_out)),
    )
}
