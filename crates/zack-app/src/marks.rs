//! Logos of agents, services and systems as Rune icons. Which name means which mark: `zack_proto::mark`.
use crate::theme::Tokens;
use rune::{Color, El, Icon, icon};
use std::sync::LazyLock;
use zack_proto::mark::{self, MARKS, Mark, NEUTRAL};

struct Drawn {
    mark: &'static Mark,
    one: Icon,
    full: Option<Icon>,
}

static ICONS: LazyLock<Vec<Drawn>> = LazyLock::new(|| {
    let marks = MARKS.iter().chain([&NEUTRAL]);
    let drawn = marks.map(|mark| Drawn {
        mark,
        one: Icon::svg(mark.id, mark.svg),
        full: mark.full.map(|svg| Icon::svg(mark.id, svg)),
    });
    drawn.collect()
});

fn drawn(mark: &'static Mark) -> &'static Drawn {
    let drawn = ICONS.iter().find(|d| std::ptr::eq(d.mark, mark));
    drawn.expect("every mark is drawn")
}

/// An agent by the first of `names` that says which tool it is, else the neutral mark.
fn tool(names: &[&str]) -> &'static Drawn {
    drawn(names.iter().find_map(|n| mark::tool(n)).unwrap_or(&NEUTRAL))
}

/// An agent in a list: one colour, `ink`.
pub fn agent(names: &[&str], size: f32, ink: Color) -> El {
    icon(&tool(names).one, size).color(ink)
}

/// An agent where there is room, 20 points and more: its logo in the owner's colours.
pub fn agent_colored(t: &Tokens, names: &[&str], size: f32) -> El {
    paint(t, tool(names), size)
}

/// Anything with a name, in one colour. A name that says nothing gets the neutral mark.
pub fn one(names: &[&str], size: f32, ink: Color) -> El {
    let found = names.iter().find_map(|n| mark::of(n));
    icon(&drawn(found.unwrap_or(&NEUTRAL)).one, size).color(ink)
}

/// Like `one`, but nothing for a name without a logo: the place keeps the icon it had.
pub fn known(name: &str, size: f32, ink: Color) -> Option<El> {
    Some(icon(&drawn(mark::of(name)?).one, size).color(ink))
}

/// Like `known`, in the owner's colours, where there is room: 20 points and more.
pub fn colored(t: &Tokens, name: &str, size: f32) -> Option<El> {
    Some(paint(t, drawn(mark::of(name)?), size))
}

fn paint(t: &Tokens, d: &'static Drawn, size: f32) -> El {
    match &d.full {
        Some(full) => icon(full, size),
        None => icon(&d.one, size).color(tint(t, d.mark)),
    }
}

/// The owner's colour, or ink where nobody would see that colour (3:1).
fn tint(t: &Tokens, mark: &Mark) -> Color {
    let own = mark.tint.map(Color::srgb);
    let seen = |c: &Color| grounds(t).iter().all(|g| contrast(*c, *g) >= 3.0);
    own.filter(seen).unwrap_or(t.ink)
}

/// What a logo may stand on.
fn grounds(t: &Tokens) -> [Color; 2] {
    [t.panel_solid, t.elevated_solid]
}

fn contrast(x: Color, y: Color) -> f32 {
    // `Color` holds linear light.
    let light = |c: Color| 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b + 0.05;
    let (x, y) = (light(x), light(y));
    x.max(y) / x.min(y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{Accent, Theme};

    #[test]
    fn the_tool_wins_over_the_name_and_an_unknown_agent_stays_neutral() {
        let id = |names: &[&str]| tool(names).one.name;
        assert_eq!(id(&["codex", "claude-studio"]), "codex");
        assert_eq!(id(&["", "claude-studio"]), "claudecode");
        assert_eq!(id(&["", "Build agent", "build-01"]), "agent");
        assert_eq!(id(&["", "macbook", "build-01"]), "agent");
    }

    /// Shares of the square: painted, and painted so that it has 3:1 against `ground`.
    fn seen(svg: &str, ink: Color, ground: Color, px: u32) -> (f32, f32) {
        let svg = svg.replace("<svg ", &format!("<svg color=\"{}\" ", &ink.hex()[..7]));
        let (w, h, rgba) = rune::image::svg_rgba(svg.as_bytes(), px).unwrap();
        let painted = rgba.chunks(4).filter(|p| p[3] > 127);
        let strong = |p: &&[u8]| contrast(Color::srgb_u8(p[0], p[1], p[2]), ground) >= 3.0;
        let share = |n: usize| n as f32 / (w * h) as f32;
        (
            share(painted.clone().count()),
            share(painted.filter(strong).count()),
        )
    }

    /// Counted in pixels: something is there, it is no solid block, and it can be told from the ground.
    #[test]
    fn every_mark_is_seen_at_every_size_on_every_look() {
        let mut bad = vec![];
        for theme in Theme::ALL {
            let t = Tokens::new(theme, Accent::Steel);
            for (d, ground) in ICONS.iter().flat_map(|d| grounds(&t).map(|g| (d, g))) {
                for px in [16, 20, 32] {
                    let mut check = |what: &str, svg: &str, ink: Color, whole: bool| {
                        let (there, clear) = seen(svg, ink, ground, px);
                        // Of several colours one may be weak: Google's yellow is yellow on white too.
                        let fine = if whole {
                            (0.06..0.98).contains(&there) && clear > there * 0.98
                        } else {
                            clear > 0.08
                        };
                        if !fine {
                            let id = d.mark.id;
                            bad.push(format!(
                                "{id} {what} {px} {theme:?}: {there:.2} painted, {clear:.2} seen"
                            ));
                        }
                    };
                    check("one colour", d.mark.svg, t.ink2, true);
                    match d.mark.full {
                        Some(full) => check("full", full, t.ink, false),
                        None => check("tinted", d.mark.svg, tint(&t, d.mark), true),
                    }
                }
            }
        }
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }
}
