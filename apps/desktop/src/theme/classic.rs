//! Classic, as it was up to 0.9: "Glut im Glas" on dark, smoked glass over coloured light on
//! near-black, the same fire by day behind white glass, and the plain looks, white and flat like
//! a paper notebook or black. `theme.rs` asks here while Classic is on, so a view never asks
//! which design it draws.
//!
//! Every pane of the smoked glass is built from the same three things, so the material reads the
//! same on macOS Liquid Glass, Windows Mica, Wayland blur and the painted backdrop: a specular
//! rim (`rim`), a catch light just under the top edge (`inset_top`) and a sheen. By day a pane is
//! white with a bright top edge (`day`). The plain looks have none of it: a flat surface, one
//! hairline and, on white, a soft shadow (`plain_lift`).

use super::{Art, BEADS, EASE_OUT, dark, flat, fnv, hex, label, layer, over_ground, pick, smoked, tinted};
use crate::api::{Actor, Status, Task};
use rune::{Color, Curve, El, PixelsWrap, Shadow, TextStyle, Transition, el};
use std::f32::consts::PI;

pub const PAGE: TextStyle = TextStyle::new(42.0, 650.0).lh(46.0).tracking(-1.4);
pub const CARD: TextStyle = TextStyle::new(24.0, 650.0).lh(29.0).tracking(-0.55);

/// How much white lies over the fire by day: the page, and the rail, which lets more of it in.
pub const DAY_PAGE: f32 = 0.78;
pub const DAY_RAIL: f32 = 0.45;

const SCHIMMER: [&str; 5] = ["#7fe7ff", "#8f8bff", "#ff8fc4", "#ffb86b", "#b6f5c8"];

/// How far a surface of the plain looks stands off its ground.
#[derive(Clone, Copy)]
enum Lift {
    /// Menus, toasts, the floating pill.
    Float,
    /// Dialogs, the detail panel, the palette.
    Sheet,
}

/// A value for each look: smoked glass, plain black, and what the light looks share.
fn tone<T>(glass: T, black: T, light: T) -> T {
    pick(if flat() { black } else { glass }, light)
}

/// The window's ground.
pub fn ink() -> Color {
    hex(tone("#04050b", "#000000", "#ffffff"))
}

pub fn text_1() -> Color {
    hex(tone("#f6f8fc", "#ebebea", "#37352f"))
}

// On the light looks the quieter inks stay at or above 4.5:1 on white and on the tinted rows and
// buttons (secondary ≈ 7.6:1, tertiary ≈ 5.6:1 on white). By day the rail lets the blue in, so the
// tertiary one is a little stronger there.
pub fn text_2() -> Color {
    tone(hex("#e6ecff").alpha(0.76), Color::WHITE.alpha(0.66), contrast().alpha(0.86))
}

pub fn text_3() -> Color {
    tone(hex("#e6ecff").alpha(0.62), Color::WHITE.alpha(0.5), contrast().alpha(if flat() { 0.76 } else { 0.84 }))
}

/// An agent at work, as text: the shimmer's cyan on the dark looks, a deep teal on light so it
/// reads on white and on the tinted urgent row alike.
pub fn agent_ink() -> Color {
    hex(tone("#7fe7ff", "#7fd8f0", "#0a5a78"))
}

/// Text on the primary action: dark on chrome and on the dark look's light Strom (≈ 7.4:1),
/// white on the light look's deep Strom (≈ 6.9:1), as the web's solid accent tokens.
pub fn on_chrome() -> Color {
    hex(tone("#090b13", "#0b111a", "#ffffff"))
}

/// The design's own accent (`theme::strom` puts the chosen one over it). On the light look it is the web's solid primary, so a white or dark numeral on
/// a badge, the `+` orb and a primary button clears 4.5:1.
pub fn strom() -> Color {
    hex(tone("#6f9dff", "#60a8e8", "#1759a8"))
}

pub fn glut() -> Color {
    hex(tone("#ff6f4a", "#e5534b", "#c5403b"))
}

/// Glut as text: warnings and destructive captions.
pub fn glut_ink() -> Color {
    hex(tone("#ffb59e", "#f0877f", "#b8352f"))
}

pub fn bernstein() -> Color {
    // Over the blue of the fire by day a shade deeper, or it falls to 4.2:1.
    hex(tone("#ffc45a", "#dfab45", if flat() { "#985b08" } else { "#8c5306" }))
}

pub fn minze() -> Color {
    hex(tone("#62e6b4", "#4dab9a", "#2f8a68"))
}

pub fn silber() -> Color {
    hex(tone("#dfe6f5", "#c8c8c6", "#5f5e5b"))
}

/// What tints and hairlines are mixed from: white on the dark looks, ink on the light one.
pub fn contrast() -> Color {
    pick(Color::WHITE, hex("#37352f"))
}

pub fn fill_1() -> Color {
    contrast().alpha(tone(0.055, 0.045, 0.04))
}

pub fn fill_2() -> Color {
    contrast().alpha(tone(0.09, 0.075, 0.07))
}

pub fn line() -> Color {
    contrast().alpha(tone(0.08, 0.09, 0.1))
}

pub fn line_strong() -> Color {
    contrast().alpha(tone(0.15, 0.16, 0.18))
}

/// Shadows and dimming; lighter on the light look.
pub fn shade(alpha: f32) -> Color {
    tone(hex("#00000c").alpha(alpha), Color::BLACK.alpha(alpha), hex("#0f0f0f").alpha(alpha * 0.45))
}

/// The scrim under a drawer or a dialog.
pub fn scrim(alpha: f32) -> Color {
    tone(hex("#020309").alpha(alpha), Color::BLACK.alpha(alpha), hex("#0f0f0f").alpha(alpha * 0.6))
}

/// Dialogs, the detail panel and the palette.
pub fn sheet_fill() -> Color {
    hex(tone("#111422", "#121212", "#ffffff"))
}

/// Menus, toasts and things held while dragging.
pub fn popover() -> Color {
    hex(if flat() || dark() { tone("#1a1e34", "#1a1a1a", "#ffffff") } else { "#fbfbfd" })
}

/// A card or a tile of the plain looks.
pub fn card() -> Color {
    hex(pick("#101010", "#ffffff"))
}

/// The rail's ground in the plain looks: by day a shade off the page, like a notebook, at night
/// the same black as the page.
pub fn deep() -> Color {
    hex(tone("#04050b", "#000000", "#f7f7f5"))
}

/// A quiet lane behind columns of cards.
pub fn lane() -> Color {
    tone(hex("#080a18").alpha(0.32), Color::WHITE.alpha(0.025), contrast().alpha(0.03))
}

/// A deep ember ground under something urgent.
pub fn glut_deep() -> Color {
    tone(hex("#3c1816").alpha(0.7), hex("#e5534b").alpha(0.16), hex("#c5403b").alpha(0.1))
}

/// A badge or a done mark: a drop of chrome, or flat Strom off the smoked glass.
pub fn chrome_drop(e: El, bottom: &str, glow: f32, glow_alpha: f32) -> El {
    if !smoked() {
        return e.fill(super::strom());
    }
    e.gradient(hex("#ffffff"), hex(bottom)).shadow(0.0, glow, hex("#9fc0ff").alpha(glow_alpha))
}

/// A ticked checkbox's face.
pub fn checked_fill() -> Color {
    if smoked() { tinted(hex("#d8e0f0")) } else { super::strom() }
}

/// Mermaid diagrams in the wiki, in the web's colours (`apps/web/src/wiki/editor/mermaid.ts`).
pub fn diagram_style(max_width: f32) -> rune_mermaid::DiagramStyle {
    let mut style = rune_mermaid::DiagramStyle::neutral(dark());
    style.max_width = max_width;
    if !smoked() {
        style.text = text_1();
        style.muted = text_2();
        // Edge labels stand on this colour, on top of the line: it has to be solid.
        style.surface = over_ground(fill_1());
        style.surface_border = line();
        return style;
    }
    style.text = hex("#f6f8fc");
    style.muted = text_2();
    style.surface = hex("#0a0d1e");
    style.surface_border = Color::WHITE.alpha(0.07);
    style.node_fill = hex("#1c2242");
    style.node_border = hex("#5f77c4");
    style.line = hex("#8ea5e8");
    style.cluster_fill = hex("#10142a");
    style.note_fill = hex("#231f45");
    style.note_border = hex("#6d5fc4");
    style
}

pub fn schimmer_stops() -> Vec<(f32, Color)> {
    let mut stops: Vec<_> = SCHIMMER
        .iter()
        .enumerate()
        .map(|(i, c)| (i as f32 / SCHIMMER.len() as f32, hex(c)))
        .collect();
    stops.push((1.0, hex(SCHIMMER[0])));
    stops
}

fn inset_top(alpha: f32) -> Shadow {
    Shadow {
        y: 1.0,
        color: Color::WHITE.alpha(alpha),
        inset: true,
        ..Shadow::default()
    }
}

/// A specular rim: `top` and `bottom` are white alphas.
fn rim(e: El, top: f32, bottom: f32) -> El {
    e.border_gradient(1.0, Color::WHITE.alpha(top), Color::WHITE.alpha(bottom))
}

/// The soft white wash over the upper part of a glass pane.
fn sheen(e: El, strength: f32) -> El {
    e.linear_gradient(
        PI,
        [
            (0.0, Color::WHITE.alpha(strength)),
            (0.42, Color::WHITE.alpha(strength * 0.28)),
            (1.0, Color::TRANSPARENT),
        ],
    )
}

/// White glass by day: a hairline, the light on its top edge and a soft shadow.
fn day(e: El, body: Color, y: f32, blur: f32, dim: f32) -> El {
    e.fill(body)
        .border(1.0, contrast().alpha(0.08))
        .box_shadow(inset_top(0.95))
        .box_shadow(Shadow { y, blur, spread: -y / 3.0, color: hex("#1c2f66").alpha(dim), ..Shadow::default() })
}

fn plain_lift(e: El, lift: Lift) -> El {
    if dark() {
        // On black a hairline carries the edge; a shadow would not show.
        return e.border(1.0, line_strong());
    }
    let shadow = |y: f32, blur: f32, spread: f32, color: Color| Shadow {
        y,
        blur,
        spread,
        color,
        ..Shadow::default()
    };
    match lift {
        Lift::Float => e
            .border(1.0, contrast().alpha(0.09))
            .box_shadow(shadow(3.0, 6.0, 0.0, hex("#0f0f0f").alpha(0.08)))
            .box_shadow(shadow(9.0, 24.0, 0.0, hex("#0f0f0f").alpha(0.14))),
        Lift::Sheet => e
            .border(1.0, contrast().alpha(0.09))
            .box_shadow(shadow(5.0, 10.0, 0.0, hex("#0f0f0f").alpha(0.07)))
            .box_shadow(shadow(18.0, 48.0, -6.0, hex("#0f0f0f").alpha(0.16))),
    }
}

/// Solid surfaces for dialogs, the detail panel and the palette. They sit inside a fading
/// overlay, where a backdrop blur would only see the scrim, so the glass is solid here and
/// carries its depth in the rim and the sheen.
pub fn overlay_sheet(e: El) -> El {
    if flat() {
        return plain_lift(e.fill(sheet_fill()), Lift::Sheet);
    }
    if !dark() {
        return day(e, hex("#fdfdfe"), 24.0, 60.0, 0.24);
    }
    sheet_edges(sheen(e.fill(sheet_fill()), 0.05))
}

pub fn sheet(e: El, blur: bool) -> El {
    if flat() {
        return plain_lift(e.fill(sheet_fill()), Lift::Sheet);
    }
    if !dark() {
        let e = day(e, Color::WHITE.alpha(if blur { 0.94 } else { 0.98 }), 24.0, 60.0, 0.24);
        return if blur { e.backdrop_blur(34.0) } else { e };
    }
    let e = sheet_edges(sheen(e.fill(hex("#111422").alpha(if blur { 0.78 } else { 0.95 })), 0.06));
    if blur { e.backdrop_blur(34.0) } else { e }
}

fn sheet_edges(e: El) -> El {
    rim(e, 0.24, 0.05)
        .box_shadow(inset_top(0.16))
        .box_shadow(Shadow {
            y: 40.0,
            blur: 90.0,
            spread: -24.0,
            color: shade(0.8),
            ..Shadow::default()
        })
        .shadow(6.0, 18.0, shade(0.35))
}

/// The floating pill and in-page indicators.
pub fn float(e: El, blur: bool) -> El {
    if flat() {
        return plain_lift(e.fill(popover()), Lift::Float);
    }
    if !dark() {
        return day(e, popover(), 12.0, 30.0, 0.22);
    }
    let e = float_edges(sheen(e.fill(hex("#1a1e34").alpha(if blur { 0.58 } else { 0.94 })), 0.08));
    if blur { e.backdrop_blur(22.0) } else { e }
}

/// Menus and toasts: they materialise, a short fade with a slight grow, even when Rune mounts
/// them without explicit travel. Under Reduce Motion Rune drops the grow and keeps the fade.
pub fn floating_overlay(e: El) -> El {
    let e = if smoked() { float_edges(sheen(e.fill(popover()), 0.06)) } else { float(e, false) };
    e.transition(Transition::scale(0.97)).transition_motion(
        Curve::tween_proportional(0.18, EASE_OUT),
        Curve::tween_proportional(0.13, EASE_OUT),
    )
}

fn float_edges(e: El) -> El {
    rim(e, 0.2, 0.06)
        .box_shadow(inset_top(0.18))
        .shadow(18.0, 40.0, shade(0.55))
}

/// Cards on the work surface.
pub fn tile(e: El) -> El {
    if flat() && dark() {
        return e.fill(card()).border(1.0, line());
    }
    if flat() {
        // A sheet of paper on the page: white, one hairline, a contact shadow you feel more
        // than see.
        return e
            .fill(card())
            .border(1.0, contrast().alpha(0.09))
            .shadow(1.0, 3.0, hex("#0f0f0f").alpha(0.05));
    }
    if !dark() {
        return day(e, Color::WHITE.alpha(0.86), 3.0, 10.0, 0.1);
    }
    rim(
        e.fill(hex("#0a0d1e").alpha(0.42))
            .gradient(Color::WHITE.alpha(0.075), Color::WHITE.alpha(0.035)),
        0.11,
        0.04,
    )
    .box_shadow(inset_top(0.13))
}

/// The selected row or tab.
pub fn lit(e: El) -> El {
    if !smoked() {
        // A step up from hover, held by a hairline so the selection has an edge.
        let e = e.fill(contrast().alpha(pick(0.08, 0.06))).border(1.0, contrast().alpha(pick(0.06, 0.07)));
        return if flat() { e } else { e.box_shadow(inset_top(0.6)) };
    }
    rim(e.gradient(Color::WHITE.alpha(0.13), Color::WHITE.alpha(0.07)), 0.14, 0.04)
        .box_shadow(inset_top(0.2))
        .shadow(10.0, 30.0, shade(0.45))
}

/// Inputs. The focus ring lies inside the field's edge, so a dialog or list that scrolls (and
/// clips) never cuts it.
pub fn well(e: El) -> El {
    if !smoked() {
        return e
            .fill(contrast().alpha(pick(0.045, 0.03)))
            .border(1.0, line_strong())
            .hover_border(contrast().alpha(pick(0.24, 0.26)))
            .focus_ring(2.0, -2.0, super::strom().alpha(0.7));
    }
    e.fill(shade(0.34))
        .border(1.0, line_strong())
        .box_shadow(Shadow {
            y: 2.0,
            blur: 6.0,
            color: shade(0.35),
            inset: true,
            ..Shadow::default()
        })
        .focus_ring(2.0, -2.0, super::strom().alpha(0.7))
}

/// Brushed chrome for the one primary action. `size` places the texture as the web does
/// (`background-size: 220%`, `background-position: 40% 55%`).
pub fn chrome(art: Option<&Art>, size: [f32; 2], radius: f32) -> Vec<El> {
    if !smoked() {
        // Chrome is what you press on the smoked glass: elsewhere a flat button in Strom.
        return vec![layer().radius(radius).fill(super::strom())];
    }
    let mut layers = vec![layer().radius(radius).fill(hex("#e4eaf7"))];
    if let Some(pixels) = art.and_then(Art::chrome) {
        let width = size[0] * 2.2;
        let height = width / 2.0;
        let x = (size[0] - width) * 0.4;
        let y = (size[1] - height) * 0.55;
        layers.push(
            layer()
                .radius(radius)
                .pixels_wrap(pixels, [x, y, width, height], PixelsWrap::Mirror),
        );
    }
    layers.push(layer().radius(radius).linear_gradient(
        PI,
        [
            (0.0, tinted(Color::WHITE).alpha(0.8)),
            (0.55, tinted(hex("#e8eefa")).alpha(0.62)),
            (1.0, tinted(Color::WHITE).alpha(0.78)),
        ],
    ));
    layers.push(
        layer()
            .radius(radius)
            .border_gradient(1.0, Color::WHITE, hex("#8e99ad")),
    );
    layers
}

/// A chrome button face: the texture, its glow, and room for a label on top.
pub fn chrome_face(art: Option<&Art>, width: f32, height: f32) -> El {
    if !smoked() {
        return el().size(width, height).radius(height / 2.0).center().children(chrome(art, [width, height], height / 2.0));
    }
    el().size(width, height)
        .radius(height / 2.0)
        .center()
        .box_shadow(Shadow {
            y: 10.0,
            blur: 26.0,
            spread: -8.0,
            color: hex("#4678ff").alpha(0.6),
            ..Shadow::default()
        })
        .children(chrome(art, [width, height], height / 2.0))
}

/// The round chrome orb with a highlight, as in the "+" of the floating pill.
pub fn orb(art: Option<&Art>, size: f32) -> El {
    if !smoked() {
        return el().size(size, size).radius(size / 2.0).center().fill(super::strom());
    }
    let mut orb = el()
        .size(size, size)
        .radius(size / 2.0)
        .center()
        .shadow(4.0, 12.0, shade(0.5));
    orb = orb.children(chrome(art, [size * 2.4, size * 2.4], size / 2.0));
    orb.child(layer().radius(size / 2.0).radial_gradient(
        [0.32, 0.25],
        size * 0.7,
        [(0.0, Color::WHITE.alpha(0.9)), (1.0, Color::WHITE.alpha(0.0))],
    ))
}

pub fn actor_hue(actor: &Actor) -> Color {
    actor
        .color
        .as_deref()
        .and_then(rune::color::hex)
        .unwrap_or_else(|| hex(BEADS[fnv(&actor.handle) as usize % BEADS.len()]))
}

pub fn bead(color: Color, size: f32) -> El {
    let bead = el().size(size, size).radius(size / 2.0).fill(color);
    if smoked() { bead.shadow(0.0, size * 1.2, color.alpha(0.55)) } else { bead }
}

/// A person's initial on their hue, flat, or an agent's quiet tile with the robot, as the web's
/// `Avatar`. The shimmer belongs to an agent at work (`ring`), never to its face.
pub fn avatar(actor: Option<&Actor>, size: f32) -> El {
    let Some(actor) = actor else {
        return el()
            .size(size, size)
            .radius(size / 2.0)
            .border(1.0, line_strong())
            .border_dash(2.0, 3.0);
    };
    if actor.agent() {
        return el()
            .size(size, size)
            .radius(size * 0.32)
            .center()
            .fill(fill_2())
            .border(1.0, line())
            .label(actor.display().to_string())
            .child(rune::icon(&crate::icons::BOT, size * 0.52).color(text_1()));
    }
    let hue = actor_hue(actor);
    let initial: String = actor.name.chars().next().unwrap_or('?').to_uppercase().collect();
    el().size(size, size)
        .radius(size / 2.0)
        .center()
        .fill(hue)
        .child(label(initial, TextStyle::new(size * 0.42, 650.0), ink_on(hue)))
}

/// WCAG relative luminance of an opaque colour (`Color` is already linear).
pub fn luminance(color: Color) -> f32 {
    0.2126 * color.r + 0.7152 * color.g + 0.0722 * color.b
}

/// Ink for text on a coloured fill: white or `#111318`, whichever contrasts more. Light fills
/// (lime, yellow, pale cyan) get the dark ink, at ≥ 8:1 from luminance 0.35 up.
pub fn ink_on(fill: Color) -> Color {
    let l = luminance(fill);
    let dark = hex("#111318");
    let on_dark = (l + 0.05) / (luminance(dark) + 0.05);
    let on_white = 1.05 / (l + 0.05);
    if on_dark > on_white { dark } else { Color::WHITE }
}

/// The state ring before a task: its status at a glance.
pub fn ring(task: &Task, size: f32, finishing: bool) -> El {
    let base = el().size(size, size).radius(size / 2.0).center();
    if (finishing || task.status == Status::Done) && !smoked() {
        // Done is a filled check, not a drop of chrome.
        return base.fill(strom()).child(label("✓", TextStyle::new(size * 0.62, 700.0), on_chrome()));
    }
    if finishing || task.status == Status::Done {
        return base
            .gradient(hex("#ffffff"), hex("#aeb8cc"))
            .border_gradient(1.0, Color::WHITE, hex("#7d889c"))
            .shadow(0.0, 10.0, hex("#9fc0ff").alpha(0.7))
            .child(label("✓", TextStyle::new(size * 0.62, 700.0), on_chrome()));
    }
    if task.blocked() {
        let bar = || el().size(2.0, size * 0.36).radius(1.0).fill(bernstein());
        return base
            .border(1.6, bernstein())
            .child(rune::row().gap(2.5).center().child(bar()).child(bar()));
    }
    match task.status {
        Status::Draft => base.border(1.6, contrast().alpha(0.45)).border_dash(2.5, 2.5),
        Status::Review => base
            .border(1.6, glut())
            .child(el().size(size * 0.32, size * 0.32).radius(size).fill(glut())),
        Status::Doing if task.for_agent() => base
            .conic_gradient([0.5, 0.5], 210f32.to_radians(), schimmer_stops())
            .child(el().size(size - 3.2, size - 3.2).radius(size).fill(if smoked() { hex("#0b0e1c") } else { ink() })),
        Status::Doing => base
            .border(1.6, strom())
            .shadow(0.0, 10.0, strom().alpha(if smoked() { 0.55 } else { 0.0 }))
            .child(
                el().size(size - 6.0, size - 6.0).radius(size).conic_gradient(
                    [0.5, 0.5],
                    0.0,
                    [
                        (0.0, strom()),
                        (0.5, strom()),
                        (0.5, Color::TRANSPARENT),
                        (1.0, Color::TRANSPARENT),
                    ],
                ),
            ),
        _ => base.border(1.6, contrast().alpha(0.5)),
    }
}

/// The work surface: "glass-smoke", darker towards the bottom; by day white, with the fire just
/// showing through.
pub fn smoke(e: El, vibrancy: bool) -> El {
    if flat() {
        return e.fill(ink());
    }
    if !dark() {
        return e.fill(Color::WHITE.alpha(DAY_PAGE));
    }
    let alpha = if vibrancy { 0.72 } else { 0.62 };
    e.fill(hex("#070811").alpha(alpha)).linear_gradient(
        PI,
        [
            (0.0, Color::TRANSPARENT),
            (0.52, Color::TRANSPARENT),
            (1.0, hex("#04050e").alpha(0.5)),
        ],
    )
}

/// The rail: "glass-clear", the most transparent pane.
pub fn clear(e: El, vibrancy: bool) -> El {
    if flat() {
        return e.fill(deep()).border_sides([0.0, 1.0, 0.0, 0.0], line());
    }
    if !dark() {
        return e.fill(Color::WHITE.alpha(DAY_RAIL)).border_sides([0.0, 1.0, 0.0, 0.0], Color::WHITE.alpha(0.7));
    }
    // The clearest pane: light falls in from the top of the rail and thins out on the way
    // down, and its trailing edge catches it as a hairline.
    e.fill(hex("#090b18").alpha(if vibrancy { 0.58 } else { 0.42 }))
        .gradient(Color::WHITE.alpha(0.035), Color::TRANSPARENT)
        .border_sides([0.0, 1.0, 0.0, 0.0], Color::WHITE.alpha(0.08))
}

/// A quiet capsule control (a ghost button, a chip): in the glass look a small pane with its
/// own rim and catch light, in the plain looks a tint and one hairline.
pub fn capsule(e: El) -> El {
    let e = e.fill(fill_1()).hover_fill(fill_2()).press_fill(contrast().alpha(tone(0.12, 0.11, 0.1)));
    if !smoked() {
        let e = e.border(1.0, line()).hover_border(line_strong());
        return if flat() { e } else { e.box_shadow(inset_top(0.7)) };
    }
    rim(e, 0.16, 0.05).hover_border(Color::WHITE.alpha(0.24)).box_shadow(inset_top(0.08))
}

/// The light under the glass: the backdrop photo with an ember glow at the bottom left and
/// cobalt from the top; by day the photo alone. Over native vibrancy only the lights remain, as
/// tints.
pub fn backdrop(art: Option<&Art>, photo: bool) -> Vec<El> {
    let mut layers = Vec::new();
    if flat() {
        return layers;
    }
    if photo && let Some(pixels) = art.and_then(Art::backdrop) {
        layers.push(layer().pixels_fit(pixels, rune::SurfaceFit::Fill).opacity(pick(0.92, 1.0)));
    }
    if !dark() {
        if !photo {
            layers.push(layer().radial_gradient([0.08, 1.05], [760.0, 520.0], [(0.0, hex("#ff9ec4").alpha(0.5)), (1.0, hex("#ff9ec4").alpha(0.0))]));
            layers.push(layer().radial_gradient([0.1, 0.5], [760.0, 620.0], [(0.0, hex("#8fb0ff").alpha(0.5)), (1.0, hex("#8fb0ff").alpha(0.0))]));
        }
        return layers;
    }
    let strength = if photo { 1.0 } else { 0.55 };
    layers.push(layer().radial_gradient(
        [0.08, 1.05],
        [760.0, 520.0],
        [
            (0.0, glut().alpha(0.42 * strength)),
            (0.45, hex("#ff3d6e").alpha(0.14 * strength)),
            (1.0, Color::TRANSPARENT),
        ],
    ));
    layers.push(layer().radial_gradient(
        [0.62, -0.1],
        [980.0, 560.0],
        [
            (0.0, hex("#2f5bff").alpha(0.34 * strength)),
            (1.0, Color::TRANSPARENT),
        ],
    ));
    layers
}
