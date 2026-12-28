//! One list of everything that Zack put on this computer. `install.sh`, `zack connect` and every
//! way back share it. A thing is on the list before it is in its place, and what is not on the list
//! is never changed or removed. What is on it but no longer as Zack left it stays, and is named.
use crate::{
    adapters::{Installed, Outcome},
    dir::{Dir, atomic_write},
    door::may_replace,
    error::{Context, Error, Result},
    profile::Store,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::{
    cell::{Ref, RefCell},
    collections::{BTreeMap, BTreeSet},
    fmt, fs, io,
    path::{Path, PathBuf},
};

pub const RECEIPT: &str = "receipt.json";
const COPIES: &str = "config-backup";
/// Lists of version 0.1.0, which knew two kinds of things.
const EARLIER: [&str; 2] = ["installed-clients.json", "installed-skills.json"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum What {
    Skill,
    Listener,
    Command,
    Server,
}
impl fmt::Display for What {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Skill => "Zack skill",
            Self::Listener => "listener",
            Self::Command => "zack command",
            Self::Server => "server address",
        })
    }
}
/// A whole file with the digests of what Zack wrote into it: one, or two while it changes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placed {
    pub what: What,
    digests: BTreeSet<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub text: String,
    /// The file came with the line.
    pub created: bool,
}
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct List {
    /// Entries in the files of clients.
    pub clients: BTreeMap<PathBuf, Installed>,
    /// The copy of each of these files from before the first change, by its name in `COPIES`.
    pub copies: BTreeMap<PathBuf, String>,
    pub files: BTreeMap<PathBuf, Placed>,
    pub links: BTreeMap<PathBuf, PathBuf>,
    /// Folders that were not there before.
    pub folders: BTreeSet<PathBuf>,
    pub lines: BTreeMap<PathBuf, Line>,
    /// `Zack.app`, or the program that looks after its own files on Linux.
    pub apps: BTreeSet<PathBuf>,
    /// Folders in which an app is made ready before it takes its place.
    pub staging: BTreeSet<PathBuf>,
}
/// How something on the list is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Gone,
    Ours,
    /// Not on the list, or not as Zack left it.
    Theirs,
}
/// What became of one thing that Zack put here.
#[derive(Debug)]
pub struct Gone {
    /// One sentence for the person.
    pub text: String,
    /// It is still there, and a second try may take it away.
    pub stays: bool,
}

pub fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

pub struct Receipt<'a> {
    home: &'a Dir,
    list: RefCell<List>,
}
impl<'a> Receipt<'a> {
    /// Callers hold the `lock_clients` lock. A list that cannot be read is no empty list.
    pub fn of(store: &'a Store) -> Result<Self> {
        let home = store.home();
        let list = match read(home, RECEIPT)? {
            Some(list) => list,
            None => List {
                clients: read(home, EARLIER[0])?.unwrap_or_default(),
                files: read::<BTreeMap<PathBuf, String>>(home, EARLIER[1])?
                    .into_iter()
                    .flatten()
                    .map(|(path, digest)| (path, placed(What::Skill, [digest])))
                    .collect(),
                ..List::default()
            },
        };
        let receipt = Self {
            home,
            list: RefCell::new(list),
        };
        receipt.note(|list| list.folders.extend(store.made().iter().cloned()))?;
        for name in EARLIER {
            // From now on the list above counts.
            if home.entry(name).is_ok() && receipt.save().is_ok() {
                let _ = home.remove(name);
            }
        }
        Ok(receipt)
    }
    pub fn list(&self) -> Ref<'_, List> {
        self.list.borrow()
    }
    /// Changes the list and has it on the disk before anything else happens.
    pub fn note<T>(&self, change: impl FnOnce(&mut List) -> T) -> Result<()> {
        let before = self.list.borrow().clone();
        change(&mut self.list.borrow_mut());
        if *self.list.borrow() == before {
            return Ok(());
        }
        self.save().inspect_err(|_| {
            self.list.replace(before);
        })
    }
    fn save(&self) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(&*self.list.borrow())
            .map_err(|_| Error::invalid("The path is not valid UTF-8."))?;
        self.home.write(RECEIPT, &bytes, 0o600)
    }

    pub fn state(&self, path: &Path) -> State {
        let Ok(meta) = fs::symlink_metadata(path) else {
            return State::Gone;
        };
        let list = self.list();
        let ours = if meta.is_symlink() {
            list.links.get(path) == fs::read_link(path).ok().as_ref()
        } else {
            let known = list.files.get(path).filter(|_| meta.is_file());
            known.is_some_and(|k| fs::read(path).is_ok_and(|b| k.digests.contains(&digest(&b))))
        };
        if ours { State::Ours } else { State::Theirs }
    }
    /// Creates what is missing of a folder.
    pub fn folder(&self, path: &Path) -> Result<()> {
        let missing = |p: &&Path| fs::symlink_metadata(p).is_err();
        let new: Vec<&Path> = path.ancestors().take_while(missing).collect();
        for dir in new.into_iter().rev() {
            self.note(|list| list.folders.insert(dir.into()))?;
            if let Err(e) = fs::create_dir(dir) {
                self.note(|list| list.folders.remove(dir))?;
                if e.kind() != io::ErrorKind::AlreadyExists {
                    return Err(e).at(dir.display());
                }
            }
        }
        Ok(())
    }
    /// Puts a whole file in its place, or a newer one there. A file of somebody else stays.
    pub fn place(&self, what: What, path: &Path, bytes: &[u8], mode: u32) -> Result<Outcome> {
        may_replace(path)?;
        let new = digest(bytes);
        let outcome = match self.state(path) {
            State::Gone => Outcome::Installed,
            State::Ours if fs::read(path).is_ok_and(|old| old == bytes) => {
                return Ok(Outcome::Unchanged);
            }
            State::Ours => Outcome::Updated,
            State::Theirs => return Ok(Outcome::Collision(what.to_string())),
        };
        if let Some(dir) = path.parent() {
            self.folder(dir)?;
        }
        self.expect(what, path, &new)?;
        atomic_write(path, bytes, mode)?;
        self.note(|list| list.files.insert(path.into(), placed(what, [new])))?;
        Ok(outcome)
    }
    /// Another part of Zack is about to write this into the file.
    pub fn expect(&self, what: What, path: &Path, digest: &str) -> Result<()> {
        self.note(|list| {
            let file = list.files.entry(path.into());
            let file = file.or_insert_with(|| placed(what, []));
            file.digests.insert(digest.into());
        })
    }
    /// Whoever writes the file is done with it.
    pub fn settled(&self, path: &Path) -> Result<()> {
        let now = fs::read(path).map(|bytes| digest(&bytes)).ok();
        self.note(|list| match now {
            Some(now) => {
                let file = list.files.get_mut(path);
                if let Some(file) = file.filter(|f| f.digests.contains(&now)) {
                    file.digests = [now].into();
                }
            }
            None => drop(list.files.remove(path)),
        })
    }
    /// Puts a link in its place. The caller has asked for the `state` of the place.
    pub fn link(&self, path: &Path, target: &Path) -> Result<()> {
        if fs::read_link(path).is_ok_and(|to| to == target) {
            return Ok(());
        }
        if self.state(path) == State::Ours {
            fs::remove_file(path).at(path.display())?;
        }
        self.note(|list| {
            list.files.remove(path);
            list.links.insert(path.into(), target.into());
        })?;
        std::os::unix::fs::symlink(target, path).at(path.display())
    }
    /// Takes away the files of one kind. What the person made of them is theirs from now on.
    pub fn take(&self, what: What, say: &mut dyn FnMut(bool, String)) -> Result<()> {
        let files = self.list().files.clone();
        for path in files.iter().filter(|(_, f)| f.what == what).map(|f| f.0) {
            self.take_one(path, &what.to_string(), say)?;
        }
        Ok(())
    }
    pub fn take_one(
        &self,
        path: &Path,
        what: &str,
        say: &mut dyn FnMut(bool, String),
    ) -> Result<()> {
        let at = path.display();
        match self.state(path) {
            State::Gone => {}
            State::Ours => {
                if let Err(e) = fs::remove_file(path) {
                    say(true, format!("The {what} is still in {at}: {e}"));
                    return Ok(());
                }
            }
            State::Theirs => say(
                false,
                format!("Your own version of the {what} stays in {at}"),
            ),
        }
        self.note(|list| {
            list.files.remove(path);
            list.links.remove(path);
        })
    }

    /// Keeps a file as it is now, unless there is a copy of it from earlier. It may hold
    /// credentials of other tools, so the copy is in Zack's own private folder.
    pub fn copy(&self, place: &Path, bytes: &[u8]) -> Result<()> {
        self.folder(&self.home.path().join(COPIES))?;
        let dir = self.home.private_child(COPIES)?;
        let known = self.list().copies.get(place).cloned();
        if known.is_some_and(|name| dir.entry(name).is_ok()) {
            return Ok(());
        }
        let name = place.file_name().unwrap_or_default().to_string_lossy();
        dir.keep(&name, bytes, |free| {
            self.note(|list| list.copies.insert(place.into(), free.into()))
        })
        .map(drop)
    }
    /// A copy goes once its file has the same bytes again. Every other one stays and is named,
    /// and those of files that still have an entry are still needed.
    pub fn settle(&self, say: &mut dyn FnMut(bool, String)) -> Result<()> {
        let mut stay = String::new();
        let done: Vec<(PathBuf, String)> = {
            let list = self.list();
            let done = list.copies.iter();
            let done = done.filter(|(place, _)| !list.clients.contains_key(*place));
            done.map(|(p, n)| (p.clone(), n.clone())).collect()
        };
        for (place, name) in done {
            if let Ok(dir) = self.home.child(COPIES)
                && dir.entry(&name).is_ok()
            {
                let copy = dir.read_private(&name).ok();
                let same = |bytes: Vec<u8>| copy.is_some_and(|copy| *copy == bytes);
                if !fs::read(&place).is_ok_and(same) || dir.remove(&name).is_err() {
                    stay += &format!("\n  {name} of {}", place.display());
                }
            }
            self.note(|list| list.copies.remove(&place))?;
        }
        if !stay.is_empty() {
            let dir = self.home.path().join(COPIES);
            let dir = dir.display();
            let text = format!("Copies of your files from before Zack stay in {dir}:{stay}");
            say(false, text);
        }
        Ok(())
    }
    /// The last step. Folders go when they are empty, and the list goes when nothing is on it.
    pub fn close(self) -> Result<()> {
        let folders = self.list().folders.clone();
        // What is inside comes first.
        let empty = |dirs: &mut dyn Iterator<Item = &PathBuf>| -> Vec<PathBuf> {
            dirs.filter(|dir| fs::remove_dir(dir).is_ok() || !dir.exists())
                .cloned()
                .collect()
        };
        let gone = empty(&mut folders.iter().rev());
        self.note(|list| list.folders.retain(|dir| !gone.contains(dir)))?;
        let rest = List {
            folders: BTreeSet::new(),
            ..self.list().clone()
        };
        if rest != List::default() {
            return Ok(());
        }
        let folders = self.list().folders.clone();
        match self.home.remove(RECEIPT) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e).at(RECEIPT),
            _ => {}
        }
        empty(&mut folders.iter().rev());
        Ok(())
    }
}
fn placed(what: What, digests: impl IntoIterator<Item = String>) -> Placed {
    Placed {
        what,
        digests: digests.into_iter().collect(),
    }
}
fn read<T: DeserializeOwned>(home: &Dir, name: &str) -> Result<Option<T>> {
    let why = match home.read_private(name) {
        Err(e) if e.is_not_found() => return Ok(None),
        Err(e) => e.to_string(),
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(list) => return Ok(Some(list)),
            Err(e) => e.to_string(),
        },
    };
    let path = home.path().join(name);
    let path = path.display();
    Err(Error::invalid(format!(
        "Nobody can tell what Zack put on this computer, so nothing was changed. {path}: {why}"
    )))
}
