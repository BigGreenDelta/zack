//! A look: the few things a person chooses, and every colour that follows from them.
//!
//! [`Seeds`] in, [`Tokens`] out, in this order:
//! 1. The solid colours: of the four first looks value by value (`theme.rs`), of every other one
//!    worked out from its file (`look/file.rs`, `look/paint.rs`).
//! 2. Contrast, if somebody moved it.
//! 3. With glass, the surfaces that lie over the system's material let it through.
//! 4. Each text colour moves until it reaches 4.5:1 on the worst surface it can land on, whatever
//!    wallpaper is behind the window. Only a colour somebody wrote into the file stays as it is.
//!
//! At glass 0 and normal contrast only step 1 runs for the first four, so they are exactly their table.
pub mod acts;
pub mod color;
pub mod file;
pub mod paint;
pub mod picture;
pub mod shelf;

use crate::theme::{Accent, Theme, Tokens};
use file::Sheet;
use rune::Color;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

/// Contrast as the look was made.
pub const NORMAL: u8 = 50;

/// What a person chooses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seeds {
    /// The table of one of the first four, for others the one of the same lightness.
    pub theme: Theme,
    pub accent: Accent,
    /// 0 is solid, 100 is as clear as text allows.
    pub glass: u8,
    /// 0 is quiet, 100 is strong.
    pub contrast: u8,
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
    /// A person's own picture, inside the window. How dark and how light it gets is known.
    Picture { low: u8, high: u8 },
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
            (Behind::Picture { low, high }, _) => [gray(low), gray(high)],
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

/// Where the colours of a look come from.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Table(Theme),
    Sheet(Rc<Sheet>),
}

/// One look to choose: ready or a person's own.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    /// `glass`, `evening`, or `own/<file name>`.
    pub id: String,
    pub name: String,
    pub from: Source,
}
impl Choice {
    pub fn table(theme: Theme) -> Self {
        Self {
            id: theme.id().into(),
            name: theme.name().into(),
            from: Source::Table(theme),
        }
    }
    pub fn own(&self) -> bool {
        self.id.starts_with(shelf::OWN)
    }
    /// Its colours without glass and without anything turned.
    fn solid(&self) -> Tokens {
        *Look::of(self.clone(), Accent::Steel, BTreeMap::new(), Behind::HERE)
    }
    fn dials(&self) -> Dials {
        match &self.from {
            Source::Table(t) => Dials {
                glass: if *t == Theme::Glass { 60 } else { 0 },
                contrast: NORMAL,
                accent: None,
            },
            Source::Sheet(s) => Dials {
                glass: s.glass,
                contrast: s.contrast,
                accent: Some(s.accent),
            },
        }
    }
}

/// What somebody turned on a ready look. A person's own look keeps these in its file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Dials {
    glass: u8,
    contrast: u8,
    /// None: the accent the first four share.
    accent: Option<Accent>,
}

/// The look on screen. Views read it like [`Tokens`].
#[derive(Clone, Debug)]
pub struct Look {
    pub seeds: Seeds,
    pub choice: Choice,
    /// The first four are one family with one accent.
    family: Accent,
    /// What was turned, by the id of the look.
    turned: BTreeMap<String, Dials>,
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
/// The solid colours of a look, and the same with glass.
fn paint(from: &Source, seeds: Seeds, behind: Behind) -> (Tokens, Tokens) {
    let sheet = match from {
        Source::Table(theme) => {
            let mut t = Tokens::new(*theme, seeds.accent);
            if seeds.contrast != NORMAL {
                paint::contrast(&mut t, seeds.contrast);
                paint::settle(&mut t, behind, 0.0);
            }
            return (t, paint::thin(&t, seeds.glass, behind));
        }
        Source::Sheet(sheet) => sheet,
    };
    let mut t = paint::derive(sheet, seeds.accent);
    paint::contrast(&mut t, seeds.contrast);
    sheet.surfaces(&mut t);
    paint::settle(&mut t, behind, 0.0);
    let mut clear = paint::thin(&t, seeds.glass, behind);
    sheet.inks(&mut t);
    sheet.inks(&mut clear);
    (t, clear)
}
impl Look {
    pub fn new(theme: Theme, accent: Accent) -> Self {
        Self::of(Choice::table(theme), accent, BTreeMap::new(), Behind::HERE)
    }
    fn of(choice: Choice, family: Accent, turned: BTreeMap<String, Dials>, behind: Behind) -> Self {
        let dials = match turned.get(&choice.id) {
            Some(d) if !choice.own() => *d,
            _ => choice.dials(),
        };
        let seeds = Seeds {
            theme: match &choice.from {
                Source::Table(t) => *t,
                Source::Sheet(s) if s.dark => Theme::Dark,
                Source::Sheet(_) => Theme::Light,
            },
            accent: dials.accent.unwrap_or(family),
            glass: dials.glass,
            contrast: dials.contrast,
        };
        let (solid, clear) = paint(&choice.from, seeds, behind);
        Self {
            seeds,
            choice,
            family,
            turned,
            behind,
            solid,
            clear,
            shows: Cell::new(false),
        }
    }
    /// The same person with another look.
    pub fn with(&self, choice: Choice) -> Self {
        let next = Self::of(choice, self.family, self.turned.clone(), self.behind);
        next.shows.set(self.shows.get());
        next
    }
    /// This look with something turned.
    fn turn(&self, f: impl FnOnce(&mut Dials)) -> Self {
        let mut d = Dials {
            glass: self.seeds.glass,
            contrast: self.seeds.contrast,
            accent: None,
        };
        f(&mut d);
        let (mut choice, mut family, mut turned) =
            (self.choice.clone(), self.family, self.turned.clone());
        match &choice.from {
            Source::Table(_) => {
                family = d.accent.unwrap_or(family);
                d.accent = None;
                turned.insert(choice.id.clone(), d);
            }
            Source::Sheet(s) => {
                let accent = d.accent.unwrap_or(self.seeds.accent);
                d.accent = Some(accent);
                if choice.own() {
                    choice.from = Source::Sheet(Rc::new(Sheet {
                        accent,
                        glass: d.glass,
                        contrast: d.contrast,
                        ..(**s).clone()
                    }));
                } else {
                    turned.insert(choice.id.clone(), d);
                }
            }
        }
        // Turned back to how it was made, there is nothing to remember.
        if turned.get(&choice.id) == Some(&choice.dials()) {
            turned.remove(&choice.id);
        }
        let next = Self::of(choice, family, turned, self.behind);
        next.shows.set(self.shows.get());
        next
    }
    /// The accent the first four share.
    pub fn family(&self) -> Accent {
        self.family
    }
    pub fn with_accent(&self, accent: Accent) -> Self {
        self.turn(|d| d.accent = Some(accent))
    }
    pub fn with_glass(&self, glass: u8) -> Self {
        self.turn(|d| d.glass = glass.min(100))
    }
    pub fn with_contrast(&self, contrast: u8) -> Self {
        self.turn(|d| d.contrast = contrast.min(100))
    }
    /// Every look at one strength, for pictures: scenes pick a look of their own.
    pub fn with_glass_everywhere(&self, glass: u8, ids: impl Iterator<Item = Choice>) -> Self {
        let mut next = self.with_glass(glass);
        for c in ids {
            let dials = Dials {
                glass: glass.min(100),
                ..c.dials()
            };
            next.turned.insert(c.id, dials);
        }
        next
    }
    /// Whether the system shows a material behind this frame, and which.
    pub fn show(&self, behind: Option<Behind>) {
        self.shows.set(behind == Some(self.behind));
    }
    /// From now on this lies behind the window.
    pub fn lay_on(&mut self, behind: Behind) {
        *self = Self::of(
            self.choice.clone(),
            self.family,
            self.turned.clone(),
            behind,
        );
    }
    /// The look as the text of a file, with everything that was turned.
    pub fn sheet(&self) -> Sheet {
        let mut sheet = match &self.choice.from {
            Source::Table(t) => shelf::like(*t),
            Source::Sheet(s) => (**s).clone(),
        };
        sheet.accent = self.seeds.accent;
        sheet.glass = self.seeds.glass;
        sheet.contrast = self.seeds.contrast;
        sheet
    }
    pub fn file(&self) -> String {
        let sheet = self.sheet();
        let from = Source::Sheet(Rc::new(sheet.clone()));
        file::write(&sheet, &paint(&from, self.seeds, self.behind).0)
    }
    /// Text colours somebody wrote into the file that are hard to read somewhere, with their contrast.
    pub fn faint(&self) -> Option<(&'static str, f32)> {
        let Source::Sheet(s) = &self.choice.from else {
            return None;
        };
        [&self.solid, &self.clear]
            .into_iter()
            .flat_map(|t| {
                s.own_inks(t)
                    .into_iter()
                    .map(move |(n, c)| (n, paint::reads(t, self.behind, c)))
            })
            .filter(|(_, r)| *r < 4.5)
            .min_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// `glass steel dark:40 evening:60:70:#aa5566`: the look, the accent of the first four, and what
    /// somebody turned on a look: glass, contrast, accent. Older versions read the first two words.
    pub fn parse(&self, text: &str, find: impl Fn(&str) -> Option<Choice>) -> Self {
        let mut words = text.split_whitespace();
        let choice = words.next().and_then(&find);
        let family = words.next().and_then(Accent::parse);
        let mut turned = self.turned.clone();
        for (id, rest) in words.filter_map(|w| w.split_once(':')) {
            let Some(c) = find(id).filter(|c| !c.own()) else {
                continue;
            };
            let mut d = c.dials();
            let mut parts = rest.split(':');
            let mut number = |now: u8| match parts.next().map(str::parse::<u8>) {
                Some(Ok(n)) => n.min(100),
                _ => now,
            };
            (d.glass, d.contrast) = (number(d.glass), number(d.contrast));
            if let (Some(_), Some(a)) = (d.accent, parts.next().and_then(Accent::parse)) {
                d.accent = Some(a);
            }
            turned.insert(c.id, d);
        }
        Self::of(
            choice.unwrap_or_else(|| self.choice.clone()),
            family.unwrap_or(self.family),
            turned,
            self.behind,
        )
    }
    pub fn text(&self) -> String {
        let mut out = format!("{} {}", self.choice.id, self.family.text());
        for (id, d) in &self.turned {
            out += &format!(" {id}:{}", d.glass);
            if d.contrast != NORMAL || d.accent.is_some() {
                out += &format!(":{}", d.contrast);
            }
            if let Some(a) = d.accent {
                out += &format!(":{}", a.text());
            }
        }
        out + "\n"
    }
}

#[cfg(test)]
mod tests;
