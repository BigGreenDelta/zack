//! "Ansicht anpassen": a small window at the top right that floats over the page and blocks
//! nothing. Everything in it applies at once, so the page itself is the preview; it stays where
//! it is while the design under it changes, and a press on it takes the keyboard from nobody:
//! whoever was writing goes on writing.

use super::*;
use crate::theme::Appearance;
use crate::view::{Accent, Change, Density, Design, Own, StartView, Surface};
use rune::ScrollSpec;

const WIDTH: f32 = 354.0;
/// Under the bar and under Classic's window controls alike.
const TOP: f32 = 68.0;

pub(super) fn view(state: &State, look: Look) -> El {
    let view = state.view();
    let designs = row().w_full().gap(10.0).role("radiogroup").label(messages::view_design())
        .children(Design::ALL.map(|design| design_tile(design, view.surface.shown(design, theme::dark()), view.design == design)));
    // Two keys for three values: the one that is down is what is on screen.
    let shown = view.shown_surface(theme::dark());
    let surfaces = [
        (Surface::Glass, "glass", messages::view_surface_glass()),
        (Surface::Plain, "plain", messages::view_surface_plain()),
    ];
    let surfaces = surfaces.map(|(value, key, caption)| choice("surface", key, caption, shown == value, Change { surface: Some(value), ..Default::default() }));
    let looks = [
        (Appearance::Light, "light", messages::view_look_light()),
        (Appearance::Dark, "dark", messages::view_look_dark()),
        (Appearance::Auto, "auto", messages::view_look_auto()),
    ];
    let looks = looks.map(|(value, key, caption)| choice("look", key, caption, view.look == value, Change { look: Some(value), ..Default::default() }));
    let densities = [
        (Density::Compact, "compact", messages::view_density_compact()),
        (Density::Standard, "standard", messages::view_density_standard()),
        (Density::Airy, "airy", messages::view_density_airy()),
    ];
    let densities = densities.map(|(value, key, caption)| choice("density", key, caption, view.density == value, Change { density: Some(value), ..Default::default() }));
    let starts = [
        (StartView::All, "all", messages::view_start_all()),
        (StartView::Day, "day", messages::view_start_day()),
    ];
    let starts = starts.map(|(value, key, caption)| {
        choice("start", key, caption, view.frame.start == value, own(Own { start: Some(value), ..Default::default() }))
    });
    let accents = row().h(bar::CONTROL).gap(8.0).center_y().role("radiogroup").label(messages::view_accent())
        .children(Accent::ALL.map(|accent| accent_dot(accent, view.accent == accent)));
    let frame = view.frame;
    let shown = col().w_full().gap(2.0)
        .child(label(messages::view_show(), META_STRONG, text_2()).pb(2.0))
        .child(switch("desks", messages::view_desks(), frame.desks, Own { desks: Some(!frame.desks), ..Default::default() }))
        .child(switch("pile", messages::view_pile(), frame.pile, Own { pile: Some(!frame.pile), ..Default::default() }))
        .child(switch("slim", messages::view_slim(), frame.slim, Own { slim: Some(!frame.slim), ..Default::default() }));
    let rule = || el().w_full().h(1.0).fill(line());
    let content = col().key("view-content").w_full().min_h(0.0).shrink().px(16.0).pb(14.0).gap(12.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(designs)
        .child(col().w_full().gap(6.0)
            .child(line_of(messages::view_surface(), bar::segments(surfaces.into())))
            .child(line_of(messages::view_look(), bar::segments(looks.into())))
            .child(line_of(messages::view_density(), bar::segments(densities.into())))
            .child(line_of(messages::view_accent(), accents))
            .child(line_of(messages::view_start(), bar::segments(starts.into()))))
        .child(rule())
        .child(shown)
        .child(rule())
        .child(row().w_full().gap(10.0).center_y()
            .child(label(messages::view_device(), META, text_2()).wrap().grow(1.0).w(0.0).min_w(0.0))
            .child(ghost("view-reset", messages::view_reset(), None, State::reset_view)
                .preserve_focus_on_press(true)
                .disabled(state.preferences.view.is_default())
                .opacity(if state.preferences.view.is_default() { 0.5 } else { 1.0 })));
    let panel = theme::floating_overlay(
        col().key("view-panel").role("dialog").label(messages::view_title()).w(WIDTH).radius(20.0)
            .max_h((look.height - TOP - 18.0).max(200.0))
            .on_escape(State::toggle_view_panel),
    )
    .child(row().w_full().pl(16.0).pr(8.0).pt(8.0).pb(8.0).gap(8.0).center_y()
        .child(label(messages::view_title(), TITLE, text_1()).grow(1.0))
        .child(round("view-close", messages::view_close(), &icons::CLOSE, State::toggle_view_panel).preserve_focus_on_press(true)))
    .child(content);
    el().key("view-layer").pin(None, Some(TOP), Some(18.0), None).child(panel)
}

fn own(own: Own) -> Change {
    Change { own, ..Default::default() }
}

fn line_of(name: &str, control: El) -> El {
    row().w_full().min_h(bar::CONTROL).gap(10.0).center_y()
        .child(label(name, META_STRONG, text_2()).w(82.0).min_w(82.0).truncate())
        .child(control)
}

fn choice(group: &str, key: &str, caption: &str, on: bool, change: Change) -> El {
    bar::segment(&format!("view-{group}-{key}"), caption, caption, on, move |state, tx| if !on { state.change_view(change, tx) })
        .px(11.0)
        .checked(on)
        .preserve_focus_on_press(true)
}

fn switch(key: &str, name: &str, on: bool, own_: Own) -> El {
    settings::switch(&format!("view-{key}"), name, on, move |state: &mut State, tx| state.change_view(own(own_), tx)).preserve_focus_on_press(true)
}

fn design_tile(design: Design, surface: Surface, on: bool) -> El {
    let (key, name, hint) = match design {
        Design::Glass => ("view-design-glass", messages::view_glass(), messages::view_glass_hint()),
        Design::Classic => ("view-design-classic", messages::view_classic(), messages::view_classic_hint()),
    };
    col().key(key).role("radio").label(name).checked(on).focusable(true).press_on_return()
        .grow(1.0).w(0.0).min_w(0.0).padding(6.0).gap(7.0).radius(14.0)
        .fill(if on { fill_1() } else { Color::TRANSPARENT })
        .border(if on { 2.0 } else { 1.0 }, if on { strom() } else { line() })
        .hover_fill(fill_1()).press_scale(0.98).motion(rune::tok::motion::SNAPPY)
        .focus_ring(2.0, 2.0, strom().alpha(0.7))
        .preserve_focus_on_press(true)
        .on_press_tx(move |state: &mut State, tx| {
            if !on { state.change_view(Change { design: Some(design), ..Default::default() }, tx); }
        })
        .child(preview(design, surface == Surface::Plain))
        .child(row().w_full().px(4.0).pb(2.0).gap(6.0).center_y()
            .child(label(name, META_STRONG, text_1()))
            .child(label(hint, EYEBROW, text_2()).truncate().min_w(0.0)))
}

/// The design in a few strokes, in the look and on the surface it would show: a bar, two panes
/// and the desks, or a rail beside one page under a large title.
fn preview(design: Design, plain: bool) -> El {
    const HIGH: f32 = 84.0;
    let at = |x: f32, y: f32, w: f32, h: f32, radius: f32, color: Color| {
        el().absolute(x, y).size(w, h).radius(radius).fill(color)
    };
    let sheet = el().w_full().h(HIGH).radius(9.0).clip_rounded(9.0).border(1.0, line()).inert();
    let ink = |alpha: f32| theme::pick(Color::WHITE, hex("#17181b")).alpha(alpha);
    match design {
        Design::Glass => {
            let glass = theme::pick([Color::WHITE.alpha(0.09), Color::WHITE.alpha(0.16), hex("#dfe4ec")], [Color::WHITE.alpha(0.72), Color::WHITE, hex("#aeb6c3")]);
            let [pane, card, main] = if plain { [Color::TRANSPARENT, ink(0.12), ink(0.95)] } else { glass };
            // On white and on black a hairline is all a pane has.
            let at = |x: f32, y: f32, w: f32, h: f32, radius: f32, color: Color| {
                let part = at(x, y, w, h, radius, color);
                if plain && h > 7.0 { part.fill(Color::TRANSPARENT).border(1.0, ink(0.2)) } else { part }
            };
            let sheet = if plain {
                sheet.fill(theme::pick(Color::BLACK, Color::WHITE))
            } else {
                sheet.gradient(hex(theme::pick("#2b2f38", "#d9dee7")), hex(theme::pick("#14161b", "#b9c0cc")))
            };
            let mut sheet = sheet
                .child(at(8.0, 6.0, 16.0, 6.0, 1.5, ink(0.75)))
                .child(at(30.0, 5.0, 50.0, 8.0, 4.0, pane))
                .child(at(31.0, 6.0, 14.0, 6.0, 3.0, card))
                .child(at(8.0, 17.0, 82.0, 42.0, 6.0, pane))
                .child(at(94.0, 17.0, 46.0, 42.0, 6.0, card))
                .child(at(99.0, 22.0, 30.0, 4.0, 2.0, ink(0.7)))
                .child(at(99.0, 48.0, 36.0, 7.0, 3.0, main))
                .child(at(8.0, 63.0, 132.0, 16.0, 6.0, pane));
            for line in 0..4 {
                sheet = sheet.child(at(14.0, 23.0 + line as f32 * 9.0, 4.0, 4.0, 2.0, ink(0.45)))
                    .child(at(22.0, 24.0 + line as f32 * 9.0, [48.0, 38.0, 52.0, 32.0][line], 2.5, 1.0, ink(0.4)));
            }
            for desk in 0..6 {
                sheet = sheet.child(at(14.0 + desk as f32 * 18.0, 67.0, 5.0, 4.0, 1.0, ink(0.6)))
                    .child(at(13.0 + desk as f32 * 18.0, 72.0, 10.0, 3.0, 1.0, ink(0.35)));
            }
            sheet
        }
        Design::Classic => {
            let blue = hex(theme::pick("#6f9dff", "#1759a8"));
            let sheet = if plain {
                sheet.fill(theme::pick(Color::BLACK, Color::WHITE))
            } else {
                sheet.gradient(hex(theme::pick("#0b1130", "#dfe6fb")), hex(theme::pick("#1a0d18", "#f6e9f2")))
            };
            let rail = match (plain, theme::dark()) {
                (true, true) => hex("#161616"),
                (true, false) => hex("#f1f1ee"),
                (false, true) => Color::WHITE.alpha(0.06),
                (false, false) => hex("#b9caff"),
            };
            let blue = if plain && theme::dark() { hex("#60a8e8") } else { blue };
            let mut sheet = sheet
                .child(at(0.0, 0.0, 36.0, HIGH, 0.0, rail))
                .child(at(6.0, 7.0, 16.0, 5.0, 1.0, ink(0.75)))
                .child(at(4.0, 17.0, 28.0, 7.0, 3.0, ink(0.12)))
                .child(at(50.0, 10.0, 34.0, 8.0, 2.0, ink(0.8)))
                .child(at(50.0, 21.0, 52.0, 2.5, 1.0, ink(0.3)))
                .child(at(6.0, 74.0, 6.0, 6.0, 3.0, blue));
            for line in 0..5 {
                sheet = sheet.child(at(7.0, 20.0 + line as f32 * 9.0, [18.0, 14.0, 20.0, 12.0, 16.0][line], 2.5, 1.0, ink(0.4)));
            }
            for line in 0..4 {
                sheet = sheet.child(at(50.0, 31.0 + line as f32 * 12.0, 5.0, 5.0, 2.5, ink(0.45)))
                    .child(at(60.0, 31.0 + line as f32 * 12.0, [58.0, 44.0, 64.0, 38.0][line], 2.5, 1.0, ink(0.6)))
                    .child(at(60.0, 35.5 + line as f32 * 12.0, 24.0, 2.0, 1.0, ink(0.25)));
            }
            sheet
        }
    }
}

/// A drop of the accent's metal. The first is the design's own: plain chrome, or Classic's blue.
fn accent_dot(accent: Accent, on: bool) -> El {
    let (key, name) = match accent {
        Accent::Standard => ("standard", messages::view_accent_standard()),
        Accent::Graphite => ("graphite", messages::view_accent_graphite()),
        Accent::Titan => ("titan", messages::view_accent_titan()),
        Accent::Copper => ("copper", messages::view_accent_copper()),
        Accent::Petrol => ("petrol", messages::view_accent_petrol()),
    };
    let (light, deep) = match accent.tones() {
        Some([_, ink, metal]) => (hex(metal), hex(ink)),
        None if theme::is_classic() => (hex("#a9c4ff"), hex("#1759a8")),
        None => (hex("#f4f6fa"), hex("#17181b")),
    };
    let drop = el().size(20.0, 20.0).radius(10.0);
    let drop = if theme::flat() && !theme::is_classic() {
        // No metal on the plain surface: the ink itself, as it colours the main key.
        drop.fill(accent.tones().map_or_else(text_1, |[on_dark, on_light, _]| hex(theme::pick(on_dark, on_light))))
    } else {
        drop.linear_gradient(std::f32::consts::PI * 0.75, [(0.0, light), (0.5, light.mix(deep, 0.25)), (0.5, light.mix(deep, 0.8)), (1.0, deep)])
            .border(1.0, contrast().alpha(0.25))
    };
    el().key(format!("view-accent-{key}")).role("radio").label(name).help(name).checked(on).focusable(true).press_on_return()
        .size(30.0, 30.0).center().radius(15.0)
        .border(if on { 2.0 } else { 0.0 }, if on { strom() } else { Color::TRANSPARENT })
        .hover_fill(fill_2()).press_scale(0.92).motion(rune::tok::motion::SNAPPY)
        .focus_ring(2.0, 1.0, strom().alpha(0.7))
        .preserve_focus_on_press(true)
        .on_press_tx(move |state: &mut State, tx| if !on { state.change_view(Change { accent: Some(accent), ..Default::default() }, tx) })
        .child(drop)
}
