//! Folders of this computer that a person shares. The listener asks the server what somebody wants
//! to read there, so nothing here is open to the network.
//!
//! The list of folders lies in the private folder of the profile. Only `zack share` puts one there, for
//! a person at this computer, after their yes in the browser and with an end. The server can take one
//! away and ask for nothing else: every step below a folder goes through its open handle and follows no
//! link. While somebody elsewhere reads, this computer says so on its screen.
use crate::{
    client::{Client, backoff},
    connect::open_browser,
    dir::{Access, Dir},
    door::own,
    error::{Context, Error, Result},
    os,
    profile::var,
    road::trust::Own,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    ffi::{OsStr, OsString},
    fs::Metadata,
    io::{IsTerminal, Read},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::task::JoinSet;
use zack_proto::{
    Time,
    shared::{Asked, Entry, Job, LARGEST, Listing, Outcome, Want},
};

const ASKED: &str = "/api/v1/folders/asked";
const SHARED: &str = "/api/v1/folders/shared";
const ANSWER: &str = "/api/v1/folders/answer";
const LIST: &str = "folders.json";
const LOCK: &str = "folders.lock";
/// How long `zack share` waits for the yes in the browser.
const YES: Duration = Duration::from_secs(10 * 60);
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
    /// How often all of them ended with a word to stop. A `zack share` from before it opens nothing.
    #[serde(default)]
    ends: u32,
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
    /// Opens a folder, unless all of them ended since `ends` was read.
    fn open(&mut self, folder: &str, until: Time, ends: u32) -> bool {
        if self.ends != ends {
            return false;
        }
        self.folders.retain(|one| one.path != folder);
        let path = folder.to_owned();
        self.folders.push(Shared { path, until });
        true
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

fn locked(dir: &Dir) -> Result<std::fs::File> {
    let lock = dir.private_file(LOCK, Access::Lock)?;
    lock.lock().at(LOCK)?;
    Ok(lock)
}
/// Changes the list. The listener and `zack share` do it at the same time.
fn change<T>(dir: &Dir, how: impl FnOnce(&mut Shares) -> T) -> Result<T> {
    let _lock = locked(dir)?;
    let mut shares: Shares = load(dir, LIST)?;
    let done = how(&mut shares);
    save(dir, LIST, &shares)?;
    Ok(done)
}

// ---- zack share ----

/// How a person knows the path. Windows puts `\\?\` before one that was resolved.
fn shown(path: &Path) -> Result<String> {
    let text = path
        .to_str()
        .ok_or_else(|| Error::invalid("Zack cannot write the name of this folder."))?;
    Ok(text.strip_prefix(r"\\?\").unwrap_or(text).to_owned())
}
/// What nobody shares: hidden things, and files that hold the key to something.
fn private(name: &OsStr) -> bool {
    let name = name.to_string_lossy().to_lowercase();
    let starts = [".", "id_rsa", "id_ed25519", "id_ecdsa", "id_dsa"];
    let ends = [".pem", ".key", ".p12", ".pfx", ".ppk", ".kdbx", ".keystore"];
    starts.iter().any(|one| name.starts_with(one)) || ends.iter().any(|one| name.ends_with(one))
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
    let named = |part: Component| matches!(part, Component::Normal(name) if name.to_string_lossy().starts_with('.'));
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
/// Asks the person in the browser, and only after their yes there this computer opens the folder.
pub async fn add(client: &Client, folder: &Path, name: Option<&str>, days: u32) -> Result<String> {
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
    let ends = load::<Shares>(&dir, LIST)?.ends;
    if !in_zack(client, &folder).await? {
        let profile = client.profile();
        let page = format!("{}/folders/new", profile.origin);
        let fields = [
            ("connection", profile.connection_id.to_string()),
            ("folder", folder.clone()),
            ("name", name),
        ];
        let link =
            reqwest::Url::parse_with_params(&page, fields).map_err(|_| Error::invalid(page))?;
        println!("Say yes in the browser:\n{link}");
        open_browser(&link);
        let until = Instant::now() + YES;
        while !in_zack(client, &folder).await? {
            if Instant::now() > until {
                return Err(Error::invalid(
                    "Nobody said yes in the browser. Nothing is shared.",
                ));
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    }
    let until = std::time::SystemTime::now() + Duration::from_secs(u64::from(days) * 24 * 60 * 60);
    let until = Time::from(until);
    let fine = no_stop(client.store().profile_dir(client.id()));
    if !fine || !change(&dir, |shares| shares.open(&folder, until, ends))? {
        return Err(Error::invalid(
            "Meanwhile the shared folders of this computer ended. Nothing is shared. Run it again.",
        ));
    }
    let until = minute(until);
    Ok(format!(
        "Shared: {folder}\nIt ends {until}. Stop it before: zack share --stop"
    ))
}
/// Whether its person shares this folder of this computer in Zack.
async fn in_zack(client: &Client, folder: &str) -> Result<bool> {
    let body = client.get(SHARED).await?;
    let all: Vec<String> = serde_json::from_slice(&body)
        .map_err(|_| Error::Network("The server sent an unreadable reply.".into()))?;
    Ok(all.iter().any(|one| one == folder))
}
fn minute(time: Time) -> String {
    time.format("%Y-%m-%d %H:%M UTC").to_string()
}
/// Takes the folder from the list, also one that is not there any more. Without one it takes all.
pub fn stop(client: &Client, folder: Option<&Path>) -> Result<String> {
    let dir = place(client)?;
    let Some(folder) = folder else {
        change(&dir, |shares| shares.folders.clear())?;
        return Ok("Nobody can read a folder of this computer through Zack any more.".into());
    };
    let full = std::fs::canonicalize(folder).or_else(|_| std::path::absolute(folder));
    let folder = shown(&full.at(folder.display())?)?;
    // Windows does not tell large letters from small ones.
    let same = |one: &str| match cfg!(windows) {
        true => one.to_lowercase() == folder.to_lowercase(),
        false => one == folder,
    };
    let gone = change(&dir, |shares| {
        let before = shares.folders.len();
        shares.folders.retain(|one| !same(&one.path));
        before - shares.folders.len()
    })?;
    match gone {
        0 => Err(Error::invalid(format!("{folder} is not shared from here."))),
        _ => Ok(format!("Nobody can read {folder} through Zack any more.")),
    }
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
            true => "until",
            false => "ended",
        };
        let read = match reads.get(&one.path) {
            Some(at) => format!("last read from elsewhere {}", minute(*at)),
            None => "never read from elsewhere".into(),
        };
        let until = minute(one.until);
        format!("Shared: {}\n  {state} {until}, {read}", one.path)
    };
    let mut lines: Vec<_> = shares.folders.iter().map(line).collect();
    lines.push("Stop: zack share --stop".into());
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
        let before = shares();
        if before.folders.is_empty() {
            tokio::time::sleep(IDLE).await;
            continue;
        }
        let asked = client.get(ASKED).await.and_then(|body| {
            serde_json::from_slice::<Asked>(&body)
                .map_err(|_| Error::Network("The server sent an unreadable reply.".into()))
        });
        let job = asked.map(|asked| {
            drop_stopped(&client, &before, &asked.shared);
            asked.job
        });
        match job {
            Ok(Some(job)) => {
                attempt = 0;
                // Read again: a stop or the end may have come while the question was open.
                // A word to stop is on the disk before the list is empty, so it is looked at first.
                let fine = no_stop(client.store().profile_dir(client.id()));
                let refused = refusal(&job, &shares(), fine);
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
/// A stop in the browser counts here too. Only for those that were on the list before the question,
/// because the answer knows no newer ones.
fn drop_stopped(client: &Client, before: &Shares, shared: &[String]) {
    let gone = |path: &str| before.folders.iter().any(|one| one.path == path);
    let gone = |path: &str| gone(path) && !shared.iter().any(|one| one == path);
    if !before.folders.iter().any(|one| gone(&one.path)) {
        return;
    }
    let done = place(client)
        .and_then(|dir| change(&dir, |shares| shares.folders.retain(|one| !gone(&one.path))));
    if let Err(e) = done {
        eprintln!("Folders: {e}");
    }
}
/// What this computer itself says against it.
fn refusal(job: &Job, shares: &Shares, fine: bool) -> Option<Outcome> {
    if job.elsewhere && !fine {
        return Some(Outcome::NoAgents);
    }
    (!shares.has(&job.root)).then_some(Outcome::Unshared)
}
/// Whether no word to stop is still on its way to the list. The yes for a folder is one of its own and
/// needs no computer that lets agents in, but what this computer says about that has to be readable.
fn no_stop(profile: Result<Dir>) -> bool {
    match profile.and_then(|dir| Own::load(&dir)) {
        Ok(own) => !own.is_some_and(|own| own.shares_end),
        Err(e) => {
            eprintln!("Computers: {e}");
            false
        }
    }
}
/// No agent works on this computer any more, or it is closed: every folder ends as well. Only a new
/// `zack share` opens one again.
pub fn end_all(profile: &Dir) -> Result<()> {
    let dir = profile.private_child("shares")?;
    let _lock = locked(&dir)?;
    // One that cannot be read ends too.
    let before = load::<Shares>(&dir, LIST).unwrap_or_default();
    let ends = before.ends.wrapping_add(1);
    let folders = vec![];
    save(&dir, LIST, &Shares { folders, ends })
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
        Err(Outcome::Folder) => ("folder", vec![]),
        Err(_) => ("gone", vec![]),
    };
    let target = format!("{ANSWER}?job={id}&outcome={outcome}");
    if let Err(e) = client.post_bytes(&target, &body).await {
        eprintln!("Folders: {e}");
    }
}

type Done<T> = std::result::Result<T, Outcome>;
/// Only after `refusal` had nothing against it.
fn work(job: &Job) -> Done<Vec<u8>> {
    let here = |path: &Path| {
        let full = std::fs::canonicalize(path).map_err(|_| Outcome::Gone)?;
        (shown(&full).ok().as_ref() == Some(&job.root))
            .then_some(full)
            .ok_or(Outcome::Gone)
    };
    // The folder itself, or one above it, may have been replaced by a link since.
    let full = here(Path::new(&job.root))?;
    let root = Dir::open(&full).map_err(|_| Outcome::Gone)?;
    here(&full)?;
    let listing = match &job.want {
        Want::Read { path } => return read(&root, path),
        Want::About { paths } => Listing {
            entries: paths.iter().filter_map(|p| about(&root, p)).collect(),
            more: false,
        },
        Want::List { path, most } => list_in(&root, path, *most)?,
        Want::Find { paths, words, most } => find(&root, paths, words, *most)?,
    };
    serde_json::to_vec(&listing).map_err(|_| Outcome::Gone)
}
/// What an entry is, if it can be shared: a file or a folder, not hidden, and no link.
fn sound(dir: &Dir, name: &OsStr) -> Option<Metadata> {
    let meta = dir.entry(name).ok()?;
    #[cfg(windows)]
    {
        // Hidden, or of the system.
        const NOT_SHOWN: u32 = 0x2 | 0x4;
        if std::os::windows::fs::MetadataExt::file_attributes(&meta) & NOT_SHOWN != 0 {
            return None;
        }
    }
    let known = !meta.is_symlink() && (meta.is_file() || meta.is_dir());
    (known && !private(name)).then_some(meta)
}
/// The same for a name from the server. It has to be the name that the folder itself lists: Windows
/// opens `.env` as `ENV~1` too, and other systems do not tell some letters apart.
fn named(dir: &Dir, name: &str) -> Done<Metadata> {
    let listed = dir.names().map_err(|_| Outcome::Gone)?;
    if !listed.iter().any(|one| one == name) || name.contains([':', '\\', '/', '\0']) {
        return Err(Outcome::Gone);
    }
    sound(dir, OsStr::new(name)).ok_or(Outcome::Gone)
}
/// The folder that a path of the server is in, and its last part. Every step goes through the handle
/// of the one before, so nothing that changes meanwhile leads out.
fn way<'a>(root: &Dir, path: &'a str) -> Done<(Dir, &'a str)> {
    let (above, name) = path.rsplit_once('/').unwrap_or(("", path));
    Ok((folder_at(root, above)?, name))
}
fn folder_at(root: &Dir, path: &str) -> Done<Dir> {
    let mut at = root.clone();
    for part in path.split('/').filter(|_| !path.is_empty()) {
        named(&at, part)?;
        at = at.child(part).map_err(|_| Outcome::Gone)?;
    }
    Ok(at)
}
fn about(root: &Dir, path: &str) -> Option<Entry> {
    let (dir, name) = way(root, path).ok()?;
    let meta = named(&dir, name).ok()?;
    Some(entry(path.to_owned(), &meta))
}
fn entry(path: String, meta: &Metadata) -> Entry {
    Entry {
        path,
        folder: meta.is_dir(),
        changed: meta.modified().ok().map(Time::from),
    }
}
fn read(root: &Dir, path: &str) -> Done<Vec<u8>> {
    let (dir, name) = way(root, path)?;
    if named(&dir, name)?.is_dir() {
        return Err(Outcome::Folder);
    }
    let file = dir.file(name).map_err(|_| Outcome::Gone)?;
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
/// What lies in a folder, folders first. `at` is its path below the shared one.
fn entries(dir: &Dir, at: &str) -> Vec<(OsString, Entry)> {
    let entry = |name: OsString| {
        let meta = sound(dir, &name)?;
        let path = match at {
            "" => name.to_str()?.to_owned(),
            at => format!("{at}/{}", name.to_str()?),
        };
        Some((name, entry(path, &meta)))
    };
    let names = dir.names().unwrap_or_default();
    let mut all: Vec<_> = names.into_iter().filter_map(entry).collect();
    all.sort_by_key(|(_, one)| (!one.folder, one.path.to_lowercase()));
    all
}
fn list_in(root: &Dir, path: &str, most: usize) -> Done<Listing> {
    let mut all = entries(&folder_at(root, path)?, path);
    let more = all.len() > most;
    all.truncate(most);
    Ok(Listing {
        entries: all.into_iter().map(|(_, entry)| entry).collect(),
        more,
    })
}
/// Files with the words in their path or their text. The more of them, the earlier.
fn find(root: &Dir, paths: &[String], words: &[String], most: usize) -> Done<Listing> {
    let words: Vec<String> = words.iter().map(|word| word.to_lowercase()).collect();
    let until = Instant::now() + SEARCH;
    // Paths and no handles, or a wide folder would use up what this process may hold open.
    let mut open: Vec<String> = match paths {
        [] => vec![String::new()],
        some => some.to_vec(),
    };
    let mut found: Vec<(usize, Entry)> = vec![];
    let (mut seen, mut more) = (0, false);
    while let Some(at) = open.pop() {
        let Ok(dir) = folder_at(root, &at) else {
            continue;
        };
        for (name, entry) in entries(&dir, &at) {
            seen += 1;
            if seen > FILES || Instant::now() > until {
                more = true;
                open.clear();
                break;
            }
            if entry.folder {
                open.push(entry.path);
                continue;
            }
            let path = entry.path.to_lowercase();
            let mut text = None;
            let has = |word: &&String| {
                path.contains(*word)
                    || text
                        .get_or_insert_with(|| small_text(&dir, &name))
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
fn small_text(dir: &Dir, name: &OsStr) -> String {
    let small = |file: &std::fs::File| file.metadata().is_ok_and(|meta| meta.len() <= WORDS);
    let mut bytes = vec![];
    if let Some(file) = dir.file(name).ok().filter(small) {
        // It may grow meanwhile.
        let _ = file.take(WORDS).read_to_end(&mut bytes);
    }
    let text = String::from_utf8(bytes).unwrap_or_default();
    text.to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::road::{
        gate::keep,
        trust::{FILE, new_secret},
    };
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
            ("Contracts/id_rsa", "x"),
            ("Contracts/2026/Server.PEM", "x"),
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
        match refusal(&job, &shares(list, 60), true) {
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
            ends: 0,
        }
    }
    fn names(body: Done<Vec<u8>>) -> Vec<String> {
        let listing: Listing = serde_json::from_slice(&body.unwrap()).unwrap();
        listing.entries.into_iter().map(|one| one.path).collect()
    }

    /// The yes for one folder is its own. A word to stop ends all of them, and only a new yes opens one.
    #[test]
    fn a_word_to_stop_ends_every_folder_until_a_new_yes() {
        let (top, shared) = folder("stop");
        let root = shown(&shared).unwrap();
        let dir = Dir::open(&top).unwrap();
        let place = dir.private_child("shares").unwrap();
        let until = shares(std::slice::from_ref(&root), 60).folders[0].until;
        let list = || load::<Shares>(&place, LIST).unwrap();
        // `zack share`, after the browser said yes.
        let share = |ends| change(&place, |shares| shares.open(&root, until, ends)).unwrap();
        let served = |elsewhere: bool| {
            let path = "Harbor.md".into();
            let job = Job {
                id: Id::nil(),
                root: root.clone(),
                elsewhere,
                want: Want::Read { path },
            };
            match refusal(&job, &list(), no_stop(Dir::open(&top))) {
                Some(why) => Err(why),
                None => work(&job),
            }
        };
        let rent = || Ok(b"The rent is 900.".to_vec());
        // This computer has no others, and nobody ever let agents work on it.
        assert!(share(0));
        assert_eq!((served(true), served(false)), (rent(), rent()));
        let mut own = Own::new(&new_secret(), Id::nil(), String::new());
        own.save(&dir).unwrap();
        assert_eq!(served(true), rent());

        // The word is on the disk, and the list is not empty yet.
        own.shares_end = true;
        own.save(&dir).unwrap();
        assert_eq!(served(true), Err(Outcome::NoAgents));
        // It cannot be emptied, so it stays like that.
        std::fs::rename(top.join("shares"), top.join("away")).unwrap();
        std::fs::write(top.join("shares"), "in the way").unwrap();
        own = keep(own, &dir);
        assert!(own.shares_end && Own::load(&dir).unwrap().unwrap().shares_end);
        std::fs::remove_file(top.join("shares")).unwrap();
        std::fs::rename(top.join("away"), top.join("shares")).unwrap();
        assert_eq!(served(true), Err(Outcome::NoAgents));
        own = keep(own, &dir);
        assert!(!own.shares_end && !Own::load(&dir).unwrap().unwrap().shares_end);
        assert!(list().folders.is_empty());
        assert_eq!(served(true), Err(Outcome::Unshared));

        // Agents may work here again. That opens no folder, and neither does a `zack share` from before.
        own.agents_allowed = true;
        own.save(&dir).unwrap();
        assert!(!share(0));
        assert_eq!(served(true), Err(Outcome::Unshared));
        assert!(share(list().ends));
        assert_eq!(served(true), rent());
        // What this computer says cannot be read.
        own::write(&dir, FILE, b"{").unwrap();
        assert_eq!(
            (served(true), served(false)),
            (Err(Outcome::NoAgents), rent())
        );
        std::fs::remove_dir_all(top).unwrap();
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
            "",
            "id_rsa",
            "2026/Server.PEM",
            "nothing.txt",
            "2026//Offer.txt",
            "./Harbor.md",
            "Harbor.md:x",
        ] {
            assert_eq!(read(&shared, path), Err(Outcome::Gone), "{path:?}");
        }
        assert_eq!(read(&shared, "2026"), Err(Outcome::Folder));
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
    /// Somebody who can write in the folder puts a link in the place of a folder, again and again.
    #[cfg(unix)]
    #[test]
    fn a_link_that_comes_meanwhile_leads_nowhere() {
        use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
        let (top, shared) = folder("swap");
        std::fs::create_dir(top.join("away")).unwrap();
        for (path, text) in [
            ("away/a.txt", "outside harbor"),
            ("Contracts/sub/a.txt", "inside harbor"),
        ] {
            std::fs::create_dir_all(top.join(path).parent().unwrap()).unwrap();
            std::fs::write(top.join(path), text).unwrap();
        }
        let (sub, aside) = (shared.join("sub"), top.join("aside"));
        std::os::unix::fs::symlink(top.join("away"), top.join("link")).unwrap();
        let list = [shown(&shared).unwrap()];
        let over = AtomicBool::new(false);
        let (mut good, mut found) = (0, 0);
        std::thread::scope(|threads| {
            threads.spawn(|| {
                while !over.load(Relaxed) {
                    std::fs::rename(&sub, &aside).unwrap();
                    std::fs::rename(top.join("link"), &sub).unwrap();
                    std::thread::yield_now();
                    std::fs::rename(&sub, top.join("link")).unwrap();
                    std::fs::rename(&aside, &sub).unwrap();
                    std::thread::sleep(Duration::from_micros(50));
                }
            });
            let until = Instant::now() + Duration::from_secs(3);
            while Instant::now() < until {
                let path = "sub/a.txt".to_owned();
                match ask(&shared, Want::Read { path }, &list) {
                    Ok(bytes) => {
                        assert_eq!(bytes, b"inside harbor");
                        good += 1;
                    }
                    Err(why) => assert_eq!(why, Outcome::Gone),
                }
                let want = Want::Find {
                    paths: vec![],
                    words: vec!["outside".into()],
                    most: 9,
                };
                assert!(names(ask(&shared, want, &list)).is_empty());
                found += 1;
            }
            over.store(true, Relaxed);
        });
        assert!(good > 0 && found > 0, "{good} {found}");
    }
    #[cfg(windows)]
    #[test]
    fn hidden_files_and_short_names_stay_here() {
        let (_, shared) = folder("short");
        std::fs::write(shared.join("plain.txt"), "x").unwrap();
        let list = [shown(&shared).unwrap()];
        let read = |path: &str| ask(&shared, Want::Read { path: path.into() }, &list);
        assert!(read("plain.txt").is_ok());
        for path in ["ENV~1", "GIT~1/config", "PLAIN.TXT"] {
            assert_eq!(read(path), Err(Outcome::Gone), "{path}");
        }
        let hide = Command::new("attrib")
            .arg("+h")
            .arg(shared.join("plain.txt"))
            .status();
        assert!(hide.unwrap().success());
        assert_eq!(read("plain.txt"), Err(Outcome::Gone));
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
        let about = Want::About {
            paths: ["2026", "Harbor.md", "nothing", ".env", "../secret.txt"]
                .map(String::from)
                .into(),
        };
        let about: Listing = serde_json::from_slice(&ask(&shared, about, &list).unwrap()).unwrap();
        let about: Vec<_> = about
            .entries
            .iter()
            .map(|one| (one.path.as_str(), one.folder))
            .collect();
        assert_eq!(about, [("2026", true), ("Harbor.md", false)]);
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
