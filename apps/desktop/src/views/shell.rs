use super::*;
use rune::ScrollSpec;

pub fn help_scene(state: &mut State) {
    state.open_help(&mut Tx::default());
}

pub fn help(state: &State, look: Look, (width, height): (f32, f32)) -> El {
    let modifier = if cfg!(target_os = "macos") {
        "⌘"
    } else {
        "Ctrl"
    };
    let mut groups = col().w_full().gap(10.0);
    for &(heading, items) in crate::shell::SHORTCUTS {
        if heading == "Wiki" && !state.area_on("wiki") { continue; }
        if heading == "Zeit" && !state.time_on() { continue; }
        if heading == "Asse" && !state.area_on("asse") { continue; }
        let mut group = col()
            .key(format!("keys-{heading}"))
            .w_full()
            .gap(4.0)
            .child(section(heading, None));
        for &(key, meaning) in items {
            let (key, meaning) = if key == "G V · G W · G M" && !state.area_on("wiki") {
                ("G V · G M", "Verlauf, Agents")
            } else {
                (key, meaning)
            };
            group = group.child(
                row()
                    .w_full()
                    .gap(12.0)
                    .center_y()
                    .child(label(meaning, BODY, text_1()).grow(1.0).min_w(0.0).wrap())
                    .child(keycap(&key.replace("Mod", modifier))),
            );
        }
        groups = groups.child(group);
    }
    let sheet = theme::overlay_sheet(
        col()
            .key("keyboard-help")
            .role("dialog")
            .label("Tastenkürzel")
            .w((width - 24.0).clamp(0.0, 576.0))
            .max_h((height - 40.0).clamp(0.0, 650.0))
            .min_h(0.0)
            .padding(20.0)
            .gap(12.0)
            .radius(24.0)
            .modal_trap(),
    )
    .child(
        row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child(label("Tastenkürzel", PANEL, text_1()).grow(1.0))
            .child(round(
                "help-close",
                "Schließen",
                &icons::CLOSE,
                |state, tx| {
                    state.back(tx);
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
    );
    sheets::scrim("help-overlay").child(
        col()
            .pin(Some(12.0), Some(20.0), Some(12.0), Some(20.0))
            .center()
            .child(sheets::rise(sheet, look, 16.0)),
    )
}

pub fn compact_rail(state: &State, look: Look, insets: rune::ChromeInsets) -> El {
    let mut top = col()
        .w_full()
        .gap(4.0)
        .items_center()
        .child(el().w_full().h(insets.height.max(18.0)).window_drag())
        .child(round(
            "rail-toggle",
            "Seitenleiste ausklappen",
            &icons::SIDEBAR,
            State::toggle_rail,
        ))
        .child(round(
            "search",
            "Suchen",
            &icons::SEARCH,
            State::open_palette,
        ))
        .child(round(
            "rail-new-task",
            "Neue Aufgabe",
            &icons::PLUS,
            State::open_composer,
        ));
    for screen in Screen::NAV.into_iter().chain(Screen::MORE).filter(|screen| state.screen_visible(*screen)) {
        let caption = if screen == Screen::Inbox {
            let count = state.model.waiting()
                + super::time::inbox_time_weeks(state)
                + state.model.data.as_ref().map_or(0, |data| usize::from(data.area_review.is_some()));
            if count > 0 {
                format!("Inbox · {count} warten auf dich")
            } else {
                "Inbox".into()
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
        top = top.child(if state.model.screen == screen {
            lit(button)
        } else {
            button
        });
    }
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
    if let Some(data) = &state.model.data {
        projects = projects.child(round("rail-new-project", "Neues Projekt", &icons::PLUS, State::new_project_from_rail));
        for project in &data.projects {
            let slug = project.slug.clone();
            let button = round(
                &format!("project-{slug}"),
                &project.name,
                &icons::FOLDER,
                move |state, tx| {
                    state.show_project(&slug, tx);
                },
            );
            projects = projects.child(projects::context_menu(button, project));
        }
    }
    clear(
        col()
            .key("rail")
            .w(64.0)
            .min_w(64.0)
            .h_full()
            .items_center()
            .gap(6.0)
            .pb(8.0),
        look.vibrancy,
    )
    .child(top)
    .child(projects)
    .children(super::time::compact_timer(state))
    .child(round("settings-open", "Einstellungen", &icons::SETTINGS, State::open_settings))
    .children(
        state
            .config
            .as_ref()
            .map(|_| round("sign-out", "Abmelden", &icons::LOGOUT, State::sign_out)),
    )
}
