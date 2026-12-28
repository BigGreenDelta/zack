//! The one door. Nothing outside of this file removes, renames or replaces a file of this
//! computer. `clippy.toml` forbids the calls of the standard library, and those of `dir.rs` are
//! private to this module. There are two ways in:
//!
//! 1. Files among those of other tools. `take` removes a thing that still is what the receipt says,
//!    `shift` renames one, `put` replaces a file, and `edit_file` changes one of another tool: read,
//!    check strictly, change, check again, write. A file that its own tool could not read is never
//!    touched, and neither is a link: the file behind it changes in its own folder. What somebody
//!    else saves at the same moment is never lost: `put` keeps what it replaced until it has looked.
//! 2. `own`: the state in Zack's private folder, which it rewrites all the time, the unfinished
//!    folder of `zack export`, and the index of a handover.
//!
//! Old copies of Zack itself leave through `trash`, whole and only to where the person finds them.
#![allow(clippy::disallowed_methods)]
use crate::{
    adapters::Outcome,
    document,
    error::{Context, Error, Result},
    os,
    receipt::{Receipt, digest},
};
use dir::Dir;
use serde_json::{Value, json};
use std::{
    borrow::Cow,
    collections::BTreeMap,
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
};

#[cfg_attr(windows, path = "door/dir_windows.rs")]
pub mod dir;
#[cfg(unix)]
pub mod trash;
/// No older Zack was ever made for Windows, so nothing there goes to the trash.
#[cfg(windows)]
pub mod trash {
    use std::{io, path::Path, path::PathBuf};
    pub fn inode(_: &Path) -> io::Result<u64> {
        Err(io::ErrorKind::Unsupported.into())
    }
    pub fn give(_: &Path, _: &Path, _: u64, _: &str) -> io::Result<PathBuf> {
        Err(io::ErrorKind::Unsupported.into())
    }
    pub fn back(_: &Path, _: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// Files that only Zack has: below its private folder, and the index of a handover in git's.
pub mod own {
    use super::{Dir, OsStr, Result, io};
    /// Replaces a file in one step, but no link and no folder.
    pub fn write(dir: &Dir, name: &str, bytes: &[u8]) -> Result<()> {
        dir.replace(name, bytes, 0o600, || dir.check_replaceable(name))
    }
    pub fn remove(dir: &Dir, name: impl AsRef<OsStr>) -> io::Result<()> {
        dir.remove(name)
    }
    /// Only the name changes, so there is no moment without the file, and nothing to wait for.
    pub fn rename(dir: &Dir, from: &str, to: &str) -> io::Result<()> {
        dir.rename(from.as_ref(), to.as_ref())
    }
}

/// What has to be true of a thing right before it goes.
pub enum Ours<'a> {
    /// A plain file with these bytes.
    File(&'a dyn Fn(&[u8]) -> bool),
    /// A link to this place.
    Link(&'a Path),
    Socket,
    /// A folder with nothing in it.
    Empty,
    /// A folder with everything in it. Only for one that `shift` looked at when it got this name.
    Tree,
}
/// Removes something. `false`: it is not what it should be, so it is still there.
pub fn take(path: &Path, ours: Ours) -> io::Result<bool> {
    let meta = match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(true),
        meta => meta?,
    };
    let kind = meta.file_type();
    // Nobody on Windows can read what is locked, and Zack locks files with nothing in them.
    let read = || match cfg!(windows) && meta.len() == 0 {
        true => Ok(vec![]),
        false => fs::read(path),
    };
    match ours {
        Ours::File(is) if kind.is_file() && is(&read()?) => {
            os::patiently(|| fs::remove_file(path))?
        }
        Ours::Link(to) if kind.is_symlink() && fs::read_link(path)? == to => {
            os::patiently(|| fs::remove_file(path))?
        }
        Ours::Socket if os::is_socket(kind) => os::patiently(|| fs::remove_file(path))?,
        Ours::Tree if kind.is_dir() => {
            // Or everything in it would be gone before the folder itself cannot go.
            if !path.parent().is_some_and(writable) {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            os::patiently(|| fs::remove_dir_all(path))?;
        }
        Ours::Empty if kind.is_dir() => {
            if fs::read_dir(path)?.next().is_some() {
                return Ok(false);
            }
            os::patiently(|| fs::remove_dir(path))?;
        }
        _ => return Ok(false),
    }
    Ok(true)
}
/// Whether entries of this folder can come and go.
pub fn writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".zack-{}", uuid::Uuid::new_v4().simple()));
    fs::create_dir(&probe).is_ok() && fs::remove_dir(&probe).is_ok()
}
/// Gives a folder another name that is free. `false`: its `tree_digest` is not one of ours, so it is
/// still there.
pub fn shift(from: &Path, to: &Path, ours: &dyn Fn(&str) -> bool) -> io::Result<bool> {
    match fs::symlink_metadata(to) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
        Ok(_) => return Err(io::ErrorKind::AlreadyExists.into()),
    }
    if !fs::symlink_metadata(from)?.is_dir() || !ours(&tree_digest(from)?) {
        return Ok(false);
    }
    fs::rename(from, to).map(|()| true)
}
/// What is in the place of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Was {
    Nothing,
    File(Vec<u8>),
    Link(PathBuf),
    Else,
}
impl Was {
    pub fn at(path: &Path) -> io::Result<Self> {
        let kind = match fs::symlink_metadata(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::Nothing),
            meta => meta?.file_type(),
        };
        if kind.is_symlink() {
            return fs::read_link(path).map(Self::Link);
        }
        match kind.is_file() {
            true => fs::read(path).map(Self::File),
            false => Ok(Self::Else),
        }
    }
    /// Enough to know it again by a name.
    fn mark(&self) -> String {
        let mut mark = match self {
            Self::Nothing => "nothing".into(),
            Self::File(bytes) => digest(bytes),
            Self::Link(to) => digest(format!("link {}", to.display()).as_bytes()),
            Self::Else => "else".into(),
        };
        mark.truncate(16);
        mark
    }
    /// Removes it, if it still is this.
    fn drop_at(&self, path: &Path) -> io::Result<bool> {
        match self {
            Self::Nothing => Ok(!is_there(path)),
            Self::File(bytes) => take(path, Ours::File(&|now| now == bytes)),
            Self::Link(to) => take(path, Ours::Link(to)),
            Self::Else => Ok(false),
        }
    }
}
/// What came of a file for a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum Put {
    Done,
    /// Somebody else was there at the same moment. That version is in the place, and not ours.
    Raced,
}
/// Puts a file in its place. `may` says whether what is there may go. It is asked right before
/// that, and once more about what really went: if that is another version, it returns to its place.
/// A place with nothing in it is only taken as long as nothing is there. The directory may be
/// reached through links. From then on its handle counts. A link in the place itself stays, unless
/// it is one of Zack's.
pub fn put(
    receipt: &Receipt,
    path: &Path,
    bytes: &[u8],
    mode: u32,
    may: impl Fn(&Was) -> Result<bool>,
) -> Result<Put> {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(Error::invalid(format!("{} is no file.", path.display())));
    };
    let dir = Dir::open(&os::canonicalize(dir).at(dir.display())?)?;
    let new = Was::File(bytes.into());
    let old = Was::at(&dir.path().join(name)).at(path.display())?;
    // Whoever is stopped before the last step leaves these behind, and `clear` has to know what
    // each of them is.
    let id = uuid::Uuid::new_v4().simple();
    let start = format!(".{}.{id}", name.display());
    let marks = format!("{}-{}", new.mark(), old.mark());
    let names = [
        format!("{start}.tmp"),
        format!("{start}.{marks}{}", ASIDE[0]),
        format!("{start}.{marks}{}", ASIDE[1]),
    ];
    let all = names.each_ref().map(|name| dir.path().join(name));
    receipt.note(|list| list.unfinished.extend(all.iter().cloned()))?;
    let trade = Trade {
        dir: &dir,
        name,
        names: names.each_ref().map(OsStr::new),
        new,
    };
    let done = trade.run(bytes, mode, |now| {
        if matches!(now, Was::Link(_)) && !receipt.list().links.contains_key(path) {
            return Err(Error::invalid(format!("{} is a link now", path.display())));
        }
        may(now)
    });
    let _ = take(&all[0], Ours::File(&|_| true));
    let mut kept = vec![];
    for aside in &all[1..] {
        // One that cannot go yet stays on the list.
        if let Ok(Left::Theirs(_)) = settle_aside(aside) {
            kept.push(aside.display().to_string());
            receipt.note(|list| list.unfinished.remove(aside))?;
        }
    }
    receipt.note(|list| {
        for path in all.iter().filter(|path| !is_there(path)) {
            list.unfinished.remove(path);
        }
    })?;
    match kept.is_empty() {
        true => done,
        false => Err(Error::invalid(theirs(path, kept.join(" and ")))),
    }
}
/// The ends of the two names for what was in a place.
const ASIDE: [&str; 2] = [".old", ".back"];
fn theirs(place: &Path, aside: impl std::fmt::Display) -> String {
    format!(
        "another program saved {} while Zack was changing it. What it saved before is {aside}",
        place.display()
    )
}
struct Trade<'a> {
    dir: &'a Dir,
    name: &'a OsStr,
    /// For the new file, for what it replaces, and for what comes back.
    names: [&'a OsStr; 3],
    new: Was,
}
impl Trade<'_> {
    fn run(&self, bytes: &[u8], mode: u32, may: impl Fn(&Was) -> Result<bool>) -> Result<Put> {
        let (dir, name) = (self.dir, self.name);
        let [temp, aside, back] = self.names;
        let place = dir.path().join(name);
        let at = |name: &OsStr| Was::at(&dir.path().join(name)).at(place.display());
        // Theirs is gone from the place, or one of theirs came there between two steps.
        let raced = |e: &io::Error| {
            [io::ErrorKind::NotFound, io::ErrorKind::AlreadyExists].contains(&e.kind())
        };
        dir.prepare(temp, name, bytes, mode)?;
        let now = at(name)?;
        if !may(&now)? {
            return Ok(Put::Raced);
        }
        hook::now(&place);
        if now == Was::Nothing {
            return match dir.rename_new(temp, name) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(Put::Raced),
                done => {
                    done.at(place.display())?;
                    dir.settle().map(|()| Put::Done)
                }
            };
        }
        match dir.swap(temp, name, aside) {
            Err(e) if raced(&e) => return Ok(Put::Raced),
            done => done.at(place.display())?,
        }
        let was = at(aside)?;
        let fine = may(&was);
        if matches!(fine, Ok(true)) {
            // It is what `may` knows, so nobody needs it.
            let _ = was.drop_at(&dir.path().join(aside));
            return dir.settle().map(|()| Put::Done);
        }
        // Somebody saved this between the look and the step, so it goes back.
        hook::now(&place);
        match dir.swap(aside, name, back) {
            // `settle_aside` gives it the place if that is free now.
            Err(e) if raced(&e) => return fine.map(|_| Put::Raced),
            done => done.at(place.display())?,
        }
        if at(back)? != self.new {
            // They saved once more, over ours. The last one stays in the place.
            dir.swap(back, name, aside).at(place.display())?;
        }
        dir.settle()?;
        fine.map(|_| Put::Raced)
    }
}
/// What became of a file that `put` set aside.
pub enum Left {
    Gone,
    /// It is from somebody else, and for this place.
    Theirs(String),
}
/// Decides about what `put` set aside, also for one that was stopped in the middle. Only what is
/// known goes: the new file, and the one that it was made from.
pub fn settle_aside(aside: &Path) -> Result<Left> {
    let name = aside.file_name().unwrap_or_default().to_string_lossy();
    let parts: Vec<&str> = name.rsplitn(4, '.').collect();
    let (Some(dir), &[_, marks, _, name]) = (aside.parent(), &*parts) else {
        return Err(Error::invalid(format!(
            "{} is no such file",
            aside.display()
        )));
    };
    let place = dir.join(name.strip_prefix('.').unwrap_or(name));
    let was = Was::at(aside).at(aside.display())?;
    let mark = was.mark();
    let (new, old) = marks.split_once('-').unwrap_or_default();
    if was == Was::Nothing {
        return Ok(Left::Gone);
    }
    if mark != new && !is_there(&place) {
        // Stopped between the two steps of a system that has no single one.
        let dir = Dir::open(dir)?;
        let (from, to) = (aside.file_name(), place.file_name());
        dir.rename_new(from.unwrap_or_default(), to.unwrap_or_default())
            .at(place.display())?;
        return Ok(Left::Gone);
    }
    if (mark == new || mark == old) && was.drop_at(aside).at(aside.display())? {
        return Ok(Left::Gone);
    }
    Ok(Left::Theirs(theirs(&place, aside.display())))
}
/// Whether `put` gave a file this name.
pub fn is_aside(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    ASIDE.iter().any(|end| name.ends_with(end))
}
/// Lets a test act between the last look at a place and the step after it.
#[cfg(not(test))]
mod hook {
    use std::path::Path;
    pub fn now(_: &Path) {}
    pub fn between(_: &Path) {}
    #[cfg(unix)]
    pub const fn is_plain() -> bool {
        false
    }
}
#[cfg(test)]
pub mod hook {
    use std::{cell::Cell, cell::RefCell, path::Path};
    type Act = Box<dyn FnMut(&Path)>;
    thread_local! {
        static ACT: RefCell<Option<Act>> = const { RefCell::new(None) };
        static BETWEEN: RefCell<Option<Act>> = const { RefCell::new(None) };
        static PLAIN: Cell<bool> = const { Cell::new(false) };
    }
    pub fn now(place: &Path) {
        // Taken out, because it may write through the door itself.
        let act = ACT.take();
        if let Some(mut act) = act {
            act(place);
            ACT.with(|now| {
                now.borrow_mut().get_or_insert(act);
            });
        }
    }
    /// Between two steps, where there is no single one: nothing is in the place.
    pub fn between(place: &Path) {
        if let Some(mut act) = BETWEEN.take() {
            act(place);
        }
    }
    /// Only the next time.
    pub fn set_between(act: impl FnMut(&Path) + 'static) {
        BETWEEN.set(Some(Box::new(act)));
    }
    pub fn set(act: impl FnMut(&Path) + 'static) {
        ACT.set(Some(Box::new(act)));
    }
    pub fn end() {
        ACT.set(None);
        BETWEEN.set(None);
        PLAIN.set(false);
    }
    /// As on a file system that knows nothing but a plain rename.
    #[cfg(unix)]
    pub fn plain() {
        PLAIN.set(true);
    }
    #[cfg(unix)]
    pub fn is_plain() -> bool {
        PLAIN.get()
    }
}
/// Every name, kind, link target and byte below a folder in one word.
pub fn tree_digest(root: &Path) -> io::Result<String> {
    let mut found = BTreeMap::new();
    let mut open = vec![PathBuf::new()];
    while let Some(dir) = open.pop() {
        for entry in fs::read_dir(root.join(&dir))? {
            let entry = entry?;
            let (name, path) = (dir.join(entry.file_name()), entry.path());
            let kind = entry.file_type()?;
            let what = if kind.is_dir() {
                open.push(name.clone());
                "folder".into()
            } else if kind.is_symlink() {
                format!("link {:?}", fs::read_link(path)?)
            } else if kind.is_file() {
                digest(&fs::read(path)?)
            } else {
                "other".into()
            };
            found.insert(name, what);
        }
    }
    Ok(digest(format!("{found:?}").as_bytes()))
}

/// How the tool reads its file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Json,
    /// With comments and trailing commas.
    Jsonc,
    Toml,
    Yaml,
    /// Instructions for a model.
    Text,
}
impl Form {
    pub fn read(self, text: &str) -> Result<Value, String> {
        match self {
            Self::Json => document::strict_json(text),
            Self::Jsonc => document::json(text),
            Self::Toml => document::toml(text),
            Self::Yaml => document::yaml(text),
            Self::Text => Ok(Value::Null),
        }
    }
}
pub enum Edit {
    Write(String, Outcome),
    Collision(String),
}
/// What may differ after an edit, and what has to be on the disk before one.
pub struct Rules<'a> {
    pub form: Form,
    /// Takes out what the edit may change. The rest has to stay equal.
    pub without: &'a dyn Fn(&mut Value),
    /// Gets the file as it is, right before the change.
    pub ready: &'a dyn Fn(Option<&str>) -> Result<()>,
}

/// A file by its name, and where it is behind all links.
pub struct Spot {
    name: PathBuf,
    place: PathBuf,
}
impl Spot {
    pub fn of(name: &Path) -> Result<Self> {
        let place = match (os::canonicalize(name), name.parent(), name.file_name()) {
            (Ok(place), ..) => place,
            (Err(e), ..) if name.is_symlink() => {
                return Err(Error::invalid(match e.kind() {
                    io::ErrorKind::NotFound => "it is a link to a file that is missing".into(),
                    _ => format!("it is a link that leads nowhere: {e}"),
                }));
            }
            (Err(e), Some(dir), Some(file)) if e.kind() == io::ErrorKind::NotFound => {
                // For one that is not there yet its folder counts.
                os::canonicalize(dir).map_or_else(|_| name.into(), |dir| dir.join(file))
            }
            (Err(e), ..) => return Err(e).at("cannot read"),
        };
        Ok(Self {
            name: name.into(),
            place,
        })
    }
    /// The file itself, which is no link.
    pub fn place(&self) -> &Path {
        &self.place
    }
    fn is_still_there(&self) -> bool {
        Self::of(&self.name).is_ok_and(|now| now.place == self.place)
    }
}
/// Whether something has this name, also a link that leads nowhere.
pub fn is_there(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}
/// What the file of another tool says, read like `edit_file` reads it. `None`: nobody can tell.
pub fn look(path: &Path, form: Form) -> Option<Value> {
    let text = fs::read_to_string(path).ok()?;
    let (_, _, plain) = plain(&text);
    // Many a tool reads comments although its own documents say nothing about them.
    let read = form.read(&plain);
    read.or_else(|e| match form {
        Form::Json => Form::Jsonc.read(&plain),
        _ => Err(e),
    })
    .ok()
}
/// The byte order mark, whether the lines end like on Windows, and the text without both.
fn plain(text: &str) -> (&str, bool, Cow<'_, str>) {
    let (mark, text) = text.split_at(if text.starts_with(MARK) {
        MARK.len()
    } else {
        0
    });
    let windows = text.contains('\n') && !text.replace("\r\n", "").contains('\n');
    let plain = match windows {
        true => Cow::Owned(text.replace("\r\n", "\n")),
        false => Cow::Borrowed(text),
    };
    (mark, windows, plain)
}
fn read_text(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).at("cannot read"),
    }
}
/// A file that its owner protected, or a link whose file is missing, is not ours to replace.
pub fn may_replace(path: &Path) -> Result<()> {
    let link = fs::symlink_metadata(path).is_ok_and(|m| m.is_symlink());
    match fs::metadata(path) {
        Err(_) if link => Err(Error::invalid("it is a link to a file that is missing")),
        Err(_) => Ok(()),
        Ok(meta) => {
            let refused = |e: io::Error| {
                use io::ErrorKind::{PermissionDenied, ReadOnlyFilesystem};
                matches!(e.kind(), PermissionDenied | ReadOnlyFilesystem)
            };
            // Opening changes nothing. It also sees other owners and access lists.
            let opened = fs::OpenOptions::new().write(true).open(path);
            if meta.permissions().readonly() || opened.err().is_some_and(refused) {
                return Err(Error::invalid("the file is read-only"));
            }
            Ok(())
        }
    }
}
/// Edits the file behind all links, in its own folder. The links stay as they are, and when one of
/// them leads somewhere else before the end, nothing is written. `edit` gets the text with
/// plain line feeds and no byte order mark, and what it says. A file that has the mark or Windows
/// line endings keeps them.
pub fn edit_file(
    receipt: &Receipt,
    spot: &Spot,
    rules: &Rules,
    edit: impl Fn(&str, &Value) -> Result<Edit, String>,
) -> Result<Outcome> {
    let others = |mut data: Value| {
        (rules.without)(&mut data);
        // An empty document says as much as none.
        if data == json!({}) { Value::Null } else { data }
    };
    let path = spot.place();
    for _ in 0..5 {
        let before = read_text(path)?;
        let text = before.as_deref().unwrap_or_default();
        let (mark, windows, plain) = plain(text);
        let data = rules.form.read(&plain).map_err(Error::Invalid)?;
        let (after, outcome) = match edit(&plain, &data).map_err(Error::Invalid)? {
            Edit::Collision(what) => return Ok(Outcome::Collision(what)),
            Edit::Write(after, _) if after == plain => return Ok(Outcome::Unchanged),
            Edit::Write(after, outcome) => (after, outcome),
        };
        let now = rules.form.read(&after);
        if now.is_ok_and(|now| others(data) == others(now)) {
            // Only what the edit is for has changed.
        } else {
            return Err(Error::invalid(
                "the file is written in a way that Zack cannot edit safely",
            ));
        }
        may_replace(path)?;
        let mode = match fs::metadata(path) {
            Ok(meta) => os::mode(&meta) & 0o777,
            Err(_) => 0o600,
        };
        (rules.ready)(before.as_deref())?;
        let after = match windows {
            true => after.replace('\n', "\r\n"),
            false => after,
        };
        let after = [mark, &after].concat();
        let was = before.map_or(Was::Nothing, |text| Was::File(text.into_bytes()));
        let put = put(receipt, path, after.as_bytes(), mode, |now| {
            if !spot.is_still_there() {
                return Err(Error::invalid("the file is somewhere else now. Try again"));
            }
            Ok(*now == was)
        });
        if put? == Put::Done {
            return Ok(outcome);
        }
    }
    Err(Error::invalid(
        "the client keeps changing this file, so it stays as the client wrote it. Try again",
    ))
}
const MARK: &str = "\u{feff}";

#[cfg(test)]
mod tests;
