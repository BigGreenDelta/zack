//! File operations with Node's semantics where the Rust standard library differs.

use crate::errors::Failure;
use crate::sys;
use serde_json::{Value, json};
use std::ffi::OsStr;
use std::fs::{self, File, Metadata};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::Path;

pub type Outcome<T> = Result<T, Failure>;

/// `{ name, kind, size, mtimeSec, mtimeNsec, dev, ino }` of lstat or fstat metadata.
pub fn info(path: &str, metadata: &Metadata) -> Value {
    let file_type = metadata.file_type();
    let kind = if file_type.is_file() {
        "file"
    } else if file_type.is_dir() {
        "directory"
    } else if file_type.is_symlink() {
        "symlink"
    } else {
        "other"
    };
    let name = Path::new(path)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (mtime_sec, mtime_nsec) = sys::mtime(metadata);
    let (dev, ino) = sys::identity(metadata);
    json!({
        "name": name,
        "kind": kind,
        "size": metadata.len(),
        "mtimeSec": mtime_sec,
        "mtimeNsec": mtime_nsec,
        "dev": dev,
        "ino": ino,
    })
}

pub fn lstat(path: &str) -> Outcome<Value> {
    fs::symlink_metadata(path)
        .map(|metadata| info(path, &metadata))
        .map_err(|error| Failure::io(&error, "lstat", path))
}

pub fn realpath(path: &str) -> Outcome<Value> {
    sys::realpath(path)
        .map(|resolved| json!({ "path": resolved }))
        .map_err(|error| Failure::io(&error, "realpath", path))
}

/// Node's recursive `mkdir`: an existing directory is fine, an existing file is `EEXIST`, a file in the way of a
/// parent is `ENOTDIR`.
pub fn mkdir_recursive(path: &Path) -> io::Result<()> {
    let is_dir = |path: &Path| {
        fs::metadata(path)
            .map(|metadata| metadata.is_dir())
            .unwrap_or(false)
    };
    match fs::create_dir(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            if is_dir(path) {
                Ok(())
            } else {
                Err(error)
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let Some(parent) = path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
            else {
                return Err(error);
            };
            match mkdir_recursive(parent) {
                Err(parent_error) if parent_error.kind() == io::ErrorKind::AlreadyExists => {
                    return Err(sys::synthetic("ENOTDIR"));
                }
                other => other?,
            }
            match fs::create_dir(path) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists && is_dir(path) => {
                    Ok(())
                }
                other => other,
            }
        }
        Err(error) => Err(error),
    }
}

pub fn mkdir(path: &str, recursive: bool) -> Outcome<Value> {
    let result = if recursive {
        mkdir_recursive(Path::new(path))
    } else {
        fs::create_dir(path)
    };
    result
        .map(|()| json!({}))
        .map_err(|error| Failure::io(&error, "mkdir", path))
}

/// `appendFile`, or `writeFile` in pieces: create missing parents like Node's recursive `mkdir`, then write. Returns the
/// open file for further chunks. `replace` is for content that is there as a whole.
pub fn write(path: &str, append: bool, parents: bool, content: &[u8]) -> Outcome<File> {
    if parents {
        make_parents(path)?;
    }
    let mode = if append {
        sys::OpenMode::Append
    } else {
        sys::OpenMode::Write
    };
    let mut file = sys::open(path, mode).map_err(|error| Failure::io(&error, "open", path))?;
    file.write_all(content)
        .map_err(|error| Failure::io(&error, "write", path))?;
    Ok(file)
}

/// Gives a file this content, all of it or none: a failure on the way leaves every old byte. The new content is written
/// beside it first and then takes its place. Where that would lose something, or the folder takes no new file, the file
/// itself is changed, after everything that needs more room on the disk has been written.
pub fn replace(path: &str, parents: bool, content: &[u8]) -> Outcome<()> {
    if parents {
        make_parents(path)?;
    }
    let existing = match fs::metadata(path) {
        Ok(of) if of.is_file() => true,
        Err(e) if e.kind() == io::ErrorKind::NotFound && fs::symlink_metadata(path).is_err() => {
            false
        }
        // A folder, a terminal, a link to nowhere: there is no content to keep, and the system says what is wrong.
        _ => return write(path, false, false, content).map(drop),
    };
    if !existing {
        return put(path, None, content).map_err(|(step, error)| Failure::io(&error, step, path));
    }
    let failed = |step: &str, error: io::Error| Failure::io(&error, step, path);
    // Whoever may not write to it may not replace it either.
    let old = sys::open(path, sys::OpenMode::Change).map_err(|error| failed("open", error))?;
    if sys::is_replaceable(&old) {
        let target = sys::realpath(path).map_err(|error| failed("realpath", error))?;
        match put(&target, Some(old), content) {
            Err(("write", error)) => return Err(failed("write", error)),
            Err(_) => {}
            Ok(()) => return Ok(()),
        }
        let old = sys::open(path, sys::OpenMode::Change).map_err(|error| failed("open", error))?;
        return change(&old, content).map_err(|error| failed("write", error));
    }
    change(&old, content).map_err(|error| failed("write", error))
}

/// Writes a file beside `target` and puts it in its place, with the rights of the `old` one. Which step failed, else;
/// then nothing is left of it. Windows may refuse to replace a file that is open, so `old` closes before.
fn put(target: &str, old: Option<File>, content: &[u8]) -> Result<(), (&'static str, io::Error)> {
    let name = format!(".zack-{}", sys::random_name());
    let draft = Path::new(target).with_file_name(name);
    let mut file = File::create_new(&draft).map_err(|error| ("open", error))?;
    let written = (|| {
        let replaces = old.is_some();
        if let Some(old) = &old {
            sys::copy_rights(old, &file).map_err(|error| ("chmod", error))?;
        }
        let write = file.write_all(content).and_then(|()| file.sync_all());
        write.map_err(|error| ("write", error))?;
        drop((file, old));
        let from = draft.to_string_lossy();
        let placed = match replaces {
            true => sys::put_in_place(&from, target),
            false => sys::rename(&from, target),
        };
        placed.map_err(|error| ("rename", error))
    })();
    if written.is_err() {
        let _ = fs::remove_file(&draft);
    }
    written
}

/// Changes the file itself. What makes it longer goes first: if there is no room for it, the old end comes back.
fn change(mut file: &File, content: &[u8]) -> io::Result<()> {
    // The files of `/proc` and `/sys` have no length to set.
    let usual = |done: io::Result<()>| match done {
        Err(error) if error.kind() == io::ErrorKind::InvalidInput => Ok(()),
        done => done,
    };
    let old = file.metadata()?.len();
    let kept = content.len().min(old.try_into().unwrap_or(usize::MAX));
    let mut longer = || {
        file.seek(SeekFrom::Start(kept as u64))?;
        file.write_all(&content[kept..])?;
        usual(file.sync_all())
    };
    if kept < content.len()
        && let Err(error) = longer()
    {
        file.set_len(old)?;
        return Err(error);
    }
    file.seek(SeekFrom::Start(0))?;
    file.write_all(&content[..kept])?;
    if (content.len() as u64) < old {
        usual(file.set_len(content.len() as u64))?;
    }
    usual(file.sync_all())
}

fn make_parents(path: &str) -> Outcome<()> {
    let parent = Path::new(path).parent();
    let Some(parent) = parent.filter(|parent| !parent.as_os_str().is_empty()) else {
        return Ok(());
    };
    mkdir_recursive(parent).map_err(|error| Failure::io(&error, "mkdir", &parent.to_string_lossy()))
}

fn open_existing_for_write(path: &str) -> Outcome<File> {
    sys::open(path, sys::OpenMode::ReadWrite).map_err(|error| Failure::io(&error, "open", path))
}

pub fn truncate(path: &str, size: u64) -> Outcome<Value> {
    let file = open_existing_for_write(path)?;
    file.set_len(size)
        .map_err(|error| Failure::io(&error, "ftruncate", path))?;
    Ok(json!({}))
}

pub fn fsync(path: &str) -> Outcome<Value> {
    // POSIX refuses to open a directory for writing; check first so Windows reports the same.
    if fs::metadata(path).is_ok_and(|metadata| metadata.is_dir()) {
        return Err(Failure::new(
            "EISDIR",
            format!("EISDIR: illegal operation on a directory, open '{path}'"),
        )
        .path(path));
    }
    let file = open_existing_for_write(path)?;
    file.sync_all()
        .map_err(|error| Failure::io(&error, "fsync", path))?;
    Ok(json!({}))
}

/// A directory's list of names flushed to disk: what was created, renamed or removed in it survives a power loss.
/// A path that is no directory fails with `ENOTDIR`.
pub fn fsync_dir(path: &str) -> Outcome<Value> {
    let directory = sys::open_directory(path).map_err(|error| Failure::io(&error, "open", path))?;
    directory
        .sync_all()
        .map_err(|error| Failure::io(&error, "fsync", path))?;
    Ok(json!({}))
}

pub fn rename(from: &str, to: &str) -> Outcome<Value> {
    sys::rename(from, to)
        .map(|()| json!({}))
        .map_err(|error| Failure::io_between(&error, "rename", from, Some(to)))
}

/// Node's `fs.rm`: missing paths fail unless `force`; a directory without `recursive` fails with `ERR_FS_EISDIR`.
pub fn rm(path: &str, recursive: bool, force: bool) -> Outcome<Value> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if force && error.kind() == io::ErrorKind::NotFound => return Ok(json!({})),
        Err(error) => return Err(Failure::io(&error, "lstat", path)),
    };
    let result = if metadata.is_dir() {
        if !recursive {
            return Err(Failure::new(
                "ERR_FS_EISDIR",
                format!("Path is a directory: rm returned EISDIR (is a directory) {path}"),
            )
            .path(path));
        }
        fs::remove_dir_all(path)
    } else {
        sys::remove_file(path)
    };
    result
        .map(|()| json!({}))
        .map_err(|error| Failure::io(&error, "rm", path))
}

/// A new directory named `prefix` plus six random characters, as libuv's `mkdtemp` creates it.
pub fn mkdtemp(prefix: &str) -> Outcome<Value> {
    sys::mkdtemp(prefix)
        .map(|path| json!({ "path": path }))
        .map_err(|error| Failure::io(&error, "mkdtemp", &format!("{prefix}XXXXXX")))
}

/// Open a regular file for positional reads; directories fail with `EISDIR`, other non-regular files with
/// `NOT_REGULAR`, and with `no_follow` a final symbolic link with `SYMLINK`.
pub fn open_reader(path: &str, no_follow: bool) -> Outcome<(File, Value)> {
    let file = sys::open_reader(path, no_follow)?;
    let metadata = file
        .metadata()
        .map_err(|error| Failure::io(&error, "fstat", path))?;
    if metadata.is_dir() {
        return Err(
            Failure::new("EISDIR", "EISDIR: illegal operation on a directory, read").path(path),
        );
    }
    if !metadata.is_file() {
        return Err(Failure::new("NOT_REGULAR", "Not a regular file").path(path));
    }
    let info = info(path, &metadata);
    Ok((file, info))
}

/// Up to `length` bytes at `offset`.
pub fn pread(file: &File, path: &str, offset: u64, length: usize) -> Outcome<Vec<u8>> {
    let mut buffer = vec![0u8; length];
    let mut filled = 0;
    while filled < length {
        match sys::read_at(file, &mut buffer[filled..], offset + filled as u64) {
            Ok(0) => break,
            Ok(read) => filled += read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(Failure::io(&error, "read", path)),
        }
    }
    buffer.truncate(filled);
    Ok(buffer)
}

/// One directory entry as Node lists it: the name decoded as UTF-8 (invalid bytes replaced), and lstat of the
/// directory joined with that decoded name, so a name that is not valid UTF-8 reports `ENOENT` as in Node.
pub fn dir_entry(dir: &str, file_name: &OsStr) -> Value {
    let name = file_name.to_string_lossy().into_owned();
    let entry_path = Path::new(dir).join(&name).to_string_lossy().into_owned();
    match fs::symlink_metadata(&entry_path) {
        Ok(metadata) => json!({ "name": name, "info": info(&entry_path, &metadata) }),
        Err(error) => {
            json!({ "name": name, "error": Failure::io(&error, "lstat", &entry_path).to_json() })
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn a_file_is_replaced_and_not_written_over() {
        let path = std::env::temp_dir().join(super::sys::random_name());
        std::fs::write(&path, "old").unwrap();
        let path = path.to_str().unwrap();
        let before = super::sys::index(path);
        super::replace(path, false, b"new").unwrap();
        assert_ne!(super::sys::index(path), before);
        assert_eq!(std::fs::read(path).unwrap(), b"new");
        std::fs::remove_file(path).unwrap();
    }
}
