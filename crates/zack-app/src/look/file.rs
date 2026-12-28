//! A look as a small text file. Data only: no path, no address, nothing that runs, because people
//! paste looks from strangers.
//!
//! The format is a strict little part of TOML, one `name = value` on a line. Reading it line by line
//! is what lets every mistake name its line.
use super::color::blend;
use super::paint::shade;
use crate::theme::{Accent, Status, Tokens};
use rune::Color;
use std::fmt;

/// More than a look with every colour in it needs.
pub const LONGEST: usize = 16 * 1024;
const NAME: usize = 40;

/// What is wrong with a file, and where. Line 0 means the file as a whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub line: usize,
    pub text: String,
}
impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            0 => write!(f, "{}", self.text),
            n => write!(f, "Line {n}: {}", self.text),
        }
    }
}
fn wrong<T>(line: usize, text: impl Into<String>) -> Result<T, Problem> {
    Err(Problem {
        line,
        text: text.into(),
    })
}

/// The eight values of a look, and the single colours somebody chose on top.
#[derive(Clone, Debug, PartialEq)]
pub struct Sheet {
    pub name: String,
    pub dark: bool,
    pub ground: Color,
    pub tint: Color,
    pub accent: Accent,
    pub glass: u8,
    pub contrast: u8,
    pub corners: u8,
    pub colors: Vec<(&'static str, Color)>,
}

// ── Single colours ─────────────────────────────────────────────────────────

type Place = fn(&mut Tokens) -> &mut Color;
/// Surfaces and lines. Text is worked out after them, so it still reads on a colour changed here.
const SURFACES: [(&str, Place, &str); 21] = [
    ("canvas", |t| &mut t.base.canvas, "window and sidebar"),
    (
        "panel",
        |t| &mut t.base.panel,
        "main panel, lists and pages",
    ),
    ("recess", |t| &mut t.base.recess, "behind the decision card"),
    ("elevated", |t| &mut t.base.elevated, "cards"),
    (
        "overlay",
        |t| &mut t.base.overlay,
        "menus, palette, dialogs",
    ),
    ("drawer", |t| &mut t.base.drawer, "open issue at the side"),
    ("hover", |t| &mut t.base.hover, "row under the pointer"),
    (
        "pressed",
        |t| &mut t.base.pressed,
        "while the button is down",
    ),
    ("selected", |t| &mut t.base.selected, "chosen row or tab"),
    ("cursor", |t| &mut t.base.cursor, "row the keyboard is on"),
    ("line", |t| &mut t.base.line, "dividers"),
    ("line2", |t| &mut t.base.line2, "edges of buttons and menus"),
    ("draft", |t| &mut t.base.draft, "dashed edge of a draft"),
    ("scrim", |t| &mut t.base.scrim, "shade behind a dialog"),
    ("field", |t| &mut t.base.field, "text fields"),
    ("control", |t| &mut t.base.control, "quiet buttons"),
    ("track", |t| &mut t.base.track, "ground of a switch"),
    ("thumb", |t| &mut t.base.thumb, "chosen part of a switch"),
    ("plate", |t| &mut t.base.plate, "badges and code"),
    (
        "progress",
        |t| &mut t.base.progress,
        "finished part of a bar",
    ),
    ("accent_solid", |t| &mut t.accent.solid, "main button"),
];
/// Text and glyphs. Taken as they are, even where they are hard to read.
const INKS: [(&str, Place, &str); 6] = [
    ("ink", |t| &mut t.base.ink, "titles and text"),
    ("ink2", |t| &mut t.base.ink2, "second line, sidebar"),
    ("ink3", |t| &mut t.base.ink3, "times and hints"),
    ("idle", |t| &mut t.base.idle, "empty circles and boxes"),
    ("accent_ink", |t| &mut t.accent.ink, "links"),
    (
        "accent_mark",
        |t| &mut t.accent.mark,
        "focus and chosen edges",
    ),
];
type Meaning = fn(&mut Tokens) -> &mut Status;
/// Colours that say something. Only how light they are can change.
const MEANINGS: [(&str, Meaning, &str); 4] = [
    ("needs", |t| &mut t.base.needs, "somebody is needed"),
    ("working", |t| &mut t.base.working, "at work"),
    ("blocked", |t| &mut t.base.blocked, "blocked, at risk"),
    ("done", |t| &mut t.base.done, "done, on track"),
];
fn names() -> impl Iterator<Item = &'static str> {
    (SURFACES.iter().map(|x| x.0))
        .chain(INKS.iter().map(|x| x.0))
        .chain(MEANINGS.iter().map(|x| x.0))
}

impl Sheet {
    fn color(&self, name: &str) -> Option<Color> {
        self.colors.iter().find(|c| c.0 == name).map(|c| c.1)
    }
    /// Colours for surfaces, before text is worked out on them.
    pub fn surfaces(&self, t: &mut Tokens) {
        for (name, place, _) in SURFACES {
            let Some(c) = self.color(name) else { continue };
            *place(t) = c;
            let b = &mut t.base;
            match name {
                // The window itself is never see-through by a colour. That is what glass is for.
                "canvas" => {
                    b.canvas = c.alpha(1.0);
                    (b.av_side, b.check) = (b.canvas, b.canvas);
                }
                "panel" => {
                    b.panel = c.alpha(1.0);
                    (b.panel_solid, b.group) = (b.panel, b.panel);
                }
                "elevated" => b.elevated_solid = super::color::over(c, b.panel_solid),
                "accent_solid" => {
                    t.accent.solid = c.alpha(1.0);
                    t.accent.hover = blend(c, Color::BLACK, 0.1);
                }
                _ => {}
            }
        }
    }
    /// Colours for text, after everything else.
    pub fn inks(&self, t: &mut Tokens) {
        for (name, place, _) in INKS {
            if let Some(c) = self.color(name) {
                *place(t) = c;
            }
        }
        for (name, place, _) in MEANINGS {
            if let Some(c) = self.color(name) {
                let s = place(t);
                s.ink = shade(s.ink, c);
                s.glyph = shade(s.glyph, c);
            }
        }
    }
    /// The names of the text colours this file sets itself, with what they became.
    pub fn own_inks(&self, t: &Tokens) -> Vec<(&'static str, Color)> {
        let mut t = *t;
        let mut out = vec![];
        for (name, place, _) in INKS {
            // Glyphs are not text.
            if self.color(name).is_some() && !matches!(name, "idle" | "accent_mark") {
                out.push((name, *place(&mut t)));
            }
        }
        for (name, place, _) in MEANINGS {
            if self.color(name).is_some() {
                out.push((name, place(&mut t).ink));
            }
        }
        out
    }
}

// ── Reading ────────────────────────────────────────────────────────────────

enum Value<'a> {
    Text(&'a str),
    Number(i64),
}

/// `text` before a comment, and the comment. A `#` between quotes starts none.
fn split(line: &str) -> (&str, &str) {
    let mut quote = None;
    for (n, c) in line.char_indices() {
        match (quote, c) {
            (None, '#') => return line.split_at(n),
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), _) if q == c => quote = None,
            _ => {}
        }
    }
    (line, "")
}
fn value(line: usize, text: &str) -> Result<Value<'_>, Problem> {
    for q in ['"', '\''] {
        if let Some(rest) = text.strip_prefix(q) {
            return match rest.strip_suffix(q) {
                Some(inner) if !inner.contains(q) && !inner.contains('\\') => {
                    Ok(Value::Text(inner))
                }
                _ => wrong(line, format!("the text needs one {q} at each end")),
            };
        }
    }
    match text.parse() {
        Ok(n) => Ok(Value::Number(n)),
        Err(_) => wrong(line, "a value is \"text in quotes\" or a whole number"),
    }
}
/// `#rgb`, `#rrggbb` or `#rrggbbaa`.
pub fn color(text: &str) -> Option<Color> {
    let hex = text.strip_prefix('#')?;
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let long = match hex.len() {
        3 => hex.chars().flat_map(|c| [c, c]).collect(),
        6 | 8 => hex.to_string(),
        _ => return None,
    };
    let at = |n: usize| u8::from_str_radix(&long[n..n + 2], 16).ok();
    let c = Color::srgb_u8(at(0)?, at(2)?, at(4)?);
    match long.len() {
        8 => Some(c.alpha(f32::from(at(6)?) / 255.0)),
        _ => Some(c),
    }
}
pub fn hex(c: Color) -> String {
    let ch = |x: f32| (super::color::encode(x) * 255.0).round() as u8;
    let mut out = format!("#{:02x}{:02x}{:02x}", ch(c.r), ch(c.g), ch(c.b));
    if c.a < 1.0 {
        out += &format!("{:02x}", (c.a * 255.0).round() as u8);
    }
    out
}
/// Letters, digits and a few signs. A name is shown in the app and must not trick anybody.
fn name(text: &str) -> Option<String> {
    let fits = |c: char| c.is_alphanumeric() || " -'&.,!()+".contains(c);
    let text = text.trim();
    let ok = !text.is_empty() && text.chars().count() <= NAME && text.chars().all(fits);
    ok.then(|| text.to_string())
}
/// The known name closest to a wrong one.
fn meant(wrong: &str, known: impl Iterator<Item = &'static str>) -> String {
    let far = |a: &str, b: &str| {
        let b: Vec<char> = b.chars().collect();
        let mut row: Vec<usize> = (0..=b.len()).collect();
        for (i, x) in a.chars().enumerate() {
            let mut last = std::mem::replace(&mut row[0], i + 1);
            for (j, y) in b.iter().enumerate() {
                let next = (last + usize::from(x != *y))
                    .min(row[j] + 1)
                    .min(row[j + 1] + 1);
                last = std::mem::replace(&mut row[j + 1], next);
            }
        }
        row[b.len()]
    };
    let short: String = wrong.chars().take(24).filter(|c| !c.is_control()).collect();
    let close = known.map(|k| (far(&short, k), k)).min();
    match close {
        Some((n, k)) if n <= 2 => format!("there is no {short}, maybe {k}?"),
        _ => format!("there is no {short}"),
    }
}

const KEYS: [&str; 8] = [
    "name", "mode", "ground", "tint", "accent", "glass", "contrast", "corners",
];
/// How far each number goes.
fn most(key: &str) -> i64 {
    if key == "corners" { 200 } else { 100 }
}

pub fn read(text: &str) -> Result<Sheet, Problem> {
    if text.len() > LONGEST {
        return wrong(0, "This file is too long for a look");
    }
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut seen: Vec<String> = vec![];
    let (mut title, mut dark) = (None, None);
    let mut color_of = [None::<Color>; 2];
    let mut accent = Accent::Steel;
    let mut numbers = [0, super::NORMAL, 100];
    let mut colors = vec![];
    let mut inside = false;
    for (n, line) in text.lines().enumerate() {
        let n = n + 1;
        let line = split(line).0.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            if line != "[colors]" || inside {
                return wrong(n, "the only section is [colors], once");
            }
            inside = true;
            continue;
        }
        let Some((key, v)) = line.split_once('=') else {
            return wrong(n, "a line is name = value");
        };
        let (key, v) = (key.trim(), value(n, v.trim())?);
        let place = if inside {
            format!("colors.{key}")
        } else {
            key.into()
        };
        if seen.contains(&place) {
            return wrong(n, "this name is there twice");
        }
        let need = |v: &Value| match v {
            Value::Text(x) => color(x),
            Value::Number(_) => None,
        };
        const LIKE: &str = "needs a colour like \"#6b84a8\"";
        if inside {
            let Some(known) = names().find(|k| *k == key) else {
                return wrong(n, meant(key, names()));
            };
            match need(&v) {
                Some(c) => colors.push((known, c)),
                None => return wrong(n, format!("{known} {LIKE}")),
            }
            seen.push(place);
            continue;
        }
        match (key, &v) {
            ("name", Value::Text(x)) => match name(x) {
                Some(x) => title = Some(x),
                None => {
                    return wrong(
                        n,
                        format!("a name has up to {NAME} letters, digits and spaces"),
                    );
                }
            },
            ("mode", Value::Text("dark")) => dark = Some(true),
            ("mode", Value::Text("light")) => dark = Some(false),
            ("mode", _) => return wrong(n, "mode is \"dark\" or \"light\""),
            ("ground" | "tint", v) => match need(v) {
                Some(c) => color_of[usize::from(key == "tint")] = Some(c.alpha(1.0)),
                None => return wrong(n, format!("{key} {LIKE}")),
            },
            ("accent", v) => {
                let named = match v {
                    Value::Text(x) => Accent::parse(x),
                    Value::Number(_) => None,
                };
                match named {
                    Some(a) => accent = a,
                    None => return wrong(n, format!("accent {LIKE}")),
                }
            }
            ("glass" | "contrast" | "corners", v) => {
                let most = most(key);
                match v {
                    Value::Number(x) if (0..=most).contains(x) => {
                        let at = KEYS.iter().position(|k| *k == key).unwrap_or(5) - 5;
                        numbers[at] = *x as u8;
                    }
                    _ => return wrong(n, format!("{key} goes from 0 to {most}")),
                }
            }
            ("name", _) => return wrong(n, "the name needs quotes"),
            _ => return wrong(n, meant(key, KEYS.into_iter())),
        }
        seen.push(place);
    }
    let Some(title) = title else {
        return wrong(0, "name is missing");
    };
    let Some(dark) = dark else {
        return wrong(0, "mode is missing, \"dark\" or \"light\"");
    };
    let Some(ground) = color_of[0] else {
        return wrong(0, "ground is missing, a colour like \"#0f1115\"");
    };
    let end = if dark { Color::WHITE } else { Color::BLACK };
    Ok(Sheet {
        name: title,
        dark,
        ground,
        tint: color_of[1].unwrap_or_else(|| blend(ground, end, 0.6)),
        accent,
        glass: numbers[0],
        contrast: numbers[1],
        corners: numbers[2],
        colors,
    })
}

// ── Writing ────────────────────────────────────────────────────────────────

/// The file, with everything a person or a coding agent has to know. `t` is what the look became, so
/// every single colour already stands there and only waits for its `#` to go.
pub fn write(s: &Sheet, t: &Tokens) -> String {
    let mut t = *t;
    let mode = if s.dark { "dark" } else { "light" };
    let mut out = format!(
        r##"# A look for Zack. Change a value, save, and the open app follows at once.
# Another file in this folder is another look: <any-name>.toml, letters, digits and -.
#
# These eight values are the whole look. Text, lines, cards, menus and buttons follow from them,
# and text always stays readable (4.5:1, over any wallpaper). So choose for the mood.
#
#   A good look is one idea, not many colours. Think of a place, a time of day and its light.
#   ground  The biggest surface, so it carries the mood. Dark looks: nearly black with a hint of
#           colour, like "#0e1210". Light looks: nearly white, like "#faf7f1". A loud ground is
#           tiring after ten minutes.
#   tint    The light that falls on the ground: lines, quiet text and raised surfaces get their
#           shade from it. Take a clear, medium colour of the scene. Near the hue of the ground it
#           looks calm, across from it it looks alive.
#   accent  The one strong colour: main button, focus, links. Take it from the scene too. Not
#           orange, orange in Zack means that somebody is needed.
#   glass   How much of the desktop shines through. 0 is solid. 40 to 80 looks like glass.

name = "{name}"
mode = "{mode}"        # "dark" or "light"
ground = "{ground}"
tint = "{tint}"
accent = "{accent}"    # a colour, or steel, ember, cobalt, emerald, indigo
glass = {glass}             # 0 to 100
contrast = {contrast}          # 0 quiet, 50 normal, 100 strong
corners = {corners}          # 0 square, 100 normal, 200 very round

# Only if one single thing should differ. Most looks need nothing here. Remove the # in front.
# Two more digits are see-through: "#ffffff20". The app takes a text colour that is hard to read,
# and says so. needs, working, blocked and done keep their hue, only how light they are counts.
[colors]
"##,
        name = s.name,
        ground = hex(s.ground),
        tint = hex(s.tint),
        accent = s.accent.text(),
        glass = s.glass,
        contrast = s.contrast,
        corners = s.corners,
    );
    let mut all = vec![];
    for (name, place, what) in SURFACES.into_iter().chain(INKS) {
        all.push((name, *place(&mut t), what));
    }
    for (name, place, what) in MEANINGS {
        all.push((name, place(&mut t).ink, what));
    }
    for (name, c, what) in all {
        out += &match s.color(name) {
            Some(c) => format!("{name} = \"{}\"  # {what}\n", hex(c)),
            None => format!("# {name} = \"{}\"  # {what}\n", hex(c)),
        };
    }
    out
}

/// `text` with one of the eight values changed. Everything else, comments too, stays as it is.
pub fn set(text: &str, key: &str, value: &str) -> String {
    let mut out = String::with_capacity(text.len() + 32);
    let (mut done, mut inside) = (false, false);
    for line in text.split_inclusive('\n') {
        let (code, comment) = split(line.trim_end_matches(['\n', '\r']));
        let end = &line[code.len() + comment.len()..];
        if code.trim_start().starts_with('[') && !inside {
            inside = true;
            if !done {
                out += &format!("{key} = {value}\n\n");
                done = true;
            }
        }
        let mine = !inside && code.split_once('=').is_some_and(|(k, _)| k.trim() == key);
        if mine && !done {
            let gap = if comment.is_empty() { "" } else { "  " };
            out += &format!("{key} = {value}{gap}{comment}{end}");
            done = true;
        } else {
            out += line;
        }
    }
    if !done {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out += &format!("{key} = {value}\n");
    }
    out
}
