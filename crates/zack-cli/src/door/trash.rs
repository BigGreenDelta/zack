//! Old copies of Zack leave their place here. They are moved, never deleted, and only as long as they
//! are what somebody looked at before.
use super::{Path, PathBuf, fs, io, is_there};
use std::{
    fmt::Write as _,
    io::Write as _,
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
};

/// One thing under one name. What gets the name later is something else.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Seen {
    pub path: PathBuf,
    /// The folder behind all links.
    pub dir: PathBuf,
    thing: (u64, u64, u64, i64, i64),
}
impl Seen {
    pub fn of(path: &Path) -> io::Result<Self> {
        Ok(Self {
            path: path.into(),
            dir: fs::canonicalize(path.parent().unwrap_or(path))?,
            thing: thing(path)?,
        })
    }
    pub fn inode(&self) -> u64 {
        self.thing.1
    }
    pub fn is_still(&self) -> io::Result<()> {
        match Self::of(&self.path)? == *self {
            true => Ok(()),
            false => Err(io::Error::other("somebody changed it just now")),
        }
    }
    /// Gives it another name that is free, on the same disk.
    pub fn shift(&self, to: &Path) -> io::Result<()> {
        if is_there(to) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        self.is_still()?;
        fs::rename(&self.path, to)?;
        if thing(to)? != self.thing {
            // It changed between the look and the move.
            fs::rename(to, &self.path)?;
            return Err(io::Error::other("somebody changed it just now"));
        }
        Ok(())
    }
}
fn thing(path: &Path) -> io::Result<(u64, u64, u64, i64, i64)> {
    let m = fs::symlink_metadata(path)?;
    Ok((m.dev(), m.ino(), m.size(), m.mtime(), m.mtime_nsec()))
}

/// Moves something to the trash that every Linux desktop shows, by the rules of freedesktop.org.
/// `data`: the person's `XDG_DATA_HOME`. `from`: where the person knows it. `now` as
/// `2026-12-28T14:00:00`, in the time of the person.
pub fn give(data: &Path, old: &Seen, from: &Path, now: &str) -> io::Result<()> {
    let (files, info) = (data.join("Trash/files"), data.join("Trash/info"));
    for dir in [&files, &info] {
        let mut make = fs::DirBuilder::new();
        make.recursive(true).mode(0o700).create(dir)?;
    }
    let text = format!("[Trash Info]\nPath={}\nDeletionDate={now}\n", escaped(from));
    let name = from.file_name().unwrap_or_default().to_string_lossy();
    let more = (2..1000).map(|n| format!("{name}.{n}"));
    for name in std::iter::once(name.to_string()).chain(more) {
        let note = info.join(format!("{name}.trashinfo"));
        let mut new = fs::OpenOptions::new();
        // Whoever makes the note has the name.
        let mut file = match new.write(true).create_new(true).mode(0o600).open(&note) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            file => file?,
        };
        let written = file.write_all(text.as_bytes());
        let moved = written.and_then(|()| old.shift(&files.join(&name)));
        let Err(why) = moved else { return Ok(()) };
        fs::remove_file(&note)?;
        if why.kind() != io::ErrorKind::AlreadyExists {
            return Err(why);
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}
fn escaped(path: &Path) -> String {
    let mut out = String::new();
    for b in path.as_os_str().as_encoded_bytes() {
        match b {
            b'/' | b'-' | b'_' | b'.' | b'~' => out.push(char::from(*b)),
            b if b.is_ascii_alphanumeric() => out.push(char::from(*b)),
            b => drop(write!(out, "%{b:02X}")),
        }
    }
    out
}
