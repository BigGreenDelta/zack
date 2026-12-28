//! A look: the few things a person chooses, and every colour that follows from them.
//!
//! [`Seeds`] in, [`Tokens`] out, in this order:
//! 1. The solid colours of a ready look, value by value (`theme.rs`).
//! 2. With glass, [`thin`] lets the surfaces through that lie over the system's material.
//! 3. [`readable`] moves each text colour until it reaches 4.5:1 on the worst surface it can land on,
//!    whatever wallpaper is behind the window.
//!
//! At glass 0 only step 1 runs, so a solid look is exactly its table.
use crate::theme::{Accent, Status, Theme, Tokens};
use rune::Color;
use std::cell::Cell;

/// What a person chooses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seeds {
    pub theme: Theme,
    pub accent: Accent,
    /// 0 is solid, 100 is as clear as text allows.
    pub glass: u8,
}

/// The material a system puts behind the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Behind {
    /// `NSVisualEffectView` with the HUD material. It lets about half of the light through.
    Mac,
    /// Windows 11 Acrylic. It brings its own tint too.
    Acrylic,
    /// A Wayland compositor blurs and tints nothing: a white wallpaper stays white.
    Blur,
}
impl Behind {
    pub const HERE: Behind = if cfg!(target_os = "macos") {
        Behind::Mac
    } else if cfg!(windows) {
        Behind::Acrylic
    } else {
        Behind::Blur
    };
    /// The darkest and the lightest the material gets over any wallpaper.
    pub fn span(self, dark: bool) -> [Color; 2] {
        let gray = |v: u8| Color::srgb_u8(v, v, v);
        match (self, dark) {
            (Behind::Blur, _) => [gray(0), gray(255)],
            // The HUD material, measured on macOS 26.7: 19 to 160 over black and white, 112 to 233 when
            // light. Behind another window it rests at 36 and 228.
            (Behind::Mac, true) => [gray(16), gray(164)],
            (Behind::Mac, false) => [gray(108), gray(237)],
            // Microsoft's recipe: 96 % luminosity and 15 to 50 % of #202020 or #F3F3F3.
            (Behind::Acrylic, true) => [gray(16), gray(110)],
            (Behind::Acrylic, false) => [gray(170), gray(255)],
        }
    }
}

/// The look on screen. Views read it like [`Tokens`].
#[derive(Clone, Debug)]
pub struct Look {
    pub seeds: Seeds,
    /// Each look remembers its own glass, in the order of [`Theme::ALL`].
    glass: [u8; 4],
    behind: Behind,
    solid: Tokens,
    clear: Tokens,
    /// Set by the frame that knows whether the system shows a material right now.
    shows: Cell<bool>,
}
impl std::ops::Deref for Look {
    type Target = Tokens;
    fn deref(&self) -> &Tokens {
        if self.shows.get() && self.seeds.glass > 0 {
            &self.clear
        } else {
            &self.solid
        }
    }
}
impl Look {
    /// How much glass a look has until somebody moves the slider.
    const fn glass_of(theme: Theme) -> u8 {
        match theme {
            Theme::Glass => 60,
            _ => 0,
        }
    }
    pub fn new(theme: Theme, accent: Accent) -> Self {
        Self::of(theme, accent, Theme::ALL.map(Self::glass_of), Behind::HERE)
    }
    fn of(theme: Theme, accent: Accent, glass: [u8; 4], behind: Behind) -> Self {
        let seeds = Seeds {
            theme,
            accent,
            glass: glass[theme as usize],
        };
        let solid = Tokens::new(theme, accent);
        Self {
            seeds,
            glass,
            behind,
            clear: thin(&solid, seeds.glass, behind),
            solid,
            shows: Cell::new(false),
        }
    }
    /// The same person's look with another theme, accent or strength.
    pub fn with(&self, theme: Theme, accent: Accent) -> Self {
        let next = Self::of(theme, accent, self.glass, self.behind);
        next.shows.set(self.shows.get());
        next
    }
    pub fn with_glass(&self, glass: u8) -> Self {
        let mut all = self.glass;
        all[self.seeds.theme as usize] = glass.min(100);
        let next = Self::of(self.seeds.theme, self.seeds.accent, all, self.behind);
        next.shows.set(self.shows.get());
        next
    }
    /// Every look at one strength, for pictures: scenes pick a theme of their own.
    pub fn with_glass_everywhere(&self, glass: u8) -> Self {
        let all = [glass.min(100); 4];
        Self::of(self.seeds.theme, self.seeds.accent, all, self.behind)
    }
    /// Whether the system shows a material behind this frame, and which.
    pub fn show(&self, behind: Option<Behind>) {
        self.shows.set(behind == Some(self.behind));
    }
    /// For pictures and tests of another system.
    pub fn pretend(&mut self, behind: Behind) {
        *self = Self::of(self.seeds.theme, self.seeds.accent, self.glass, behind);
    }

    /// `glass steel dark:40`: theme, accent, and the strengths somebody changed. Older versions
    /// read the first two words.
    pub fn parse(&self, text: &str) -> Self {
        let mut words = text.split_whitespace();
        let theme = words.next().and_then(Theme::parse);
        let accent = words.next().and_then(Accent::parse);
        let mut glass = self.glass;
        for (theme, n) in words.filter_map(|w| w.split_once(':')) {
            if let (Some(t), Ok(n)) = (Theme::parse(theme), n.parse::<u8>()) {
                glass[t as usize] = n.min(100);
            }
        }
        Self::of(
            theme.unwrap_or(self.seeds.theme),
            accent.unwrap_or(self.seeds.accent),
            glass,
            self.behind,
        )
    }
    pub fn text(&self) -> String {
        let accent = self.seeds.accent.name().to_lowercase();
        let mut out = format!("{} {accent}", self.seeds.theme.id());
        for (t, n) in Theme::ALL.into_iter().zip(self.glass) {
            if n != Self::glass_of(t) {
                out += &format!(" {}:{n}", t.id());
            }
        }
        out + "\n"
    }
}

// ── Colour sums, in sRGB like the renderer ─────────────────────────────────

fn encode(x: f32) -> f32 {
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
pub fn over(top: Color, below: Color) -> Color {
    blend(below, top, top.a)
}
pub fn contrast(a: Color, b: Color) -> f32 {
    // `Color` holds linear light.
    let lum = |c: Color| 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b + 0.05;
    let (a, b) = (lum(a), lum(b));
    a.max(b) / a.min(b)
}
/// The lowest contrast of `ink` on any of `grounds`.
pub fn worst(ink: Color, grounds: &[Color]) -> f32 {
    grounds
        .iter()
        .map(|g| contrast(ink, *g))
        .fold(21.0, f32::min)
}
/// `ink`, moved only as far as `least` needs: first to its most vivid, then towards white. On a light
/// look towards black, which keeps a colour vivid by itself. So orange stays orange.
pub fn readable(ink: Color, grounds: &[Color], least: f32, dark: bool) -> Color {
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

/// The tints at the clearest setting: over the whole window, then the panel's own on top of it.
fn clearest(behind: Behind, theme: Theme) -> (f32, f32) {
    match (behind, theme.is_dark()) {
        (Behind::Mac, true) => (0.68, 0.5),
        (Behind::Mac, false) => (0.6, 0.5),
        (Behind::Acrylic, true) => (0.55, 0.55),
        (Behind::Acrylic, false) => (0.35, 0.6),
        (Behind::Blur, true) => (0.8, 0.5),
        (Behind::Blur, false) => (0.8, 0.5),
    }
}

/// The solid look `s` over a system material.
pub fn thin(s: &Tokens, glass: u8, behind: Behind) -> Tokens {
    let mut t = *s;
    if glass == 0 {
        return t;
    }
    t.real = true;
    let k = f32::from(glass.min(100)) / 100.0;
    let least = |c: f32| 1.0 - k * (1.0 - c);
    let (window, pane) = clearest(behind, s.theme);
    let window = least(window);
    // A colour that was already a tint stays one.
    let veil = |c: Color, a: f32| if c.a < 1.0 { c } else { c.alpha(least(a)) };

    let b = &mut t.base;
    if s.ground.is_none() {
        b.canvas = s.canvas.alpha(window);
    }
    // The wallpaper brings its own light, so the steel under it goes deeper.
    let deep = |c: Color| blend(c, Color::BLACK, 0.6 * k);
    b.ground = s.ground.map(|g| g.map(|c| deep(c).alpha(window)));
    if s.theme.is_dark() {
        for fill in [&mut b.hover, &mut b.selected, &mut b.cursor] {
            if fill.a < 1.0 {
                fill.a *= 1.0 - 0.4 * k;
            }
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

    let grounds = surfaces(&t, behind);
    let dark = s.theme.is_dark();
    let text = |c: Color| readable(c, &grounds.text, TEXT, dark);
    let glyph = |c: Color| readable(c, &grounds.text, GLYPH, dark);
    let word = |c: Color| match text(c) {
        same if dark || same == c => same,
        _ => text(blend(c, richer(c), k)),
    };
    let status = |x: Status| Status {
        glyph: glyph(x.glyph),
        ink: word(x.ink),
        ..x
    };
    let b = &mut t.base;
    (b.ink, b.ink2, b.ink3) = (text(s.ink), text(s.ink2), text(s.ink3));
    b.idle = glyph(s.idle);
    b.needs = status(s.needs);
    b.working = status(s.working);
    b.blocked = status(s.blocked);
    b.done = status(s.done);
    t.accent.ink = text(s.accent.ink);
    t.accent.mark = glyph(s.accent.mark);
    t
}

/// Every colour text can lie on, over the darkest and the lightest the material gets.
pub struct Grounds {
    pub text: Vec<Color>,
}
pub fn surfaces(t: &Tokens, behind: Behind) -> Grounds {
    let mut text = Vec::new();
    for end in behind.span(t.theme.is_dark()) {
        let window = match t.ground {
            Some([a, b]) => vec![over(a, end), over(b, end)],
            None => vec![over(t.canvas, end)],
        };
        for w in window {
            let panel = over(t.panel, w);
            let recess = over(t.recess, panel);
            let [top, bottom] = t.card();
            let cards = [over(top, recess), over(bottom, recess)];
            let mut on = vec![
                w,
                panel,
                recess,
                over(t.overlay, panel),
                over(t.drawer, panel),
            ];
            on.push(over(t.overlay, w));
            on.extend(cards);
            for g in on {
                text.push(g);
                for x in [t.hover, t.selected, t.cursor, t.control, t.field, t.track] {
                    text.push(over(x, g));
                }
            }
        }
    }
    Grounds { text }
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

    #[test]
    fn text_on_glass_reads_over_any_wallpaper() {
        each(|t, behind, name| {
            let g = surfaces(t, behind);
            for ink in inks(t) {
                let c = worst(ink, &g.text);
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
                let c = worst(glyph, &g.text);
                assert!(c >= 3.0, "{name}: {glyph:?} {c}");
            }
        });
    }
    /// The span is only a corner. Grey, red and blue wallpapers lie between them.
    #[test]
    fn what_lies_between_black_and_white_is_no_worse() {
        each(|t, behind, name| {
            let [low, high] = behind.span(t.theme.is_dark());
            for wall in [0x808080, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0x00FFFF] {
                let end = readable_mix(low, high, Color::srgb(wall));
                let w = over(t.ground.map_or(t.canvas, |g| g[0]), end);
                for g in [w, over(t.panel, w)] {
                    for ink in inks(t) {
                        let c = contrast(ink, g);
                        assert!(c >= 4.5, "{name} on {wall:06x}: {c}");
                    }
                }
            }
        });
    }
    /// `wall` squeezed into the span of a material.
    fn readable_mix(low: Color, high: Color, wall: Color) -> Color {
        let ch = |l: f32, h: f32, w: f32| {
            let (l, h) = (encode(l), encode(h));
            ((l + (h - l) * encode(w)) * 255.0).round() as u8
        };
        Color::srgb_u8(
            ch(low.r, high.r, wall.r),
            ch(low.g, high.g, wall.g),
            ch(low.b, high.b, wall.b),
        )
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
        for behind in BEHIND {
            for theme in Theme::ALL {
                for accent in Accent::ALL {
                    let table = format!("{:?}", Tokens::new(theme, accent));
                    // At 0 even a system that could show glass changes nothing.
                    let mut look = Look::new(theme, accent).with_glass(0);
                    look.pretend(behind);
                    look.show(Some(behind));
                    assert_eq!(format!("{:?}", *look), table);
                    // And neither does a strength the system cannot show.
                    let look = look.with_glass(100);
                    look.show(None);
                    assert_eq!(format!("{:?}", *look), table);
                }
            }
        }
    }
    #[test]
    fn a_look_survives_the_file_and_a_broken_one_harms_nothing() {
        let look = Look::new(Theme::Light, Accent::Cobalt).with_glass(35);
        assert_eq!(look.text(), "light cobalt light:35\n");
        let base = Look::new(Theme::Dark, Accent::Steel);
        let back = base.parse(&look.text());
        assert_eq!(back.seeds, look.seeds);
        // Another theme has its own strength, and the way back finds the old one.
        assert_eq!(back.with(Theme::Dark, Accent::Steel).seeds.glass, 0);
        let there = back.with(Theme::Glass, Accent::Steel);
        assert_eq!(there.with(Theme::Light, Accent::Steel).seeds.glass, 35);
        // The file of an older version, and nonsense.
        assert_eq!(base.parse("glass ember").seeds.theme, Theme::Glass);
        for text in ["", "x", "dark steel dark:", "dark steel dark:999 :: a:b"] {
            assert_eq!(base.parse(text).seeds, base.seeds, "{text}");
        }
    }
}
