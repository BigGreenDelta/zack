//! The one door. Nothing outside of this file removes, renames or replaces a file of this
//! computer, see `clippy.toml`. `take` removes a thing that still is what the receipt says, `put`
//! replaces a file, and `edit_file` changes one of another tool: read, check strictly, change,
//! check again, write. A file that its own tool could not read is never touched.
//!
//! Besides, only `Dir` removes and replaces, and only entries of Zack's own private folder: the
//! state it rewrites all the time, old connections and offloaded results. `zack skill export`
//! uses it for the folder that the person names.
#![allow(clippy::disallowed_methods)]
use crate::{
    adapters::Outcome,
    dir::Dir,
    document,
    error::{Context, Error, Result},
    receipt::{Receipt, digest},
};
use serde_json::{Value, json};
use std::{
    borrow::Cow,
    collections::BTreeMap,
    fs, io,
    os::unix::fs::{FileTypeExt, PermissionsExt},
    path::{Path, PathBuf},
};

/// What has to be true of a thing right before it goes.
pub enum Ours<'a> {
    /// A plain file with these bytes.
    File(&'a dyn Fn(&[u8]) -> bool),
    /// A link to this place.
    Link(&'a Path),
    Socket,
    /// A folder with nothing in it.
    Empty,
    /// A folder with everything in it, by its `tree_digest`.
    Tree(&'a dyn Fn(&str) -> bool),
}
/// Removes something. `false`: it is not what it should be, so it is still there.
pub fn take(path: &Path, ours: Ours) -> io::Result<bool> {
    let kind = match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(true),
        meta => meta?.file_type(),
    };
    match ours {
        Ours::File(is) if kind.is_file() && is(&fs::read(path)?) => fs::remove_file(path)?,
        Ours::Link(to) if kind.is_symlink() && fs::read_link(path)? == to => fs::remove_file(path)?,
        Ours::Socket if kind.is_socket() => fs::remove_file(path)?,
        Ours::Tree(is) if kind.is_dir() && is(&tree_digest(path)?) => {
            // Or everything in it would be gone before the folder itself cannot go.
            if !path.parent().is_some_and(writable) {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            fs::remove_dir_all(path)?;
        }
        Ours::Empty if kind.is_dir() => {
            if fs::read_dir(path)?.next().is_some() {
                return Ok(false);
            }
            fs::remove_dir(path)?;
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
/// Gives something of ours another name that is free.
pub fn shift(from: &Path, to: &Path) -> io::Result<()> {
    match fs::symlink_metadata(to) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => fs::rename(from, to),
        Err(e) => Err(e),
        Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
    }
}
/// Puts a file in its place in one step. `check` looks right before that whether it still may. The
/// directory may be reached through links. From then on its handle counts.
pub fn put(
    receipt: &Receipt,
    path: &Path,
    bytes: &[u8],
    mode: u32,
    check: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(Error::invalid(format!("{} is no file.", path.display())));
    };
    let dir = Dir::open(&fs::canonicalize(dir).at(dir.display())?)?;
    let unique = format!(".{}.{}.tmp", name.display(), uuid::Uuid::new_v4().simple());
    // Whoever is stopped before the last step leaves this one behind.
    let unfinished = dir.path().join(&unique);
    receipt.note(|list| list.unfinished.insert(unfinished.clone()))?;
    let done = dir.replace_through(unique.as_ref(), name, bytes, mode, check);
    if fs::symlink_metadata(&unfinished).is_err() {
        receipt.note(|list| list.unfinished.remove(&unfinished))?;
    }
    done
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
/// Edits a file in place of its final target, so dotfile links survive. `edit` gets the text with
/// plain line feeds and no byte order mark, and what it says. A file that has the mark or Windows
/// line endings keeps them.
pub fn edit_file(
    receipt: &Receipt,
    path: &Path,
    rules: &Rules,
    edit: impl Fn(&str, &Value) -> Result<Edit, String>,
) -> Result<Outcome> {
    let others = |mut data: Value| {
        (rules.without)(&mut data);
        // An empty document says as much as none.
        if data == json!({}) { Value::Null } else { data }
    };
    let changing = || Error::invalid("the client keeps changing this file. Try again");
    for _ in 0..3 {
        let before = read_text(path)?;
        let text = before.as_deref().unwrap_or_default();
        let (mark, text) = match text.strip_prefix(MARK) {
            Some(text) => (MARK, text),
            None => ("", text),
        };
        let windows = text.contains('\n') && !text.replace("\r\n", "").contains('\n');
        let plain = match windows {
            true => Cow::Owned(text.replace("\r\n", "\n")),
            false => Cow::Borrowed(text),
        };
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
            Ok(meta) => meta.permissions().mode() & 0o777,
            Err(_) => 0o600,
        };
        (rules.ready)(before.as_deref())?;
        let after = match windows {
            true => after.replace('\n', "\r\n"),
            false => after,
        };
        let after = [mark, &after].concat();
        let mut raced = false;
        let written = put(receipt, path, after.as_bytes(), mode, || {
            raced = read_text(path)? != before;
            if raced { Err(changing()) } else { Ok(()) }
        });
        if !raced {
            return written.map(|()| outcome);
        }
    }
    Err(changing())
}
const MARK: &str = "\u{feff}";
