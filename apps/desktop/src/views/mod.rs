mod inbox;
mod lists;
mod overlays;

use crate::{State, metal, state::Screen};
use rune::{Color, Cx, El, TextEdit, TextStyle, Tx, col, el, row, text, text_input};

pub const BODY: TextStyle = TextStyle::new(15.0, 400.0);
pub const TITLE: TextStyle = TextStyle::new(15.0, 500.0);
pub const META: TextStyle = TextStyle::new(13.0, 400.0);
pub const MONO: TextStyle = TextStyle::new(12.0, 400.0).mono();
pub const PANEL: TextStyle = TextStyle::new(20.0, 500.0);
const SPARK: rune::Icon = rune::Icon {
    name: "agent-spark",
    view: 12.0,
    body: r#"<path d="M6 0 7.7 4.3 12 6 7.7 7.7 6 12 4.3 7.7 0 6 4.3 4.3Z"/>"#,
};
pub const PAGE: TextStyle = TextStyle::new(28.0, 500.0);

pub fn bg() -> Color {
    tone("#090b0f")
}
pub fn surface() -> Color {
    tone("#101319")
}
pub fn raised() -> Color {
    tone("#161a22")
}
pub fn ink() -> Color {
    tone("#f2f4f7")
}
pub fn muted() -> Color {
    tone("#a3a9b5")
}
pub fn quiet() -> Color {
    tone("#858d9b")
}
pub fn line() -> Color {
    Color::WHITE.alpha(0.07)
}
pub fn strong() -> Color {
    Color::WHITE.alpha(0.14)
}
pub fn danger() -> Color {
    tone("#ff6b6b")
}
pub fn gold() -> Color {
    tone("#e6bc6c")
}
pub fn tone(hex: &str) -> Color {
    rune::color::hex(hex).unwrap()
}

pub fn label(value: impl AsRef<str>, font: TextStyle, color: Color) -> El {
    text(value.as_ref()).font(font).color(color)
}

pub fn actor_label(value: &str, font: TextStyle, color: Color, agent: bool) -> El {
    row()
        .min_w(0.0)
        .center_y()
        .gap(5.0)
        .children(agent.then(|| rune::icon(&SPARK, 10.0).color(color).label("Agent")))
        .child(label(value, font, color).min_w(0.0).truncate())
}

pub fn keycap(value: &str) -> El {
    el().px(7.0)
        .h(23.0)
        .center()
        .radius(5.0)
        .fill(raised())
        .border(1.0, line())
        .child(label(value, MONO, muted()))
}

pub fn shortcut(key: &str, action: &str) -> El {
    row()
        .center_y()
        .gap(7.0)
        .child(keycap(key))
        .child(label(action, META, quiet()))
}

pub fn primary(
    animate: bool,
    name: &str,
    key: &str,
    width: f32,
    action: fn(&mut State, &mut Tx),
) -> El {
    let mut chrome = el()
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .radius(999.0)
        .fill(tone("#c4ccd7"))
        .gradient(tone("#eef2f6"), tone("#abb6c5"))
        .border_gradient(1.0, tone("#fafbfc"), tone("#85909f"));
    if animate {
        chrome = chrome.shader(metal::sheen(0.24, true));
    }
    el().key(key)
        .role("button")
        .label(name)
        .focusable(true)
        .press_on_return()
        .size(width, 34.0)
        .center()
        .radius(999.0)
        .press_offset(0.0, 1.0)
        .motion(rune::tok::motion::SNAPPY)
        .on_press_tx(action)
        .child(chrome)
        .child(label(name, TextStyle::new(13.0, 600.0), bg()))
}

pub fn input(value: &TextEdit, key: &str, caption: &str, hint: &str) -> El {
    text_input(value, BODY)
        .key(key)
        .label(caption)
        .single_line()
        .w_full()
        .h(42.0)
        .padding(10.0)
        .radius(8.0)
        .fill(raised())
        .border(1.0, strong())
        .color(ink())
        .placeholder(hint, quiet())
}

pub fn dismiss(state: &mut State, tx: &mut Tx) {
    state.back(tx);
}

fn today(state: &mut State) {
    state.model.show(Screen::Today);
}
fn inbox_scene(state: &mut State) {
    state.model.show(Screen::Inbox);
}
fn backlog(state: &mut State) {
    state.model.show(Screen::Backlog);
}
fn composer(state: &mut State) {
    state.composer = true;
}
fn detail(state: &mut State) {
    if let Some(task) = state.model.tasks().first().map(|t| (*t).clone()) {
        state.open_panel(task, &mut Tx::default());
    }
}
fn setup(state: &mut State) {
    state.mock = None;
    state.config = None;
    state.model.data = None;
}

pub const SCENES: &[(&str, fn(&mut State))] = &[
    ("today", today),
    ("inbox", inbox_scene),
    ("backlog", backlog),
    ("composer", composer),
    ("detail", detail),
    ("setup", setup),
];

pub fn root(state: &State, cx: &mut Cx<State>) -> El {
    if state.onboarding() {
        return overlays::setup(state, cx.is_reduced_motion());
    }
    let body = if state.model.data.is_none() {
        let offline = state.sync_error.is_some();
        col().grow(1.0).justify_center().items_center().child(label(
            if offline {
                "Verbindung fehlgeschlagen."
            } else {
                "Zack wird verbunden …"
            },
            BODY,
            muted(),
        ))
    } else {
        match state.model.screen {
            Screen::Inbox => inbox::view(state, cx.is_reduced_motion()),
            _ => lists::view(state),
        }
    };
    let mut top = col()
        .w_full()
        .gap(4.0)
        .child(label(state.model.screen.label(), PAGE, ink()));
    if state.model.data.is_some() && state.model.screen != Screen::Inbox {
        top = top.child(label(
            format!("{} offen", state.model.tasks().len()),
            META,
            muted(),
        ));
    }
    let feedback = state.error.as_ref().or(state.sync_error.as_ref());
    let mut main = col()
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .padding(32.0)
        .items_center();
    main = main.child(
        col()
            .w_full()
            .max_w(760.0)
            .grow(1.0)
            .min_h(0.0)
            .gap(24.0)
            .child(top)
            .child(body)
            .children(feedback.map(|error| {
                row()
                    .key("error")
                    .role("status")
                    .w_full()
                    .h(36.0)
                    .center_y()
                    .px(10.0)
                    .radius(8.0)
                    .fill(raised())
                    .child(label(error, META, danger()).w_full().truncate())
            })),
    );
    let mut root = window_background(el().key("zack").w_full().h_full()).child(
        row()
            .w_full()
            .h_full()
            .child(rail(state, cx.is_reduced_motion()))
            .child(main),
    );
    if let Some(panel) = &state.panel {
        root = root.child(overlays::detail(state, panel, cx.is_reduced_motion()));
    }
    if state.composer {
        root = root.child(overlays::composer(state, cx.is_reduced_motion()));
    }
    root
}

fn window_background(root: El) -> El {
    let root = root.fill(bg());
    if crate::glass() {
        root.system_material(rune::SystemMaterial::Glass)
    } else {
        root
    }
}

fn quiet_button(title: &str, key: &str, press: fn(&mut State, &mut Tx)) -> El {
    el().key(key)
        .role("button")
        .label(title)
        .focusable(true)
        .press_on_return()
        .h(32.0)
        .px(10.0)
        .radius(8.0)
        .center()
        .hover_fill(raised())
        .on_press_tx(press)
        .child(label(title, META, muted()))
}

fn rail(state: &State, reduced: bool) -> El {
    let dash = row()
        .w_full()
        .center_y()
        .gap(10.0)
        .px(8.0)
        .h(36.0)
        .child(
            el().size(29.0, 29.0)
                .radius(8.0)
                .gradient(tone("#eef2f6"), tone("#abb6c5"))
                .border_gradient(1.0, tone("#fafbfc"), tone("#85909f"))
                .center()
                .child(label("Z", TITLE, bg())),
        )
        .child(label("Zack", PANEL, ink()));
    let mut nav = col().w_full().gap(2.0);
    for (screen, key) in [
        (Screen::Today, "nav-today"),
        (Screen::Inbox, "nav-inbox"),
        (Screen::Backlog, "nav-backlog"),
    ] {
        let active = state.model.screen == screen;
        let mut item = row()
            .w_full()
            .h(32.0)
            .gap(9.0)
            .px(10.0)
            .center_y()
            .radius(8.0)
            .key(key)
            .role("button")
            .label(screen.label())
            .a11y_selected(active)
            .fill(if active { raised() } else { Color::TRANSPARENT })
            .hover_fill(raised())
            .focusable(true)
            .press_on_return()
            .on_press_tx(move |state: &mut State, tx| state.show(screen, tx))
            .child(nav_icon(screen, if active { ink() } else { quiet() }))
            .child(label(screen.label(), META, if active { ink() } else { muted() }).grow(1.0));
        if screen == Screen::Inbox {
            if let Some(count) = state
                .model
                .data
                .as_ref()
                .map(|data| data.inbox.len())
                .filter(|n| *n > 0)
            {
                item = item.child(
                    el().px(7.0)
                        .h(19.0)
                        .center()
                        .radius(999.0)
                        .fill(bg())
                        .border(1.0, strong())
                        .child(label(count.to_string(), MONO, ink())),
                );
            }
        }
        nav = nav.child(item);
    }
    let mut rail = col()
        .key("rail")
        .w(220.0)
        .min_w(220.0)
        .h_full()
        .padding(12.0)
        .gap(12.0)
        .fill(tone("#0d1015"))
        .border_sides([0.0, 1.0, 0.0, 0.0], line())
        .child(dash)
        .child(primary(
            !state.plain && !reduced && !state.composer && state.panel.is_none(),
            "+   Neue Aufgabe",
            "new-task",
            196.0,
            State::open_composer,
        ))
        .child(nav)
        .child(el().grow(1.0));
    if let Some(user) = state.model.data.as_ref().map(|d| &d.me) {
        let initial = user
            .name
            .chars()
            .next()
            .unwrap_or('?')
            .to_uppercase()
            .collect::<String>();
        rail = rail.child(
            row()
                .w_full()
                .center_y()
                .gap(10.0)
                .px(8.0)
                .h(48.0)
                .child(
                    el().size(32.0, 32.0)
                        .radius(999.0)
                        .center()
                        .fill(raised())
                        .border(1.0, gold())
                        .child(label(initial, META, ink())),
                )
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .child(label(&user.name, TITLE, ink()).truncate())
                        .child(label(format!("@{}", user.handle), META, quiet()).truncate()),
                ),
        );
    }
    if state.config.is_some() {
        rail = if state.auth_busy() {
            rail.child(label("Abmelden …", META, muted()).role("status"))
        } else {
            let rail = rail.child(quiet_button("Abmelden", "sign-out", State::sign_out));
            if state.sign_in.local_sign_out_available {
                rail.child(
                    col()
                        .gap(4.0)
                        .child(
                            label(
                                "Widerrufe danach den Geräte-Token im Web unter Agents.",
                                META,
                                muted(),
                            )
                            .wrap(),
                        )
                        .child(quiet_button(
                            "Nur lokal abmelden",
                            "sign-out-local",
                            State::sign_out_locally,
                        )),
                )
            } else {
                rail
            }
        };
    }
    rail
}

fn nav_icon(screen: Screen, color: Color) -> El {
    let line = |width| el().w(width).h(1.0).fill(color);
    let shape = match screen {
        Screen::Today => col()
            .size(13.0, 13.0)
            .radius(3.0)
            .border(1.0, color)
            .child(
                el().pin(Some(0.0), Some(3.0), Some(0.0), None)
                    .h(1.0)
                    .fill(color),
            )
            .child(
                el().absolute(3.0, 7.0)
                    .size(3.0, 2.0)
                    .radius(1.0)
                    .fill(color),
            ),
        Screen::Inbox => label("↓", TITLE, color),
        Screen::Backlog => col()
            .gap(3.0)
            .child(line(13.0))
            .child(line(13.0))
            .child(line(8.0)),
    };
    el().w(19.0).h(18.0).center().child(shape)
}
