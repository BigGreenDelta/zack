//! Every look there is: the ready ones, and one file for each of a person's own.
use super::file::{self, LONGEST, Problem, Sheet};
use super::picture::Picture;
use super::{Choice, NORMAL, Source};
use crate::theme::{Accent, Theme, Tokens};
use rune::Color;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// The id of a person's own look starts with this, the name of its file follows.
pub const OWN: &str = "own/";
/// More files than this are not looks but an accident.
const MOST: usize = 64;

/// Ready looks are files like any other, so the format can always do what we ship.
const READY: [(&str, &str); 6] = [
    ("evening", include_str!("ready/evening.toml")),
    ("forest", include_str!("ready/forest.toml")),
    ("nocturne", include_str!("ready/nocturne.toml")),
    ("paper", include_str!("ready/paper.toml")),
    ("frost", include_str!("ready/frost.toml")),
    ("blossom", include_str!("ready/blossom.toml")),
];

/// What a reading of the folder found.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    New(Choice),
    Saved(Choice),
    /// The name of the file, and what is wrong with it. The look it was stays as it is.
    Broken(String, Problem),
}

#[derive(Default)]
pub struct Shelf {
    dir: Option<PathBuf>,
    ready: Vec<Choice>,
    own: BTreeMap<String, Choice>,
    /// Every file as it was read last.
    seen: BTreeMap<String, String>,
    /// Every look as it is without glass and without anything turned, for the small pictures.
    small: BTreeMap<String, Tokens>,
    pub broken: BTreeMap<String, Problem>,
    pub desk: super::acts::Desk,
    /// What lies behind the glass instead of the desktop.
    pub picture: Option<Rc<Picture>>,
}

/// The seeds that come closest to one of the first four, to start a file from.
pub fn like(theme: Theme) -> Sheet {
    let c = Color::srgb;
    let (ground, tint) = match theme {
        Theme::Light => (c(0xFFFFFF), c(0x8A919E)),
        Theme::Dark => (c(0x0F1115), c(0xC9D2E0)),
        Theme::Black => (c(0x000000), c(0xCDD5E4)),
        Theme::Glass => (c(0x161B24), c(0xC9D8F0)),
    };
    Sheet {
        name: format!("My {}", theme.name()),
        dark: theme.is_dark(),
        ground,
        tint,
        accent: Accent::Steel,
        glass: 0,
        contrast: NORMAL,
        corners: 100,
        colors: vec![],
    }
}

fn own_id(stem: &str) -> String {
    format!("{OWN}{stem}")
}
/// A file name that is safe everywhere, out of the name of a look.
fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-');
    if out.is_empty() {
        "look".into()
    } else {
        out.into()
    }
}
fn fits(stem: &str) -> bool {
    let ok = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
    !stem.is_empty() && stem.len() <= 60 && stem.bytes().all(ok)
}
fn load(path: &Path) -> std::io::Result<String> {
    let mut bytes = vec![];
    // One byte more than allowed is enough to know that it is too much.
    let most = LONGEST as u64 + 1;
    std::fs::File::open(path)?
        .take(most)
        .read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

impl Shelf {
    /// The ready looks alone. Nothing of this device.
    pub fn ready() -> Self {
        let made = READY.iter().filter_map(|(id, text)| {
            let sheet = file::read(text).ok()?;
            Some(Choice {
                id: (*id).into(),
                name: sheet.name.clone(),
                from: Source::Sheet(Rc::new(sheet)),
            })
        });
        let first = [Theme::Glass, Theme::Light, Theme::Dark, Theme::Black];
        let mut s = Self {
            ready: first.into_iter().map(Choice::table).chain(made).collect(),
            ..Self::default()
        };
        s.draw();
        s
    }
    /// With the looks a person keeps in `dir`.
    pub fn open(dir: PathBuf) -> Self {
        let mut s = Self::ready();
        s.dir = Some(dir);
        let copy = s.copy();
        s.picture = copy.and_then(|p| Picture::open(&p)).map(Rc::new);
        for change in s.read() {
            if let Change::Broken(stem, why) = change {
                tracing::warn!("look {stem}: {why}");
            }
        }
        s
    }
    pub fn tokens(&self, id: &str) -> Option<Tokens> {
        self.small.get(id).copied()
    }
    fn draw(&mut self) {
        let made = self.all().filter(|c| matches!(c.from, Source::Sheet(_)));
        self.small = made.map(|c| (c.id.clone(), c.solid())).collect();
    }
    /// Where the copy of a person's picture lies: next to the looks, not among them.
    pub fn copy(&self) -> Option<PathBuf> {
        Some(self.dir.as_ref()?.with_file_name("background.png"))
    }
    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }
    /// In the order of the popover: the glass one first, own looks last.
    pub fn all(&self) -> impl Iterator<Item = &Choice> {
        self.ready.iter().chain(self.own.values())
    }
    pub fn find(&self, id: &str) -> Option<Choice> {
        self.all().find(|c| c.id == id).cloned()
    }
    pub fn path(&self, id: &str) -> Option<PathBuf> {
        let stem = id.strip_prefix(OWN)?;
        Some(self.dir.as_ref()?.join(format!("{stem}.toml")))
    }
    /// The text of an own look, as it is on disk.
    pub fn source(&self, id: &str) -> Option<&str> {
        self.seen.get(id.strip_prefix(OWN)?).map(String::as_str)
    }

    /// Reads the folder and says what is different. A file that is broken now keeps its old look.
    pub fn read(&mut self) -> Vec<Change> {
        let Some(dir) = &self.dir else {
            return vec![];
        };
        let mut found = BTreeMap::new();
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = e.path();
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            let hidden = stem.starts_with('.');
            if hidden || path.extension().is_none_or(|x| x != "toml") || !path.is_file() {
                continue;
            }
            if found.len() == MOST {
                tracing::warn!("more than {MOST} looks, the rest is left out");
                break;
            }
            if let Ok(text) = load(&path) {
                found.insert(stem.to_string(), text);
            }
        }
        self.own.retain(|_, c| {
            let stem = c.id.trim_start_matches(OWN);
            found.contains_key(stem)
        });
        self.broken.retain(|stem, _| found.contains_key(stem));
        let mut out = vec![];
        for (stem, text) in &found {
            if self.seen.get(stem) == Some(text) {
                continue;
            }
            match Self::judge(stem, text) {
                Ok(c) => {
                    self.broken.remove(stem);
                    let old = self.own.insert(stem.clone(), c.clone());
                    out.push(match old {
                        Some(_) => Change::Saved(c),
                        None => Change::New(c),
                    });
                }
                Err(p) => {
                    self.broken.insert(stem.clone(), p.clone());
                    out.push(Change::Broken(stem.clone(), p));
                }
            }
        }
        self.seen = found;
        self.draw();
        out
    }
    fn judge(stem: &str, text: &str) -> Result<Choice, Problem> {
        if !fits(stem) {
            return Err(Problem {
                line: 0,
                text: "A file name has letters, digits and - only".into(),
            });
        }
        let sheet = file::read(text)?;
        Ok(Choice {
            id: own_id(stem),
            name: sheet.name.clone(),
            from: Source::Sheet(Rc::new(sheet)),
        })
    }

    /// Writes an own look in one step, so nobody ever reads half a file.
    pub fn write(&mut self, id: &str, text: &str) -> std::io::Result<Choice> {
        let bad = |e: &str| std::io::Error::new(std::io::ErrorKind::InvalidInput, e.to_string());
        let stem = id.strip_prefix(OWN).ok_or_else(|| bad("not an own look"))?;
        let path = self.path(id).ok_or_else(|| bad("no folder for looks"))?;
        let c = Self::judge(stem, text).map_err(|p| bad(&p.to_string()))?;
        let dir = path.parent().ok_or_else(|| bad("no folder for looks"))?;
        std::fs::create_dir_all(dir)?;
        let half = dir.join(format!(".{stem}.new"));
        std::fs::write(&half, text)?;
        std::fs::rename(&half, &path)?;
        self.seen.insert(stem.into(), text.into());
        self.broken.remove(stem);
        self.own.insert(stem.into(), c.clone());
        self.draw();
        Ok(c)
    }
    /// A new file next to the others. Never one that is there already.
    pub fn add(&mut self, name: &str, text: &str) -> std::io::Result<Choice> {
        let first = slug(name);
        let taken = |stem: &str| {
            let id = own_id(stem);
            self.seen.contains_key(stem) || self.path(&id).is_some_and(|p| p.exists())
        };
        let stem = std::iter::once(first.clone())
            .chain((2..).map(|n| format!("{first}-{n}")))
            .find(|stem| !taken(stem))
            .unwrap_or(first);
        self.write(&own_id(&stem), text)
    }
}
