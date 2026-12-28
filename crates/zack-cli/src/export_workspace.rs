//! `zack export <dir>`: everything this connection may read, as a folder that reads without Zack.
//!
//! The rows of `GET /api/v1/sync` go to disk as they arrive, so memory holds names and places
//! and no texts. The readable files are written from those rows. All of it happens in a folder
//! beside the target, which takes the final name only when it is complete.
//!
//! An earlier export is updated by one rule: only what Zack can prove it wrote, by the list in
//! it, is ever removed. The person's folder never leaves its name: the new one, with their files
//! linked into it, takes its place in one step.
use crate::{
    client::Client,
    commands,
    dir::{Access, Dir},
    door::{Ours, folder as export_folder, own, take},
    error::{Context, Error, Result},
};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ffi::{OsStr, OsString},
    fs::{self, DirBuilder, File, Metadata, Permissions, TryLockError},
    io::{self, BufWriter, Write},
    ops::Range,
    os::unix::fs::{DirBuilderExt, FileExt, MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
};
use tokio::signal::unix::{SignalKind, signal};
use unicode_normalization::UnicodeNormalization;
use zack_proto::{Id, REPLICA_KINDS};

/// Tells an export from any other folder: every file Zack wrote into it, with its SHA-256.
const MANIFEST: &str = ".zack-export";
const SPOOL: &str = ".rows";
const PAGE_SIZE: u32 = 200;
/// Characters in one file name, and bytes, because file systems count bytes.
const NAME_CHARS: usize = 80;
const NAME_BYTES: usize = 200;

#[derive(clap::Args)]
pub struct Args {
    /// A new or empty folder.
    pub dir: PathBuf,
    /// Update an earlier export. Files you added or changed in it stay.
    #[arg(long)]
    pub force: bool,
}

pub async fn run(client: &Client, args: Args) -> Result<()> {
    let target = Target::new(&args.dir, args.force)?;
    target.name_leftovers();
    let (said, problem) = tokio::select! {
        done = export(client, &target, &args.dir) => done?,
        stopped = stopped() => {
            stopped?;
            return Err(Error::invalid("Stopped. Nothing was written."));
        }
    };
    commands::print_line(&said)?;
    // The new export is in place, but the old one could not be taken away.
    problem.map_or(Ok(()), |problem| Err(Error::invalid(problem)))
}

/// Ctrl-C, a closed terminal or a plain kill. The unfinished folder is removed on the way out.
async fn stopped() -> Result<()> {
    let listen = |kind| signal(kind).at("signal handler");
    let mut interrupt = listen(SignalKind::interrupt())?;
    let mut terminate = listen(SignalKind::terminate())?;
    let mut hangup = listen(SignalKind::hangup())?;
    tokio::select! {
        _ = interrupt.recv() => {}
        _ = terminate.recv() => {}
        _ = hangup.recv() => {}
    }
    Ok(())
}

async fn export(client: &Client, target: &Target, dir: &Path) -> Result<(String, Option<String>)> {
    let partial = Partial::new(target)?;
    let mut said = fill(client, &partial.dir, dir).await?;
    let published = partial.publish(target)?;
    if !published.kept.is_empty() {
        said.push_str("\nYou had changed these. Your version is beside the new one:");
        for path in &published.kept {
            said.push_str(&format!("\n  {path}"));
        }
    }
    Ok((said, published.problem))
}

// ---- The target and the folder beside it ----

struct Target {
    parent: Dir,
    name: OsString,
    path: PathBuf,
    force: bool,
    /// Held as long as the run: one export at a time per folder.
    _lock: File,
}
impl Target {
    fn new(dir: &Path, force: bool) -> Result<Self> {
        let path = std::path::absolute(dir).at(dir.display())?;
        // "." and ".." name the folder one stands in, which cannot be swapped out underneath.
        let named = dir.file_name().is_some();
        let (Some(parent), Some(name), true) = (path.parent(), path.file_name(), named) else {
            return Err(Error::invalid(
                "Name a folder of its own, for example: zack export ./zack-backup",
            ));
        };
        let parent = Dir::export_root(parent)?;
        let lock = format!("{}lock", prefix(name));
        let held = parent.private_file(&lock, Access::Lock)?;
        match held.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                return Err(Error::invalid(
                    "Another export into this folder is running.",
                ));
            }
            Err(TryLockError::Error(e)) => return Err(e).at(lock),
        }
        let target = Self {
            parent,
            name: name.to_owned(),
            path: path.clone(),
            force,
            _lock: held,
        };
        target.existing()?;
        Ok(target)
    }
    /// What Zack wrote into the folder that is there now. None when nothing is there to keep.
    fn existing(&self) -> Result<Option<Wrote>> {
        let shown = shown(&self.path);
        let meta = match self.parent.entry(&self.name) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            meta => meta.at(&shown)?,
        };
        if !meta.is_dir() {
            return Err(Error::invalid(format!("{shown} is not a folder.")));
        }
        let dir = self.parent.child(&self.name)?;
        if dir.names()?.is_empty() {
            return Ok(None);
        }
        let Some(wrote) = manifest(&dir) else {
            return Err(Error::invalid(format!(
                "{shown} is not empty and has no list of what Zack wrote, so nothing is written \
                 over it. Name a new folder."
            )));
        };
        if !self.force {
            return Err(Error::invalid(format!(
                "{shown} holds an earlier export: add --force to update it."
            )));
        }
        Ok(Some(wrote))
    }
    /// The unfinished export beside the target, under a name only this program uses.
    fn partial(&self) -> OsString {
        let unique = uuid::Uuid::new_v4().simple().to_string();
        let prefix = prefix(&self.name);
        OsString::from(format!("{prefix}partial-{}", &unique[..8]))
    }
    /// A killed run cannot tidy up. What it left may be the only place of a file, so it is
    /// named, and never called safe to remove.
    fn name_leftovers(&self) {
        let start = format!("{}partial-", prefix(&self.name));
        for name in self.parent.names().unwrap_or_default() {
            if name.to_string_lossy().starts_with(&start) {
                eprintln!(
                    "{} is left from an export that was cut off. It holds a copy of the workspace \
                     and maybe files of yours.",
                    shown(&self.parent.path().join(&name))
                );
            }
        }
    }
}
fn prefix(name: &OsStr) -> String {
    let name: String = name.to_string_lossy().chars().take(40).collect();
    format!(".{name}.zack-")
}

/// The unfinished export. Dropping it removes it.
struct Partial {
    parent: Dir,
    name: OsString,
    dir: Dir,
    published: bool,
}
impl Partial {
    fn new(target: &Target) -> Result<Self> {
        let name = target.partial();
        let dir = target.parent.private_child(&name)?;
        Ok(Self {
            parent: target.parent.clone(),
            name,
            dir,
            published: false,
        })
    }
    /// Takes the final name. No step here waits, so a signal cannot cut it in half.
    fn publish(mut self, target: &Target) -> Result<Published> {
        let new = self.parent.path().join(&self.name);
        let Some(wrote) = target.existing()? else {
            sync_folders(&new)?;
            // An empty folder gives way to the rename, anything else makes it fail.
            export_folder::place(&self.parent, &self.name, &target.name).at(shown(&target.path))?;
            self.published = true;
            sync(self.parent.path())?;
            return Ok(Published::default());
        };
        let carried = carry(&target.path, &new, &wrote)?;
        sync_folders(&new)?;
        export_folder::swap(&self.parent, &self.name, &target.name).map_err(|e| {
            match e.kind() {
                io::ErrorKind::InvalidInput | io::ErrorKind::Unsupported => Error::invalid(
                    "This drive cannot replace a folder in one step. Export into a new folder.",
                ),
                _ => Error::Io {
                    what: shown(&target.path),
                    source: e,
                },
            }
        })?;
        // From here on the name of the unfinished folder holds the old export.
        self.published = true;
        let _ = sync(self.parent.path());
        Ok(settle(&new, &target.path, &wrote, carried))
    }
}
impl Drop for Partial {
    fn drop(&mut self) {
        if !self.published
            && let Err(e) = export_folder::discard(&self.parent, &self.name)
        {
            let path = self.parent.path().join(&self.name);
            eprintln!("Could not remove {}: {e}", shown(&path));
        }
    }
}

fn sync(path: &Path) -> Result<()> {
    File::open(path)
        .and_then(|file| file.sync_all())
        .at(shown(path))
}
/// The names in every folder below `root` reach the disk. The files did when they were written.
fn sync_folders(root: &Path) -> Result<()> {
    for (path, meta) in walk(root)? {
        if meta.is_dir() {
            sync(&root.join(path))?;
        }
    }
    sync(root)
}

// ---- What an earlier export holds ----

/// Paths below the export and the SHA-256 of what Zack wrote there.
type Wrote = BTreeMap<String, String>;

/// The list in a folder. It is input from outside: anything but plain relative paths with
/// their digests, and the folder counts as not made by Zack.
fn manifest(dir: &Dir) -> Option<Wrote> {
    if !dir.entry(MANIFEST).is_ok_and(|m| m.is_file()) {
        return None;
    }
    let wrote: Wrote = serde_json::from_slice(&fs::read(dir.path().join(MANIFEST)).ok()?).ok()?;
    let sound = |(path, digest): (&String, &String)| {
        path.split('/').all(|part| !matches!(part, "" | "." | ".."))
            && digest.len() == 64
            && digest.bytes().all(|b| b.is_ascii_hexdigit())
    };
    (!wrote.is_empty() && wrote.iter().all(sound)).then_some(wrote)
}

/// Everything below `root`, what a folder holds before the folder itself. No link is followed.
fn walk(root: &Path) -> Result<Vec<(PathBuf, Metadata)>> {
    fn below(root: &Path, under: &Path, found: &mut Vec<(PathBuf, Metadata)>) -> Result<()> {
        let folder = root.join(under);
        for entry in fs::read_dir(&folder).at(shown(&folder))? {
            let entry = entry.at(shown(&folder))?;
            let meta = entry.metadata().at(shown(&folder))?;
            let path = under.join(entry.file_name());
            if meta.is_dir() {
                below(root, &path, found)?;
            }
            found.push((path, meta));
        }
        Ok(())
    }
    let mut found = vec![];
    below(root, Path::new(""), &mut found)?;
    Ok(found)
}

fn digest(path: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    File::open(path)
        .and_then(|mut file| io::copy(&mut file, &mut hash))
        .at(shown(path))?;
    Ok(hex::encode(hash.finalize()))
}

fn write_manifest(root: &Dir) -> Result<()> {
    let mut wrote = Wrote::new();
    for (path, meta) in walk(root.path())? {
        if meta.is_file() {
            let digest = digest(&root.path().join(&path))?;
            wrote.insert(path.to_string_lossy().into_owned(), digest);
        }
    }
    let list = serde_json::to_string_pretty(&wrote).expect("a map of strings");
    write(root, &[MANIFEST.into()], &list)
}

fn listed<'a>(wrote: &'a Wrote, path: &Path) -> Option<&'a String> {
    path.to_str().and_then(|path| wrote.get(path))
}
/// Whether the file at `path` still is what Zack wrote there.
fn ours(root: &Path, path: &Path, meta: &Metadata, wrote: &Wrote) -> Result<bool> {
    Ok(match listed(wrote, path) {
        Some(then) if meta.is_file() => digest(&root.join(path))? == *then,
        _ => false,
    })
}
/// The folders Zack made: those that hold a listed file, and the export itself.
fn made(wrote: &Wrote) -> HashSet<&Path> {
    wrote
        .keys()
        .flat_map(|path| Path::new(path).ancestors().skip(1))
        .collect()
}

fn folder(path: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(path)
}
/// Gives the file at `from` a second name. Neither a copy nor a move.
fn hard_link(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(parent) = to.parent() {
        folder(parent)?;
    }
    fs::hard_link(from, to)
}

/// What of the old export is in the new one now.
struct Carried {
    /// Old path to the path in the new folder, and the file that was linked there.
    files: BTreeMap<PathBuf, (PathBuf, u64)>,
    /// The folders of the old export with their modes. The empty path is the export itself.
    folders: Vec<(PathBuf, u32)>,
}

/// Links into the new export what the person added to the old one or changed in it. The old
/// one stays as it is, so a run that stops here has lost nothing.
fn carry(old: &Path, new: &Path, wrote: &Wrote) -> Result<Carried> {
    let made = made(wrote);
    let (mut files, mut folders) = (BTreeMap::new(), vec![]);
    for (path, meta) in walk(old)? {
        let from = old.join(&path);
        let mut to = path.clone();
        let done = if meta.is_dir() {
            folders.push((path, meta.mode()));
            // A folder of the person, even an empty one. Ours appear when something is in them.
            if made.contains(to.as_path()) {
                continue;
            }
            folder(&new.join(to))
        } else if path == Path::new(MANIFEST) || ours(old, &path, &meta, wrote)? {
            continue;
        } else {
            if listed(wrote, &path).is_some() {
                to = beside(old, new, &path);
            }
            let done = hard_link(&from, &new.join(&to));
            files.insert(path, (to, meta.ino()));
            done
        };
        done.map_err(|e| match e.kind() {
            io::ErrorKind::AlreadyExists | io::ErrorKind::NotADirectory => Error::invalid(format!(
                "{} is yours, and the export needs that name. Move it and run again.",
                shown(&from)
            )),
            _ => Error::Io {
                what: shown(&from),
                source: e,
            },
        })?;
    }
    let meta = fs::symlink_metadata(old).at(shown(old))?;
    folders.push((PathBuf::new(), meta.mode()));
    Ok(Carried { files, folders })
}

#[derive(Default)]
struct Published {
    /// Files the person had changed, under the names they have now.
    kept: Vec<String>,
    /// Why the old export is still there.
    problem: Option<String>,
}

/// After the exchange. Carries what was saved while the export ran, then removes the old
/// export, and never a file that is neither ours nor in the new one.
fn settle(old: &Path, new: &Path, wrote: &Wrote, carried: Carried) -> Published {
    // Entries leave only a folder that may be written to.
    for (path, _) in &carried.folders {
        let _ = fs::set_permissions(old.join(path), Permissions::from_mode(0o700));
    }
    let inode = |path: &Path| fs::symlink_metadata(path).ok().map(|m| m.ino());
    let moved = carried.files.iter().filter(|(from, (to, _))| *from != to);
    let mut kept: Vec<String> = moved.map(|(_, (to, _))| to.display().to_string()).collect();
    let mut left = vec![];
    let made = made(wrote);
    for (path, meta) in walk(old).unwrap_or_default() {
        let at = old.join(&path);
        if meta.is_dir() {
            // One that appeared meanwhile is carried like the others before it goes.
            if made.contains(path.as_path()) || folder(&new.join(&path)).is_ok() {
                let _ = take(&at, Ours::Empty);
            }
            continue;
        }
        let seen = carried.files.get(&path);
        let there = new.join(seen.map_or(&path, |(to, _)| to));
        // Nothing is lost with it: the list, a file of ours, or one the new folder holds.
        let proven = || {
            path == Path::new(MANIFEST)
                || ours(old, &path, &meta, wrote).unwrap_or(false)
                || inode(&there).is_some_and(|there| inode(&at) == Some(there))
        };
        if !matches!(take(&at, Ours::Proven(&proven)), Ok(false)) {
            continue;
        }
        // Saved while the export ran.
        let done = match seen {
            // The new folder still has the earlier save: this one takes its place.
            Some((_, earlier)) if inode(&there) == Some(*earlier) => {
                take(&there, Ours::Proven(&|| inode(&there) == Some(*earlier)))
                    .and_then(|_| hard_link(&at, &there))
                    .map(|()| {
                        let _ = take(&at, Ours::Proven(&|| inode(&at) == inode(&there)));
                    })
            }
            _ => {
                let mut to = path.clone();
                if listed(wrote, &path).is_some() || inode(&new.join(&path)).is_some() {
                    to = beside(old, new, &path);
                }
                let saved = new.join(&to);
                hard_link(&at, &saved).map(|()| {
                    if to != path {
                        kept.push(to.display().to_string());
                    }
                    let _ = take(&at, Ours::Proven(&|| inode(&at) == inode(&saved)));
                })
            }
        };
        if done.is_err() {
            left.push(path.display().to_string());
        }
    }
    let _ = take(old, Ours::Empty);
    // Carried folders keep their mode. New ones are 0700.
    for (path, mode) in &carried.folders {
        let path = new.join(path);
        if path.is_dir() {
            let _ = fs::set_permissions(path, Permissions::from_mode(mode & 0o7777));
        }
    }
    kept.sort();
    let problem = if !left.is_empty() {
        Some(format!(
            "The export is updated. These files of yours are still in {}: {}",
            shown(old),
            left.join(", ")
        ))
    } else {
        inode(old).map(|_| {
            format!(
                "The export is updated, but the old one could not be removed: {}. It holds \
                 private issues.",
                shown(old)
            )
        })
    };
    Published { kept, problem }
}

/// A free name for the person's version of a file that Zack writes anew.
fn beside(old: &Path, new: &Path, path: &Path) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let end = path
        .extension()
        .map_or_else(String::new, |e| format!(".{}", e.to_string_lossy()));
    let mut n = 1;
    loop {
        let number = if n == 1 {
            String::new()
        } else {
            format!(" {n}")
        };
        let to = path.with_file_name(format!("{stem} (your version{number}){end}"));
        let taken = |root: &Path| root.join(&to).symlink_metadata().is_ok();
        if !taken(old) && !taken(new) {
            return to;
        }
        n += 1;
    }
}

// ---- Rows ----

#[derive(Deserialize)]
struct Listing {
    more: bool,
    cursor: Option<String>,
    objects: Vec<Value>,
}

/// Every row as one line of a file, found again by kind and id. Server order within a kind is
/// not promised, so whatever is written from here goes by id or by an order of its own.
struct Spool {
    out: BufWriter<File>,
    back: File,
    end: u64,
    index: BTreeMap<String, BTreeMap<Id, (u64, usize)>>,
}
impl Spool {
    fn new(dir: &Dir) -> Result<Self> {
        let out = dir.private_file(SPOOL, Access::New)?;
        Ok(Self {
            out: BufWriter::new(out),
            back: dir.private_file(SPOOL, Access::Read)?,
            end: 0,
            index: BTreeMap::new(),
        })
    }
    fn add(&mut self, row: &Value) -> Result<()> {
        let unreadable = || Error::Network("The server sent an unreadable row.".into());
        let kind = row["kind"].as_str().ok_or_else(unreadable)?;
        // It becomes a file name, so a server cannot choose a path with it.
        let plain = !kind.is_empty()
            && kind.len() <= 40
            && kind.bytes().all(|b| b.is_ascii_lowercase() || b == b'_');
        let id: Id = row["id"]
            .as_str()
            .and_then(|id| id.parse().ok())
            .filter(|_| plain)
            .ok_or_else(unreadable)?;
        let line = serde_json::to_vec(row).map_err(|_| unreadable())?;
        self.out.write_all(&line).at("export rows")?;
        self.index
            .entry(kind.to_owned())
            .or_default()
            .insert(id, (self.end, line.len()));
        self.end += line.len() as u64;
        Ok(())
    }
    fn line(&self, (at, len): (u64, usize)) -> Result<Vec<u8>> {
        let mut line = vec![0; len];
        self.back.read_exact_at(&mut line, at).at("export rows")?;
        Ok(line)
    }
    fn ids(&self, kind: &str) -> Vec<Id> {
        self.index
            .get(kind)
            .map_or_else(Vec::new, |rows| rows.keys().copied().collect())
    }
    fn count(&self, kind: &str) -> usize {
        self.index.get(kind).map_or(0, BTreeMap::len)
    }
    fn get<T: DeserializeOwned>(&self, kind: &str, id: Id) -> Result<T> {
        #[derive(Deserialize)]
        struct Row<T> {
            data: T,
        }
        let unknown = || {
            Error::Network(format!(
                "The server sent a {kind} this version cannot read. Update zack."
            ))
        };
        let at = self.index.get(kind).and_then(|rows| rows.get(&id));
        let line = self.line(*at.ok_or_else(unknown)?)?;
        serde_json::from_slice::<Row<T>>(&line)
            .map(|row| row.data)
            .map_err(|_| unknown())
    }
    /// `data/<kind>.json`: the rows as the server sent them, by id.
    fn write_data(&self, root: &Dir) -> Result<()> {
        let dir = root.private_child("data")?;
        let mut kinds: Vec<&str> = REPLICA_KINDS.split_whitespace().collect();
        kinds.extend(self.index.keys().map(String::as_str));
        kinds.sort_unstable();
        kinds.dedup();
        for kind in kinds {
            let name = format!("{kind}.json");
            let mut out = BufWriter::new(dir.private_file(&name, Access::New)?);
            out.write_all(b"[").at(&name)?;
            let rows = self.index.get(kind).into_iter().flatten();
            for (n, (_, at)) in rows.enumerate() {
                let between: &[u8] = if n == 0 { b"\n" } else { b",\n" };
                out.write_all(between).at(&name)?;
                out.write_all(&self.line(*at)?).at(&name)?;
            }
            let end: &[u8] = if self.count(kind) == 0 {
                b"]\n"
            } else {
                b"\n]\n"
            };
            out.write_all(end).at(&name)?;
            let file = out.into_inner().map_err(|e| e.into_error()).at(&name)?;
            file.sync_all().at(&name)?;
        }
        Ok(())
    }
}

async fn fill(client: &Client, root: &Dir, dir: &Path) -> Result<String> {
    let mut spool = Spool::new(root)?;
    let mut cursor: Option<String> = None;
    loop {
        let mut target = format!("/api/v1/sync?since=0&limit={PAGE_SIZE}");
        if let Some(cursor) = &cursor {
            let pairs = crate::client::form(&[("cursor", cursor)]);
            target = format!("{target}&{}", String::from_utf8_lossy(&pairs));
        }
        let listing: Listing = serde_json::from_slice(&client.get(&target).await?)
            .map_err(|_| Error::Network("The server sent an unreadable list.".into()))?;
        for row in &listing.objects {
            spool.add(row)?;
        }
        if !listing.more {
            break;
        }
        // The same place again would never end.
        if listing.cursor.is_none() || listing.cursor == cursor {
            return Err(Error::Network("The server's list does not end.".into()));
        }
        cursor = listing.cursor;
    }
    spool.out.flush().at("export rows")?;
    spool.write_data(root)?;
    let book = Book::read(&spool)?;
    book.write(&spool, root).await?;
    own::remove(root, SPOOL).at(SPOOL)?;
    write_manifest(root)?;
    Ok(book.said(dir))
}

// ---- What the rows say, as far as the readable files need it ----

/// A person, an agent or a label.
#[derive(Deserialize)]
struct Named {
    name: String,
}
#[derive(Deserialize)]
struct Project {
    name: String,
    slug: String,
    goal: Option<String>,
    lead_id: Option<Id>,
    start_date: Option<String>,
    target_date: Option<String>,
    #[serde(default)]
    archived: bool,
}
#[derive(Deserialize)]
struct Milestone {
    project: Id,
    name: String,
    due_on: Option<String>,
}
#[derive(Deserialize)]
struct Cycle {
    project: Option<Id>,
    name: String,
    start: String,
    end: String,
}
#[derive(Deserialize)]
struct Issue {
    title: String,
    body: Option<String>,
    project: Option<Id>,
    priority: Option<String>,
    assignee: Option<Id>,
    parent: Option<Id>,
    #[serde(default)]
    labels: Vec<Id>,
    milestone: Option<Id>,
    cycle: Option<Id>,
    scope: Option<String>,
    stand: Option<BTreeMap<String, String>>,
    due_on: Option<String>,
    number: u32,
    status: String,
    updated_at: String,
}
#[derive(Deserialize)]
struct Comment {
    issue: Id,
    author: Id,
    body: String,
    evidence: Option<Evidence>,
    at: String,
}
#[derive(Deserialize)]
struct Evidence {
    note: String,
    source_ref: String,
    quote: Option<String>,
}
#[derive(Deserialize)]
struct Edge {
    from: Id,
    to: Id,
    relation: String,
    #[serde(default)]
    removed: bool,
}
#[derive(Deserialize)]
struct WikiPage {
    slug: String,
    title: String,
    markdown: String,
    project: Option<Id>,
    purpose: Option<String>,
    scope: Option<String>,
    author: Id,
    updated_at: String,
}
#[derive(Deserialize)]
struct Fact {
    page: Id,
    kind: String,
    text: String,
    source_ref: String,
    author: Id,
    valid_from: String,
    valid_until: Option<String>,
    superseded_by: Option<Id>,
}

/// A file of the export as its path parts.
type Place = Vec<String>;
/// Rows by the time they are from.
type Dated = Vec<(String, Id)>;

struct IssueRef {
    number: u32,
    title: String,
    status: String,
    project: Option<Id>,
    place: Place,
}
struct ProjectRef {
    row: Project,
    place: Place,
}
struct PageRef {
    title: String,
    slug: String,
    project: Option<Id>,
    private: bool,
    place: Place,
}

/// Names and places. No issue text, comment or page is held here.
#[derive(Default)]
struct Book {
    actors: HashMap<Id, String>,
    labels: HashMap<Id, String>,
    projects: BTreeMap<Id, ProjectRef>,
    milestones: BTreeMap<Id, Milestone>,
    cycles: BTreeMap<Id, Cycle>,
    issues: BTreeMap<Id, IssueRef>,
    numbers: HashMap<u32, Id>,
    pages: BTreeMap<Id, PageRef>,
    children: HashMap<Id, Vec<Id>>,
    relations: HashMap<Id, Vec<(&'static str, Id)>>,
    /// Comment ids per issue, oldest first.
    comments: HashMap<Id, Dated>,
    /// Fact ids per page, oldest first.
    facts: BTreeMap<Id, Dated>,
    newest: String,
    private: usize,
}
impl Book {
    fn read(spool: &Spool) -> Result<Self> {
        let mut book = Self::default();
        for id in spool.ids("actor") {
            book.actors
                .insert(id, spool.get::<Named>("actor", id)?.name);
        }
        for id in spool.ids("label") {
            book.labels
                .insert(id, spool.get::<Named>("label", id)?.name);
        }
        for id in spool.ids("milestone") {
            book.milestones.insert(id, spool.get("milestone", id)?);
        }
        for id in spool.ids("cycle") {
            book.cycles.insert(id, spool.get("cycle", id)?);
        }
        book.read_projects(spool)?;
        book.read_issues(spool)?;
        book.read_pages(spool)?;
        for id in spool.ids("comment") {
            let comment: Comment = spool.get("comment", id)?;
            book.newest = comment.at.clone().max(book.newest);
            let list = book.comments.entry(comment.issue).or_default();
            list.push((comment.at, id));
        }
        for list in book.comments.values_mut() {
            list.sort();
        }
        for id in spool.ids("issue_relation") {
            let edge: Edge = spool.get("issue_relation", id)?;
            if edge.removed {
                continue;
            }
            let (there, back) = match edge.relation.as_str() {
                "blocks" => ("Blocks", "Blocked by"),
                "duplicate" => ("Duplicate of", "Has duplicate"),
                _ => ("Related to", "Related to"),
            };
            book.relations
                .entry(edge.from)
                .or_default()
                .push((there, edge.to));
            book.relations
                .entry(edge.to)
                .or_default()
                .push((back, edge.from));
        }
        for id in spool.ids("fact") {
            let fact: Fact = spool.get("fact", id)?;
            book.newest = fact.valid_from.clone().max(book.newest);
            book.facts
                .entry(fact.page)
                .or_default()
                .push((fact.valid_from, id));
        }
        for list in book.facts.values_mut() {
            list.sort();
        }
        Ok(book)
    }
    fn read_projects(&mut self, spool: &Spool) -> Result<()> {
        let mut rows = vec![];
        for id in spool.ids("project") {
            rows.push((id, spool.get::<Project>("project", id)?));
        }
        rows.sort_by(|a, b| (&a.1.slug, a.0).cmp(&(&b.1.slug, b.0)));
        let mut used = HashSet::new();
        for (id, row) in rows {
            let mut name = clean(&row.slug);
            if name.is_empty() {
                name = clean(&row.name);
            }
            let dir = unique(&mut used, "", &name, "project", "");
            let place = vec!["projects".into(), dir, "README.md".into()];
            self.projects.insert(id, ProjectRef { row, place });
        }
        Ok(())
    }
    fn read_issues(&mut self, spool: &Spool) -> Result<()> {
        for id in spool.ids("issue") {
            let issue: Issue = spool.get("issue", id)?;
            self.newest = issue
                .updated_at
                .clone()
                .max(std::mem::take(&mut self.newest));
            self.private += usize::from(issue.scope.as_deref() == Some("private"));
            // Numbers are unique, so these names are too.
            let start = format!("Z-{}", issue.number);
            let slug = cut(
                &clean(&issue.title),
                NAME_CHARS - start.len() - " .md".len(),
                NAME_BYTES - start.len() - " .md".len(),
            );
            let file = if slug.is_empty() {
                format!("{start}.md")
            } else {
                format!("{start} {slug}.md")
            };
            let place = match issue.project.and_then(|p| self.projects.get(&p)) {
                Some(project) => vec!["projects".into(), project.place[1].clone(), file],
                None => vec!["issues".into(), file],
            };
            if let Some(parent) = issue.parent {
                self.children.entry(parent).or_default().push(id);
            }
            self.numbers.insert(issue.number, id);
            self.issues.insert(
                id,
                IssueRef {
                    number: issue.number,
                    title: issue.title,
                    status: issue.status,
                    project: issue.project,
                    place,
                },
            );
        }
        Ok(())
    }
    fn read_pages(&mut self, spool: &Spool) -> Result<()> {
        let mut rows = vec![];
        for id in spool.ids("page") {
            let page: WikiPage = spool.get("page", id)?;
            self.newest = page
                .updated_at
                .clone()
                .max(std::mem::take(&mut self.newest));
            let private = page.scope.as_deref() == Some("private");
            self.private += usize::from(private);
            let found = PageRef {
                title: page.title,
                slug: page.slug,
                project: page.project,
                private,
                place: vec![],
            };
            rows.push((id, found));
        }
        // A shared page keeps its name when a private one has the same.
        rows.sort_by(|a, b| (&a.1.slug, a.1.private, a.0).cmp(&(&b.1.slug, b.1.private, b.0)));
        let mut used = HashSet::new();
        for (id, mut page) in rows {
            let mut parts: Vec<String> = page
                .slug
                .split('/')
                .filter(|part| !part.is_empty())
                .map(|part| named(&clean(part), "page"))
                .collect();
            let last = parts.pop().unwrap_or_default();
            let mut place = vec!["wiki".to_owned()];
            place.extend(parts);
            let folder = place.join("/");
            place.push(unique(&mut used, &folder, &last, "page", ".md"));
            page.place = place;
            self.pages.insert(id, page);
        }
        Ok(())
    }

    fn person(&self, id: Id) -> String {
        self.actors
            .get(&id)
            .map_or_else(|| "Someone".into(), |name| plain(name))
    }
    fn issue_label(&self, issue: &IssueRef) -> String {
        format!("Z-{} {}", issue.number, plain(&issue.title))
    }
    fn issue_link(&self, from: &[String], id: Id) -> String {
        self.issues.get(&id).map_or_else(
            || "an issue that is not in this export".into(),
            |issue| link(&self.issue_label(issue), from, &issue.place),
        )
    }
    fn page_by_slug(&self, project: Option<&str>, slug: &str) -> Option<&PageRef> {
        self.pages
            .values()
            .filter(|page| page.slug == slug)
            .filter(|page| {
                project.is_none_or(|wanted| {
                    let of = page.project.and_then(|p| self.projects.get(&p));
                    of.is_some_and(|p| p.row.slug == wanted)
                })
            })
            .min_by_key(|page| page.private)
    }
    /// The name and place of what `[[…]]`, `{Z-n}` or a source reference points at.
    fn target(&self, text: &str) -> Option<(String, &Place)> {
        let text = text.trim();
        let issue = |id: &Id| {
            let issue = self.issues.get(id)?;
            Some((self.issue_label(issue), &issue.place))
        };
        let page = |page: &PageRef| plain(&page.title);
        let number = text.strip_prefix("Z-").or(text.strip_prefix("ZCK-"));
        if let Some(number) = number.and_then(|n| n.parse::<u32>().ok()) {
            return issue(self.numbers.get(&number)?);
        }
        let project = |p: &ProjectRef| plain(&p.row.name);
        match text.split_once(':') {
            None => {
                let by_id = text.parse::<Id>().ok().and_then(|id| self.pages.get(&id));
                let found = self.page_by_slug(None, text).or(by_id)?;
                Some((page(found), &found.place))
            }
            Some(("wiki", slug)) => {
                let found = self.page_by_slug(None, slug)?;
                Some((page(found), &found.place))
            }
            Some(("issue", id)) => issue(&id.parse().ok()?),
            Some(("page", id)) => {
                let found = self.pages.get(&id.parse().ok()?)?;
                Some((page(found), &found.place))
            }
            Some(("project", key)) => {
                let by_id = key.parse::<Id>().ok().and_then(|id| self.projects.get(&id));
                let found = by_id.or_else(|| self.projects.values().find(|p| p.row.slug == key))?;
                Some((project(found), &found.place))
            }
            Some((slug_of_project, slug)) => {
                let found = self.page_by_slug(Some(slug_of_project), slug)?;
                Some((page(found), &found.place))
            }
        }
    }
    /// A reference as a link, when it leads to something in this export.
    fn source(&self, spool: &Spool, from: &[String], reference: &str) -> Result<Option<String>> {
        if let Some(id) = reference
            .strip_prefix("comment:")
            .and_then(|id| id.parse::<Id>().ok())
            && spool
                .index
                .get("comment")
                .is_some_and(|c| c.contains_key(&id))
        {
            let comment: Comment = spool.get("comment", id)?;
            return Ok(Some(format!(
                "a comment by {} on {}",
                self.person(comment.author),
                self.issue_link(from, comment.issue)
            )));
        }
        Ok(self
            .target(reference)
            .map(|(label, place)| link(&label, from, place)))
    }
    /// Text written in Zack, with its links turned into links between these files.
    fn markdown(&self, from: &[String], text: &str) -> String {
        rewrite(text, |inner| {
            let (name, label) = match inner.split_once('|') {
                Some((name, label)) => (name, Some(label)),
                None => (inner, None),
            };
            // Tables escape the separator as `\|`.
            let name = name.strip_suffix('\\').unwrap_or(name);
            let (found, place) = self.target(name)?;
            let label = label.map_or(found, plain);
            Some(link(&label, from, place))
        })
    }
}

// ---- The readable files ----

const PRIVATE_HINT: &str = "No private issue or page is in it. If you have some, run zack connect again and tick \
     \"Also let it read my private issues and pages\".";

impl Book {
    /// What the command prints.
    fn said(&self, dir: &Path) -> String {
        let mut text = format!(
            "{}, {}, {} in {}\nNot in it: history of changes, key values, files behind links, \
             other people's private things, archived items. See README.md.",
            count(self.issues.len(), "issue"),
            count(self.projects.len(), "project"),
            count(self.pages.len(), "page"),
            shown(dir),
        );
        if self.private == 0 {
            text.push('\n');
            text.push_str(PRIVATE_HINT);
        }
        text
    }

    /// Writing thousands of files gives a signal its turn after each one.
    async fn write(&self, spool: &Spool, root: &Dir) -> Result<()> {
        for (id, issue) in &self.issues {
            let text = self.issue_file(spool, *id, issue)?;
            write(root, &issue.place, &text)?;
            tokio::task::yield_now().await;
        }
        for (id, page) in &self.pages {
            let text = self.page_file(spool, *id, page)?;
            write(root, &page.place, &text)?;
            tokio::task::yield_now().await;
        }
        for (id, project) in &self.projects {
            write(root, &project.place, &self.project_file(*id, project))?;
            tokio::task::yield_now().await;
        }
        let memory: Place = vec!["memory".into(), "facts.md".into()];
        write(root, &memory, &self.facts_file(spool, &memory)?)?;
        write(root, &["README.md".into()], &self.readme(spool))
    }

    fn issue_file(&self, spool: &Spool, id: Id, at: &IssueRef) -> Result<String> {
        let issue: Issue = spool.get("issue", id)?;
        let from = &at.place;
        let mut text = format!("# {}\n\n", self.issue_label(at));
        let mut field = |name: &str, value: &str| {
            text.push_str(&format!("- {name}: {value}\n"));
        };
        field("Status", &status(&issue.status));
        if let Some(priority) = issue.priority.filter(|p| p != "none") {
            field("Priority", &capital(&priority));
        }
        if let Some(assignee) = issue.assignee {
            field("Person", &self.person(assignee));
        }
        if let Some(project) = issue.project.and_then(|p| self.projects.get(&p)) {
            let name = plain(&project.row.name);
            field("Project", &link(&name, from, &project.place));
        }
        let mut labels: Vec<String> = issue
            .labels
            .iter()
            .filter_map(|l| self.labels.get(l).map(|name| plain(name)))
            .collect();
        labels.sort();
        if !labels.is_empty() {
            field("Labels", &labels.join(", "));
        }
        if let Some(due) = &issue.due_on {
            field("Due", due);
        }
        if let Some(milestone) = issue.milestone.and_then(|m| self.milestones.get(&m)) {
            field("Milestone", &plain(&milestone.name));
        }
        if let Some(cycle) = issue.cycle.and_then(|c| self.cycles.get(&c)) {
            field("Cycle", &plain(&cycle.name));
        }
        if let Some(parent) = issue.parent {
            field("Parent", &self.issue_link(from, parent));
        }
        if issue.scope.as_deref() == Some("private") {
            field("Private", "only you");
        }
        if let Some(body) = issue.body.filter(|b| !b.trim().is_empty()) {
            text.push('\n');
            text.push_str(&self.markdown(from, &body));
        }
        if let Some(stand) = issue.stand {
            let lines: Vec<String> = ["goal", "done", "next", "where", "open"]
                .iter()
                .filter_map(|key| {
                    let value = stand.get(*key).filter(|v| !v.trim().is_empty())?;
                    Some(format!("- {}: {}\n", capital(key), plain(value)))
                })
                .collect();
            if !lines.is_empty() {
                text.push_str("\n## Where it stands\n\n");
                text.push_str(&lines.concat());
            }
        }
        if let Some(children) = self.children.get(&id) {
            let mut children: Vec<&IssueRef> =
                children.iter().filter_map(|c| self.issues.get(c)).collect();
            children.sort_by_key(|c| c.number);
            text.push_str("\n## Sub-issues\n\n");
            for child in children {
                let line = link(&self.issue_label(child), from, &child.place);
                text.push_str(&format!("- {line} · {}\n", status(&child.status)));
            }
        }
        if let Some(relations) = self.relations.get(&id) {
            let mut relations = relations.clone();
            relations.sort_by_key(|(how, other)| {
                (*how, self.issues.get(other).map(|i| i.number), *other)
            });
            relations.dedup();
            text.push_str("\n## Relations\n\n");
            for (how, other) in relations {
                text.push_str(&format!("- {how} {}\n", self.issue_link(from, other)));
            }
        }
        if let Some(comments) = self.comments.get(&id) {
            text.push_str("\n## Comments\n");
            for (_, comment) in comments {
                let comment: Comment = spool.get("comment", *comment)?;
                text.push_str(&format!(
                    "\n### {} · {}\n\n{}",
                    self.person(comment.author),
                    minute(&comment.at),
                    self.markdown(from, &comment.body)
                ));
                if let Some(evidence) = comment.evidence {
                    text.push_str(&format!(
                        "\n> Evidence: {} ({})\n",
                        plain(&evidence.note),
                        self.source(spool, from, &evidence.source_ref)?
                            .unwrap_or_else(|| plain(&evidence.source_ref))
                    ));
                    if let Some(quote) = evidence.quote {
                        text.push_str(&format!("> \"{}\"\n", plain(&quote)));
                    }
                }
            }
        }
        Ok(text)
    }

    fn page_file(&self, spool: &Spool, id: Id, at: &PageRef) -> Result<String> {
        let page: WikiPage = spool.get("page", id)?;
        let from = &at.place;
        let (front, body) = page.markdown.split_at(front_matter(&page.markdown));
        let mut text = front.to_owned();
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&format!("# {}\n\n", plain(&page.title)));
        if let Some(project) = page.project.and_then(|p| self.projects.get(&p)) {
            let name = plain(&project.row.name);
            text.push_str(&format!(
                "- Project: {}\n",
                link(&name, from, &project.place)
            ));
        }
        if page.purpose.as_deref() == Some("procedure") {
            text.push_str("- A procedure\n");
        }
        if at.private {
            text.push_str("- Private: only you\n");
        }
        text.push_str(&format!(
            "- Last changed: {} by {}\n\n",
            minute(&page.updated_at),
            self.person(page.author)
        ));
        // The title is above already.
        let body = body.trim_start();
        let body = body
            .strip_prefix(&format!("# {}", page.title))
            .filter(|rest| rest.is_empty() || rest.starts_with(['\r', '\n']))
            .map_or(body, str::trim_start);
        text.push_str(&self.markdown(from, body));
        Ok(text)
    }

    fn issues_of(&self, project: Option<Id>) -> Vec<&IssueRef> {
        let known = |p: Option<Id>| p.filter(|p| self.projects.contains_key(p));
        let mut issues: Vec<&IssueRef> = self
            .issues
            .values()
            .filter(|i| known(i.project) == project)
            .collect();
        issues.sort_by_key(|i| i.number);
        issues
    }
    fn issue_list(&self, from: &[String], issues: &[&IssueRef]) -> String {
        issues
            .iter()
            .map(|issue| {
                format!(
                    "- {} · {}\n",
                    link(&self.issue_label(issue), from, &issue.place),
                    status(&issue.status)
                )
            })
            .collect()
    }
    fn page_list(&self, from: &[String], project: Option<Id>) -> String {
        let mut pages: Vec<&PageRef> = self
            .pages
            .values()
            .filter(|p| project.is_none() || p.project == project)
            .collect();
        pages.sort_by(|a, b| a.place.cmp(&b.place));
        pages
            .iter()
            .map(|p| format!("- {}\n", link(&plain(&p.title), from, &p.place)))
            .collect()
    }
    fn cycle_list(&self, project: Option<Id>) -> String {
        let mut cycles: Vec<&Cycle> = self
            .cycles
            .values()
            .filter(|c| c.project == project)
            .collect();
        cycles.sort_by_key(|c| (&c.start, &c.name));
        cycles
            .iter()
            .map(|c| format!("- {} · {} to {}\n", plain(&c.name), c.start, c.end))
            .collect()
    }

    fn project_file(&self, id: Id, project: &ProjectRef) -> String {
        let row = &project.row;
        let from = &project.place;
        let mut text = format!("# {}\n\n", plain(&row.name));
        if let Some(goal) = &row.goal {
            text.push_str(&format!("{}\n\n", self.markdown(from, goal).trim_end()));
        }
        if let Some(lead) = row.lead_id {
            text.push_str(&format!("- Lead: {}\n", self.person(lead)));
        }
        if let Some(start) = &row.start_date {
            text.push_str(&format!("- Start: {start}\n"));
        }
        if let Some(target) = &row.target_date {
            text.push_str(&format!("- Target: {target}\n"));
        }
        if row.archived {
            text.push_str("- Archived: yes\n");
        }
        let mut milestones: Vec<&Milestone> = self
            .milestones
            .values()
            .filter(|m| m.project == id)
            .collect();
        milestones.sort_by_key(|m| (&m.due_on, &m.name));
        let milestones: String = milestones
            .iter()
            .map(|m| {
                let due = m
                    .due_on
                    .as_ref()
                    .map_or_else(String::new, |d| format!(" · due {d}"));
                format!("- {}{due}\n", plain(&m.name))
            })
            .collect();
        section(&mut text, "Milestones", &milestones);
        section(&mut text, "Cycles", &self.cycle_list(Some(id)));
        let issues = self.issue_list(from, &self.issues_of(Some(id)));
        section(&mut text, "Issues", &issues);
        section(&mut text, "Pages", &self.page_list(from, Some(id)));
        text
    }

    fn facts_file(&self, spool: &Spool, from: &[String]) -> Result<String> {
        let mut text = "# Facts\n".to_owned();
        if self.facts.is_empty() {
            text.push_str("\nNone.\n");
        }
        let mut pages: Vec<(Option<&PageRef>, &Dated)> = self
            .facts
            .iter()
            .map(|(page, facts)| (self.pages.get(page), facts))
            .collect();
        pages.sort_by_key(|(page, _)| page.map(|p| &p.place));
        for (page, facts) in pages {
            let heading = page.map_or_else(
                || "A page that is not in this export".into(),
                |p| link(&plain(&p.title), from, &p.place),
            );
            text.push_str(&format!("\n## {heading}\n\n"));
            for (since, id) in facts {
                let fact: Fact = spool.get("fact", *id)?;
                let mut note = String::new();
                if fact.superseded_by.is_some() {
                    note.push_str(" · replaced by a newer fact");
                }
                if let Some(until) = &fact.valid_until {
                    note.push_str(&format!(" · valid until {}", day(until)));
                }
                text.push_str(&format!(
                    "- **{}** · {} · {}{note}\n",
                    capital(&fact.kind),
                    self.person(fact.author),
                    day(since)
                ));
                for line in self.markdown(from, &fact.text).lines() {
                    text.push_str(&format!("  {line}\n"));
                }
                text.push_str(&format!(
                    "  Source: {}\n",
                    self.source(spool, from, &fact.source_ref)?
                        .unwrap_or_else(|| plain(&fact.source_ref))
                ));
            }
        }
        Ok(text)
    }

    fn readme(&self, spool: &Spool) -> String {
        let from: Place = vec!["README.md".into()];
        let mut text = format!(
            "# Zack export\n\n{} · {} · {} · {} · {}\n",
            count(self.issues.len(), "issue"),
            count(self.projects.len(), "project"),
            count(self.pages.len(), "page"),
            count(spool.count("comment"), "comment"),
            count(spool.count("fact"), "fact"),
        );
        if !self.newest.is_empty() {
            text.push_str(&format!("Newest change in it: {}\n", minute(&self.newest)));
        }
        let mut projects: Vec<(&Id, &ProjectRef)> = self.projects.iter().collect();
        projects.sort_by(|a, b| a.1.place.cmp(&b.1.place));
        let projects: String = projects
            .iter()
            .map(|(id, p)| {
                let archived = if p.row.archived { " · archived" } else { "" };
                format!(
                    "- {} · {}{archived}\n",
                    link(&plain(&p.row.name), &from, &p.place),
                    count(self.issues_of(Some(**id)).len(), "issue")
                )
            })
            .collect();
        section(&mut text, "Projects", &projects);
        let loose = self.issue_list(&from, &self.issues_of(None));
        section(&mut text, "Issues without a project", &loose);
        section(&mut text, "Pages", &self.page_list(&from, None));
        section(&mut text, "Cycles across projects", &self.cycle_list(None));
        text.push_str(
            "\n## Memory\n\n- [Facts and their sources](memory/facts.md)\n\n\
             ## Data\n\n`data/` holds the same and more, complete, one file per kind, each row as \
             the server sends it (`kind`, `id`, `rev`, `data`). Requests, proposals, saved views, \
             pull request links, agent sessions, connectors, the links between texts and the names \
             of keys are only there.\n\n\
             ## Not in here\n\n\
             - The history of changes: who changed what, and when. Older versions of pages.\n\
             - The values of keys. Only their names are here.\n\
             - Files behind links. A link stays a link.\n\
             - Private things of other people, and whatever else this computer's connection may \
             not read.\n\
             - Archived issues, pages and other archived things. Archived projects are here.\n\
             - A link that uses a page's former name stays as `[[…]]`.\n",
        );
        if self.private == 0 {
            text.push_str(&format!("- {PRIVATE_HINT}\n"));
        }
        text.push_str(
            "\n## Your own files\n\n`zack export --force` updates this folder. What you add stays, \
             and a file you changed is kept beside the new one.\n",
        );
        text
    }
}

// ---- Words and links ----

fn section(text: &mut String, heading: &str, lines: &str) {
    if !lines.is_empty() {
        text.push_str(&format!("\n## {heading}\n\n{lines}"));
    }
}
fn count(n: usize, what: &str) -> String {
    let s = if n == 1 { "" } else { "s" };
    format!("{n} {what}{s}")
}
/// The path as a person writes it.
fn shown(path: &Path) -> String {
    let home = std::env::var_os("HOME").filter(|h| !h.is_empty());
    match home.and_then(|home| path.strip_prefix(home).ok().map(Path::to_owned)) {
        Some(rest) if !rest.as_os_str().is_empty() => format!("~/{}", rest.display()),
        _ => path.display().to_string(),
    }
}
fn capital(word: &str) -> String {
    let word = word.replace('_', " ");
    let mut chars = word.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}
/// The status words of the app.
fn status(code: &str) -> String {
    match code {
        "in_progress" => "Working".into(),
        code => capital(code),
    }
}
fn minute(time: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(time).map_or_else(
        |_| time.to_owned(),
        |t| {
            t.with_timezone(&chrono::Utc)
                .format("%Y-%m-%d %H:%M UTC")
                .to_string()
        },
    )
}
fn day(time: &str) -> String {
    minute(time).chars().take(10).collect()
}
/// One line that cannot open a link or a tag.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            // Line separators and marks that turn the reading direction.
            c if c.is_control()
                || matches!(c,
                    '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}'
                    | '\u{2066}'..='\u{2069}') =>
            {
                out.push(' ')
            }
            '\\' | '[' | ']' | '<' => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out.trim().to_owned()
}
/// A relative link. The names in it hold nothing that needs encoding but spaces.
fn link(label: &str, from: &[String], to: &[String]) -> String {
    let folders = from.len() - 1;
    let shared = from[..folders]
        .iter()
        .zip(&to[..to.len() - 1])
        .take_while(|(a, b)| a == b)
        .count();
    let mut href = "../".repeat(folders - shared);
    href.push_str(&to[shared..].join("/").replace(' ', "%20"));
    format!("[{label}]({href})")
}

/// Puts in what `link` returns for every `[[…]]` and `{Z-n}` of the running text: not in code,
/// raw HTML or a link of any kind. A fence left open is closed, so it cannot swallow what
/// follows.
fn rewrite(text: &str, link: impl Fn(&str) -> Option<String>) -> String {
    let options = Options::ENABLE_TABLES | Options::ENABLE_FOOTNOTES;
    let parser = Parser::new_ext(text, options);
    let definitions = parser.reference_definitions().iter();
    let mut closed: Vec<Range<usize>> = definitions.map(|(_, d)| d.span.clone()).collect();
    for (event, range) in parser.into_offset_iter() {
        if matches!(
            event,
            Event::Code(_)
                | Event::Html(_)
                | Event::InlineHtml(_)
                | Event::Start(
                    Tag::CodeBlock(_) | Tag::HtmlBlock | Tag::Link { .. } | Tag::Image { .. }
                )
        ) {
            closed.push(range);
        }
    }
    let mut out = String::with_capacity(text.len() + 16);
    let mut done = 0;
    for (at, _) in text.match_indices(['[', '{']) {
        let Some((inner, len)) = wiki_link(&text[at..]).filter(|_| at >= done) else {
            continue;
        };
        let before = &text[..at];
        let escaped = (before.len() - before.trim_end_matches('\\').len()) % 2 == 1;
        // A bare address is a link to many readers, though not to the parser.
        let word = before
            .rsplit(char::is_whitespace)
            .next()
            .unwrap_or_default();
        let inside = closed.iter().any(|c| c.start < at + len && at < c.end);
        if escaped || inside || word.contains("://") {
            continue;
        }
        if let Some(replaced) = link(inner) {
            out.push_str(&text[done..at]);
            out.push_str(&replaced);
            done = at + len;
        }
    }
    out.push_str(&text[done..]);
    if !out.ends_with('\n') {
        out.push('\n');
    }
    if let Some(fence) = open_fence(&out) {
        out.push_str(&fence);
        out.push('\n');
    }
    out
}
/// The closing line a text needs: without it, what is written after it is code.
fn open_fence(text: &str) -> Option<String> {
    let probe = format!("{text}\nx\n");
    let mut blocks = Parser::new(&probe).into_offset_iter();
    blocks.find_map(|(event, range)| {
        let code = matches!(
            event,
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(_)))
        );
        if !code || range.end <= text.len() + 1 {
            return None;
        }
        let start = probe[range.start..].trim_start();
        let mark = start.chars().next()?;
        Some(start.chars().take_while(|c| *c == mark).collect())
    })
}
/// The inside of `[[…]]` or `{Z-n}` at the start of `text`, and its whole length.
fn wiki_link(text: &str) -> Option<(&str, usize)> {
    if let Some(body) = text.strip_prefix("[[") {
        let end = body.find("]]")?;
        let inner = &body[..end];
        return (!inner.contains("[[") && !inner.contains('\n')).then_some((inner, end + 4));
    }
    let body = text.strip_prefix('{')?;
    let end = body.find('}')?;
    let inner = &body[..end];
    let number = inner.strip_prefix("Z-")?;
    (!number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())).then_some((inner, end + 2))
}

/// How many bytes at the start of a page are front matter: a closed block between `---` lines
/// in which every line reads as a key with its value, a list item or nothing.
fn front_matter(text: &str) -> usize {
    let mut at = 0;
    for (n, line) in text.split_inclusive('\n').enumerate() {
        at += line.len();
        let line = line.trim_end_matches(['\r', '\n']);
        let inner = line.trim_start();
        let field = inner.split_once(':').is_some_and(|(key, value)| {
            !key.is_empty() && !key.contains(' ') && (value.is_empty() || value.starts_with(' '))
        });
        match n {
            0 if line != "---" => return 0,
            0 => {}
            _ if line == "---" => return at,
            _ if field || inner.is_empty() || inner.starts_with("- ") => {}
            _ => return 0,
        }
    }
    0
}

// ---- File names ----

/// A title as a part of a file name that every system takes: no separators, nothing Windows
/// refuses, no dots, no invisible direction marks. Letters of any script and emoji stay.
fn clean(title: &str) -> String {
    let mut out = String::new();
    // One spelling per name: macOS takes the composed and the decomposed form for the same.
    for c in title.nfc().collect::<String>().to_lowercase().chars() {
        let drop = c.is_whitespace()
            || c.is_control()
            || (c.is_ascii() && !c.is_ascii_alphanumeric())
            || matches!(c,
                '\u{ad}' | '\u{61c}' | '\u{200b}'..='\u{200c}' | '\u{200e}'..='\u{206f}'
                | '\u{feff}' | '\u{fff9}'..='\u{ffff}');
        if !drop {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    cut(&out, NAME_CHARS, NAME_BYTES)
}
fn cut(name: &str, chars: usize, bytes: usize) -> String {
    let mut out = String::new();
    for c in name.chars().take(chars) {
        if out.len() + c.len_utf8() > bytes {
            break;
        }
        out.push(c);
    }
    out.trim_matches('-').to_owned()
}
/// Something to call it, and not a name Windows keeps for a device.
fn named(name: &str, fallback: &str) -> String {
    let name = if name.is_empty() { fallback } else { name };
    let device = matches!(name, "con" | "prn" | "aux" | "nul" | "conin" | "conout")
        || ["com", "lpt"].iter().any(|port| {
            name.strip_prefix(port).is_some_and(|n| {
                n.chars().count() == 1 && n.chars().all(|c| c.is_ascii_digit() || "¹²³".contains(c))
            })
        });
    if device {
        format!("{name}_")
    } else {
        name.to_owned()
    }
}
/// A name no sibling has, even on a file system that ignores case. The names are composed
/// already, and upper then lower case folds what lower case alone does not, such as `ß`.
fn unique(
    used: &mut HashSet<String>,
    folder: &str,
    name: &str,
    fallback: &str,
    end: &str,
) -> String {
    let mut n = 1;
    loop {
        let number = if n == 1 {
            String::new()
        } else {
            format!("-{n}")
        };
        let room = end.len() + number.len();
        let base = cut(name, NAME_CHARS - room, NAME_BYTES - room);
        let file = format!("{}{number}{end}", named(&base, fallback));
        if used.insert(format!("{folder}/{file}").to_uppercase().to_lowercase()) {
            return file;
        }
        n += 1;
    }
}

// ---- Writing ----

fn write(root: &Dir, place: &[String], text: &str) -> Result<()> {
    let Some((name, folders)) = place.split_last() else {
        return Ok(());
    };
    let mut dir = root.clone();
    for folder in folders {
        dir = dir.private_child(folder)?;
    }
    let mut file = dir.private_file(name, Access::New)?;
    file.write_all(text.as_bytes())
        .and_then(|()| file.sync_all())
        .at(dir.path().join(name).display())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_stay_inside_and_work_everywhere() {
        for (title, name) in [
            ("../../x", "x"),
            ("a/b\\c", "a-b-c"),
            ("  Fix: the <printer>?! ", "fix-the-printer"),
            ("Über Maße", "über-maße"),
            ("🚀🚀", "🚀🚀"),
            ("abc \u{202e}txt.exe", "abc-txt-exe"),
            ("שלום עולם", "שלום-עולם"),
            ("...", ""),
            ("\0\n", ""),
        ] {
            assert_eq!(clean(title), name, "{title:?}");
        }
        for title in ["x".repeat(300), "🚀".repeat(300), "ß ".repeat(300)] {
            let name = clean(&title);
            assert!(name.chars().count() <= NAME_CHARS && name.len() <= NAME_BYTES);
        }
        for device in ["con", "nul", "com1", "lpt9", "com²"] {
            assert_eq!(named(device, "page"), format!("{device}_"));
        }
        assert_eq!(named("console", "page"), "console");
        let mut used = HashSet::new();
        let long = "a".repeat(100);
        let first = unique(&mut used, "wiki", &long, "page", ".md");
        let second = unique(&mut used, "wiki", &long, "page", ".md");
        assert_eq!(first.len(), NAME_CHARS);
        assert_eq!(second.len(), NAME_CHARS);
        assert_ne!(first, second);
        assert_eq!(unique(&mut used, "a", "X", "page", ""), "X");
        assert_eq!(unique(&mut used, "a", "x", "page", ""), "x-2");
    }

    #[test]
    fn only_front_matter_is_front_matter() {
        for (text, front) in [
            (
                "---\ntags: [a]\nlist:\n  - b\n\n---\n# T",
                "---\ntags: [a]\nlist:\n  - b\n\n---\n",
            ),
            (
                "---\r\ntitle: T\r\n---\r\n# T",
                "---\r\ntitle: T\r\n---\r\n",
            ),
            ("---\nSome words between two rules.\n---\nmore", ""),
            ("---\nHe said: no\n---\n", ""),
            ("---\nkey: value\nnever closed", ""),
            ("\n---\nkey: value\n---\n", ""),
        ] {
            assert_eq!(&text[..front_matter(text)], front, "{text:?}");
        }
    }

    #[test]
    fn a_name_has_one_spelling() {
        assert_eq!(clean("Cafe\u{301}"), clean("Café"));
        let mut used = HashSet::new();
        assert_eq!(unique(&mut used, "wiki", "straße", "page", ""), "straße");
        assert_eq!(
            unique(&mut used, "wiki", "strasse", "page", ""),
            "strasse-2"
        );
    }

    #[test]
    fn links_change_outside_code_only() {
        let link = |inner: &str| (inner != "gone").then(|| format!("<{inner}>"));
        for (text, expected) in [
            ("see [[a|b]] and {Z-12}.", "see <a|b> and <Z-12>.\n"),
            ("`[[a]]` ``{Z-1} ` `` [[b]]", "`[[a]]` ``{Z-1} ` `` <b>\n"),
            ("\\[[a]] [[gone]] {Z-} {x}", "\\[[a]] [[gone]] {Z-} {x}\n"),
            (
                "[ext](https://example.com/{Z-2}) <https://example.com/{Z-2}>",
                "[ext](https://example.com/{Z-2}) <https://example.com/{Z-2}>\n",
            ),
            (
                "https://example.com/{Z-2} ![i]({Z-2}.png) [see [[a]]](x)",
                "https://example.com/{Z-2} ![i]({Z-2}.png) [see [[a]]](x)\n",
            ),
            (
                "<a href=\"{Z-2}\">{Z-3}</a>\n\n[r]: /u/{Z-2}",
                "<a href=\"{Z-2}\"><Z-3></a>\n\n[r]: /u/{Z-2}\n",
            ),
            ("| [[a\\|b]] |\n|---|", "| <a\\|b> |\n|---|\n"),
            ("```\n[[a]]\n```\n[[b]]", "```\n[[a]]\n```\n<b>\n"),
            // A quoted fence ends with its quote, an open one is closed.
            ("> ~~~\n> [[a]]", "> ~~~\n> [[a]]\n"),
            ("````md\n[[a]]", "````md\n[[a]]\n````\n"),
            ("lone ` [[a]] ü[[", "lone ` <a> ü[[\n"),
        ] {
            assert_eq!(rewrite(text, link), expected, "{text:?}");
        }
    }
}
