//! `zack export <dir>`: everything this connection may read, as a folder that reads without Zack.
//!
//! The rows of `GET /api/v1/sync` go to disk as they arrive, so memory holds names and places
//! and no texts. The readable files are written from those rows. All of it happens in a folder
//! beside the target, which takes the final name only when it is complete.
use crate::{
    client::Client,
    commands,
    dir::{Access, Dir},
    error::{Context, Error, Result},
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ffi::{OsStr, OsString},
    fs::{self, File, Permissions},
    io::{self, BufWriter, Write},
    os::unix::fs::{FileExt, PermissionsExt},
    path::{Path, PathBuf},
};
use tokio::signal::unix::{SignalKind, signal};
use zack_proto::{ErrorCode, Id, REPLICA_KINDS};

/// The file that tells an export from any other folder.
pub const MARKER: &str = ".zack-export";
/// What `--force` carries over: an export may live in git.
const KEPT: [&str; 3] = [".git", ".gitattributes", ".gitignore"];
const SPOOL: &str = ".rows";
const PAGE_SIZE: u32 = 200;
/// Characters in one file name, and bytes, because file systems count bytes.
const NAME_CHARS: usize = 80;
const NAME_BYTES: usize = 200;

#[derive(clap::Args)]
pub struct Args {
    /// A new or empty folder.
    pub dir: PathBuf,
    /// Replace an earlier export. Files you added to it are removed, its .git stays.
    #[arg(long)]
    pub force: bool,
}

pub async fn run(client: &Client, args: Args) -> Result<()> {
    let target = Target::new(&args.dir, args.force)?;
    target.name_leftovers();
    let summary = tokio::select! {
        done = export(client, &target) => done?,
        stopped = stopped() => {
            stopped?;
            return Err(Error::invalid("Stopped. Nothing was written."));
        }
    };
    commands::print_line(&summary.text(&args.dir))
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

async fn export(client: &Client, target: &Target) -> Result<Summary> {
    let mut attempt = 0;
    loop {
        attempt += 1;
        let partial = Partial::new(target)?;
        match fill(client, &partial.dir).await {
            // The server dropped its snapshot, for example by restarting. Start over.
            Err(e) if e.api_code() == Some(ErrorCode::CursorExpired) && attempt < 3 => {}
            Err(e) => return Err(e),
            Ok(summary) => {
                partial.publish(target)?;
                return Ok(summary);
            }
        }
    }
}

// ---- The target and the folder beside it ----

struct Target {
    parent: Dir,
    name: OsString,
    path: PathBuf,
    force: bool,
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
        let target = Self {
            parent: Dir::export_root(parent)?,
            name: name.to_owned(),
            path: path.clone(),
            force,
        };
        target.existing()?;
        Ok(target)
    }
    /// The folder that is there now and may be replaced.
    fn existing(&self) -> Result<Option<Dir>> {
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
            return Ok(Some(dir));
        }
        let marked = dir.entry(MARKER).is_ok_and(|m| m.is_file());
        match (marked, self.force) {
            (true, true) => Ok(Some(dir)),
            (true, false) => Err(Error::invalid(format!(
                "{shown} is not empty. It holds an earlier export: add --force to replace it."
            ))),
            (false, true) => Err(Error::invalid(format!(
                "{shown} is not empty and is no Zack export, so --force leaves it alone."
            ))),
            (false, false) => Err(Error::invalid(format!("{shown} is not empty."))),
        }
    }
    /// A sibling of the target that only this program names.
    fn sibling(&self, what: &str) -> OsString {
        let unique = uuid::Uuid::new_v4().simple().to_string();
        OsString::from(format!("{}{what}-{}", self.prefix(), &unique[..8]))
    }
    fn prefix(&self) -> String {
        let name: String = self.name.to_string_lossy().chars().take(40).collect();
        format!(".{name}.zack-")
    }
    /// A killed run cannot tidy up. What it left behind holds private text, so say where.
    fn name_leftovers(&self) {
        let prefix = self.prefix();
        for name in self.parent.names().unwrap_or_default() {
            if name.to_string_lossy().starts_with(&prefix) {
                let path = self.parent.path().join(&name);
                eprintln!(
                    "An earlier export was cut off and left {}. Remove it when no export is running.",
                    shown(&path)
                );
            }
        }
    }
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
        let name = target.sibling("partial");
        let dir = target.parent.private_child(&name)?;
        Ok(Self {
            parent: target.parent.clone(),
            name,
            dir,
            published: false,
        })
    }
    /// Takes the final name. No step here waits, so a signal cannot cut it in half.
    fn publish(mut self, target: &Target) -> Result<()> {
        flush_to_disk();
        let old = match target.existing()? {
            Some(dir) if !dir.names()?.is_empty() => Some(target.sibling("old")),
            _ => None,
        };
        let Some(old) = old else {
            // An empty folder gives way to the rename, anything else makes it fail.
            self.rename(&self.name, &target.name)?;
            self.published = true;
            return Ok(());
        };
        self.rename(&target.name, &old)?;
        let from = self.parent.path().join(&old);
        let to = self.parent.path().join(&self.name);
        let mut moved = vec![];
        let result = KEPT
            .iter()
            .try_for_each(|kept| match fs::rename(from.join(kept), to.join(kept)) {
                Ok(()) => {
                    moved.push(kept);
                    Ok(())
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(e).at(shown(&from.join(kept))),
            })
            .and_then(|()| self.rename(&self.name, &target.name));
        if let Err(e) = result {
            for kept in moved {
                let _ = fs::rename(to.join(kept), from.join(kept));
            }
            let _ = self.rename(&old, &target.name);
            return Err(e);
        }
        self.published = true;
        self.parent.remove_tree(&old)
    }
    fn rename(&self, from: &OsStr, to: &OsStr) -> Result<()> {
        self.parent
            .rename(from, to)
            .at(shown(&self.parent.path().join(to)))
    }
}
impl Drop for Partial {
    fn drop(&mut self) {
        if !self.published
            && let Err(e) = self.parent.remove_tree(&self.name)
        {
            let path = self.parent.path().join(&self.name);
            eprintln!("Could not remove {}: {e}", shown(&path));
        }
    }
}

/// Everything written so far reaches the disk before the folder gets its name.
fn flush_to_disk() {
    unsafe extern "C" {
        safe fn sync();
    }
    sync();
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
            let mut out = BufWriter::new(new_file(&dir, &name)?);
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

async fn fill(client: &Client, root: &Dir) -> Result<Summary> {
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
    let summary = book.write(&spool, root).await?;
    root.remove(SPOOL).at(SPOOL)?;
    Ok(summary)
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
    health: Option<String>,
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
    planned_on: Option<String>,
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
    #[serde(default)]
    backlinks: Vec<String>,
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
    parent: Option<Id>,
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
            book.seen(&comment.at);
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
            book.seen(&fact.valid_from);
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
    fn seen(&mut self, time: &str) {
        let time = minute(time);
        if time > self.newest {
            self.newest = time;
        }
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
            self.seen(&issue.updated_at);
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
                    parent: issue.parent,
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
            self.seen(&page.updated_at);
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

struct Summary {
    issues: usize,
    projects: usize,
    pages: usize,
    private: usize,
}
impl Summary {
    fn text(&self, dir: &Path) -> String {
        let mut text = format!(
            "{}, {}, {} in {}\nNot in it: history of changes, key values, files behind links, \
             other people's private things, archived items. See README.md.",
            count(self.issues, "issue"),
            count(self.projects, "project"),
            count(self.pages, "page"),
            shown(dir),
        );
        if self.private == 0 {
            text.push('\n');
            text.push_str(PRIVATE_HINT);
        }
        text
    }
}
const PRIVATE_HINT: &str = "No private issue or page is in it. If you have some, run zack connect again and tick \
     \"Also let it read my private issues and pages\".";

/// Writing thousands of files gives a signal its turn in between.
struct Turns(usize);
impl Turns {
    async fn next(&mut self) {
        self.0 += 1;
        if self.0.is_multiple_of(100) {
            tokio::task::yield_now().await;
        }
    }
}

impl Book {
    async fn write(&self, spool: &Spool, root: &Dir) -> Result<Summary> {
        let mut turns = Turns(0);
        for (id, issue) in &self.issues {
            let text = self.issue_file(spool, *id, issue)?;
            write(root, &issue.place, &text)?;
            turns.next().await;
        }
        for (id, page) in &self.pages {
            let text = self.page_file(spool, *id, page)?;
            write(root, &page.place, &text)?;
            turns.next().await;
        }
        for (id, project) in &self.projects {
            write(root, &project.place, &self.project_file(*id, project))?;
            turns.next().await;
        }
        let memory: Place = vec!["memory".into(), "facts.md".into()];
        write(root, &memory, &self.facts_file(spool, &memory)?)?;
        let summary = Summary {
            issues: self.issues.len(),
            projects: self.projects.len(),
            pages: self.pages.len(),
            private: self.private,
        };
        write(root, &["README.md".into()], &self.readme(spool, &summary))?;
        write(root, &[MARKER.into()], "zack export 1\n")?;
        Ok(summary)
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
        if let Some(planned) = &issue.planned_on {
            field("Planned", planned);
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
        let title = plain(&page.title);
        let mut text = format!("# {title}\n\n");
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
        let body = page.markdown.trim_start();
        let body = body
            .strip_prefix(&format!("# {}\n", page.title))
            .map_or(body, str::trim_start);
        text.push_str(&self.markdown(from, body));
        let mut back = vec![];
        for reference in &page.backlinks {
            back.extend(self.source(spool, from, reference)?);
        }
        back.sort();
        back.dedup();
        if !back.is_empty() {
            text.push_str("\n## Mentioned in\n\n");
            for line in back {
                text.push_str(&format!("- {line}\n"));
            }
        }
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
                let under = issue
                    .parent
                    .and_then(|p| self.issues.get(&p))
                    .map_or_else(String::new, |p| format!(" · part of Z-{}", p.number));
                format!(
                    "- {} · {}{under}\n",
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
        if let Some(health) = row.health.as_deref().filter(|h| *h != "unknown") {
            text.push_str(&format!("- Health: {}\n", capital(health)));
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

    fn readme(&self, spool: &Spool, summary: &Summary) -> String {
        let from: Place = vec!["README.md".into()];
        let mut text = format!(
            "# Zack export\n\n{} · {} · {} · {} · {}\n",
            count(summary.issues, "issue"),
            count(summary.projects, "project"),
            count(summary.pages, "page"),
            count(spool.count("comment"), "comment"),
            count(spool.count("fact"), "fact"),
        );
        if !self.newest.is_empty() {
            text.push_str(&format!("Newest change in it: {}\n", self.newest));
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
             pull request links and the names of keys are only there.\n\n\
             ## Not in here\n\n\
             - The history of changes: who changed what, and when. Older versions of pages.\n\
             - The values of keys. Only their names are here.\n\
             - Files behind links. A link stays a link.\n\
             - Private things of other people, and whatever else this computer's connection may \
             not read.\n\
             - Archived issues, pages and other archived things. Archived projects are here.\n",
        );
        if self.private == 0 {
            text.push_str(&format!("- {PRIVATE_HINT}\n"));
        }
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
            c if c.is_control() => out.push(' '),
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

/// Calls `link` for every `[[…]]` and `{Z-n}` outside code and puts in what it returns. A code
/// block left open is closed, so it cannot swallow what follows.
fn rewrite(text: &str, link: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut fence: Option<(char, usize)> = None;
    for line in text.lines() {
        // A fence may sit in a quote or a list.
        let start = line.trim_start_matches([' ', '\t', '>', '-', '*', '+']);
        let mark = start.chars().next().unwrap_or(' ');
        let run = start.chars().take_while(|c| *c == mark).count();
        match fence {
            Some((open, len)) => {
                if mark == open && run >= len && start[run..].trim().is_empty() {
                    fence = None;
                }
                out.push_str(line);
            }
            None if matches!(mark, '`' | '~')
                && run >= 3
                && (mark == '~' || !start[run..].contains('`')) =>
            {
                fence = Some((mark, run));
                out.push_str(line);
            }
            None => rewrite_line(line, &link, &mut out),
        }
        out.push('\n');
    }
    if let Some((mark, len)) = fence {
        out.extend(std::iter::repeat_n(mark, len));
        out.push('\n');
    }
    out
}
fn rewrite_line(line: &str, link: &impl Fn(&str) -> Option<String>, out: &mut String) {
    let mut rest = line;
    while let Some(at) = rest.find(['\\', '`', '[', '{']) {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let taken = if let Some(escaped) = rest.strip_prefix('\\') {
            let next = escaped.chars().next().map_or(0, char::len_utf8);
            out.push_str(&rest[..1 + next]);
            1 + next
        } else if rest.starts_with('`') {
            let ticks = rest.len() - rest.trim_start_matches('`').len();
            let end = closing_ticks(&rest[ticks..], ticks).map_or(ticks, |end| ticks + end);
            out.push_str(&rest[..end]);
            end
        } else if let Some((inner, len)) = wiki_link(rest)
            && let Some(replaced) = link(inner)
        {
            out.push_str(&replaced);
            len
        } else {
            out.push_str(&rest[..1]);
            1
        };
        rest = &rest[taken..];
    }
    out.push_str(rest);
}
/// Where the code span that began with `ticks` ticks ends.
fn closing_ticks(text: &str, ticks: usize) -> Option<usize> {
    let mut at = 0;
    while let Some(start) = text[at..].find('`').map(|i| at + i) {
        let run = text[start..].len() - text[start..].trim_start_matches('`').len();
        at = start + run;
        if run == ticks {
            return Some(at);
        }
    }
    None
}
/// The inside of `[[…]]` or `{Z-n}` at the start of `text`, and its whole length.
fn wiki_link(text: &str) -> Option<(&str, usize)> {
    if let Some(body) = text.strip_prefix("[[") {
        let end = body.find("]]")?;
        let inner = &body[..end];
        return (!inner.contains("[[")).then_some((inner, end + 4));
    }
    let body = text.strip_prefix('{')?;
    let end = body.find('}')?;
    let inner = &body[..end];
    let number = inner.strip_prefix("Z-")?;
    (!number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())).then_some((inner, end + 2))
}

// ---- File names ----

/// A title as a part of a file name that every system takes: no separators, nothing Windows
/// refuses, no dots, no invisible direction marks. Letters of any script and emoji stay.
fn clean(title: &str) -> String {
    let mut out = String::new();
    for c in title.to_lowercase().chars() {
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
/// A name no sibling has, even on a file system that ignores case.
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
        if used.insert(format!("{folder}/{file}").to_lowercase()) {
            return file;
        }
        n += 1;
    }
}

// ---- Writing ----

/// A new file that only its owner reads.
fn new_file(dir: &Dir, name: &str) -> Result<File> {
    let file = dir.private_file(name, Access::New)?;
    file.set_permissions(Permissions::from_mode(0o600))
        .at(dir.path().join(name).display())?;
    Ok(file)
}
fn write(root: &Dir, place: &[String], text: &str) -> Result<()> {
    let Some((name, folders)) = place.split_last() else {
        return Ok(());
    };
    let mut dir = root.clone();
    for folder in folders {
        dir = dir.private_child(folder)?;
    }
    new_file(&dir, name)?
        .write_all(text.as_bytes())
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
    fn links_change_outside_code_only() {
        let link = |inner: &str| (inner != "gone").then(|| format!("<{inner}>"));
        for (text, expected) in [
            ("see [[a|b]] and {Z-12}.", "see <a|b> and <Z-12>.\n"),
            ("`[[a]]` ``{Z-1} ` `` [[b]]", "`[[a]]` ``{Z-1} ` `` <b>\n"),
            ("\\[[a]] [[gone]] {Z-} {x}", "\\[[a]] [[gone]] {Z-} {x}\n"),
            ("```\n[[a]]\n```\n[[b]]", "```\n[[a]]\n```\n<b>\n"),
            ("> ~~~\n> [[a]]", "> ~~~\n> [[a]]\n~~~\n"),
            ("lone ` [[a]] ü[[", "lone ` <a> ü[[\n"),
        ] {
            assert_eq!(rewrite(text, link), expected, "{text:?}");
        }
    }

    #[test]
    fn links_are_relative_to_the_file() {
        let place = |p: &str| p.split('/').map(String::from).collect::<Vec<_>>();
        for (from, to, href) in [
            ("README.md", "wiki/a/b.md", "wiki/a/b.md"),
            ("issues/Z-1.md", "issues/Z-2 x.md", "Z-2%20x.md"),
            ("wiki/a/b.md", "issues/Z-1.md", "../../issues/Z-1.md"),
            (
                "projects/a/Z-1.md",
                "projects/b/README.md",
                "../b/README.md",
            ),
        ] {
            assert_eq!(link("l", &place(from), &place(to)), format!("[l]({href})"));
        }
    }
}
