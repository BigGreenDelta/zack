//! Folders of this computer that a person shares. The listener asks the server what somebody wants
//! to read there, so nothing here is open to the network.
//!
//! The list of folders lies in the private folder of the profile and only `zack share` writes it, for
//! a person at this computer and with an end. The server can ask for nothing else: every path is
//! resolved here and has to stay in its folder. While somebody elsewhere reads, this computer says so
//! on its screen.
use crate::{
    client::{Client, backoff},
    connect::open_browser,
    dir::Dir,
    door::own,
    error::{Context, Error, Result},
    os,
    profile::var,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    io::{IsTerminal, Read},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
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
/// When somebody elsewhere last read in a folder. The listener writes it.
const READS: &str = "reads.json";
/// The screen says it again after this long.
const AGAIN: Duration = Duration::from_secs(10 * 60);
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
    folders: Vec<Shared>,
}
#[derive(Serialize, Deserialize)]
struct Shared {
    path: String,
    /// Then the yes of this computer is over, whatever the server says.
    until: Time,
}
impl Shares {
    /// Whether this folder is open now.
    fn has(&self, path: &str) -> bool {
        let now = Time::from(std::time::SystemTime::now());
        let open = |one: &Shared| one.path == path && one.until > now;
        self.folders.iter().any(open)
    }
}
fn place(client: &Client) -> Result<Dir> {
    let store = client.store();
    store.profile_dir(client.id())?.private_child("shares")
}
fn load<T: Default + serde::de::DeserializeOwned>(dir: &Dir, file: &str) -> Result<T> {
    match dir.read_private(file) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|_| Error::invalid(format!("shares/{file} is not readable"))),
        Err(e) if e.is_not_found() => Ok(T::default()),
        Err(e) => Err(e),
    }
}
fn save(dir: &Dir, file: &str, what: &impl Serialize) -> Result<()> {
    let bytes = serde_json::to_vec(what).map_err(|_| Error::invalid(file))?;
    own::write(dir, file, &bytes)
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
/// Agents set one of these for whatever they start.
const AGENTS: [&str; 5] = [
    "CLAUDECODE",
    "CODEX_THREAD_ID",
    "OPENCODE",
    "GEMINI_CLI",
    "CURSOR_AGENT",
];
fn person() -> Result<()> {
    let sits = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    match sits && AGENTS.iter().all(|name| var(name).is_none()) {
        true => Ok(()),
        false => Err(Error::invalid(
            "Only a person can share a folder. Open a terminal on this computer and run it there yourself.",
        )),
    }
}
/// Opens the folder here for some days and asks the person in the browser with whom to share it.
pub fn add(client: &Client, folder: &Path, name: Option<&str>, days: u32) -> Result<String> {
    person()?;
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
    let mut shares: Shares = load(&dir, LIST)?;
    let until = std::time::SystemTime::now() + Duration::from_secs(u64::from(days) * 24 * 60 * 60);
    let until = Time::from(until);
    let known = shares.folders.iter_mut().find(|one| one.path == folder);
    let again = known.map(|one| one.until = until).is_some();
    if !again {
        let path = folder.clone();
        shares.folders.push(Shared { path, until });
    }
    save(&dir, LIST, &shares)?;
    let until = minute(until);
    let profile = client.profile();
    let page = format!("{}/folders/new", profile.origin);
    let fields = [
        ("connection", profile.connection_id.to_string()),
        ("folder", folder),
        ("name", name),
    ];
    let link = reqwest::Url::parse_with_params(&page, fields).map_err(|_| Error::invalid(page))?;
    let ends = format!("This computer hands it out until {until}, or until: zack share --stop");
    if again {
        return Ok(format!(
            "{ends}\nIf it is not in Zack yet, add it here:\n{link}"
        ));
    }
    open_browser(&link);
    Ok(format!("Share it in the browser:\n{link}\n{ends}"))
}
fn minute(time: Time) -> String {
    time.format("%Y-%m-%d %H:%M UTC").to_string()
}
/// Takes the folder from the list, also one that is not there any more. Without one it takes all.
pub fn stop(client: &Client, folder: Option<&Path>) -> Result<String> {
    let Some(folder) = folder else {
        save(&place(client)?, LIST, &Shares::default())?;
        return Ok("Nobody can read a folder of this computer through Zack any more.".into());
    };
    let full = std::fs::canonicalize(folder).or_else(|_| std::path::absolute(folder));
    let folder = shown(&full.at(folder.display())?)?;
    let dir = place(client)?;
    let mut shares: Shares = load(&dir, LIST)?;
    let before = shares.folders.len();
    shares.folders.retain(|one| one.path != folder);
    if shares.folders.len() == before {
        return Err(Error::invalid(format!("{folder} is not shared from here.")));
    }
    save(&dir, LIST, &shares)?;
    Ok(format!("Nobody can read {folder} through Zack any more."))
}
pub fn list(client: &Client) -> Result<String> {
    let dir = place(client)?;
    let shares: Shares = load(&dir, LIST)?;
    let reads: HashMap<String, Time> = load(&dir, READS)?;
    if shares.folders.is_empty() {
        return Ok("Nothing is shared from this computer. Run zack share FOLDER.".into());
    }
    let line = |one: &Shared| {
        let state = match shares.has(&one.path) {
            true => "shared until",
            false => "ended",
        };
        let read = match reads.get(&one.path) {
            Some(at) => format!("last read from elsewhere {}", minute(*at)),
            None => "never read from elsewhere".into(),
        };
        format!("{}\n  {state} {}, {read}", one.path, minute(one.until))
    };
    let lines: Vec<_> = shares.folders.iter().map(line).collect();
    Ok(lines.join("\n"))
}

// ---- the listener ----

/// Asks for work as long as there is a folder on the list.
pub async fn run(client: Arc<Client>) -> Error {
    let mut attempt = 0;
    let mut work = JoinSet::new();
    let mut said = HashMap::new();
    let shares = || match place(&client).and_then(|dir| load::<Shares>(&dir, LIST)) {
        Ok(shares) => shares,
        Err(e) => {
            eprintln!("Folders: {e}");
            Shares::default()
        }
    };
    loop {
        while work.len() >= AT_ONCE {
            work.join_next().await;
        }
        while work.try_join_next().is_some() {}
        if shares().folders.is_empty() {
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
                // Read again: a stop or the end may have come while the question was open.
                let refused = refusal(&job, &shares());
                if refused.is_none() && job.elsewhere {
                    sign(&client, &job.root, &mut said);
                }
                work.spawn(answer(client.clone(), job, refused));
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
/// What this computer itself says against it.
fn refusal(job: &Job, shares: &Shares) -> Option<Outcome> {
    (!shares.has(&job.root)).then_some(Outcome::Unshared)
}
/// Says on this computer that somebody elsewhere reads in the folder.
fn sign(client: &Client, folder: &str, said: &mut HashMap<String, Instant>) {
    let noted = place(client).and_then(|dir| {
        let mut reads: HashMap<String, Time> = load(&dir, READS).unwrap_or_default();
        reads.insert(folder.into(), std::time::SystemTime::now().into());
        save(&dir, READS, &reads)
    });
    if let Err(e) = noted {
        eprintln!("Folders: {e}");
    }
    if said.get(folder).is_some_and(|at| at.elapsed() < AGAIN) {
        return;
    }
    said.insert(folder.into(), Instant::now());
    let mut screen = on_screen(&format!(
        "An agent on another computer reads in {folder}. To stop it: zack share --stop"
    ));
    // One without a screen has no such program. There `zack share` tells it.
    tokio::task::spawn_blocking(move || {
        let quiet = screen.stdin(Stdio::null()).stdout(Stdio::null());
        let _ = quiet.stderr(Stdio::null()).status();
    });
}
/// The words never become part of a script.
fn on_screen(words: &str) -> Command {
    const MAC: &str =
        "on run words\ndisplay notification (item 1 of words) with title \"Zack\"\nend run";
    const WINDOWS: &str = "Add-Type -AssemblyName System.Windows.Forms,System.Drawing; $n = New-Object System.Windows.Forms.NotifyIcon; $n.Icon = [System.Drawing.SystemIcons]::Information; $n.Visible = $true; $n.ShowBalloonTip(10000, 'Zack', $env:ZACK_WORDS, 'Info'); Start-Sleep 10; $n.Dispose()";
    let mut show = match std::env::consts::OS {
        "macos" => {
            let mut show = Command::new("/usr/bin/osascript");
            show.args(["-e", MAC, words]);
            show
        }
        "windows" => {
            let mut show = Command::new("powershell.exe");
            show.args(["-NoProfile", "-NonInteractive", "-Command", WINDOWS]);
            show.env("ZACK_WORDS", words);
            show
        }
        _ => {
            let mut show = Command::new("notify-send");
            show.args(["--app-name=Zack", "--", "Zack", words]);
            show
        }
    };
    os::own_group(&mut show);
    show
}
async fn answer(client: Arc<Client>, job: Job, refused: Option<Outcome>) {
    let id = job.id;
    let done = tokio::task::spawn_blocking(move || match refused {
        Some(why) => Err(why),
        None => work(&job),
    })
    .await;
    let (outcome, body) = match done.unwrap_or(Err(Outcome::Gone)) {
        Ok(body) => ("done", body),
        Err(Outcome::TooLarge) => ("too_large", vec![]),
        Err(Outcome::NoAgents) => ("no_agents", vec![]),
        Err(Outcome::Unshared) => ("unshared", vec![]),
        Err(_) => ("gone", vec![]),
    };
    let target = format!("{ANSWER}?job={id}&outcome={outcome}");
    if let Err(e) = client.post(&target, &body).await {
        eprintln!("Folders: {e}");
    }
}

type Done<T> = std::result::Result<T, Outcome>;
/// Only after `refusal` had nothing against it.
fn work(job: &Job) -> Done<Vec<u8>> {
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
            elsewhere: false,
            want,
        };
        match refusal(&job, &shares(list, 60)) {
            Some(why) => Err(why),
            None => work(&job),
        }
    }
    /// These folders, until so many seconds from now.
    fn shares(list: &[String], seconds: i64) -> Shares {
        let now = Time::from(std::time::SystemTime::now()).timestamp();
        let until = std::time::UNIX_EPOCH + Duration::from_secs((now + seconds) as u64);
        let one = |path: &String| Shared {
            path: path.clone(),
            until: until.into(),
        };
        Shares {
            folders: list.iter().map(one).collect(),
        }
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
        assert_eq!(read(&top, "secret.txt"), Err(Outcome::Unshared));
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
    fn a_folder_ends_here_whatever_the_server_says() {
        let list = ["/home/ada/Contracts".to_owned()];
        assert!(shares(&list, 60).has(&list[0]));
        assert!(!shares(&list, -1).has(&list[0]));
        assert!(!shares(&[], 60).has(&list[0]));
    }
    #[test]
    fn the_name_of_a_folder_is_no_part_of_a_script() {
        let words = "$(id) \"; `id`";
        let show = on_screen(words);
        let holds: Vec<_> = show
            .get_args()
            .filter(|one| one.to_string_lossy().contains("id)"))
            .collect();
        match cfg!(windows) {
            true => assert!(holds.is_empty()),
            false => assert_eq!(holds, [words]),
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
