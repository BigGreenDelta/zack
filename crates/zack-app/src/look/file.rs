//! A look as one small file, to write, copy and send. Six values and nothing that runs, because
//! people paste looks from strangers.
use super::derive::derive;
use crate::theme::{Accent, Tokens};
use rune::Color;
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::Path;
use std::sync::{Arc, LazyLock};

const LONGEST: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Dark,
    Light,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sheet {
    pub name: String,
    pub mode: Mode,
    #[serde(with = "hex")]
    pub ground: Color,
    #[serde(with = "hex")]
    pub tint: Color,
    #[serde(with = "hex")]
    pub accent: Color,
    #[serde(default)]
    pub glass: u8,
}
mod hex {
    use rune::Color;
    use serde::{Deserialize, Deserializer, Serializer, de::Error};
    pub fn serialize<S: Serializer>(c: &Color, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&c.hex()[..7])
    }
    pub fn deserialize<'a, D: Deserializer<'a>>(d: D) -> Result<Color, D::Error> {
        let color = rune::hex(&String::deserialize(d)?);
        let color = color.ok_or_else(|| D::Error::custom(t!("file.a_color_looks_like_6b84a8")))?;
        Ok(color.alpha(1.0))
    }
}

impl Sheet {
    pub fn read(text: &str) -> Result<Self, String> {
        if text.len() > LONGEST {
            return Err(t!("file.too_long").into());
        }
        let sheet: Self = toml::from_str(text).map_err(|e| {
            let line = e
                .span()
                .map(|at| text[..at.start].matches('\n').count() + 1);
            let line = line.map_or(String::new(), |n| t!("file.line", n = n));
            format!("{line}{}", e.message())
        })?;
        let name = &sheet.name;
        if name.trim().is_empty() || name.chars().count() > 40 || name.contains(char::is_control) {
            return Err(t!("file.name_1_to_40_characters").into());
        }
        Ok(sheet)
    }
    /// Writes it into `dir` as a new file and returns its id. The same look twice is one file.
    pub fn add(&self, dir: &Path) -> Result<String, String> {
        let slug = slug(&self.name);
        let text = toml::to_string(self).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        for n in 1.. {
            let stem = if n == 1 {
                slug.clone()
            } else {
                format!("{slug}-{n}")
            };
            let path = dir.join(format!("{stem}.toml"));
            if !path.exists() {
                std::fs::write(&path, &text).map_err(|e| e.to_string())?;
            } else if std::fs::read_to_string(&path).ok().as_ref() != Some(&text) {
                continue;
            }
            return Ok(own(&stem));
        }
        unreachable!()
    }
}
fn slug(name: &str) -> String {
    let plain = |c: char| if c.is_alphanumeric() { c } else { '-' };
    name.to_lowercase().chars().map(plain).collect()
}
/// Files of a person never take the id of a look that comes with Zack.
fn own(stem: &str) -> String {
    format!("my-{}", slug(stem))
}

/// One look to choose, worked out.
#[derive(Debug)]
pub struct Entry {
    pub id: String,
    pub sheet: Sheet,
    pub paint: Tokens,
}
impl Entry {
    fn new(id: String, sheet: Sheet) -> Arc<Self> {
        let paint = derive(&sheet, Accent::of(sheet.accent));
        Arc::new(Self { id, sheet, paint })
    }
}

/// Every look to choose besides the four themes.
#[derive(Debug, Default)]
pub struct Shelf {
    pub looks: Vec<Arc<Entry>>,
    /// Files that are no look, and why.
    pub broken: Vec<String>,
}
impl Shelf {
    pub fn read(dir: Option<&Path>) -> Self {
        static READY: LazyLock<Vec<Arc<Entry>>> = LazyLock::new(|| {
            let files = [
                ("evening", include_str!("ready/evening.toml")),
                ("forest", include_str!("ready/forest.toml")),
                ("nocturne", include_str!("ready/nocturne.toml")),
                ("paper", include_str!("ready/paper.toml")),
                ("frost", include_str!("ready/frost.toml")),
                ("blossom", include_str!("ready/blossom.toml")),
            ];
            let entry =
                |(id, text): (&str, _)| Some(Entry::new(id.into(), Sheet::read(text).ok()?));
            files.into_iter().filter_map(entry).collect()
        });
        let mut shelf = Self {
            looks: READY.clone(),
            broken: vec![],
        };
        let files = dir.and_then(|d| std::fs::read_dir(d).ok());
        let paths = files.into_iter().flatten().flatten().map(|f| f.path());
        let mut paths: Vec<_> = paths
            .filter(|p| p.extension().is_some_and(|e| e == "toml") && p.is_file())
            .collect();
        paths.sort();
        for path in paths {
            let mut text = String::new();
            let read = std::fs::File::open(&path)
                .and_then(|f| f.take(LONGEST as u64 + 1).read_to_string(&mut text));
            let sheet = read
                .map_err(|e| e.to_string())
                .and_then(|_| Sheet::read(&text));
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            match sheet {
                Ok(sheet) => shelf.looks.push(Entry::new(own(&stem), sheet)),
                Err(why) => shelf.broken.push(t!("file.toml", stem = stem, why = why)),
            }
        }
        shelf
    }
    pub fn find(&self, id: &str) -> Option<Arc<Entry>> {
        self.looks.iter().find(|e| e.id == id).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOSS: &str = "name = \"Moss & Co\"\nmode = \"dark\"\nground = \"#101410\"\ntint = \"#a0b090\"\naccent = \"#3b6ff5\"\n";

    #[test]
    fn a_look_goes_through_a_file_unchanged() {
        for entry in Shelf::read(None).looks {
            let text = toml::to_string(&entry.sheet).unwrap();
            assert_eq!(Sheet::read(&text).unwrap(), entry.sheet, "{text}");
        }
        assert_eq!(
            Shelf::read(None).looks.len(),
            6,
            "all ready ones can be read"
        );
        let moss = Sheet::read(MOSS).unwrap();
        assert_eq!(Accent::of(moss.accent), Accent::Cobalt);
        assert_eq!(moss.glass, 0);
    }
    #[test]
    fn a_broken_look_says_where() {
        for (from, to, says) in [
            ("#101410", "green", "line 3: a color looks like #6b84a8"),
            ("dark", "dim", "line 2: "),
            ("tint", "tnit", "missing field `tint`"),
            ("Moss & Co", "", "name: "),
            ("Moss & Co", "a\\u0007b", "name: "),
        ] {
            let why = Sheet::read(&MOSS.replace(from, to)).unwrap_err();
            assert!(why.contains(says), "{to}: {why}");
        }
        assert_eq!(Sheet::read(&"#".repeat(5000)).unwrap_err(), "too long");
        assert!(Sheet::read("rm -rf /").is_err());
    }
    #[test]
    fn a_pasted_look_never_replaces_or_leaves_the_folder() {
        let dir = std::env::temp_dir().join(format!("zack-app-{}", uuid::Uuid::new_v4()));
        let mut look = Sheet::read(MOSS).unwrap();
        look.name = "../../Moss".into();
        let first = look.add(&dir).unwrap();
        assert_eq!(look.add(&dir).unwrap(), first, "the same look twice");
        look.glass = 30;
        assert_ne!(look.add(&dir).unwrap(), first, "another one of that name");
        std::fs::write(dir.join("bad.toml"), "name = 3").unwrap();
        let shelf = Shelf::read(Some(&dir));
        assert_eq!(shelf.looks.len(), 8);
        assert_eq!(shelf.find(&first).unwrap().sheet.glass, 0);
        assert!(
            shelf.broken[0].starts_with("bad.toml, line 1"),
            "{:?}",
            shelf.broken
        );
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 3);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
