//! Classic, the design up to 0.9: a rail with every place and the projects, each page under a
//! large title, the Inbox and the team as pages of their own. It draws the same state with the
//! same words, keys and rules as the frame since 0.10; only what looks different is here.

pub(super) mod inbox;
pub(super) mod lists;
pub(crate) mod team;

use super::*;
use rune::{ScrollSpec, TextStyle};

pub const RAIL: f32 = 240.0;
pub const SLIM: f32 = 64.0;
/// The height of the band the window controls sit in.
const TITLEBAR: f32 = 52.0;
/// The rail's project tree: a group heading (pt 12 + line 16 + pb 4 + gap) and one project row.
const RAIL_HEADING: f32 = 33.0;
const RAIL_PROJECT: f32 = 31.0;
const RAIL_DIVIDER: f32 = 9.0;
/// The rail's daily places, above the project tree.
const RAIL_PRIMARY: [Screen; 6] = [Screen::Today, Screen::Inbox, Screen::Alle, Screen::Wiki, Screen::Pinnwand, Screen::Zeit];
/// Folded under "Mehr" at the rail's foot, as on the web. Agents is a jump into Team.
const RAIL_TOOLS: [Screen; 4] = [Screen::Ideen, Screen::Asse, Screen::Keys, Screen::Agents];
/// The narrow rail keeps the five daily places, as on the web; "Mehr" unfolds the others.
const DAILY: [Screen; 5] = [Screen::Today, Screen::Inbox, Screen::Alle, Screen::Wiki, Screen::Projects];
const REST: [Screen; 7] = [Screen::Pinnwand, Screen::Zeit, Screen::Team, Screen::Ideen, Screen::Asse, Screen::Keys, Screen::Agents];

/// The window's backdrop: system material where the OS draws one, otherwise painted light.
pub fn window(state: &State, look: Look, root: El) -> El {
    let art = state.art.as_ref();
    let root = if crate::material() == crate::Material::Glass && look.vibrancy {
        root.fill(ink()).system_material(rune::SystemMaterial::Glass)
    } else if look.vibrancy && crate::material() == crate::Material::Blur {
        // Compositor blur has no tint of its own (Mica and Liquid Glass do): a deeper smoke
        // keeps every text tone at 4.5:1 even over a white window behind, or, by day, a black one.
        root.fill(theme::pick(hex("#05060d").alpha(0.56), Color::WHITE.alpha(0.74)))
    } else if look.vibrancy {
        root.fill(theme::pick(hex("#05060d").alpha(0.5), Color::WHITE.alpha(0.7)))
    } else {
        root.fill(ink())
    };
    root.children(theme::classic::backdrop(art, !look.vibrancy))
}

/// How much waits here: in a row, or smaller on the corner of an icon.
fn count_badge(count: usize, height: f32, size: f32) -> El {
    el().min_w(height)
        .h(height)
        .px(height * 0.3)
        .center()
        .radius(999.0)
        // Solid Strom in the plain looks: white on deep blue (light), dark ink on light blue
        // (dark), each ≥ 6.9:1. Flat chrome on the glass.
        .fill(if theme::smoked() { silber() } else { strom() })
        .child(label(count.to_string(), TextStyle::new(size, 650.0).mono(), on_chrome()))
}

fn nav_item(state: &State, screen: Screen, active: bool, badge: Option<usize>) -> El {
    // The rail names the place for what is there, as on the web: "Aufgaben", not "Alle".
    let caption = if screen == Screen::Alle { messages::nav_tasks() } else { screen.label() };
    let mut item = row()
        .key(format!("nav-{}", screen.key()))
        .role("button")
        .label(caption)
        .a11y_selected(active)
        .focusable(true)
        .press_on_return()
        .w_full()
        .h(32.0)
        .px(10.0)
        .gap(10.0)
        .center_y()
        .radius(12.0)
        .hover_fill(fill_1())
        .press_scale(0.98)
        .motion(rune::tok::motion::SNAPPY)
        .focus_ring(2.0, 1.0, strom().alpha(0.7))
        .on_press_tx(move |state: &mut State, tx| state.show(screen, tx))
        .child(icon(label_for(screen), 16.0, if active { text_1() } else { text_2() }))
        .child(label(caption, if active { STRONG } else { BODY }, text_1()).grow(1.0));
    if active {
        item = lit(item.fill(contrast().alpha(0.06)));
    }
    if let Some(count) = badge.filter(|n| *n > 0) {
        item = item.child(count_badge(count, 20.0, 11.5));
    }
    if let Some(id) = crate::keys::nav_id(screen) {
        item = item.help(crate::keys::hint(id));
    }
    task_drag::nav_target(item, state, screen)
}

pub fn rail(state: &State, look: Look, insets: rune::ChromeInsets, win_h: f32) -> El {
    if rail_slim(state) {
        return slim_rail(state, look, insets);
    }
    let art = state.art.as_ref();
    let band = insets.height.max(0.0);
    let lead = (insets.leading + 10.0).max(18.0);
    let top = if band > 0.0 {
        row()
            .w_full()
            .h(band.max(TITLEBAR))
            .pl(lead)
            .pr(12.0)
            .center_y()
            .window_drag()
            .child(theme::wordmark(art, if insets.leading > 0.0 { 104.0 } else { 124.0 }))
    } else {
        row()
            .w_full()
            .h(64.0)
            .px(18.0)
            .center_y()
            .child(theme::wordmark(art, 124.0))
    };
    let top = top.child(el().grow(1.0)).child(round(
        "rail-toggle", messages::rail_collapse(), &icons::SIDEBAR, State::toggle_slim,
    ));
    let search = row()
        .key("search")
        .role("button")
        .label(messages::shell_search())
        .focusable(true)
        .press_on_return()
        .w_full()
        .h(34.0)
        .px(10.0)
        .gap(9.0)
        .center_y()
        .radius(12.0)
        // A well in the glass; on the plain grounds a shadow fill would read as a grey hole.
        .fill(if theme::smoked() { shade(0.28) } else { fill_1() })
        .border(1.0, line())
        .hover_border(line_strong())
        .press_scale(0.98)
        .motion(rune::tok::motion::SNAPPY)
        .focus_ring(2.0, 1.0, strom().alpha(0.7))
        .on_press_tx(State::open_palette)
        .child(icon(&icons::SEARCH, 15.0, text_3()))
        .child(label(messages::shell_search(), BODY, text_3()).grow(1.0))
        .child(shortcut_keys());
    let data = state.model.data.as_ref();
    let screen = state.model.screen;
    // "Neue Aufgabe" stands at the rail's foot on every screen, as on the web: the one way in.
    let new_task = row()
        .key("rail-new-task")
        .role("button")
        .label(messages::shell_new_task())
        .focusable(true)
        .press_on_return()
        .w_full()
        .h(40.0)
        .pl(6.0)
        .pr(11.0)
        .gap(10.0)
        .center_y()
        .radius(999.0)
        .fill(fill_1())
        .border(1.0, line())
        .hover_fill(fill_2())
        .press_scale(0.98)
        .motion(rune::tok::motion::SNAPPY)
        .focus_ring(2.0, 1.0, strom().alpha(0.7))
        .on_press_tx(|state: &mut State, tx: &mut Tx| {
            state.play_user_sound(crate::preferences::Sound::Press);
            state.open_composer(tx);
        })
        .child(theme::orb(art, 28.0).child(icon(&icons::PLUS, 14.0, on_chrome())))
        .child(label(messages::shell_new_task(), BODY, text_1()).grow(1.0))
        .child(keycap("C"));
    // The places opened every day. Projekte comes last so its tree hangs under it.
    let primary: Vec<Screen> = RAIL_PRIMARY.into_iter().filter(|item| state.screen_visible(*item)).collect();
    let mut nav = col().w_full().gap(2.0);
    for item in primary.iter().copied() {
        let badge = (item == Screen::Inbox).then(|| state.model.waiting());
        nav = nav.child(nav_item(state, item, screen.rail_place() == item, badge));
    }
    // The plus shows on the way to it; the project page offers the same button in full.
    nav = nav.child(row().w_full().center_y().hover_group()
        .child(nav_item(state, Screen::Projects, screen == Screen::Projects, None).grow(1.0).min_w(0.0))
        .children(data.map(|_| round("rail-new-project", messages::shell_new_project(), &icons::PLUS, new_project)
            .pin(None, Some(0.0), Some(0.0), None).group_opacity(0.0, 1.0))));
    // The quiet footer: Team, then the tools folded under "Mehr". Their `g` keys and palette
    // entries reach them while folded.
    let tools: Vec<Screen> = RAIL_TOOLS.into_iter().filter(|item| state.screen_visible(*item)).collect();
    let tools_open = state.shell.tools_open && !tools.is_empty();
    let stack = |n: usize, h: f32, gap: f32| if n == 0 { 0.0 } else { n as f32 * h + (n - 1) as f32 * gap };
    let footer_h = RAIL_DIVIDER
        + stack(1 + usize::from(!tools.is_empty()), 32.0, 2.0)
        + if tools_open { 2.0 + stack(tools.len(), 28.0, 0.0) } else { 0.0 }
        + 12.0
        + if state.time_on() { 46.0 } else { 0.0 }
        + 46.0
        + if data.is_some() { 52.0 } else { 0.0 };
    let fixed = (if band > 0.0 { band.max(TITLEBAR) } else { 64.0 })
        + 44.0
        + stack(primary.len() + 1, 32.0, 2.0)
        + footer_h;
    // The tree gets what is left and holds only whole rows: a group heading never stands
    // alone, and nothing is cut off by the window's edge. Before the first layout the window
    // has no size yet: show the whole tree.
    let mut room = if win_h > 0.0 { (win_h - fixed - 14.0).max(0.0) } else { f32::INFINITY };
    let mut projects = col().w_full().gap(1.0);
    if let Some(data) = data {
        'tiers: for (tier, title) in [("firma", messages::labels_tier_company()), ("produkt", messages::labels_tier_products()), ("beratung", messages::labels_tier_consulting())] {
            let roots: Vec<_> = data
                .projects
                .iter()
                .filter(|p| projects::is_root(data, p) && p.tier.as_deref().unwrap_or("produkt") == tier)
                .collect();
            if roots.is_empty() {
                continue;
            }
            let rows: Vec<(&crate::api::Project, bool)> = roots
                .into_iter()
                .flat_map(|project| {
                    std::iter::once((project, false)).chain(
                        data.projects
                            .iter()
                            .filter(move |p| p.parent_id.as_deref() == Some(project.id.as_str()))
                            .map(|child| (child, true)),
                    )
                })
                .collect();
            if room < RAIL_HEADING + RAIL_PROJECT {
                break 'tiers;
            }
            room -= RAIL_HEADING;
            // Group headings read as labels, not hints: the secondary ink keeps them above
            // 4.6:1 on every look.
            projects = projects.child(
                label(title, EYEBROW, text_2())
                    .pl(10.0)
                    .pt(12.0)
                    .pb(4.0),
            );
            for (project, child) in rows {
                if room < RAIL_PROJECT {
                    break 'tiers;
                }
                room -= RAIL_PROJECT;
                projects = projects.child(project_item(state, project, child));
            }
        }
    }
    let tree = col()
        .key("rail-projects")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .shrink()
        .px(12.0)
        .pb(6.0)
        .scroll(rune::ScrollSpec { stick_bottom: false })
        .scroll_edge_fade(24.0)
        .child(projects);
    let team_lit = screen.rail_place() == Screen::Team;
    let mut footer = col()
        .key("rail-footer")
        .w_full()
        .px(12.0)
        .gap(2.0)
        // One hairline sets the workspace apart from the places above.
        .child(col().key("rail-divider").w_full().px(10.0).pt(4.0).pb(4.0).child(el().w_full().h(1.0).fill(line())))
        .child(nav_item(state, Screen::Team, team_lit, None));
    if !tools.is_empty() {
        // Agents lights Team, its tab's place; only Ideen, Asse and Schlüssel light "Mehr".
        let lit_tool = tools.contains(&screen) && !team_lit && !tools_open;
        let mut toggle = row()
            .key("rail-tools")
            .role("button")
            .label(messages::shell_more())
            .expanded(tools_open)
            .focusable(true)
            .press_on_return()
            .w_full()
            .h(32.0)
            .px(10.0)
            .gap(10.0)
            .center_y()
            .radius(12.0)
            .hover_fill(fill_1())
            .press_scale(0.98)
            .motion(rune::tok::motion::SNAPPY)
            .focus_ring(2.0, 1.0, strom().alpha(0.7))
            .on_press_tx(|state: &mut State, _| state.shell.tools_open = !state.shell.tools_open)
            .child(icon(&icons::MORE, 16.0, text_2()))
            .child(label(messages::shell_more(), BODY, if lit_tool { text_1() } else { text_2() }).grow(1.0))
            .child(icon(&icons::CHEVRON, 12.0, text_2()).rotate(if tools_open { std::f32::consts::FRAC_PI_2 } else { 0.0 }));
        if lit_tool {
            toggle = toggle.fill(contrast().alpha(0.04));
        }
        footer = footer.child(toggle);
        if tools_open {
            // Tighter than the places above: a folded drawer, not a second nav.
            let mut list = col().key("rail-tools-list").w_full().pl(12.0);
            for item in tools {
                list = list.child(nav_item(state, item, screen == item, None).h(28.0));
            }
            footer = footer.child(list);
        }
    }
    let mut rail = theme::classic::clear(
        col().key("rail").w(RAIL).min_w(RAIL).h_full(),
        look.vibrancy,
    )
    .child(top.key("rail-top"))
    .child(col().key("rail-search").w_full().px(12.0).pb(10.0).child(search));
    let nav = col().key("rail-nav").w_full().px(12.0).child(nav);
    // Too short even without the tree: the places scroll, the timer, the orb and the account stay.
    rail = if win_h > 0.0 && win_h < fixed {
        rail.child(col().key("rail-short").w_full().grow(1.0).min_h(0.0).shrink()
            .scroll(rune::ScrollSpec { stick_bottom: false }).scroll_edge_fade(16.0)
            .child(nav).child(footer.pb(6.0)))
    } else {
        rail.child(nav).child(tree).child(footer.pb(6.0))
    };
    rail = rail
    .children(state.time_on().then(|| col().key("rail-timer").w_full().px(12.0).pb(6.0).child(time::rail_timer(state))))
    .child(col().key("rail-compose").w_full().px(12.0).pb(6.0).child(new_task));
    if let Some(user) = data.map(|d| &d.me) {
        let account = row().key("settings-open").role("button").label(messages::shell_settings())
            .help(messages::shell_settings()).focusable(true).press_on_return()
            .grow(1.0).min_w(0.0).gap(8.0).center_y().radius(10.0)
            .hover_fill(fill_1()).focus_ring(2.0, 3.0, strom().alpha(0.7))
            .on_press_tx(State::open_settings)
            .child(theme::avatar(Some(user), 28.0))
            .child(label(&user.name, STRONG, text_1()).truncate().grow(1.0).min_w(0.0))
            .child(icon(&icons::SETTINGS, 15.0, text_2()));
        let mut footer = row().key("rail-account").w_full().h(52.0).px(16.0).gap(8.0)
            .center_y().child(account).child(view_button());
        if state.config.is_some() {
            footer = if state.auth_busy() {
                footer.child(label("…", META, text_3()).role("status"))
            } else {
                footer.child(round("sign-out", messages::shell_sign_out(), &icons::LOGOUT, |s: &mut State, tx| s.sign_out(tx)))
            };
        }
        rail = rail.child(footer);
        if state.config.is_some() && state.sign_in.local_sign_out_available {
            rail = rail.child(
                col()
                    .w_full()
                    .px(16.0)
                    .pb(12.0)
                    .gap(6.0)
                    .child(
                        label(
                            messages::shell_revoke_failed(),
                            META,
                            text_2(),
                        )
                        .wrap(),
                    )
                    .child(ghost("sign-out-local", messages::shell_sign_out_locally(), None, |s: &mut State, tx| {
                        s.sign_out_locally(tx)
                    })),
            );
        }
    }
    rail
}

pub fn shortcut_keys() -> El {
    row()
        .gap(3.0)
        .child(keycap(theme::mod_key()))
        .child(keycap("K"))
}

fn project_item(state: &State, project: &crate::api::Project, child: bool) -> El {
    let active = state.model.screen == Screen::Project
        && state.model.project.as_deref() == Some(project.slug.as_str());
    let slug = project.slug.clone();
    let hue = project_hue(state.model.data.as_ref(), project);
    let mut item = row()
        .key(format!("project-{}", project.slug))
        .role("button")
        .label(&project.name)
        .a11y_selected(active)
        .focusable(true)
        .press_on_return()
        .w_full()
        .h(30.0)
        .pl(if child { 34.0 } else { 14.0 })
        .pr(10.0)
        .gap(11.0)
        .center_y()
        .radius(12.0)
        .hover_fill(fill_1())
        .press_scale(0.98)
        .motion(rune::tok::motion::SNAPPY)
        .focus_ring(2.0, 1.0, strom().alpha(0.7))
        .on_press_tx(move |state: &mut State, tx| state.show_project(&slug, tx));
    if !child {
        item = item.child(bead(hue, 7.0));
    }
    item = item.child(
        label(&project.name, if child { META } else { BODY }, if child { text_2() } else { text_1() })
            .grow(1.0)
            .truncate(),
    );
    if active {
        item = lit(item.fill(contrast().alpha(0.06)));
    }
    let item = task_drag::target(item, state, task_drag::Target::project(project));
    projects::context_menu(item, project)
}

fn slim_rail(state: &State, look: Look, insets: rune::ChromeInsets) -> El {
    let mut top = col()
        .w_full()
        .gap(4.0)
        .items_center()
        .child(el().w_full().h(insets.height.max(18.0)).window_drag())
        .child(round(
            "rail-toggle",
            messages::rail_expand(),
            &icons::SIDEBAR,
            State::toggle_slim,
        ))
        .child(round(
            "search",
            messages::shell_search(),
            &icons::SEARCH,
            State::open_palette,
        ));
    let place = |screen: Screen| {
        let caption = if screen == Screen::Inbox {
            let count = state.model.waiting();
            if count > 0 {
                messages::rail_inbox_waiting(count)
            } else {
                messages::nav_inbox().into()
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
        let waiting = if screen == Screen::Inbox { state.model.waiting() } else { 0 };
        let button = button.children((waiting > 0).then(|| count_badge(waiting, 16.0, 10.0).pin(None, Some(-2.0), Some(-4.0), None)));
        task_drag::nav_target(button, state, screen)
    };
    let shown = |screens: &[Screen]| screens.iter().copied().filter(|screen| state.screen_visible(*screen)).collect::<Vec<_>>();
    top = top.children(shown(&DAILY).into_iter().map(place));
    let rest = shown(&REST);
    let open = state.shell.tools_open;
    let more = round("rail-tools", messages::shell_more(), &icons::MORE, |state, _| {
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
            projects = projects.child(round("rail-new-project", messages::shell_new_project(), &icons::PLUS, new_project));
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
    theme::classic::clear(
        col()
            .key("rail")
            .w(SLIM)
            .min_w(SLIM)
            .h_full()
            .items_center()
            .gap(6.0)
            .pb(8.0),
        look.vibrancy,
    )
    .child(top.child(more))
    .child(projects)
    .children(time::slim_timer(state))
    .child(
        theme::orb(state.art.as_ref(), 32.0)
            .key("rail-new-task")
            .role("button")
            .label(messages::shell_new_task())
            .help(messages::shell_new_task())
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
    .child(view_button())
    .child(round("settings-open", messages::shell_settings(), &icons::SETTINGS, State::open_settings))
    .children(
        state
            .config
            .as_ref()
            .map(|_| round("sign-out", messages::shell_sign_out(), &icons::LOGOUT, State::sign_out)),
    )
}

/// "Ansicht anpassen", beside the account.
fn view_button() -> El {
    round("view-open", messages::view_title(), &icons::VIEW, State::toggle_view_panel)
        // Whoever is typing goes on typing.
        .preserve_focus_on_press(true)
        .help(format!("{} · {}", messages::view_title(), crate::keys::hint("view")))
}

fn new_project(state: &mut State, tx: &mut Tx) {
    state.show(Screen::Projects, tx);
    state.new_project(tx);
}

/// The page's side of the window: the band to drag it by, and an update that waits.
pub fn work(state: &State, look: Look, insets: rune::ChromeInsets, work: El) -> El {
    let top = insets.height.max(18.0);
    theme::classic::smoke(work, look.vibrancy)
        .child(el().pin(Some(0.0), Some(0.0), Some(insets.trailing), None).h(top).window_drag())
        .child(el().h(top).w_full())
        .children(update::notice(state).filter(|_| state.settings.is_none())
            .map(|notice| row().w_full().justify_end().px(28.0).pb(8.0).child(notice.max_w(320.0).items_end())))
}
