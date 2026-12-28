//! A look: theme, accent, and how much of the desktop shines through.
//!
//! At glass 0 every colour is the value of its table (`theme.rs`). Above, [`thin`] makes the surfaces
//! tints over what the system blurs behind the window, and [`readable`] moves each text colour until
//! it reaches 4.5:1 on the worst surface over the worst wallpaper.
use crate::theme::{Accent, Status, Theme, Tokens};
use file::{Entry, Shelf};
use rune::Color;
use std::cell::Cell;
use std::path::Path;
use std::sync::Arc;

mod derive;
pub mod file;
pub use derive::accent;

/// What the system puts behind the window.
#[derive(Clone, Copy, Debug)]
enum Behind {
    /// `NSVisualEffectView` with the HUD material.
    Mac,
    Acrylic,
    /// A Wayland desktop blurs and tints nothing: a white wallpaper stays white.
    Blur,
}
impl Behind {
    const HERE: Behind = if cfg!(target_os = "macos") {
        Behind::Mac
    } else if cfg!(windows) {
        Behind::Acrylic
    } else {
        Behind::Blur
    };
    /// The darkest and the lightest grey it gets over any wallpaper, then our tints at the clearest:
    /// over the window, and the panel's own on top of it.
    fn material(self, dark: bool) -> ([u8; 2], f32, f32) {
        match (self, dark) {
            // Measured on macOS 26.7 over black and white.
            (Behind::Mac, true) => ([16, 164], 0.68, 0.5),
            (Behind::Mac, false) => ([108, 237], 0.6, 0.5),
            // Microsoft's recipe: 96 % luminosity and 15 to 50 % of #202020 or #F3F3F3.
            (Behind::Acrylic, true) => ([16, 110], 0.55, 0.55),
            (Behind::Acrylic, false) => ([170, 255], 0.35, 0.6),
            (Behind::Blur, _) => ([0, 255], 0.8, 0.5),
        }
    }
}

/// The look on screen. Views read it like [`Tokens`].
#[derive(Clone, Debug)]
pub struct Look {
    /// 0 is solid, 100 is as clear as text allows.
    pub glass: u8,
    solid: Tokens,
    clear: Tokens,
    /// Set by every frame: the system shows its material right now.
    shows: Cell<bool>,
    /// The file it comes from. None is one of the four themes.
    pub file: Option<Arc<Entry>>,
    pub shelf: Arc<Shelf>,
    /// The accent of the four themes, while a file brings its own.
    pub family: Accent,
}
impl std::ops::Deref for Look {
    type Target = Tokens;
    fn deref(&self) -> &Tokens {
        if self.shows.get() {
            &self.clear
        } else {
            &self.solid
        }
    }
}
impl Look {
    pub fn new(theme: Theme, accent: Accent) -> Self {
        let solid = Tokens::new(theme, accent);
        Self {
            glass: 0,
            clear: solid,
            solid,
            shows: Cell::new(false),
            file: None,
            shelf: Shelf::read(None).into(),
            family: accent,
        }
        .theme(theme)
    }
    fn with(&self, solid: Tokens, glass: u8) -> Self {
        Self {
            glass,
            clear: thin(&solid, glass, Behind::HERE),
            solid,
            ..self.clone()
        }
    }
    pub fn theme(&self, theme: Theme) -> Self {
        let glass = if theme == Theme::Glass { 60 } else { 0 };
        let mut look = self.with(Tokens::new(theme, self.family), glass);
        look.file = None;
        look
    }
    pub fn from_file(&self, e: Arc<Entry>) -> Self {
        let mut look = self.with(e.paint, e.sheet.glass.min(100));
        look.file = Some(e);
        look
    }
    pub fn with_accent(&self, accent: Accent) -> Self {
        let Some(e) = &self.file else {
            let mut look = self.with(Tokens::new(self.theme, accent), self.glass);
            look.family = accent;
            return look;
        };
        self.with(derive::derive(&e.sheet, accent), self.glass)
    }
    pub fn with_glass(&self, glass: u8) -> Self {
        self.with(self.solid, glass.min(100))
    }
    /// Reads the folder of looks again. A changed file shows at once, a broken one changes nothing.
    pub fn read(&self, dir: &Path) -> Self {
        let shelf = Shelf::read(Some(dir));
        let now = self.file.as_ref().and_then(|old| {
            let new = shelf.find(&old.id)?;
            (new.sheet != old.sheet).then_some(new)
        });
        let mut look = now.map_or_else(|| self.clone(), |e| self.from_file(e));
        look.shelf = shelf.into();
        look
    }
    /// The file to send to somebody, with accent and glass as they are now.
    pub fn sheet(&self) -> Option<String> {
        let mut sheet = self.file.as_ref()?.sheet.clone();
        (sheet.accent, sheet.glass) = (self.accent_name.reference(), self.glass);
        toml::to_string(&sheet).ok()
    }
    pub fn show(&self, on: bool) {
        self.shows.set(on);
    }
    /// `glass steel 40` or `evening - 40`. Older versions wrote and read the first two words.
    pub fn parse(&self, text: &str) -> Self {
        let mut words = text.split_whitespace();
        let id = words.next().unwrap_or_default();
        let look = match self.shelf.find(id) {
            Some(e) => self.from_file(e),
            None => self.theme(Theme::parse(id).unwrap_or(self.theme)),
        };
        let look = match words.next().and_then(Accent::parse) {
            Some(accent) => look.with_accent(accent),
            None => look,
        };
        match words.next().and_then(|n| n.parse().ok()) {
            Some(glass) => look.with_glass(glass),
            None => look,
        }
    }
    pub fn text(&self) -> String {
        let (mut accent, mut glass) = (self.accent_name.text(), self.glass.to_string());
        let Some(e) = &self.file else {
            return format!("{} {accent} {glass}\n", self.theme.id());
        };
        // What the file says itself is left to the file, or it could not be edited any more.
        if self.accent_name == e.paint.accent_name {
            accent = "-".into();
        }
        if self.glass == e.sheet.glass.min(100) {
            glass = "-".into();
        }
        format!("{} {accent} {glass}\n", e.id)
    }
}

// ── Colour sums, in sRGB like the renderer ─────────────────────────────────

pub(crate) fn encode(x: f32) -> f32 {
    if x <= 0.0031308 {
        x * 12.92
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}
fn blend(a: Color, b: Color, k: f32) -> Color {
    let ch = |a: f32, b: f32| ((encode(a) * (1.0 - k) + encode(b) * k) * 255.0).round() as u8;
    Color::srgb_u8(ch(a.r, b.r), ch(a.g, b.g), ch(a.b, b.b))
}
/// `top` with its alpha on an opaque `below`.
fn over(top: Color, below: Color) -> Color {
    blend(below, top, top.a)
}
/// The lowest contrast of `ink` on any of `grounds`.
fn worst(ink: Color, grounds: &[Color]) -> f32 {
    let ink = ink.luminance() + 0.05;
    let on = grounds.iter().map(|g| g.luminance() + 0.05);
    on.map(|g| ink.max(g) / ink.min(g)).fold(21.0, f32::min)
}
/// `ink`, moved only as far as `least` needs: first to its most vivid, then towards white. On a light
/// look towards black, which keeps a colour vivid by itself. So orange stays orange.
fn readable(ink: Color, grounds: &[Color], least: f32, dark: bool) -> Color {
    let end = Color::srgb(if dark { 0xFFFFFF } else { 0x000000 });
    let peak = encode(ink.r).max(encode(ink.g)).max(encode(ink.b));
    let up = |x: f32| (encode(x) / peak.max(0.01) * 255.0).round() as u8;
    let vivid = if dark {
        Color::srgb_u8(up(ink.r), up(ink.g), up(ink.b))
    } else {
        ink
    };
    let steps = |a: Color, b: Color| (0..=50).map(move |n| blend(a, b, n as f32 / 50.0));
    steps(ink, vivid)
        .chain(steps(vivid, end))
        .find(|c| worst(*c, grounds) >= least)
        .unwrap_or(end)
}

/// Half way to the fullest colour of the same hue. Dark brown on a light look reads as black, a
/// richer brown does not. Only half, or "blocked" would turn into the amber of "working".
fn richer(c: Color) -> Color {
    let all = [encode(c.r), encode(c.g), encode(c.b)];
    let hi = all.iter().fold(0.0, |a: f32, b| a.max(*b));
    let lo = all.iter().fold(1.0, |a: f32, b| a.min(*b));
    let full = all.map(|x| ((x - lo) / (hi - lo).max(0.01) * hi * 255.0).round() as u8);
    blend(c, Color::srgb_u8(full[0], full[1], full[2]), 0.5)
}

// ── Glass ──────────────────────────────────────────────────────────────────

/// A little above 4.5 and 3, because the screen rounds.
const TEXT: f32 = 4.55;
const GLYPH: f32 = 3.05;

/// The solid look `s` over a material of the system.
fn thin(s: &Tokens, glass: u8, behind: Behind) -> Tokens {
    let mut t = *s;
    if glass == 0 {
        return t;
    }
    t.real = true;
    let dark = s.theme.is_dark();
    let k = f32::from(glass) / 100.0;
    let least = |c: f32| 1.0 - k * (1.0 - c);
    let (_, window, pane) = behind.material(dark);
    // A colour that was already a tint stays one.
    let veil = |c: Color, a: f32| if c.a < 1.0 { c } else { c.alpha(least(a)) };

    let b = &mut t.base;
    // The wallpaper brings its own light, so the steel over it goes deeper.
    let deep = |c: Color| blend(c, Color::BLACK, 0.6 * k).alpha(least(window));
    match s.ground {
        Some(g) => b.ground = Some(g.map(deep)),
        None => b.canvas = s.canvas.alpha(least(window)),
    }
    if dark {
        for fill in [&mut b.hover, &mut b.selected, &mut b.cursor] {
            fill.a *= 1.0 - 0.4 * k;
        }
    }
    b.panel = s.panel.alpha(s.panel.a + k * (pane - s.panel.a));
    b.recess = veil(s.recess, 0.35);
    b.elevated = veil(s.elevated, 0.6);
    b.field = veil(s.field, 0.6);
    b.control = veil(s.control, 0.6);
    b.track = veil(s.track, 0.6);
    b.overlay = veil(s.overlay, 0.82);
    b.drawer = veil(s.drawer, 0.9);
    b.group = s.group.alpha(0.0);

    settle(&mut t, behind, k);
    t
}

/// Every ink and glyph moves until it reads on the worst surface. `k` is how clear the glass is.
fn settle(t: &mut Tokens, behind: Behind, k: f32) {
    let dark = t.theme.is_dark();
    let grounds = surfaces(t, behind);
    let text = |c: Color| readable(c, &grounds, TEXT, dark);
    let glyph = |c: Color| readable(c, &grounds, GLYPH, dark);
    let status = |x: Status| {
        let ink = text(x.ink);
        let ink = if dark || ink == x.ink {
            ink
        } else {
            text(blend(x.ink, richer(x.ink), k))
        };
        Status {
            glyph: glyph(x.glyph),
            ink,
            ..x
        }
    };
    let b = &mut t.base;
    for ink in [&mut b.ink, &mut b.ink2, &mut b.ink3, &mut t.accent.ink] {
        *ink = text(*ink);
    }
    for mark in [&mut b.idle, &mut t.accent.mark] {
        *mark = glyph(*mark);
    }
    for word in [&mut b.needs, &mut b.working, &mut b.blocked, &mut b.done] {
        *word = status(*word);
    }
}

/// Every colour text can lie on, over the darkest and the lightest the material gets.
fn surfaces(t: &Tokens, behind: Behind) -> Vec<Color> {
    let mut all = Vec::new();
    for end in behind.material(t.theme.is_dark()).0 {
        let end = Color::srgb_u8(end, end, end);
        for window in t.ground.unwrap_or([t.canvas; 2]) {
            let w = over(window, end);
            let panel = over(t.panel, w);
            let recess = over(t.recess, panel);
            let cards = t.card().map(|c| over(c, recess));
            let (menu, side) = (over(t.overlay, panel), over(t.drawer, panel));
            for g in [w, panel, recess, menu, side, over(t.overlay, w)]
                .into_iter()
                .chain(cards)
            {
                let fills = [t.hover, t.selected, t.cursor, t.control, t.field, t.track];
                all.push(g);
                all.extend(fills.map(|x| over(x, g)));
                all.push(over(t.accent.tint, g));
            }
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEHIND: [Behind; 3] = [Behind::Mac, Behind::Acrylic, Behind::Blur];

    /// Every ready look, accent, system and strength.
    fn each(mut f: impl FnMut(&Tokens, Behind, String)) {
        for behind in BEHIND {
            for theme in Theme::ALL {
                for accent in Accent::ALL {
                    for glass in [1, 5, 25, 50, 60, 75, 100] {
                        let t = thin(&Tokens::new(theme, accent), glass, behind);
                        f(
                            &t,
                            behind,
                            format!("{behind:?} {theme:?} {accent:?} {glass}"),
                        );
                    }
                }
            }
        }
    }
    fn inks(t: &Tokens) -> [Color; 8] {
        [
            t.ink,
            t.ink2,
            t.ink3,
            t.needs.ink,
            t.working.ink,
            t.blocked.ink,
            t.done.ink,
            t.accent.ink,
        ]
    }

    pub fn reads(t: &Tokens, on: &[Color], name: &str) {
        for ink in inks(t) {
            let c = worst(ink, on);
            assert!(c >= 4.5, "{name}: {ink:?} {c}");
        }
        for glyph in [
            t.idle,
            t.accent.mark,
            t.needs.glyph,
            t.working.glyph,
            t.blocked.glyph,
            t.done.glyph,
        ] {
            let c = worst(glyph, on);
            assert!(c >= 3.0, "{name}: {glyph:?} {c}");
        }
    }
    #[test]
    fn text_on_glass_reads_over_any_wallpaper() {
        each(|t, behind, name| reads(t, &surfaces(t, behind), &name));
    }
    /// Orange means "somebody needs you", so it has to stay a strong orange.
    #[test]
    fn orange_stays_orange_on_glass() {
        each(|t, _, name| {
            let solid = Tokens::new(t.theme, Accent::Steel).needs;
            let turn = |a: Color, b: Color| {
                let d = (hue(a) - hue(b)).abs();
                d.min(360.0 - d)
            };
            assert!(turn(t.needs.glyph, solid.glyph) < 8.0, "{name}");
            assert!(turn(t.needs.ink, solid.ink) < 8.0, "{name}");
            for (c, least) in [(t.needs.glyph, 0.5), (t.needs.ink, 0.33)] {
                let vivid = 1.0 - encode(c.b) / encode(c.r);
                assert!(vivid > least, "{name}: {c:?} is pale ({vivid})");
            }
        });
    }
    /// "At risk" and "Off track" are read by their colour too, at every strength.
    #[test]
    fn status_colours_stay_colours_on_glass() {
        let strong = |c: Color| {
            let all = [encode(c.r), encode(c.g), encode(c.b)];
            1.0 - all.iter().fold(1.0, |a: f32, b| a.min(*b))
                / all.iter().fold(0.0, |a, b| b.max(a))
        };
        each(|t, _, name| {
            let s = Tokens::new(t.theme, Accent::Steel);
            for (now, solid) in [
                (t.needs, s.needs),
                (t.working, s.working),
                (t.blocked, s.blocked),
                (t.done, s.done),
            ] {
                for (now, solid) in [(now.ink, solid.ink), (now.glyph, solid.glyph)] {
                    let kept = strong(now) / strong(solid);
                    assert!(kept > 0.6, "{name}: {solid:?} became {now:?}, {kept}");
                }
            }
        });
    }
    /// A meaning colour gives up lightness, never its hue.
    #[test]
    fn meanings_stay_apart_on_glass() {
        each(|t, _, name| {
            let hues = [t.needs, t.working, t.done].map(|s| hue(s.ink));
            for (a, b) in [(0, 1), (1, 2), (0, 2)] {
                let d = (hues[a] - hues[b]).abs();
                assert!(d.min(360.0 - d) > 12.0, "{name}: {hues:?}");
            }
            // The same hue: blocked is the quiet one of the two.
            let spread = |c: Color| {
                let all = [encode(c.r), encode(c.g), encode(c.b)];
                all.iter().fold(0.0, |a: f32, b| a.max(*b))
                    - all.iter().fold(1.0, |a: f32, b| a.min(*b))
            };
            let (quiet, loud) = (spread(t.blocked.ink), spread(t.working.ink));
            assert!(quiet < 0.85 * loud, "{name}: {quiet} next to {loud}");
            let solid = spread(Tokens::new(t.theme, Accent::Steel).blocked.ink);
            assert!(quiet > 0.9 * solid, "{name}: {quiet}, solid {solid}");
        });
    }
    fn hue(c: Color) -> f32 {
        let (r, g, b) = (encode(c.r), encode(c.g), encode(c.b));
        let (hi, lo) = (r.max(g).max(b), r.min(g).min(b));
        assert!(hi - lo > 0.05, "a grey has no meaning: {c:?}");
        let h = if hi == r {
            (g - b) / (hi - lo)
        } else if hi == g {
            2.0 + (b - r) / (hi - lo)
        } else {
            4.0 + (r - g) / (hi - lo)
        };
        (h * 60.0).rem_euclid(360.0)
    }

    #[test]
    fn solid_is_the_table_value_for_value() {
        for theme in Theme::ALL {
            for accent in Accent::ALL {
                let table = format!("{:?}", Tokens::new(theme, accent));
                let look = Look::new(theme, accent);
                // A strength this window cannot show changes nothing, and neither does 0 that it can.
                assert_eq!(format!("{:?}", *look.with_glass(100)), table);
                let none = look.with_glass(0);
                none.show(true);
                assert_eq!(format!("{:?}", *none), table);
            }
        }
    }
    #[test]
    fn a_look_survives_the_file_and_a_broken_one_harms_nothing() {
        let base = Look::new(Theme::Dark, Accent::Steel);
        let look = Look::new(Theme::Light, Accent::Cobalt).with_glass(35);
        assert_eq!(look.text(), "light cobalt 35\n");
        assert_eq!(base.parse(&look.text()).text(), look.text());
        for (text, same) in [
            ("glass ember", "glass ember 60\n"),
            ("light", "light steel 0\n"),
            ("", "dark steel 0\n"),
            ("x y z", "dark steel 0\n"),
            ("dark steel 999", "dark steel 0\n"),
            ("dark steel 200", "dark steel 100\n"),
        ] {
            assert_eq!(base.parse(text).text(), same, "{text}");
        }
    }
}
