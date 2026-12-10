//! "Glut im Glas": smoked glass over coloured light on near-black. Tokens follow the web app's
//! `styles.css`; chrome is reserved for the primary action, completion and the logo.

use crate::api::{Actor, Project, Snapshot, Status, Task};
use rune::{Color, Curve, El, Pixels, PixelsWrap, Shadow, TextStyle, Transition, el, text};
use std::f32::consts::PI;

pub const FONTS: &[&[u8]] = &[
    include_bytes!("../assets/fonts/InstrumentSans.ttf"),
    include_bytes!("../assets/fonts/GeistMono.ttf"),
];
pub const FAMILIES: (&str, &str) = ("Instrument Sans", "Geist Mono"); // i18n-ignore: font family names

const CHROME_JPG: &[u8] = include_bytes!("../assets/images/chrome.jpg");
const BACKDROP_JPG: &[u8] = include_bytes!("../assets/images/backdrop-wide.jpg");
const WORDMARK_PNG: &[u8] = include_bytes!("../assets/images/wordmark-chrome.png");
pub const ICON_PNG: &[u8] = include_bytes!("../assets/icon/icon-512.png");

// Type. Sizes and leading follow the web scale; tracking is in points.
pub const PAGE: TextStyle = TextStyle::new(42.0, 650.0).lh(46.0).tracking(-1.4);
pub const PANEL: TextStyle = TextStyle::new(22.5, 650.0).lh(27.0).tracking(-0.5);
pub const CARD: TextStyle = TextStyle::new(24.0, 650.0).lh(29.0).tracking(-0.55);
pub const TITLE: TextStyle = TextStyle::new(16.0, 550.0).lh(21.0).tracking(-0.1);
pub const LEDE: TextStyle = TextStyle::new(16.0, 450.0).lh(24.0);
pub const BODY: TextStyle = TextStyle::new(15.0, 450.0).lh(22.0);
pub const STRONG: TextStyle = TextStyle::new(15.0, 550.0).lh(22.0);
pub const META: TextStyle = TextStyle::new(13.5, 450.0).lh(18.0);
pub const META_STRONG: TextStyle = TextStyle::new(13.5, 550.0).lh(18.0);
pub const EYEBROW: TextStyle = TextStyle::new(12.5, 550.0).lh(16.0);
pub const MONO: TextStyle = TextStyle::new(12.0, 450.0).lh(16.0).mono();
pub const KEY: TextStyle = TextStyle::new(11.0, 500.0).lh(14.0).mono();

pub fn hex(value: &str) -> Color {
    rune::color::hex(value).unwrap_or(Color::WHITE)
}

pub fn ink() -> Color {
    hex("#04050b")
}
pub fn text_1() -> Color {
    hex("#f6f8fc")
}
pub fn text_2() -> Color {
    hex("#e6ecff").alpha(0.76)
}
pub fn text_3() -> Color {
    hex("#e6ecff").alpha(0.62)
}
pub fn on_chrome() -> Color {
    hex("#090b13")
}
pub fn strom() -> Color {
    hex("#6f9dff")
}
pub fn glut() -> Color {
    hex("#ff6f4a")
}
pub fn bernstein() -> Color {
    hex("#ffc45a")
}
pub fn minze() -> Color {
    hex("#62e6b4")
}
pub fn silber() -> Color {
    hex("#dfe6f5")
}
pub fn fill_1() -> Color {
    Color::WHITE.alpha(0.055)
}
pub fn fill_2() -> Color {
    Color::WHITE.alpha(0.09)
}
pub fn line() -> Color {
    Color::WHITE.alpha(0.08)
}
pub fn line_strong() -> Color {
    Color::WHITE.alpha(0.15)
}
pub fn shade(alpha: f32) -> Color {
    hex("#00000c").alpha(alpha)
}

pub const SCHIMMER: [&str; 5] = ["#7fe7ff", "#8f8bff", "#ff8fc4", "#ffb86b", "#b6f5c8"];
const BEADS: [&str; 6] = ["#a78bfa", "#6f9dff", "#ff8fb1", "#c8e870", "#5fd4f5", "#62e6b4"];

pub fn schimmer_stops() -> Vec<(f32, Color)> {
    let mut stops: Vec<_> = SCHIMMER
        .iter()
        .enumerate()
        .map(|(i, c)| (i as f32 / SCHIMMER.len() as f32, hex(c)))
        .collect();
    stops.push((1.0, hex(SCHIMMER[0])));
    stops
}

/// Bundled images, decoded once on Rune's image thread.
pub struct Art {
    _cache: rune::ImageCache,
    chrome: rune::Image,
    backdrop: rune::Image,
    wordmark: rune::Image,
}

impl Art {
    pub fn load(waker: rune::Waker) -> Self {
        let cache = rune::ImageCache::new(waker);
        Self {
            chrome: cache.load(CHROME_JPG),
            backdrop: cache.load(BACKDROP_JPG),
            wordmark: cache.load(WORDMARK_PNG),
            _cache: cache,
        }
    }
    /// How many images have decoded, so the view redraws as each one lands.
    pub fn loaded(&self) -> usize {
        [&self.chrome, &self.backdrop, &self.wordmark]
            .iter()
            .filter(|image| image.is_ready())
            .count()
    }
    fn ready(image: &rune::Image) -> Option<&Pixels> {
        image.is_ready().then(|| image.pixels())
    }
    pub fn chrome(&self) -> Option<&Pixels> {
        Self::ready(&self.chrome)
    }
    pub fn backdrop(&self) -> Option<&Pixels> {
        Self::ready(&self.backdrop)
    }
    pub fn wordmark(&self) -> Option<&Pixels> {
        Self::ready(&self.wordmark)
    }
}

pub fn label(value: impl AsRef<str>, font: TextStyle, color: Color) -> El {
    text(value.as_ref()).font(font).color(color)
}

/// A layer filling its parent, for stacking paint.
pub fn layer() -> El {
    el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
}

fn inset_top(alpha: f32) -> Shadow {
    Shadow {
        y: 1.0,
        color: Color::WHITE.alpha(alpha),
        inset: true,
        ..Shadow::default()
    }
}

/// Solid surfaces for dialogs, the detail panel and the palette.
pub fn overlay_sheet(e: El) -> El {
    sheet_edges(e.fill(hex("#111422")))
}

pub fn sheet(e: El, blur: bool) -> El {
    let e = sheet_edges(e.fill(hex("#111422").alpha(if blur { 0.82 } else { 0.95 })));
    if blur { e.backdrop_blur(30.0) } else { e }
}

fn sheet_edges(e: El) -> El {
    e
        .border_gradient(1.0, Color::WHITE.alpha(0.2), Color::WHITE.alpha(0.05))
        .box_shadow(inset_top(0.14))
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
    let e = float_edges(e.fill(hex("#1a1e34").alpha(if blur { 0.62 } else { 0.94 })));
    if blur { e.backdrop_blur(18.0) } else { e }
}

/// Menus and toasts have a short fade even when Rune mounts them without explicit travel.
pub fn floating_overlay(e: El) -> El {
    overlay_fade(float_edges(e.fill(hex("#1a1e34"))))
}

pub fn overlay_fade(e: El) -> El {
    let fade = Curve::linear(0.12);
    e.transition(Transition::opacity()).transition_motion(fade, fade)
}

fn float_edges(e: El) -> El {
    e
        .border(1.0, Color::WHITE.alpha(0.1))
        .box_shadow(inset_top(0.16))
        .shadow(18.0, 40.0, shade(0.55))
}

/// Cards on the work surface.
pub fn tile(e: El) -> El {
    e.fill(hex("#0a0d1e").alpha(0.42))
        .gradient(Color::WHITE.alpha(0.075), Color::WHITE.alpha(0.035))
        .border(1.0, Color::WHITE.alpha(0.07))
        .box_shadow(inset_top(0.13))
}

/// The selected row or tab.
pub fn lit(e: El) -> El {
    e.gradient(Color::WHITE.alpha(0.13), Color::WHITE.alpha(0.07))
        .border(1.0, Color::WHITE.alpha(0.07))
        .box_shadow(inset_top(0.2))
        .shadow(10.0, 30.0, shade(0.45))
}

/// Inputs.
pub fn well(e: El) -> El {
    e.fill(shade(0.34))
        .border(1.0, line_strong())
        .box_shadow(Shadow {
            y: 2.0,
            blur: 6.0,
            color: shade(0.35),
            inset: true,
            ..Shadow::default()
        })
        .focus_ring(2.0, 2.0, strom().alpha(0.7))
}

/// Brushed chrome for the one primary action. `size` places the texture as the web does
/// (`background-size: 220%`, `background-position: 40% 55%`).
pub fn chrome(art: Option<&Art>, size: [f32; 2], radius: f32) -> Vec<El> {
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
            (0.0, Color::WHITE.alpha(0.8)),
            (0.55, hex("#e8eefa").alpha(0.62)),
            (1.0, Color::WHITE.alpha(0.78)),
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

pub fn wordmark(art: Option<&Art>, width: f32) -> El {
    let height = (width * 656.0 / 2808.0).round();
    match art.and_then(Art::wordmark) {
        Some(pixels) => el()
            .size(width, height)
            .pixels_fit(pixels, rune::SurfaceFit::Fit)
            .label("Zack")
            .role("img"),
        None => el()
            .size(width, height)
            .center()
            .child(label("ZACK", TextStyle::new(height, 700.0).mono(), silber())), // i18n-ignore: wordmark fallback
    }
}

pub fn keycap(value: &str) -> El {
    el().px(5.0)
        .min_w(18.0)
        .h(18.0)
        .center()
        .radius(5.0)
        .fill(Color::WHITE.alpha(0.07))
        .border(1.0, Color::WHITE.alpha(0.1))
        .child(if value == "⌘" {
            rune::icon(&crate::icons::COMMAND, 11.0).color(text_2())
        } else {
            label(value, KEY, text_2())
        })
}

pub fn shortcut(key: &str, action: &str) -> El {
    rune::row()
        .center_y()
        .gap(6.0)
        .children(key.split(' ').map(keycap))
        .child(label(action, META, text_3()))
}

pub fn mod_key() -> &'static str {
    if cfg!(target_os = "macos") { "⌘" } else { "Ctrl" } // i18n-ignore: key name
}

fn fnv(text: &str) -> u32 {
    let mut value: u32 = 2166136261;
    for unit in text.encode_utf16() {
        value = (value ^ u32::from(unit)).wrapping_mul(16777619);
    }
    value >> 11
}

pub fn project_hue(data: Option<&Snapshot>, project: &Project) -> Color {
    if let Some(color) = project.color.as_deref().and_then(rune::color::hex) {
        return color;
    }
    if let Some(parent) = project.parent_id.as_ref().and_then(|id| {
        data.and_then(|d| d.projects.iter().find(|p| &p.id == id))
    }) {
        return project_hue(data, parent);
    }
    if project.tier.as_deref() == Some("firma") {
        return silber();
    }
    hex(BEADS[fnv(&project.slug) as usize % BEADS.len()])
}

pub fn actor_hue(actor: &Actor) -> Color {
    actor
        .color
        .as_deref()
        .and_then(rune::color::hex)
        .unwrap_or_else(|| hex(BEADS[fnv(&actor.handle) as usize % BEADS.len()]))
}

pub fn bead(color: Color, size: f32) -> El {
    el().size(size, size)
        .radius(size / 2.0)
        .fill(color)
        .shadow(0.0, size * 1.2, color.alpha(0.55))
}

/// A person's initial on their hue, or the shimmering spark of an agent.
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
            .radius(size * 0.3)
            .center()
            .conic_gradient([0.5, 0.5], 210f32.to_radians(), schimmer_stops())
            .label(actor.display().to_string())
            .child(
                el().size(size - 3.0, size - 3.0)
                    .radius(size * 0.3 - 1.0)
                    .fill(ink())
                    .center()
                    .child(rune::icon(&crate::icons::SPARK, size * 0.55).color(text_1())),
            );
    }
    let hue = actor_hue(actor);
    let initial: String = actor.name.chars().next().unwrap_or('?').to_uppercase().collect();
    el().size(size, size)
        .radius(size / 2.0)
        .center()
        .fill(hue.alpha(0.85))
        .radial_gradient(
            [0.35, 0.25],
            size,
            [(0.0, Color::WHITE.alpha(0.35)), (1.0, Color::WHITE.alpha(0.0))],
        )
        .border(1.5, hue.mix(Color::WHITE, 0.45))
        .shadow(0.0, 10.0, hue.alpha(0.35))
        .child(label(initial, TextStyle::new(size * 0.42, 650.0), Color::WHITE))
}

/// The state ring before a task: its status at a glance.
pub fn ring(task: &Task, size: f32, finishing: bool) -> El {
    let base = el().size(size, size).radius(size / 2.0).center();
    if finishing || task.status == Status::Done {
        return base
            .gradient(hex("#ffffff"), hex("#aeb8cc"))
            .border_gradient(1.0, Color::WHITE, hex("#7d889c"))
            .shadow(0.0, 10.0, hex("#9fc0ff").alpha(0.7))
            .child(label("✓", TextStyle::new(size * 0.62, 700.0), on_chrome()));
    }
    if task.blocker.is_some() {
        let bar = || el().size(2.0, size * 0.36).radius(1.0).fill(bernstein());
        return base
            .border(1.6, bernstein())
            .child(rune::row().gap(2.5).center().child(bar()).child(bar()));
    }
    match task.status {
        Status::Draft => base.border(1.6, Color::WHITE.alpha(0.45)).border_dash(2.5, 2.5),
        Status::Review => base
            .border(1.6, glut())
            .child(el().size(size * 0.32, size * 0.32).radius(size).fill(glut())),
        Status::Doing if task.for_agent() => base
            .conic_gradient([0.5, 0.5], 210f32.to_radians(), schimmer_stops())
            .child(el().size(size - 3.2, size - 3.2).radius(size).fill(hex("#0b0e1c"))),
        Status::Doing => base
            .border(1.6, strom())
            .shadow(0.0, 10.0, strom().alpha(0.55))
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
        _ => base.border(1.6, Color::WHITE.alpha(0.5)),
    }
}

/// One day block of the "Heute" progress strip.
pub fn day_block(task: Option<&Task>) -> El {
    let block = el().size(13.0, 13.0).radius(3.5);
    let Some(task) = task else {
        return block
            .gradient(hex("#ffffff"), hex("#b7c1d4"))
            .shadow(0.0, 6.0, hex("#9fc0ff").alpha(0.5));
    };
    if task.blocker.is_some() {
        return block.fill(bernstein().alpha(0.45));
    }
    match task.status {
        Status::Doing => block.fill(hex("#6289ea")),
        Status::Review => block.fill(glut().alpha(0.4)),
        _ => block.fill(Color::WHITE.alpha(0.08)).border(1.0, Color::WHITE.alpha(0.06)),
    }
}

/// Three ascending bars for easy, hard and big.
pub fn weight_bars(weight: Option<&str>, color: Color) -> El {
    let lit = match weight {
        Some("big") => 3,
        Some("hard") => 2,
        _ => 1,
    };
    let mut bars = rune::row().h(10.0).gap(1.5).items_end();
    for index in 0..3 {
        let height = 4.0 + index as f32 * 3.0;
        bars = bars.child(el().size(2.0, height).radius(1.0).fill(if index < lit {
            color
        } else {
            color.alpha(0.3)
        }));
    }
    bars
}

/// The work surface: "glass-smoke", darker towards the bottom.
pub fn smoke(e: El, vibrancy: bool) -> El {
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
    e.fill(hex("#090b18").alpha(if vibrancy { 0.58 } else { 0.42 }))
        .border_sides([0.0, 1.0, 0.0, 0.0], Color::WHITE.alpha(0.07))
}

/// The light under the glass: the backdrop photo with an ember glow at the bottom left and
/// cobalt from the top. Over native vibrancy only the lights remain, as tints.
pub fn backdrop(art: Option<&Art>, photo: bool) -> Vec<El> {
    let mut layers = Vec::new();
    if photo {
        if let Some(pixels) = art.and_then(Art::backdrop) {
            layers.push(layer().pixels_fit(pixels, rune::SurfaceFit::Fill).opacity(0.92));
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bead_hues_match_the_web_hash() {
        // The web screenshots show these beads for the seed projects.
        let pick = |slug: &str| BEADS[fnv(slug) as usize % BEADS.len()];
        assert_eq!(pick("farnquadrat"), "#6f9dff");
        assert_eq!(pick("moorfalter"), "#6f9dff");
        assert_eq!(pick("aktenfink"), "#6f9dff");
        assert_eq!(pick("morgenfeld"), "#5fd4f5");
    }
}
