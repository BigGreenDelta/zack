//! The one way into the files of other tools: read, check strictly, change, check again, write.
//! A file that its own tool could not read is never touched.
use crate::{
    adapters::Outcome,
    dir::atomic_replace,
    document,
    error::{Context, Error, Result},
};
use serde_json::{Value, json};
use std::{borrow::Cow, fs, io, os::unix::fs::PermissionsExt, path::Path};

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
        let written = atomic_replace(path, after.as_bytes(), mode, || {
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
