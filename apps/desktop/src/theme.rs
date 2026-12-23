//! Liquid glass over the brand's liquid chrome, light or dark. Tokens follow the web app's
//! `styles.css`; the numbers behind them are the approved "Mix" design's.
//!
//! Three things carry the look: the liquid chrome under everything (`backdrop`), glass that
//! refracts it (`pane`, `gfx.rs`), and brushed-metal keys (`key_face`), where the one that is
//! recommended or releases something wears the chrome itself (`chrome`). The interface has no
//! colour of its own: amber says that work is going on, the signal red that somebody waits for you.
//! The plain surface leaves all of it out: flat white or flat black, a hairline around each pane,
//! and the main key in full ink.
//! Every colour below reads the look, so a view never asks which one is on. Classic has its own
//! module: each function here hands over to it while Classic is on.

use crate::api::{Actor, Project, Snapshot, Status, Task};
use rune::{Color, Curve, Easing, El, Pixels, PixelsWrap, Shadow, TextStyle, Transition, el, text};
use serde::{Deserialize, Serialize};
use std::f32::consts::PI;
use std::cell::Cell;

pub(crate) mod classic;

/// How the app looks on this device, as on the web (`apps/web/src/settings/view.ts`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    /// Like the device, and with it when it changes.
    #[default]
    Auto,
    Light,
    Dark,
}

impl Appearance {
    /// The old "glut" and anything unknown follow the device.
    pub fn parse(value: &str) -> Self {
        match value {
            "dark" => Self::Dark,
            "light" => Self::Light,
            _ => Self::Auto,
        }
    }

    pub fn color_scheme(self) -> rune::ColorScheme {
        match self {
            Self::Auto => rune::ColorScheme::System,
            Self::Dark => rune::ColorScheme::Dark,
            Self::Light => rune::ColorScheme::Light,
        }
    }

    /// Whether this choice is dark on a device that is (`system_dark`) or is not.
    pub fn is_dark(self, system_dark: bool) -> bool {
        match self {
            Self::Auto => system_dark,
            Self::Dark => true,
            Self::Light => false,
        }
    }
}

/// What `views::Look::of` settled for the frame that is being drawn: the look, and what
/// "Ansicht anpassen" chose. Every window draws on one thread.
#[derive(Clone, Copy)]
struct Shown {
    dark: bool,
    classic: bool,
    flat: bool,
    density: crate::view::Density,
    accent: crate::view::Accent,
    refracts: bool,
}

thread_local! {
    static SHOWN: Cell<Shown> = const { Cell::new(Shown {
        dark: true,
        classic: false,
        flat: false,
        density: crate::view::Density::Standard,
        accent: crate::view::Accent::Standard,
        refracts: false,
    }) };
}

fn shown() -> Shown {
    SHOWN.with(Cell::get)
}

/// Once per frame, before anything is drawn. `refracts` says whether the window can draw glass
/// (`views::Look::blur`), for the sheets that are built without a look at hand.
pub fn settle(view: &crate::view::View, dark: bool, refracts: bool) {
    let classic = view.design == crate::view::Design::Classic;
    let flat = view.shown_surface(dark) == crate::view::Surface::Plain;
    SHOWN.with(|shown| shown.set(Shown { dark, classic, flat, density: view.density, accent: view.accent, refracts }));
}

/// Whether the look on screen is the dark one.
pub fn dark() -> bool {
    shown().dark
}

/// Whether Classic is on screen. What differs asks here; everything else is one code.
pub fn is_classic() -> bool {
    shown().classic
}

/// Whether the surface on screen is the plain one: nothing shines through and nothing shines.
pub fn flat() -> bool {
    shown().flat
}

/// Classic's own glass, smoked and dark: chrome, glows and deep grounds are only there.
pub fn smoked() -> bool {
    let shown = shown();
    shown.classic && shown.dark && !shown.flat
}

/// A height or a gap of the page's content at the chosen density. The bar, the rail, the desks
/// and the text keep their size.
pub fn roomy(points: f32) -> f32 {
    match shown().density {
        crate::view::Density::Compact => (points * 0.8).round(),
        crate::view::Density::Standard => points,
        crate::view::Density::Airy => (points * 1.24).round(),
    }
}

/// The chosen accent's ink on this look and what it tints metal with.
fn accent() -> Option<(Color, Color)> {
    let [on_dark, on_light, metal] = shown().accent.tones()?;
    Some((hex(pick(on_dark, on_light)), hex(metal)))
}

/// A light on the polished key, in the accent's metal.
fn tinted(light: Color) -> Color {
    accent().map_or(light, |(_, metal)| light.mix(metal, 0.8))
}

/// A value for each look.
pub fn pick<T>(dark: T, light: T) -> T {
    if self::dark() { dark } else { light }
}

pub const FONTS: &[&[u8]] = &[
    include_bytes!("../assets/fonts/InstrumentSans.ttf"),
    include_bytes!("../assets/fonts/GeistMono.ttf"),
];
pub const FAMILIES: (&str, &str) = ("Instrument Sans", "Geist Mono"); // i18n-ignore: font family names

const CHROME_JPG: &[u8] = include_bytes!("../assets/images/chrome.jpg");
const LIQUID_JPG: &[u8] = include_bytes!("../assets/images/liquid.jpg");
/// Classic's light under the glass.
const BACKDROP_JPG: &[u8] = include_bytes!("../assets/images/backdrop-wide.jpg");
const BACKDROP_DAY_JPG: &[u8] = include_bytes!("../assets/images/backdrop-wide-light.jpg");
const BRUSHED_PNG: &[u8] = include_bytes!("../assets/images/brushed.png");
const WORDMARK_PNG: &[u8] = include_bytes!("../assets/images/wordmark-chrome.png");
pub const ICON_PNG: &[u8] = include_bytes!("../assets/icon/icon-512.png");

// Type. Sizes and leading follow the web scale; tracking is in points.
pub const PAGE: TextStyle = TextStyle::new(21.0, 650.0).lh(27.0).tracking(-0.45);
pub const PANEL: TextStyle = TextStyle::new(22.5, 650.0).lh(27.0).tracking(-0.5);
pub const CARD: TextStyle = TextStyle::new(25.0, 650.0).lh(29.0).tracking(-0.6);
/// A card's question where the window has the height for it.
pub const CARD_TALL: TextStyle = TextStyle::new(31.0, 650.0).lh(35.5).tracking(-0.75);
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

/// What the page looks like behind a glass pane, solid: for anything that has to cover it.
pub fn ink() -> Color {
    if is_classic() { return classic::ink(); }
    hex(if flat() { pick("#000000", "#ffffff") } else { pick("#1c1f25", "#eef1f5") })
}
pub fn text_1() -> Color {
    if is_classic() { return classic::text_1(); }
    hex(pick("#f1f2f4", "#17181b"))
}
// The quieter inks hold 4.5:1 on the glass over the brightest and the darkest chrome.
pub fn text_2() -> Color {
    if is_classic() { return classic::text_2(); }
    hex(pick("#b4b8bf", "#41454c"))
}
pub fn text_3() -> Color {
    if is_classic() { return classic::text_3(); }
    hex(pick("#a3a7af", "#565a62"))
}
/// An agent at work, as text.
pub fn agent_ink() -> Color {
    if is_classic() { return classic::agent_ink(); }
    text_2()
}
/// Text on chrome, which is bright in both looks; the plain light look's main key is dark.
pub fn on_chrome() -> Color {
    if is_classic() { return classic::on_chrome(); }
    hex(if flat() { pick("#0d0f14", "#ffffff") } else { "#0d0f14" })
}
/// The accent: the chosen one, else ink itself (Classic: its blue). It marks focus, links,
/// what is switched on and a ticked box.
pub fn strom() -> Color {
    accent().map_or_else(|| if is_classic() { classic::strom() } else { text_1() }, |(ink, _)| ink)
}
/// Text on a surface filled with the accent.
pub fn on_strom() -> Color {
    if is_classic() && accent().is_none() { return on_chrome(); }
    hex(pick("#131417", "#ffffff"))
}
/// The signal: it waits for you, or it burns.
pub fn glut() -> Color {
    if is_classic() { return classic::glut(); }
    hex(pick("#ff8d68", "#b8380c"))
}
/// The signal as text.
pub fn glut_ink() -> Color {
    if is_classic() { return classic::glut_ink(); }
    hex(pick("#ff8d68", "#a5330a"))
}
/// The lamp: work is going on.
pub fn lamp() -> Color {
    if is_classic() { return classic::bernstein(); }
    hex(pick("#ffc04a", "#eea21a"))
}
/// The lamp as text: standing still, a warning that is not urgent.
pub fn bernstein() -> Color {
    if is_classic() { return classic::bernstein(); }
    hex(pick("#f0bd62", "#7d4f06"))
}
pub fn minze() -> Color {
    if is_classic() { return classic::minze(); }
    hex(pick("#7fd0ae", "#22694d"))
}
pub fn silber() -> Color {
    if is_classic() { return classic::silber(); }
    hex(pick("#c8cbd1", "#5f636b"))
}
/// What tints and hairlines are mixed from: white on the dark look, ink on the light one.
pub fn contrast() -> Color {
    if is_classic() { return classic::contrast(); }
    pick(Color::WHITE, hex("#17181b"))
}
pub fn fill_1() -> Color {
    if is_classic() { return classic::fill_1(); }
    contrast().alpha(pick(0.065, 0.055))
}
pub fn fill_2() -> Color {
    if is_classic() { return classic::fill_2(); }
    contrast().alpha(pick(0.12, 0.1))
}
pub fn line() -> Color {
    if is_classic() { return classic::line(); }
    contrast().alpha(pick(0.09, 0.1))
}
pub fn line_strong() -> Color {
    if is_classic() { return classic::line_strong(); }
    contrast().alpha(pick(0.17, 0.17))
}
/// Shadows and dimming; lighter on the light look.
pub fn shade(alpha: f32) -> Color {
    if is_classic() { return classic::shade(alpha); }
    pick(Color::BLACK.alpha(alpha), hex("#17181b").alpha(alpha * 0.4))
}
/// The scrim under a drawer or a dialog.
pub fn scrim(alpha: f32) -> Color {
    if is_classic() { return classic::scrim(alpha); }
    hex("#0a0b0d").alpha(alpha * pick(0.8, 0.5))
}
/// Dialogs, the detail panel and the palette.
pub fn sheet_fill() -> Color {
    if is_classic() { return classic::sheet_fill(); }
    hex(if flat() { pick("#111113", "#ffffff") } else { pick("#272a30", "#f7f8fa") })
}
/// Menus, toasts and things held while dragging.
pub fn popover() -> Color {
    if is_classic() { return classic::popover(); }
    hex(if flat() { pick("#19191b", "#ffffff") } else { pick("#30333a", "#fbfbfd") })
}
/// A card of the plain looks.
fn card() -> Color {
    hex(pick("#0d0d0e", "#ffffff"))
}
/// A quiet lane behind columns of cards.
pub fn lane() -> Color {
    if is_classic() { return classic::lane(); }
    contrast().alpha(pick(0.035, 0.03))
}
/// Under a block of code.
pub fn code_ground() -> Color {
    if smoked() { shade(0.42) } else { contrast().alpha(0.05) }
}
/// Under the segments of a switch.
pub fn groove() -> Color {
    if smoked() { shade(0.3) } else { fill_1() }
}
/// Under the segment or the tab that is on; `glass` is how much light it takes on dark glass.
pub fn chosen(glass: f32) -> Color {
    if flat() && !is_classic() { return fill_2(); }
    contrast().alpha(pick(if flat() { glass - 0.02 } else { glass }, 0.1))
}
/// A deep ground under something urgent.
pub fn glut_deep() -> Color {
    if is_classic() { return classic::glut_deep(); }
    pick(hex("#48271b"), hex("#fbe2d8"))
}
/// Lets a chain hand its element to a look-aware helper (`.apply(|e| chrome_drop(e, …))`).
pub trait Apply {
    fn apply(self, f: impl FnOnce(El) -> El) -> El;
}

impl Apply for El {
    fn apply(self, f: impl FnOnce(El) -> El) -> El {
        f(self)
    }
}

/// A badge or a done mark: a drop of ink.
pub fn chrome_drop(e: El, bottom: &str, glow: f32, glow_alpha: f32) -> El {
    if is_classic() { return classic::chrome_drop(e, bottom, glow, glow_alpha); }
    e.fill(strom())
}

/// A ticked checkbox's face.
pub fn checked_fill() -> Color {
    if is_classic() { return classic::checked_fill(); }
    strom()
}

/// Mermaid diagrams in the wiki, in the web's colours (`apps/web/src/wiki/editor/mermaid.ts`).
pub fn diagram_style(max_width: f32) -> rune_mermaid::DiagramStyle {
    if is_classic() { return classic::diagram_style(max_width); }
    let mut style = rune_mermaid::DiagramStyle::neutral(dark());
    style.max_width = max_width;
    style.text = text_1();
    style.muted = text_2();
    // Edge labels stand on this colour, on top of the line: it has to be solid.
    style.surface = over_ground(fill_1());
    style.surface_border = line();
    style
}

/// A translucent tint as it looks on the page, solid.
fn over_ground(tint: Color) -> Color {
    ink().mix(tint.alpha(1.0), tint.a)
}

/// A chip's ground in its colour.
pub fn wash(glass: Color, color: Color) -> Color {
    if smoked() { return glass; }
    color.alpha(pick(0.16, 0.1))
}

const BEADS: [&str; 6] = ["#a78bfa", "#6f9dff", "#ff8fb1", "#c8e870", "#5fd4f5", "#62e6b4"];

/// Bundled images, decoded once on Rune's image thread.
pub struct Art {
    _cache: rune::ImageCache,
    chrome: rune::Image,
    liquid: rune::Image,
    backdrop: rune::Image,
    backdrop_day: rune::Image,
    brushed: rune::Image,
    wordmark: rune::Image,
}

impl Art {
    pub fn load(waker: rune::Waker) -> Self {
        let cache = rune::ImageCache::new(waker);
        Self {
            chrome: cache.load(CHROME_JPG),
            liquid: cache.load(LIQUID_JPG),
            backdrop: cache.load(BACKDROP_JPG),
            backdrop_day: cache.load(BACKDROP_DAY_JPG),
            brushed: cache.load(BRUSHED_PNG),
            wordmark: cache.load(WORDMARK_PNG),
            _cache: cache,
        }
    }
    /// How many images have decoded, so the view redraws as each one lands.
    pub fn loaded(&self) -> usize {
        [&self.chrome, &self.liquid, &self.backdrop, &self.backdrop_day, &self.brushed, &self.wordmark]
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
    pub fn liquid(&self) -> Option<&Pixels> {
        Self::ready(&self.liquid)
    }
    pub fn backdrop(&self) -> Option<&Pixels> {
        Self::ready(pick(&self.backdrop, &self.backdrop_day))
    }
    pub fn brushed(&self) -> Option<&Pixels> {
        Self::ready(&self.brushed)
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

// Glass, as light meets it. A pane refracts and blurs the liquid chrome behind it (`gfx.rs`)
// and catches light on its edges:
// - a crisp line just inside the top edge and fainter ones at the sides and the foot;
// - a hairline ring, so the edge holds over bright chrome;
// - two soft inner washes, bright from the top and the bottom, that give the pane thickness;
// - a wide drop shadow, because it floats.

/// What a sheet of glass is used for: it decides how much of the chrome comes through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glass {
    /// A pane of the page, the capsule in the bar, the shelf.
    Pane,
    /// A card on the pile: more of the glass's own body, so it stands in front.
    Card,
    /// A dialog, a menu, a notice: hardly any of the chrome, because it covers a page of text.
    Sheet,
}

impl Glass {
    /// The glass's body colour and how much of it covers what is behind.
    pub fn body(self) -> (Color, f32) {
        match self {
            Self::Pane => pick((hex("#14171f"), 0.56), (Color::WHITE, 0.52)),
            Self::Card => pick((hex("#1d212a"), 0.7), (Color::WHITE, 0.68)),
            Self::Sheet => pick((hex("#22262f"), 0.88), (Color::WHITE, 0.86)),
        }
    }

    /// The same body for the lens (`gfx.rs`), which mixes light itself: what it veils the chrome
    /// with, in linear light and a little over white on the light look, and how much of it.
    pub fn veil(self) -> ([f32; 3], f32) {
        let (body, amount) = self.body();
        match (dark(), self) {
            (true, _) => ([body.r, body.g, body.b], amount),
            (false, Self::Pane) => ([1.13, 1.16, 1.26], 0.46),
            (false, Self::Card) => ([1.18, 1.19, 1.22], 0.64),
            (false, Self::Sheet) => ([1.03, 1.035, 1.05], 0.86),
        }
    }
}

fn inset(x: f32, y: f32, blur: f32, spread: f32, color: Color) -> Shadow {
    Shadow { x, y, blur, spread, color, inset: true, ..Shadow::default() }
}

/// How strongly an edge catches the light.
fn gleam(alpha: f32) -> Color {
    Color::WHITE.alpha(alpha * pick(0.22, 1.0))
}

/// The light on a pane's edges, painted over what the pane holds.
fn edges(radius: f32) -> El {
    layer()
        .key("glass-edge")
        .inert()
        .radius(radius)
        .border(1.0, Color::WHITE.alpha(pick(0.1, 0.72)))
        .box_shadow(inset(0.0, 1.5, 1.0, -0.5, gleam(1.0)))
        .box_shadow(inset(1.0, 0.0, 1.0, -0.5, gleam(0.8)))
        .box_shadow(inset(0.0, -1.0, 1.0, -0.5, gleam(0.8)))
        .box_shadow(inset(0.0, 14.0, 26.0, -18.0, gleam(0.9)))
        .box_shadow(inset(0.0, -18.0, 30.0, -22.0, gleam(0.9)))
}

/// A sheet of glass with `content` behind its edges. `blur` is false where the window cannot
/// refract (the CPU path, *Reduce transparency*): then the pane is solid.
pub fn pane(e: El, kind: Glass, radius: f32, blur: bool, content: impl IntoIterator<Item = El>) -> El {
    if is_classic() {
        // The same children in the same places, so nothing on the page is new to the window
        // after a switch.
        let e = e.radius(radius).child(layer().inert()).children(content).child(layer().inert());
        return match kind {
            Glass::Pane => classic::tile(e),
            Glass::Card | Glass::Sheet => classic::sheet(e, false),
        };
    }
    if flat() {
        let e = e.radius(radius);
        let e = match kind {
            Glass::Pane => e,
            Glass::Card => contact(e),
            Glass::Sheet => off_page(e),
        };
        let ground = match kind {
            Glass::Pane => ink(),
            Glass::Card => card(),
            Glass::Sheet => sheet_fill(),
        };
        return e
            .child(layer().radius(radius).fill(ground).inert())
            .children(content)
            .child(layer().radius(radius).border(1.0, line()).inert());
    }
    let (body, amount) = kind.body();
    let drop = |y: f32, blur: f32, spread: f32, color: Color| Shadow { y, blur, spread, color, ..Shadow::default() };
    let ground = if blur {
        layer().effect(crate::gfx::GLASS).effect_data([kind as u8 as f32, 0.0, 0.0, 0.0])
            .effect_fallback(ink().mix(body, amount))
            .radius(radius)
            .inert()
    } else {
        layer().radius(radius).fill(ink().mix(body, amount)).inert()
    };
    e.radius(radius)
        .box_shadow(drop(1.0, 1.0, 0.0, shade(0.2)))
        .box_shadow(drop(18.0, 40.0, -22.0, pick(Color::BLACK.alpha(0.9), hex("#17181b").alpha(0.5))))
        .child(ground)
        .children(content)
        .child(edges(radius))
}

/// The soft, short shadow under a card on white. On black a hairline carries the edge.
fn contact(e: El) -> El {
    if dark() { return e; }
    e.box_shadow(Shadow { y: 1.0, blur: 2.0, color: Color::BLACK.alpha(0.05), ..Shadow::default() })
        .box_shadow(Shadow { y: 6.0, blur: 18.0, spread: -6.0, color: Color::BLACK.alpha(0.12), ..Shadow::default() })
}

/// The shadow under a plain sheet or menu, which covers a page of text.
fn off_page(e: El) -> El {
    e.box_shadow(Shadow { y: 12.0, blur: 36.0, spread: -8.0, color: Color::BLACK.alpha(pick(0.7, 0.2)), ..Shadow::default() })
}

/// The lower edge of a card that lies under the first one, `depth` cards down.
pub fn under_card(e: El, depth: usize) -> El {
    if flat() && (dark() || !is_classic()) {
        return e.fill(if is_classic() { classic::card() } else { card() }).border(1.0, line());
    }
    let (body, amount) = Glass::Card.body();
    e.fill(body.alpha(amount * if depth == 1 { 0.75 } else { 0.5 }))
        .border(1.0, Color::WHITE.alpha(pick(0.1, 0.6)))
        .shadow(3.0, 10.0, shade(0.2))
}

/// Strong ease-out for anything that enters or leaves: it starts fast, so the surface answers
/// the moment it is asked for, and lands softly (`cubic-bezier(0.23, 1, 0.32, 1)`).
pub const EASE_OUT: Easing = Easing::cubic(0.23, 1.0, 0.32, 1.0);

/// Surfaces for dialogs, the detail panel and the palette: the thickest glass. Like every pane it
/// refracts the chrome, not the page under it, so text on it stays readable and nothing pops
/// while its overlay fades.
pub fn overlay_sheet(e: El) -> El {
    if is_classic() { return classic::overlay_sheet(e); }
    if flat() { return off_page(e.fill(sheet_fill()).border(1.0, line())); }
    lifted(thick(e, sheet_fill()), 40.0, 90.0, -24.0)
}

fn thick(e: El, solid: Color) -> El {
    if !shown().refracts {
        return e.fill(solid);
    }
    e.effect(crate::gfx::GLASS)
        .effect_data([Glass::Sheet as u8 as f32, 0.0, 0.0, 0.0])
        .effect_fallback(solid)
        .effect_backdrop(true)
        .effect_applies_opacity(true)
}

pub fn sheet(e: El, blur: bool) -> El {
    if is_classic() { return classic::sheet(e, blur); }
    overlay_sheet(e)
}

/// The floating pill and in-page indicators.
pub fn float(e: El, blur: bool) -> El {
    if is_classic() { return classic::float(e, blur); }
    if flat() { return off_page(e.fill(popover()).border(1.0, line_strong())); }
    lifted(thick(e, popover()), 18.0, 40.0, -10.0)
}

/// A solid piece of glass off the page: a rim, a catch light, a sheen and its shadow.
fn lifted(e: El, y: f32, blur: f32, spread: f32) -> El {
    e.linear_gradient(
        PI,
        [
            (0.0, Color::WHITE.alpha(pick(0.06, 0.9))),
            (0.4, Color::WHITE.alpha(pick(0.015, 0.25))),
            (1.0, Color::TRANSPARENT),
        ],
    )
    .border_gradient(1.0, Color::WHITE.alpha(pick(0.24, 1.0)), pick(Color::WHITE.alpha(0.07), hex("#17181b").alpha(0.14)))
    .box_shadow(inset(0.0, 1.0, 0.0, 0.0, Color::WHITE.alpha(pick(0.14, 1.0))))
    .box_shadow(Shadow { blur: 0.0, spread: 1.0, color: pick(Color::BLACK.alpha(0.5), hex("#17181b").alpha(0.07)), ..Shadow::default() })
    .box_shadow(Shadow { y, blur, spread, color: pick(Color::BLACK.alpha(0.75), hex("#17181b").alpha(0.34)), ..Shadow::default() })
}

/// Menus and toasts: they materialise, a short fade with a slight grow, even when Rune mounts
/// them without explicit travel. Under Reduce Motion Rune drops the grow and keeps the fade.
pub fn floating_overlay(e: El) -> El {
    if is_classic() { return classic::floating_overlay(e); }
    float(e, false).transition(Transition::scale(0.97)).transition_motion(
        Curve::tween_proportional(0.18, EASE_OUT),
        Curve::tween_proportional(0.13, EASE_OUT),
    )
}

/// The fade of an overlay (a scrim, a dialog's layer): quick on the way in, quicker out, and
/// reversible halfway.
pub fn overlay_fade(e: El) -> El {
    e.transition(Transition::opacity()).transition_motion(
        Curve::tween_proportional(0.16, EASE_OUT),
        Curve::tween_proportional(0.12, EASE_OUT),
    )
}

/// Cards inside a pane: a thinner sheet lying on the glass.
pub fn tile(e: El) -> El {
    if is_classic() { return classic::tile(e); }
    if flat() { return e.fill(card()).border(1.0, line()); }
    e.fill(Color::WHITE.alpha(pick(0.05, 0.46)))
        .border_gradient(1.0, Color::WHITE.alpha(pick(0.14, 0.95)), pick(Color::WHITE.alpha(0.05), hex("#17181b").alpha(0.08)))
        .box_shadow(inset(0.0, 1.0, 0.0, 0.0, Color::WHITE.alpha(pick(0.05, 0.8))))
        .shadow(2.0, 6.0, shade(0.12))
}

/// The selected row or tab.
pub fn lit(e: El) -> El {
    if is_classic() { return classic::lit(e); }
    if flat() { return e.fill(fill_2()); }
    e.fill(contrast().alpha(pick(0.1, 0.07))).border(1.0, contrast().alpha(pick(0.09, 0.08)))
}

/// Inputs. The focus ring lies inside the field's edge, so a dialog or list that scrolls (and
/// clips) never cuts it.
pub fn well(e: El) -> El {
    if is_classic() { return classic::well(e); }
    let e = e.fill(contrast().alpha(0.05))
        .border(1.0, line())
        .hover_border(line_strong())
        .focus_ring(2.0, -2.0, strom().alpha(0.7));
    if flat() { return e; }
    e.box_shadow(inset(0.0, 1.0, 2.0, 0.0, Color::BLACK.alpha(pick(0.3, 0.12))))
}

// Metal. A key is a brushed plate, milled from one piece: lit along its top edge, two points
// thick at the foot, and it goes down when pressed.

fn brushed(art: Option<&Art>, radius: f32, strength: f32) -> Option<El> {
    let grain = art.and_then(Art::brushed)?;
    Some(layer().inert().radius(radius).pixels_tile(grain, [420.0, 210.0]).opacity(strength))
}

/// The raised lens of brushed metal under the open place in the bar.
pub fn metal_lens(art: Option<&Art>, radius: f32) -> Vec<El> {
    if flat() { return vec![layer().inert().radius(radius).fill(fill_2())]; }
    let plate = layer()
        .inert()
        .radius(radius)
        .gradient(hex(pick("#4a4d54", "#ffffff")), hex(pick("#2a2c30", "#dfe2e7")))
        .border(1.0, hex("#80848c").alpha(pick(0.3, 0.2)))
        .box_shadow(inset(0.0, 1.0, 0.0, 0.0, Color::WHITE.alpha(pick(0.34, 1.0))))
        .box_shadow(Shadow { y: 3.0, blur: 9.0, spread: -3.0, color: Color::BLACK.alpha(0.55), ..Shadow::default() });
    std::iter::once(plate).chain(brushed(art, radius, pick(0.14, 0.12))).collect()
}

/// A key's face, `chrome` for the recommended one. Put it first in the key; `pressed` takes the
/// thickness away while the key is down.
pub fn key_face(art: Option<&Art>, size: [f32; 2], radius: f32, chrome: bool) -> Vec<El> {
    if flat() {
        let plate = layer().inert().radius(radius);
        return vec![if chrome { plate.fill(strom()) } else { plate.fill(fill_1()).border(1.0, line()) }];
    }
    let foot = hex(if chrome { pick("#8d929c", "#9da2ab") } else { pick("#08090a", "#a9adb5") });
    let solid = |y: f32| Shadow { y, color: foot, ..Shadow::default() };
    let plate = layer()
        .inert()
        .radius(radius)
        .box_shadow(Shadow { y: 8.0, blur: 14.0, spread: -8.0, color: Color::BLACK.alpha(0.55), ..Shadow::default() })
        .box_shadow(solid(2.0))
        .box_shadow(solid(1.0));
    let gleam = layer()
        .inert()
        .radius(radius)
        .border(1.0, hex("#80848c").alpha(0.18))
        .box_shadow(inset(0.0, 1.0, 0.0, 0.0, Color::WHITE.alpha(if chrome { 1.0 } else { pick(0.34, 1.0) })));
    if chrome {
        return std::iter::once(plate.fill(hex("#e4eaf7"))).chain(chrome_texture(art, size, radius)).chain([gleam]).collect();
    }
    let plate = plate.gradient(hex(pick("#474a50", "#fdfdfe")), hex(pick("#2a2c30", "#dcdfe4")));
    std::iter::once(plate).chain(brushed(art, radius, pick(0.2, 0.16))).chain([gleam]).collect()
}

/// The brand's chrome, lit from the top left so a label on it stays readable.
fn chrome_texture(art: Option<&Art>, size: [f32; 2], radius: f32) -> Vec<El> {
    let mut layers = Vec::new();
    if let Some(pixels) = art.and_then(Art::chrome) {
        let width = size[0] * 3.0;
        let height = width / 2.0;
        let place = [(size[0] - width) * 0.32, (size[1] - height) * 0.38, width, height];
        layers.push(layer().inert().radius(radius).pixels_wrap(pixels, place, PixelsWrap::Mirror));
    }
    layers.push(layer().inert().radius(radius).linear_gradient(
        PI,
        [(0.0, tinted(Color::WHITE).alpha(0.78)), (1.0, tinted(Color::WHITE).alpha(0.52))],
    ));
    layers
}

/// Chrome for the one primary action.
pub fn chrome(art: Option<&Art>, size: [f32; 2], radius: f32) -> Vec<El> {
    if is_classic() { return classic::chrome(art, size, radius); }
    key_face(art, size, radius, true)
}

/// A chrome button face with room for a label on top.
pub fn chrome_face(art: Option<&Art>, width: f32, height: f32) -> El {
    if is_classic() { return classic::chrome_face(art, width, height); }
    let radius = (height * 0.36).min(15.0);
    el().size(width, height).radius(radius).center().children(chrome(art, [width, height], radius))
}

/// The round chrome orb with a highlight.
pub fn orb(art: Option<&Art>, size: f32) -> El {
    if is_classic() { return classic::orb(art, size); }
    if flat() { return el().size(size, size).radius(size / 2.0).center().fill(strom()); }
    el().size(size, size)
        .radius(size / 2.0)
        .center()
        .children(chrome(art, [size * 1.6, size * 1.6], size / 2.0))
        .child(layer().inert().radius(size / 2.0).radial_gradient(
            [0.32, 0.25],
            size * 0.7,
            [(0.0, Color::WHITE.alpha(0.9)), (1.0, Color::WHITE.alpha(0.0))],
        ))
}

pub fn wordmark(art: Option<&Art>, width: f32) -> El {
    if !dark() || flat() {
        return block_wordmark(width, text_1());
    }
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

/// The ZACK block letters as on the web (`apps/web/src/ui/Wordmark.tsx`), in one colour for
/// the plain looks: 7 × 7 blocks with a little gap, letters a kern apart.
const GLYPHS: [[&str; 7]; 4] = [
    ["#######", "#######", "....###", "..###..", "###....", "#######", "#######"],
    ["..###..", ".#####.", "##...##", "##...##", "#######", "##...##", "##...##"],
    [".######", "#######", "##.....", "##.....", "##.....", "#######", ".######"],
    ["##...##", "##..##.", "##.##..", "####...", "##.##..", "##..##.", "##...##"],
];

fn block_wordmark(width: f32, color: Color) -> El {
    // On whole pixels, so every block and gap is the same size; small blocks touch.
    let block = (width / (4.0 * 7.0 + 3.0 * 1.2)).floor().max(1.0);
    let pitch = if block < 6.0 { block } else { (block * 1.14).round() };
    let kern = (pitch * 1.2).round();
    let drawn = 4.0 * 7.0 * pitch + 3.0 * kern - (pitch - block);
    let height = 7.0 * pitch - (pitch - block);
    let left = ((width - drawn) / 2.0).floor().max(0.0);
    let mut mark = el().size(width, height).label("Zack").role("img"); // i18n-ignore: brand name
    let mut x0 = left;
    for glyph in GLYPHS {
        for (r, line) in glyph.iter().enumerate() {
            for (c, cell) in line.chars().enumerate() {
                if cell == '#' {
                    let x = x0 + c as f32 * pitch;
                    let y = r as f32 * pitch;
                    mark = mark.child(el().pin(Some(x), Some(y), None, None).size(block, block).radius(block * 0.16).fill(color));
                }
            }
        }
        x0 += 7.0 * pitch + kern;
    }
    mark
}

pub fn keycap(value: &str) -> El {
    el().px(5.0)
        .min_w(18.0)
        .h(18.0)
        .center()
        .radius(5.0)
        .fill(contrast().alpha(0.07))
        .border(1.0, contrast().alpha(0.1))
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

pub fn bead(color: Color, size: f32) -> El {
    if is_classic() { return classic::bead(color, size); }
    el().size(size, size).radius(size / 2.0).fill(color)
}

/// A person's initial in a quiet disc, or an agent's quiet tile with the robot, as the web's
/// `Avatar`: the shape says person or agent, the desk below says what they do.
pub fn avatar(actor: Option<&Actor>, size: f32) -> El {
    if is_classic() { return classic::avatar(actor, size); }
    let Some(actor) = actor else {
        return el()
            .size(size, size)
            .radius(size / 2.0)
            .border(1.0, line_strong())
            .border_dash(2.0, 3.0);
    };
    let face = el()
        .size(size, size)
        .center()
        .fill(contrast().alpha(pick(0.13, 0.1)))
        .label(actor.display().to_string());
    if actor.agent() {
        return face.radius(size * 0.3).child(rune::icon(&crate::icons::BOT, size * 0.56).color(text_1()));
    }
    let initial: String = actor.name.chars().next().unwrap_or('?').to_uppercase().collect();
    face.radius(size / 2.0).child(label(initial, TextStyle::new(size * 0.46, 600.0), text_1()))
}

/// The state ring before a task: its status at a glance. A lamp burns in what is being worked
/// on, what stands still is dashed, what is done is a filled drop.
pub fn ring(task: &Task, size: f32, finishing: bool) -> El {
    if is_classic() { return classic::ring(task, size, finishing); }
    let base = el().size(size, size).radius(size / 2.0).center();
    if finishing || task.status == Status::Done {
        return base.fill(text_1()).child(rune::icon(&crate::icons::CHECK, size * 0.74).color(hex(pick("#131417", "#ffffff"))));
    }
    if task.blocked() {
        return base.border(1.6, text_2()).border_dash(3.2, 2.6);
    }
    match task.status {
        Status::Draft => base.border(1.4, text_3().alpha(0.7)).border_dash(1.4, 2.6),
        Status::Review => base
            .border(1.8, text_1())
            .child(el().size(size * 0.34, size * 0.34).radius(size).fill(text_1())),
        Status::Doing => base
            .border(1.8, text_1())
            .child(el().size(size * 0.5, size * 0.5).radius(size).fill(lamp())),
        _ => base.border(1.7, text_2()),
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

/// A quiet capsule control (a ghost button, a chip): a tint, one hairline and a catch light.
pub fn capsule(e: El) -> El {
    if is_classic() { return classic::capsule(e); }
    if flat() {
        return e.fill(fill_1()).hover_fill(fill_2()).press_fill(contrast().alpha(0.14)).border(1.0, line()).hover_border(line_strong());
    }
    e.fill(Color::WHITE.alpha(pick(0.06, 0.5)))
        .hover_fill(Color::WHITE.alpha(pick(0.12, 0.85)))
        .press_fill(contrast().alpha(0.12))
        .border(1.0, line())
        .hover_border(line_strong())
        .box_shadow(inset(0.0, 1.0, 0.0, 0.0, Color::WHITE.alpha(pick(0.07, 0.9))))
}

/// The liquid chrome under the glass: the brand's texture, softly blurred and toned down so
/// that glass and text rule and the metal only shimmers through.
pub fn backdrop(art: Option<&Art>) -> Vec<El> {
    if flat() { return Vec::new(); }
    let mut layers = vec![layer().fill(hex(pick("#1b1e25", "#dfe4ec")))];
    if let Some(pixels) = art.and_then(Art::liquid) {
        layers.push(layer().pixels_fit(pixels, rune::SurfaceFit::Fill));
    }
    let tint = pick(
        [hex("#101217").alpha(0.6), hex("#090a0d").alpha(0.8)],
        [hex("#e9edf2").alpha(0.5), hex("#d6dce4").alpha(0.66)],
    );
    layers.push(layer().gradient(tint[0], tint[1]));
    layers
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::{Accent, Choices, View};

    fn show(design: &str, surface: &str, dark: bool, accent: Accent) {
        let view = Choices::parse(&format!(r#"{{"design":"{design}","surface":"{surface}"}}"#)).view();
        settle(&View { accent, ..view }, dark, true);
    }

    /// `top` as the window lays it over `ground`: on the encoded values, as CSS does.
    fn over(ground: Color, top: Color) -> [f32; 3] {
        let encode = |v: f32| if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
        [(ground.r, top.r), (ground.g, top.g), (ground.b, top.b)]
            .map(|(under, ink)| encode(under) + (encode(ink) - encode(under)) * top.a)
    }

    fn laid(ground: Color, top: Color) -> Color {
        let part = |v: f32| (v * 255.0).round() as u8;
        let [r, g, b] = over(ground, top);
        hex(&format!("#{:02x}{:02x}{:02x}", part(r), part(g), part(b)))
    }

    fn contrast_of(ground: Color, ink: Color) -> f32 {
        let (a, b) = (classic::luminance(ground), classic::luminance(laid(ground, ink)));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// Everything that is read stands at 4.5:1 or more on `ground` and on a tint over it.
    fn readable(ground: Color, tints: &[Color], place: &str) {
        for ground in std::iter::once(ground).chain(tints.iter().map(|tint| laid(ground, *tint))) {
            for (name, ink) in [
                ("text_1", text_1()), ("text_2", text_2()), ("text_3", text_3()),
                ("glut_ink", glut_ink()), ("bernstein", bernstein()), ("agent_ink", agent_ink()), ("strom", strom()),
            ] {
                let ratio = contrast_of(ground, ink);
                assert!(ratio >= 4.5, "{name} on {place}: {ratio:.2}");
            }
        }
    }

    #[test]
    fn plain_surfaces_and_classics_day_are_readable_with_every_accent() {
        for (design, dark, grounds) in [
            ("glass", false, ["#ffffff", "#ffffff"]),
            ("glass", true, ["#000000", "#0d0d0e"]),
            ("classic", false, ["#ffffff", "#ffffff"]),
            ("classic", true, ["#000000", "#101010"]),
        ] {
            for accent in Accent::ALL {
                show(design, "plain", dark, accent);
                let place = format!("{design} plain dark={dark} {accent:?}");
                assert_eq!(ink(), hex(grounds[0]), "{place}");
                let tints = [fill_1(), if design == "glass" { fill_2() } else { contrast().alpha(pick(0.08, 0.06)) }];
                for ground in [ink(), hex(grounds[1]), sheet_fill(), popover()] {
                    readable(ground, &tints, &place);
                }
                if design == "classic" { readable(classic::deep(), &tints, &place); }
                for ink in [on_chrome(), on_chrome().alpha(0.82), on_strom()] {
                    let ratio = contrast_of(strom(), ink);
                    assert!(ratio >= 4.5, "main key, {place}: {ratio:.2}");
                }
            }
        }
        for accent in Accent::ALL {
            show("classic", "glass", false, accent);
            // The deepest blue of `backdrop-wide-light.jpg`, and a black screen behind the window
            // where the system draws the material (`views::classic::window`).
            for (behind, name) in [(hex("#93aefb"), "fire"), (laid(Color::BLACK, Color::WHITE.alpha(0.7)), "black screen")] {
                let tint = contrast().alpha(0.06);
                readable(laid(behind, Color::WHITE.alpha(classic::DAY_PAGE)), &[tint], &format!("day page over {name}, {accent:?}"));
                let rail = laid(behind, Color::WHITE.alpha(classic::DAY_RAIL));
                for (what, ink) in [("text_1", text_1()), ("text_2", text_2()), ("text_3", text_3())] {
                    for ground in [rail, laid(rail, tint)] {
                        let ratio = contrast_of(ground, ink);
                        assert!(ratio >= 4.5, "{what} on the day rail over {name}: {ratio:.2}");
                    }
                }
            }
            assert!(contrast_of(strom(), on_chrome()) >= 4.5, "main key by day, {accent:?}");
        }
    }

    #[test]
    fn the_plain_surface_shows_no_metal_and_no_light() {
        for dark in [false, true] {
            show("glass", "plain", dark, Accent::Standard);
            assert!(flat() && !smoked() && backdrop(None).is_empty());
            assert_eq!((metal_lens(None, 8.0).len(), key_face(None, [90.0, 40.0], 8.0, true).len()), (1, 1));
            show("classic", "plain", dark, Accent::Standard);
            assert!(flat() && !smoked() && classic::backdrop(None, true).is_empty());
        }
        show("classic", "auto", false, Accent::Standard);
        assert!(flat(), "Classic in the light is plain unless glass was chosen");
        show("classic", "auto", true, Accent::Standard);
        assert!(smoked());
    }

    #[test]
    fn bead_hues_match_the_web_hash() {
        // The web screenshots show these beads for the seed projects.
        let pick = |slug: &str| BEADS[fnv(slug) as usize % BEADS.len()];
        assert_eq!(pick("farnquadrat"), "#6f9dff");
        assert_eq!(pick("glutbogen"), "#c8e870");
        assert_eq!(pick("tonregal"), "#ff8fb1");
        assert_eq!(pick("flockentakt"), "#c8e870");
    }
}
