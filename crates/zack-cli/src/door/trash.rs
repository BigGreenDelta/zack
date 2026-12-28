//! Old copies of Zack leave their place here. They are moved, never deleted.
use super::is_there;
use std::{
    fmt::Write as _,
    fs,
    io::{self, Write as _},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

/// What gets this name later has another number.
pub fn inode(path: &Path) -> io::Result<u64> {
    fs::symlink_metadata(path).map(|meta| meta.ino())
}
/// Moves something to the trash that every Linux desktop shows, by the rules of freedesktop.org, and
/// says where it is. `data`: the person's `XDG_DATA_HOME`. `now`: like `2026-12-28T14:00:00`, in the
/// time of the person.
pub fn give(data: &Path, old: &Path, inode: u64, now: &str) -> io::Result<PathBuf> {
    let (files, info) = (data.join("Trash/files"), data.join("Trash/info"));
    for dir in [&files, &info] {
        let mut make = fs::DirBuilder::new();
        make.recursive(true).mode(0o700).create(dir)?;
    }
    let name = old.file_name().unwrap_or_default().to_string_lossy();
    let free = |n: &String| !is_there(&files.join(n)) && !is_there(&info.join(note(n)));
    let mut names = (2..).map(|n| format!("{name}.{n}"));
    let name = Some(name.to_string()).filter(free);
    let name = name.or_else(|| names.find(free)).unwrap_or_default();
    let (to, note) = (files.join(&name), info.join(note(&name)));
    // Whoever makes the note has the name.
    let mut new = fs::OpenOptions::new();
    let mut file = new.write(true).create_new(true).mode(0o600).open(&note)?;
    let text = format!("[Trash Info]\nPath={}\nDeletionDate={now}\n", escaped(old));
    let moved = file.write_all(text.as_bytes());
    let moved = moved.and_then(|()| fs::rename(old, &to));
    let moved = moved.and_then(|()| match self::inode(&to)? == inode {
        true => Ok(()),
        false => back(&to, old).and(Err(io::Error::other("somebody changed it just now"))),
    });
    match moved {
        Ok(()) => Ok(to),
        Err(why) => fs::remove_file(&note).and(Err(why)),
    }
}
/// Out of the trash again, unless the place has something new.
pub fn back(from: &Path, to: &Path) -> io::Result<()> {
    match is_there(to) {
        true => Err(io::ErrorKind::AlreadyExists.into()),
        false => fs::rename(from, to),
    }
}
fn note(name: &str) -> String {
    format!("{name}.trashinfo")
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
