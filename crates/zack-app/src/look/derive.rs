//! From the few values of a [`Sheet`] to every colour.
use super::file::{Mode, Sheet};
use super::{Behind, blend, encode, settle, worst};
use crate::theme::{Accent, AccentColors, Base, Theme, Tokens};
use rune::Color;

const BLACK: Color = Color::BLACK;
const WHITE: Color = Color::WHITE;

/// `c`, moved towards `end` only as far as it takes to stand out from `from` by `least`.
fn apart(c: Color, end: Color, from: Color, least: f32) -> Color {
    (0..=50)
        .map(|n| blend(c, end, n as f32 / 50.0))
        .find(|c| worst(*c, &[from]) >= least)
        .unwrap_or(end)
}

/// Status and project colours come from the theme of the same lightness, because they mean something.
pub fn derive(sheet: &Sheet, accent: Accent) -> Tokens {
    let dark = sheet.mode == Mode::Dark;
    // `far` is the end the text goes to, `near` the one the ground goes to.
    let (kin, near, far) = if dark {
        (Theme::Dark, BLACK, WHITE)
    } else {
        (Theme::Light, WHITE, BLACK)
    };
    // A dark look on a light ground could not carry text. The ground gives way, not the text.
    let ground = apart(sheet.ground, near, far, if dark { 11.0 } else { 13.0 });
    // The tint as light on a dark look, as ink on a light one.
    let ray = apart(sheet.tint, far, near, if dark { 14.0 } else { 15.0 });
    let on = |k: f32| blend(ground, ray, k);
    let mut t = Tokens::new(kin, accent);
    let k = t.base;
    let faint = |c: Color| ray.alpha(c.a);
    let shades = if dark {
        let deep = blend(ground, BLACK, 0.27);
        // On nearly black the same step is hard to see. Surfaces that lie higher take a bigger one.
        let high = encode(ground.r).max(encode(ground.g)).max(encode(ground.b));
        let up = |k: f32| on(k + 0.03 * (1.0 - high / 0.07).max(0.0));
        Base {
            canvas: deep,
            recess: deep,
            track: deep,
            elevated: up(0.018),
            overlay: up(0.05),
            plate: up(0.08),
            scrim: blend(ground, BLACK, 0.7).alpha(0.45),
            ink: blend(ray, WHITE, 0.8),
            ink2: on(0.86),
            ink3: on(0.74),
            idle: on(0.55),
            thumb: on(0.24),
            progress: on(0.4),
            field: faint(k.field),
            control: faint(k.control),
            check: deep,
            wm_top: WHITE,
            ..k
        }
    } else {
        let paper = blend(ground, WHITE, 0.7);
        let shade = blend(ground, sheet.tint, 0.05);
        Base {
            canvas: shade,
            recess: shade,
            track: on(0.09),
            elevated: paper,
            overlay: paper,
            plate: on(0.06),
            scrim: faint(k.scrim),
            ink: blend(ray, BLACK, 0.5),
            ink2: on(0.78),
            ink3: on(0.7),
            idle: on(0.54),
            thumb: paper,
            progress: on(0.32),
            field: paper,
            control: paper,
            check: paper,
            wm_top: ray,
            ..k
        }
    };
    t.base = Base {
        panel: ground,
        panel_solid: ground,
        group: ground,
        drawer: shades.elevated,
        elevated_solid: shades.elevated,
        av_side: shades.canvas,
        hover: faint(k.hover),
        pressed: faint(k.pressed),
        selected: faint(k.selected),
        cursor: faint(k.cursor),
        line: faint(k.line),
        line2: faint(k.line2),
        draft: faint(k.draft),
        wm_bottom: ray,
        ..shades
    };
    settle(&mut t, Behind::HERE, 0.0);
    t
}

/// The shades of any colour as accent. [`settle`] sees to the mark and the ink.
pub fn accent(dark: bool, own: Color) -> AccentColors {
    // White at 0.94, the second line of a filled button, needs 4.5:1 too.
    let solid = apart(own, BLACK, WHITE, 5.1);
    AccentColors {
        solid,
        hover: blend(solid, BLACK, 0.1),
        mark: own,
        ink: own,
        // The solid one is dark enough under white text, so no accent can hide words on its tint.
        tint: if dark {
            solid.alpha(0.18)
        } else {
            own.alpha(0.1)
        },
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Look, file::Shelf, over, surfaces, tests::reads};
    use super::*;

    /// Any six values give a look one can read, solid and at every strength of glass.
    #[test]
    fn whatever_somebody_writes_it_can_be_read() {
        let mut sheets: Vec<Sheet> = (Shelf::read(None).looks.iter())
            .map(|e| e.sheet.clone())
            .collect();
        for mode in [Mode::Dark, Mode::Light] {
            for (ground, tint, accent) in [
                (WHITE, WHITE, WHITE),
                (BLACK, BLACK, BLACK),
                (
                    Color::srgb(0xFF0000),
                    Color::srgb(0x00FF00),
                    Color::srgb(0x0000FF),
                ),
                (
                    Color::srgb(0x808080),
                    Color::srgb(0x808080),
                    Color::srgb(0xFFEE00),
                ),
            ] {
                let name = format!("{mode:?} {ground:?}");
                sheets.push(Sheet {
                    name,
                    mode,
                    ground,
                    tint,
                    accent,
                    glass: 0,
                });
            }
        }
        for sheet in sheets {
            let t = derive(&sheet, Accent::of(sheet.accent));
            for behind in [Behind::Mac, Behind::Acrylic, Behind::Blur] {
                for glass in [0, 40, 100] {
                    let t = super::super::thin(&t, glass, behind);
                    reads(
                        &t,
                        &surfaces(&t, behind),
                        &format!("{} {behind:?} {glass}", sheet.name),
                    );
                }
            }
            // Ticked answers and selected rows.
            let row = over(t.accent.tint, t.elevated);
            for ink in [t.ink, t.ink2, t.ink3] {
                let c = worst(ink, &[row]);
                assert!(c >= 4.5, "{}: on the tint, {c}", sheet.name);
            }
            for word in [t.on, t.on2] {
                let c = worst(over(word, t.accent.solid), &[t.accent.solid]);
                assert!(c >= 4.5, "{}: a button, {c}", sheet.name);
            }
        }
    }
    #[test]
    fn a_theme_keeps_its_accent_through_a_look() {
        let shelf = Shelf::read(None);
        let look = Look::new(Theme::Dark, Accent::Cobalt);
        let evening = look.from_file(shelf.looks[0].clone());
        assert_eq!(evening.text(), "evening - -\n");
        assert_eq!(
            evening.with_accent(Accent::Ember).text(),
            "evening ember -\n"
        );
        assert_eq!(evening.theme(Theme::Light).text(), "light cobalt 0\n");
    }
}
