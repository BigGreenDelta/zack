//! From a few values to every colour.
//!
//! [`derive`] works a look out of its file, [`contrast`] makes any look quieter or stronger, [`thin`]
//! lets the desktop through. All three end in [`settle`]: whatever they did, text has 4.5:1 on the
//! worst surface it can land on, and glyphs have 3:1.
use super::color::{blend, contrast as ratio, encode, over, readable, richer, worst};
use super::file::Sheet;
use super::{Behind, NORMAL};
use crate::theme::{Accent, Base, Status, Theme, Tokens};
use rune::Color;

/// A little above 4.5 and 3, because the screen rounds.
const TEXT: f32 = 4.55;
const GLYPH: f32 = 3.05;

/// `c`, moved towards `end` only as far as it takes to stand out from `from` by `least`.
fn apart(c: Color, end: Color, from: Color, least: f32) -> Color {
    (0..=50)
        .map(|n| blend(c, end, n as f32 / 50.0))
        .find(|c| ratio(*c, from) >= least)
        .unwrap_or(end)
}

/// Every token of a look somebody wrote. The status colours, the project colours and the depth come
/// from the ready look of the same lightness, because they mean something.
pub fn derive(sheet: &Sheet, accent: Accent) -> Tokens {
    let kin = if sheet.dark {
        Theme::Dark
    } else {
        Theme::Light
    };
    let (black, white) = (Color::BLACK, Color::WHITE);
    // A dark look on a light ground could not carry text. The ground gives way, not the text.
    let ground = if sheet.dark {
        apart(sheet.ground, black, white, 11.0)
    } else {
        apart(sheet.ground, white, black, 13.0)
    };
    // The tint as light on a dark look, as ink on a light one.
    let ray = if sheet.dark {
        apart(sheet.tint, white, black, 14.0)
    } else {
        apart(sheet.tint, black, white, 15.0)
    };
    let on = |k: f32| blend(ground, ray, k);
    let mut t = Tokens::new(kin, accent);
    let k = t.base;
    let faint = |c: Color| ray.alpha(c.a);
    let lines = |b: Base| Base {
        hover: faint(k.hover),
        pressed: faint(k.pressed),
        selected: faint(k.selected),
        cursor: faint(k.cursor),
        line: faint(k.line),
        line2: faint(k.line2),
        draft: faint(k.draft),
        ..b
    };
    t.round = f32::from(sheet.corners) / 100.0;
    t.base = lines(if sheet.dark {
        let canvas = blend(ground, black, 0.27);
        // On nearly black, the same step is hard to see. Surfaces that lie higher take a bigger one.
        let high = encode(ground.r).max(encode(ground.g)).max(encode(ground.b));
        let up = |k: f32| on(k + 0.03 * (1.0 - high / 0.07).max(0.0));
        Base {
            canvas,
            panel: ground,
            recess: blend(ground, black, 0.25),
            elevated: up(0.018),
            overlay: up(0.05),
            scrim: blend(ground, black, 0.7).alpha(0.45),
            ink: blend(ray, white, 0.8),
            ink2: on(0.86),
            ink3: on(0.74),
            idle: on(0.55),
            thumb: on(0.24),
            track: blend(ground, black, 0.25),
            progress: on(0.4),
            field: faint(k.field),
            control: faint(k.control),
            plate: up(0.08),
            group: ground,
            drawer: up(0.018),
            av_side: canvas,
            check: canvas,
            elevated_solid: up(0.018),
            panel_solid: ground,
            wm_top: white,
            wm_bottom: ray,
            ..k
        }
    } else {
        let canvas = blend(ground, sheet.tint, 0.05);
        let paper = blend(ground, white, 0.7);
        Base {
            canvas,
            panel: ground,
            recess: blend(ground, sheet.tint, 0.04),
            elevated: paper,
            overlay: paper,
            scrim: ray.alpha(k.scrim.a),
            ink: blend(ray, black, 0.5),
            ink2: on(0.78),
            ink3: on(0.7),
            idle: on(0.54),
            thumb: paper,
            track: on(0.09),
            progress: on(0.32),
            field: paper,
            control: paper,
            plate: on(0.06),
            group: ground,
            drawer: paper,
            av_side: canvas,
            check: paper,
            elevated_solid: paper,
            panel_solid: ground,
            wm_top: ray,
            wm_bottom: ray,
            ..k
        }
    });
    t
}

/// `strength` from 0 (quiet) to 100 (strong). At [`NORMAL`] nothing moves.
pub fn contrast(t: &mut Tokens, strength: u8) {
    let k = (f32::from(strength.min(100)) - f32::from(NORMAL)) / f32::from(NORMAL);
    if k == 0.0 {
        return;
    }
    let end = if t.theme.is_dark() {
        Color::WHITE
    } else {
        Color::BLACK
    };
    let below = t.panel_solid;
    let b = &mut t.base;
    let up = k.max(0.0);
    let down = -k.min(0.0);
    let ink = b.ink;
    b.ink = blend(blend(ink, end, 0.7 * up), below, 0.2 * down);
    b.ink2 = blend(blend(b.ink2, ink, 0.6 * up), below, 0.12 * down);
    b.ink3 = blend(blend(b.ink3, ink, 0.6 * up), below, 0.08 * down);
    b.idle = blend(b.idle, ink, 0.4 * up);
    for edge in [&mut b.line, &mut b.line2, &mut b.draft] {
        edge.a = (edge.a * (1.0 + 1.2 * up - 0.4 * down)).min(1.0);
    }
    for fill in [&mut b.hover, &mut b.selected, &mut b.cursor] {
        fill.a = (fill.a * (1.0 + 0.1 * up - 0.25 * down)).min(1.0);
    }
}

/// The tints at the clearest setting: over the whole window, then the panel's own on top of it.
fn clearest(behind: Behind, dark: bool) -> (f32, f32) {
    match (behind, dark) {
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
    let (window, pane) = clearest(behind, s.theme.is_dark());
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
    settle(&mut t, behind, k);
    t
}

/// Every ink and glyph moves until it reads on the worst surface. `k` is how clear the glass is.
pub fn settle(t: &mut Tokens, behind: Behind, k: f32) {
    let dark = t.theme.is_dark();
    let grounds = surfaces(t, behind);
    let text = |c: Color| readable(c, &grounds, TEXT, dark);
    let glyph = |c: Color| readable(c, &grounds, GLYPH, dark);
    let word = |c: Color| match text(c) {
        same if dark || same == c => same,
        _ => text(blend(c, richer(c), k)),
    };
    let status = |x: Status| Status {
        glyph: glyph(x.glyph),
        ink: word(x.ink),
        ..x
    };
    let s = *t;
    let b = &mut t.base;
    (b.ink, b.ink2, b.ink3) = (text(s.ink), text(s.ink2), text(s.ink3));
    b.idle = glyph(s.idle);
    b.needs = status(s.needs);
    b.working = status(s.working);
    b.blocked = status(s.blocked);
    b.done = status(s.done);
    t.accent.ink = text(s.accent.ink);
    t.accent.mark = glyph(s.accent.mark);
}

/// Every colour text can lie on, over the darkest and the lightest the material gets.
pub fn surfaces(t: &Tokens, behind: Behind) -> Vec<Color> {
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
        if t.canvas.a >= 1.0 && t.ground.is_none() {
            // Nothing behind an opaque window counts.
            break;
        }
    }
    text
}

/// How well an ink reads at its worst place.
pub fn reads(t: &Tokens, behind: Behind, ink: Color) -> f32 {
    worst(ink, &surfaces(t, behind))
}

/// `c` with the hue it has, as light as `like`. A status colour can get lighter or darker, never
/// another colour.
pub fn shade(c: Color, like: Color) -> Color {
    let lum = |c: Color| 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
    let end = if lum(like) > lum(c) {
        Color::WHITE
    } else {
        Color::BLACK
    };
    let far = |c: Color| (encode(lum(c)) - encode(lum(like))).abs();
    // Not all the way to white or black, where every colour is the same.
    (0..=40)
        .map(|n| blend(c, end, n as f32 / 50.0))
        .min_by(|a, b| far(*a).total_cmp(&far(*b)))
        .unwrap_or(c)
}
