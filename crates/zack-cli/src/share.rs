//! Folders of this computer that a person shares. The listener asks the server what somebody wants
//! to read there, so nothing here is open to the network.
//!
//! The list of folders lies in the private folder of the profile and only `zack share` writes it. The
//! server can ask for nothing else: every path is resolved here and has to stay in its folder.
use crate::{
    client::{Client, backoff},
    connect::open_browser,
    dir::Dir,
    door::own,
    error::{Context, Error, Result},
};
use serde::{Deserialize, Serialize};
use std::{
    io::Read,
    path::{Component, Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::task::JoinSet;
use zack_proto::{
    Time,
    shared::{Entry, Job, LARGEST, Listing, Outcome, Want},
};

const ASKED: &str = "/api/v1/folders/asked";
const ANSWER: &str = "/api/v1/folders/answer";
const LIST: &str = "folders.json";
/// How often the list is looked at while it is empty.
const IDLE: Duration = Duration::from_secs(5);
/// Files that are answered at the same time.
const AT_ONCE: usize = 4;
/// What one search may take: this long, this many files, and words only in files up to this size.
const SEARCH: Duration = Duration::from_secs(8);
const FILES: usize = 50_000;
const WORDS: u64 = 1024 * 1024;

#[derive(Default, Serialize, Deserialize)]
struct Shares {
    folders: Vec<String>,
}
fn place(client: &Client) -> Result<Dir> {
    let store = client.store();
    store.profile_dir(client.id())?.private_child("shares")
}
fn load(dir: &Dir) -> Result<Shares> {
    match dir.read_private(LIST) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|_| Error::invalid(format!("shares/{LIST} is not readable"))),
        Err(e) if e.is_not_found() => Ok(Shares::default()),
        Err(e) => Err(e),
    }
}
fn save(dir: &Dir, shares: &Shares) -> Result<()> {
    let bytes = serde_json::to_vec(shares).map_err(|_| Error::invalid(LIST))?;
    own::write(dir, LIST, &bytes)
}

// ---- zack share ----

/// How a person knows the path. Windows puts `\\?\` before one that was resolved.
fn shown(path: &Path) -> Result<String> {
    let text = path
        .to_str()
        .ok_or_else(|| Error::invalid("Zack cannot write the name of this folder."))?;
    Ok(text.strip_prefix(r"\\?\").unwrap_or(text).to_owned())
}
fn hidden(name: &std::ffi::OsStr) -> bool {
    name.to_string_lossy().starts_with('.')
}
/// The folder with every link followed, if it is one that can be shared.
fn sharable(folder: &Path, home: Option<&Path>, zack: &Path) -> Result<PathBuf> {
    let full = std::fs::canonicalize(folder).at(folder.display())?;
    if !full.is_dir() {
        return Err(Error::invalid("This is not a folder."));
    }
    let resolved = |path: &Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.into());
    // Keys and sign-ins of other programs lie in a home folder, and those of Zack in its own.
    let whole = full.parent().is_none()
        || home.is_some_and(|home| resolved(home).starts_with(&full))
        || resolved(zack).starts_with(&full)
        || full.starts_with(resolved(zack));
    if whole {
        return Err(Error::invalid(
            "This folder holds more than you want to share. Choose one inside it.",
        ));
    }
    let named = |part: Component| matches!(part, Component::Normal(name) if hidden(name));
    if full.components().any(named) {
        return Err(Error::invalid(
            "Zack does not share hidden folders. Programs keep their keys there.",
        ));
    }
    Ok(full)
}
/// Notes the folder here and asks the person in the browser. Only their click there counts.
pub fn add(client: &Client, folder: &Path, name: Option<&str>) -> Result<String> {
    let home = std::env::home_dir();
    let full = sharable(folder, home.as_deref(), client.store().root())?;
    let folder = shown(&full)?;
    let name = match name {
        Some(name) => name.to_owned(),
        None => full
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
    };
    let dir = place(client)?;
    let mut shares = load(&dir)?;
    if !shares.folders.contains(&folder) {
        shares.folders.push(folder.clone());
        save(&dir, &shares)?;
    }
    let profile = client.profile();
    let page = format!("{}/folders/new", profile.origin);
    let fields = [
        ("connection", profile.connection_id.to_string()),
        ("folder", folder),
        ("name", name),
    ];
    let link = reqwest::Url::parse_with_params(&page, fields).map_err(|_| Error::invalid(page))?;
    if std::io::IsTerminal::is_terminal(&std::io::stdout()) {
        open_browser(&link);
    }
    Ok(format!("Share it in the browser:\n{link}"))
}
/// Takes the folder from the list, also one that is not there any more.
pub fn stop(client: &Client, folder: &Path) -> Result<String> {
    let full = std::fs::canonicalize(folder).or_else(|_| std::path::absolute(folder));
    let folder = shown(&full.at(folder.display())?)?;
    let dir = place(client)?;
    let mut shares = load(&dir)?;
    let before = shares.folders.len();
    shares.folders.retain(|one| *one != folder);
    if shares.folders.len() == before {
        return Err(Error::invalid(format!("{folder} is not shared from here.")));
    }
    save(&dir, &shares)?;
    Ok(format!("Nobody can read {folder} through Zack any more."))
}
pub fn list(client: &Client) -> Result<String> {
    let shares = load(&place(client)?)?;
    Ok(match shares.folders.is_empty() {
        true => "Nothing is shared from this computer. Run zack share FOLDER.".into(),
        false => shares.folders.join("\n"),
    })
}

// ---- the listener ----

/// Asks for work as long as there is a folder on the list.
pub async fn run(client: Arc<Client>) -> Error {
    let mut attempt = 0;
    let mut work = JoinSet::new();
    loop {
        while work.len() >= AT_ONCE {
            work.join_next().await;
        }
        while work.try_join_next().is_some() {}
        let shares = match place(&client).and_then(|dir| load(&dir)) {
            Ok(shares) => shares,
            Err(e) => {
                eprintln!("Folders: {e}");
                Shares::default()
            }
        };
        if shares.folders.is_empty() {
            tokio::time::sleep(IDLE).await;
            continue;
        }
        let job = client.get(ASKED).await.and_then(|body| {
            serde_json::from_slice::<Option<Job>>(&body)
                .map_err(|_| Error::Network("The server sent an unreadable reply.".into()))
        });
        match job {
            Ok(Some(job)) => {
                attempt = 0;
                work.spawn(answer(client.clone(), job, shares));
            }
            Ok(None) => attempt = 0,
            Err(e) if e.is_final() => return e,
            Err(e) => {
                eprintln!("Folders: {e}");
                tokio::time::sleep(backoff(attempt).max(Duration::from_secs(1))).await;
                attempt += 1;
            }
        }
    }
}
async fn answer(client: Arc<Client>, job: Job, shares: Shares) {
    let id = job.id;
    let done = tokio::task::spawn_blocking(move || work(&job, &shares.folders)).await;
    let (outcome, body) = match done.unwrap_or(Err(Outcome::Gone)) {
        Ok(body) => ("done", body),
        Err(Outcome::TooLarge) => ("too_large", vec![]),
        Err(_) => ("gone", vec![]),
    };
    let target = format!("{ANSWER}?job={id}&outcome={outcome}");
    if let Err(e) = client.post(&target, &body).await {
        eprintln!("Folders: {e}");
    }
}

type Done<T> = std::result::Result<T, Outcome>;
fn work(job: &Job, shared: &[String]) -> Done<Vec<u8>> {
    // The list here decides, whatever the server says.
    if !shared.contains(&job.root) {
        return Err(Outcome::Gone);
    }
    let root = std::fs::canonicalize(&job.root).map_err(|_| Outcome::Gone)?;
    // The folder itself was replaced by a link since.
    if shown(&root).ok().as_ref() != Some(&job.root) {
        return Err(Outcome::Gone);
    }
    let listing = match &job.want {
        Want::Read { path } => return read(&inside(&root, path)?),
        Want::List { path, most } => list_in(&root, path, *most)?,
        Want::Find { paths, words, most } => find(&root, paths, words, *most)?,
    };
    serde_json::to_vec(&listing).map_err(|_| Outcome::Gone)
}
/// The place of a path that the server names. No part of it may be a link, hidden or lead up.
fn inside(root: &Path, path: &str) -> Done<PathBuf> {
    let mut at = root.to_owned();
    if path.is_empty() {
        return Ok(at);
    }
    for part in path.split('/') {
        let mut names = Path::new(part).components();
        let plain = match (names.next(), names.next()) {
            (Some(Component::Normal(name)), None) => name == part && !hidden(name),
            _ => false,
        };
        // On Windows a colon opens a second stream of the same file.
        if !plain || part.contains([':', '\\', '\0']) {
            return Err(Outcome::Gone);
        }
        at.push(part);
        let kind = std::fs::symlink_metadata(&at).map_err(|_| Outcome::Gone)?;
        if kind.is_symlink() {
            return Err(Outcome::Gone);
        }
    }
    // Mounts and junctions of Windows are no links by name, so the end counts too.
    let full = std::fs::canonicalize(&at).map_err(|_| Outcome::Gone)?;
    full.starts_with(root).then_some(full).ok_or(Outcome::Gone)
}
fn read(path: &Path) -> Done<Vec<u8>> {
    // Opening a pipe would wait for ever.
    let file = std::fs::symlink_metadata(path).map_err(|_| Outcome::Gone)?;
    if !file.is_file() {
        return Err(Outcome::Gone);
    }
    let file = std::fs::File::open(path).map_err(|_| Outcome::Gone)?;
    let mut bytes = vec![];
    let most = LARGEST as u64 + 1;
    file.take(most)
        .read_to_end(&mut bytes)
        .map_err(|_| Outcome::Gone)?;
    match bytes.len() > LARGEST {
        true => Err(Outcome::TooLarge),
        false => Ok(bytes),
    }
}
/// What lies in a folder, without links and hidden files, folders first.
fn entries(root: &Path, folder: &Path) -> Vec<(PathBuf, Entry)> {
    let Ok(all) = std::fs::read_dir(folder) else {
        return vec![];
    };
    let entry = |one: std::io::Result<std::fs::DirEntry>| {
        let one = one.ok()?;
        let data = one.metadata().ok()?;
        if hidden(&one.file_name()) || !(data.is_file() || data.is_dir()) {
            return None;
        }
        let path = one.path();
        let below = path.strip_prefix(root).ok()?.components();
        let below: Option<Vec<&str>> = below.map(|part| part.as_os_str().to_str()).collect();
        let entry = Entry {
            path: below?.join("/"),
            folder: data.is_dir(),
            changed: data.modified().ok().map(Time::from),
        };
        Some((path, entry))
    };
    let mut all: Vec<_> = all.filter_map(entry).collect();
    all.sort_by_key(|(_, one)| (!one.folder, one.path.to_lowercase()));
    all
}
fn list_in(root: &Path, path: &str, most: usize) -> Done<Listing> {
    let folder = inside(root, path)?;
    if !folder.is_dir() {
        return Err(Outcome::Gone);
    }
    let mut all = entries(root, &folder);
    let more = all.len() > most;
    all.truncate(most);
    Ok(Listing {
        entries: all.into_iter().map(|(_, entry)| entry).collect(),
        more,
    })
}
/// Files with the words in their path or their text. The more of them, the earlier.
fn find(root: &Path, paths: &[String], words: &[String], most: usize) -> Done<Listing> {
    let words: Vec<String> = words.iter().map(|word| word.to_lowercase()).collect();
    let until = Instant::now() + SEARCH;
    let mut open = match paths {
        [] => vec![root.to_owned()],
        some => some
            .iter()
            .filter_map(|path| inside(root, path).ok())
            .collect(),
    };
    let mut found: Vec<(usize, Entry)> = vec![];
    let (mut seen, mut more) = (0, false);
    while let Some(folder) = open.pop() {
        for (path, entry) in entries(root, &folder) {
            seen += 1;
            if seen > FILES || Instant::now() > until {
                more = true;
                open.clear();
                break;
            }
            if entry.folder {
                open.push(path);
                continue;
            }
            let name = entry.path.to_lowercase();
            let mut text = None;
            let has = |word: &&String| {
                name.contains(*word)
                    || text
                        .get_or_insert_with(|| small_text(&path))
                        .contains(*word)
            };
            let count = words.iter().filter(has).count();
            if count > 0 {
                found.push((count, entry));
            }
        }
    }
    found.sort_by_key(|(count, _)| std::cmp::Reverse(*count));
    // Files with every word stand alone, if there are any.
    if found
        .first()
        .is_some_and(|(count, _)| *count == words.len())
    {
        found.retain(|(count, _)| *count == words.len());
    }
    more |= found.len() > most;
    found.truncate(most);
    Ok(Listing {
        entries: found.into_iter().map(|(_, entry)| entry).collect(),
        more,
    })
}
/// The words of a small text file, or nothing.
fn small_text(path: &Path) -> String {
    let small = std::fs::metadata(path).is_ok_and(|data| data.len() <= WORDS);
    let bytes = small.then(|| std::fs::read(path).ok()).flatten();
    let text = bytes.and_then(|bytes| String::from_utf8(bytes).ok());
    text.map(|text| text.to_lowercase()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use zack_proto::Id;

    /// A folder of its own for each test, with one file outside of what is shared.
    fn folder(name: &str) -> (PathBuf, PathBuf) {
        let top = std::env::temp_dir().join(format!("zack-share-{name}-{}", Id::new_v4()));
        let shared = top.join("Contracts");
        std::fs::create_dir_all(shared.join("2026")).unwrap();
        std::fs::create_dir_all(shared.join(".git")).unwrap();
        for (path, text) in [
            ("secret.txt", "outside"),
            ("Contracts/Harbor.md", "The rent is 900."),
            ("Contracts/2026/Offer.txt", "Harbor offers more"),
            ("Contracts/.env", "TOKEN=x"),
            ("Contracts/.git/config", "x"),
        ] {
            std::fs::write(top.join(path), text).unwrap();
        }
        let top = std::fs::canonicalize(top).unwrap();
        let shared = top.join("Contracts");
        (top, shared)
    }
    fn ask(root: &Path, want: Want, list: &[String]) -> Done<Vec<u8>> {
        let job = Job {
            id: Id::nil(),
            root: shown(root).unwrap(),
            want,
        };
        work(&job, list)
    }
    fn names(body: Done<Vec<u8>>) -> Vec<String> {
        let listing: Listing = serde_json::from_slice(&body.unwrap()).unwrap();
        listing.entries.into_iter().map(|one| one.path).collect()
    }

    #[test]
    fn only_what_is_on_the_list_and_below_it_is_read() {
        let (top, shared) = folder("read");
        let list = [shown(&shared).unwrap()];
        let read = |root: &Path, path: &str| ask(root, Want::Read { path: path.into() }, &list);
        assert_eq!(
            read(&shared, "2026/Offer.txt").unwrap(),
            b"Harbor offers more"
        );
        for path in [
            "../secret.txt",
            "2026/../../secret.txt",
            "..",
            ".env",
            ".git/config",
            "/etc/hostname",
            "2026",
            "",
            "nothing.txt",
            "2026//Offer.txt",
            "./Harbor.md",
            "Harbor.md:x",
        ] {
            assert_eq!(read(&shared, path), Err(Outcome::Gone), "{path:?}");
        }
        // The server cannot name a folder that nobody shared here.
        assert_eq!(read(&top, "secret.txt"), Err(Outcome::Gone));
        std::fs::write(shared.join("big.bin"), vec![0; LARGEST + 1]).unwrap();
        assert_eq!(read(&shared, "big.bin"), Err(Outcome::TooLarge));
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            symlink(top.join("secret.txt"), shared.join("link.txt")).unwrap();
            symlink(&top, shared.join("up")).unwrap();
            assert_eq!(read(&shared, "link.txt"), Err(Outcome::Gone));
            assert_eq!(read(&shared, "up/secret.txt"), Err(Outcome::Gone));
            // Somebody put a link in the place of the folder.
            std::fs::create_dir(top.join("other")).unwrap();
            symlink(&top, top.join("other/Contracts")).unwrap();
            let moved = top.join("other/Contracts");
            let want = Want::Read {
                path: "secret.txt".into(),
            };
            let list = [moved.to_str().unwrap().to_owned()];
            assert_eq!(ask(&moved, want, &list), Err(Outcome::Gone));
        }
    }
    #[test]
    fn lists_and_searches_show_no_hidden_file_and_no_link() {
        let (top, shared) = folder("find");
        #[cfg(unix)]
        std::os::unix::fs::symlink(top.join("secret.txt"), shared.join("link.txt")).unwrap();
        let _ = &top;
        let list = [shown(&shared).unwrap()];
        let all = Want::List {
            path: String::new(),
            most: 9,
        };
        assert_eq!(names(ask(&shared, all, &list)), ["2026", "Harbor.md"]);
        let find = |paths: &[&str], words: &[&str]| {
            let own = |all: &[&str]| all.iter().map(|one| one.to_string()).collect();
            let want = Want::Find {
                paths: own(paths),
                words: own(words),
                most: 9,
            };
            names(ask(&shared, want, &list))
        };
        // By its text and by its name.
        assert_eq!(find(&[], &["harbor", "rent"]), ["Harbor.md"]);
        assert_eq!(find(&["2026"], &["harbor"]), ["2026/Offer.txt"]);
        assert!(find(&[], &["token"]).is_empty() && find(&["../"], &["outside"]).is_empty());
    }
    #[test]
    fn a_folder_with_more_in_it_than_files_is_not_shared() {
        let (top, shared) = folder("choose");
        let zack = top.join("home/.config/zack");
        std::fs::create_dir_all(&zack).unwrap();
        let home = top.join("home");
        let may = |path: &Path| sharable(path, Some(&home), &zack).is_ok();
        assert!(may(&shared));
        for no in [
            &home,
            &top,
            &zack,
            Path::new("/"),
            &shared.join(".git"),
            &shared.join("Harbor.md"),
        ] {
            assert!(!may(no), "{}", no.display());
        }
    }
}
