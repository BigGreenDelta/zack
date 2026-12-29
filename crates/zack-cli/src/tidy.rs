//! One Zack on this computer. Finds the copies that earlier versions left and moves them to the
//! trash. Texts, sign-ins and data stay.
//!
//! Nothing is guessed. A copy is an app with Zack's identifier or the program of version 1, a file
//! that has the bytes of a release or begins as the command of version 1 did, a folder as such a
//! release was packed, or a link to one of these.
//! Everything else is somebody's, whatever its name is, and nobody hears about it.
//!
//! It looks at the places where people put apps, and asks the system for more. It never walks
//! through a disk, and where macOS would ask the person for access first, it does not look.
use crate::{
    commands, connect,
    door::{Ours, is_there, take, trash, writable},
    error::{Context, Error, Result},
    profile::Store,
    receipt::{Receipt, State, digest},
    setup,
};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::BTreeSet,
    env, fs,
    io::{self, Read},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};
use zack_proto::{
    fork,
    place::{APP_ID, LINUX_APP},
};

const COMMAND: &str = "zack";
/// The program in the app, today and in version 1.
const APPS: [&str; 2] = ["zack-app", "zack-desktop"];
/// The digest of every program of 0.1.0, which came without an app around it.
const RELEASED: &[&str] = &[
    // `zack`: Mac with Apple's chip, Mac with Intel's, Linux
    "573557ae65127b451fd1e0e74332c6b2e21da3cef867311542cde328d7f2352f",
    "a56c6e571bf20dffccbcc18fc715446bc425a216a10c0a2ee07c0178e30f3c7a",
    "5a3d4d3f51421383d98fac5021b477f1f4050c5ff361e2ffe11525cbecaf8fc7",
    // `zack-app`, in the same order
    "7ab07f7b3848fd560b51e371a2efb2ba903b8516f645fb802966724a7ca40e53",
    "f78da08ef576b455fc391140c48ed0e083cb92a45ae501015fd1e59b15abd7f8",
    "881a936ee8db2bb2f95fb805295eb016084f5f4376193bdd78e9113d723e371e",
    // `tests::OLD`
    #[cfg(test)]
    "87147912c1d1d0c26ba0c06b914f4c224319f46699fd2b7f11ec79c1dfda0274",
];
/// How the command of version 1 began, a file for Node. It replaced itself with every update, so
/// nobody knows all its bytes. The last one is from its first days.
const COMMAND_1: [&str; 2] = [
    "#!/usr/bin/env node\n/*! Zack is MIT-licensed. ",
    "#!/usr/bin/env node\n/*! Third-party notices for Zack's bundled agent skills\n",
];
const ENTRY: &str = "io.github.duozokker.zack.desktop";
/// The menu entry of version 1 for Linux, which never changed.
const ENTRY_1: &str = "b3eed17646988dff8cf19e4d8c4cd54dfca819589d9d4da973df300dd52e4f46";
/// Everything in the folder of version 1 for Linux. Its program replaced itself with every update.
const UNPACKED_1: [&str; 7] = [
    "LICENSE",
    "OFL-GeistMono.txt",
    "OFL-InstrumentSans.txt",
    "THIRD_PARTY_NOTICES.txt",
    ENTRY,
    "io.github.duozokker.zack.png",
    "zack-desktop",
];
/// Folders that macOS guards, with the right that opens each. The last one opens all of them.
const GUARDED: [(&str, &str); 3] = [
    ("Downloads", "kTCCServiceSystemPolicyDownloadsFolder"),
    ("Desktop", "kTCCServiceSystemPolicyDesktopFolder"),
    ("Documents", "kTCCServiceSystemPolicyDocumentsFolder"),
];
const EVERYTHING: &str = "kTCCServiceSystemPolicyAllFiles";

/// The value of a key in the property list of an app, if there is exactly one.
fn key(app: &Path, key: &str) -> Option<String> {
    let text = fs::read_to_string(app.join("Contents/Info.plist")).ok()?;
    let mut plain = String::new();
    let mut rest = &*text;
    while let Some((head, comment)) = rest.split_once("<!--") {
        plain += head;
        rest = comment.split_once("-->")?.1;
    }
    plain += rest;
    let key = format!("<key>{key}</key>");
    let (_, value) = plain.split_once(&key)?;
    if value.contains(&key) || plain.contains("<![CDATA[") {
        return None;
    }
    let value = value.trim_start().strip_prefix("<string>")?;
    Some(value.split_once("</string>")?.0.to_owned())
}
/// Anybody can call an app Zack. Version 1 also had another identifier, but nobody else ever had a
/// program of that name.
pub fn is_app(app: &Path) -> bool {
    let program = key(app, "CFBundleExecutable").unwrap_or_default();
    let ours = || key(app, "CFBundleIdentifier").as_deref() == Some(APP_ID);
    is_dir(app) && (program == APPS[1] || program == APPS[0] && ours())
}
fn has(file: &Path, digests: &[&str]) -> bool {
    let plain = fs::symlink_metadata(file).is_ok_and(|m| m.is_file());
    plain && fs::read(file).is_ok_and(|bytes| digests.contains(&&*digest(&bytes)))
}
fn is_command_1(file: &Path) -> bool {
    let plain = fs::symlink_metadata(file).is_ok_and(|m| m.is_file());
    let mut head = vec![];
    let mut read = || fs::File::open(file)?.take(100).read_to_end(&mut head);
    plain && read().is_ok() && COMMAND_1.iter().any(|c| head.starts_with(c.as_bytes()))
}
/// A folder with everything that a release had in it and nothing else.
fn is_unpacked(dir: &Path) -> bool {
    let all = fs::read_dir(dir).and_then(Iterator::collect::<io::Result<Vec<_>>>);
    let all = all.unwrap_or_default();
    if !all.iter().all(|e| e.file_type().is_ok_and(|t| t.is_file())) {
        return false;
    }
    let mut names: Vec<_> = all.iter().map(|e| name(&e.path())).collect();
    names.sort();
    names == UNPACKED_1 && has(&dir.join(ENTRY), &[ENTRY_1])
        || names == [COMMAND, APPS[0]] && all.iter().all(|e| has(&e.path(), RELEASED))
}
/// Whether this is one of ours.
pub fn is_zack(path: &Path) -> bool {
    let itself = |path: &Path| match is_dir(path) {
        true => is_app(path) || is_unpacked(path),
        false => {
            has(path, RELEASED)
                || is_command_1(path)
                || name(path) == ENTRY && has(path, &[ENTRY_1])
        }
    };
    match path.is_symlink() {
        true => fs::canonicalize(path).is_ok_and(|to| to.ancestors().any(itself)),
        false => itself(path),
    }
}

fn name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}
/// Without links on the way, also when nothing has this name yet.
fn real(path: &Path) -> PathBuf {
    let above = || Some(real(path.parent()?).join(path.file_name()?));
    let there = fs::canonicalize(path).ok();
    there.or_else(above).unwrap_or(path.into())
}
/// Where the thing itself is, also when it is a link.
fn place(path: &Path) -> PathBuf {
    let dir = path.parent().map(real).unwrap_or_default();
    dir.join(path.file_name().unwrap_or_default())
}
fn is_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}
/// Whether a command starts at all.
pub fn works(command: &Path) -> Result<()> {
    let out = fork::patiently(|| Command::new(command).arg("--version").output());
    match out.at(command.display())?.status.success() {
        true => Ok(()),
        false => Err(Error::invalid("the new zack command does not start")),
    }
}

/// One run, and what the person hears about it.
pub struct Tidy<'a> {
    home: PathBuf,
    mac: bool,
    receipt: &'a Receipt<'a>,
    moved: RefCell<Vec<PathBuf>>,
    /// What stays for now and why. The next start tries it again.
    stays: RefCell<Vec<String>>,
}
impl<'a> Tidy<'a> {
    pub fn new(home: &Path, mac: bool, receipt: &'a Receipt<'a>) -> Self {
        Self {
            home: real(home),
            mac,
            receipt,
            moved: RefCell::default(),
            stays: RefCell::default(),
        }
    }
    /// The home of somebody else. After `sudo` the PATH can lead there, and so can a link.
    fn is_elsewhere(&self, dir: &Path) -> bool {
        let dir = real(dir);
        let homes = self.home.parent().filter(|dir| dir.parent().is_some());
        let all = [Path::new("/home"), Path::new("/Users")];
        let mut homes = homes.into_iter().chain(all);
        !dir.starts_with(&self.home) && homes.any(|homes| dir.starts_with(homes))
    }
    /// In a folder with source code, or built from it.
    fn is_source(&self, path: &Path) -> bool {
        let marks = [".git", "Cargo.toml", "CACHEDIR.TAG"];
        let dirs = path.ancestors().skip(1);
        let mut dirs = dirs.take_while(|dir| *dir != self.home && dir.starts_with(&self.home));
        path.components().any(|c| c.as_os_str() == "target")
            || dirs.any(|dir| marks.iter().any(|mark| is_there(&dir.join(mark))))
    }
    /// Whether an app there is open. When nobody can tell, it is.
    pub fn is_open(&self, at: &Path) -> bool {
        let at = place(at);
        running(self.mac).is_none_or(|all| {
            let mut all = all.iter();
            all.any(|program| {
                // macOS starts an app from Downloads in a copy that nobody sees.
                let copied = program
                    .components()
                    .any(|c| c.as_os_str() == "AppTranslocation");
                let hidden = !at.starts_with("/Applications") && (copied || !program.is_absolute());
                let app = APPS.iter().any(|app| name(program).starts_with(app));
                app && (hidden || program.starts_with(&at))
            })
        })
    }
    /// Whether something of ours has to leave the place before something new can go there. The error
    /// says why nothing can.
    pub fn in_the_way(&self, at: &Path) -> Result<bool> {
        let why = match self.receipt.state(at) {
            _ if self.is_elsewhere(at.parent().unwrap_or(at)) => "is in the home of somebody else",
            State::Gone => return Ok(false),
            // The list replaces a file or a link in one step.
            State::Ours if !is_dir(at) => return Ok(false),
            State::Theirs if !is_zack(at) && at.extension().is_some() => "is another app",
            State::Theirs if !is_zack(at) => "is not from this installer",
            _ if self.is_open(at) => return Err(open()),
            _ => return Ok(true),
        };
        let (at, mv) = (at.display(), if cfg!(windows) { "mv" } else { "mv -i" });
        Err(Error::invalid(format!(
            "{at} {why}, so nothing was installed. Move it away, then run this again:\n  {mv} '{at}' '{at}-old'"
        )))
    }
    /// Puts something new in a place. The old one goes to the trash in one step right before that, and
    /// comes back when the new one does not get there.
    pub fn replace(&self, at: &Path, put: impl FnOnce() -> Result<()>) -> Result<()> {
        if !self.in_the_way(at)? {
            return put();
        }
        let to = self.trash(at).map_err(|why| {
            let at = at.display();
            Error::invalid(format!(
                "{at} cannot be replaced, so it stays as it is: {why}"
            ))
        })?;
        put().map_err(|why| {
            Error::invalid(match trash::back(&to, at) {
                Ok(()) => {
                    self.moved.borrow_mut().retain(|moved| moved != at);
                    format!("{why}. The older Zack is back in {}", at.display())
                }
                Err(_) => format!("{why}. The older Zack is in the Trash"),
            })
        })
    }
    /// The one way to the trash. It looks right before that whether the thing is ours and may go.
    fn trash(&self, at: &Path) -> Result<PathBuf, String> {
        let inode = trash::inode(at).map_err(|e| e.to_string())?;
        if self.receipt.state(at) != State::Ours && !is_zack(at) {
            return Err("somebody changed it just now".into());
        }
        let data = data(&self.home);
        let dirs = [at.parent().unwrap_or(at), &data.join("Trash")];
        if dirs.into_iter().any(|dir| self.is_elsewhere(dir)) {
            return Err("it is in the home of somebody else".into());
        }
        // Nobody misses a link or a menu entry.
        let copy = !at.is_symlink() && name(at) != ENTRY;
        let to = if self.mac {
            // Without a limit, or it would go after somebody said that it stays.
            let args = [at.to_str().unwrap_or_default(), &inode.to_string()];
            let done = ask("trash", &args).recv().map_err(|e| e.to_string())?;
            match done {
                Ok(done) => {
                    let done: Value = serde_json::from_str(&done).unwrap_or_default();
                    let why = done["why"].as_str().unwrap_or("macOS refused");
                    done["to"].as_str().ok_or(why)?.into()
                }
                // What it does not say anymore can have happened.
                Err(_) if trash::inode(at).ok() != Some(inode) => {
                    self.home.join(".Trash").join(name(at))
                }
                Err(why) => return Err(format!("macOS did not answer. {why}")),
            }
        } else {
            let now = hear(begin(Command::new("date").arg("+%Y-%m-%dT%H:%M:%S")), 2);
            let now = now.unwrap_or_default();
            trash::give(&data, at, inode, now.trim()).map_err(|e| e.to_string())?
        };
        if copy {
            self.moved.borrow_mut().push(at.into());
        }
        Ok(to)
    }
    /// Moves an old one away. `false`: it stays for now, and the person hears why.
    fn away(&self, at: &Path) -> bool {
        let done = match self.is_open(at) {
            true => Err("it is open".into()),
            false => self.trash(at),
        };
        if let Err(why) = &done {
            let at = at.display();
            let line = format!("An older Zack stays in {at} until Zack starts again: {why}");
            self.stays.borrow_mut().push(line);
            let mac = self.home.join("Library/Application Support");
            let data = if self.mac { mac } else { data(&self.home) };
            forget(&data.join("zack-app"));
        }
        done.is_ok()
    }
    /// The commands `zack` of this person but the one that counts.
    fn commands(&self, but: &Path) -> BTreeSet<PathBuf> {
        let path = env::var_os("PATH").unwrap_or_default();
        let dirs = env::split_paths(&path).filter(|dir| dir.is_absolute());
        let dirs = dirs.chain(["/usr/local/bin".into()]);
        // A test has a home of its own. The commands of this computer are none of its business.
        let dirs = dirs.filter(|_| !cfg!(test));
        let usual = [".local/bin", "bin", ".cargo/bin"].map(|dir| self.home.join(dir));
        let dirs = dirs.chain(usual);
        let dirs = dirs.filter(|dir| !self.is_elsewhere(dir));
        let all = dirs.map(|dir| place(&dir.join(COMMAND)));
        all.filter(|at| *at != place(but) && !self.is_source(at) && is_zack(at))
            .collect()
    }
    /// `at` is a link to the command from now on, and starts it.
    pub fn link(&self, at: &Path, command: &Path) -> Result<()> {
        if fs::read_link(at).ok().as_deref() != Some(command) {
            works(command)?;
            self.replace(at, || {
                self.receipt.folder(at.parent().unwrap_or(at))?;
                self.receipt.link(at, command)
            })?;
        }
        works(at)
    }
    /// A new terminal finds the command of an app that came without the installer. `None`: somebody
    /// has a command of their own there.
    fn reach(&self, command: &Path) -> Result<Option<PathBuf>> {
        let usual = || self.home.join(".local/bin").join(COMMAND);
        let at = self.receipt.link_to(command).unwrap_or_else(usual);
        if self.receipt.state(&at) == State::Theirs && !is_zack(&at) {
            return Ok(None);
        }
        // The app for Linux takes itself away and does not know the command, so there it only follows
        // an older one.
        let wanted = self.mac || is_there(&at) || !self.commands(&at).is_empty();
        if wanted && fs::read_link(&at).ok().as_deref() != Some(command) {
            self.in_the_way(&at)?;
            let profile = if self.mac { ".zprofile" } else { ".profile" };
            let dir = at.parent().unwrap_or(&at);
            if !setup::is_on_path(dir) {
                setup::add_line(self.receipt, &self.home.join(profile), dir)?;
            }
            self.link(&at, command)?;
        }
        Ok(Some(at))
    }
    /// Everything else, once the new one is in its place. `command`: what a terminal starts now, if it
    /// is the new one. Says where nobody looked.
    pub fn rest(&self, stays: &Path, command: Option<&Path>) -> Vec<&'static str> {
        let all = self.commands(command.unwrap_or(stays));
        // One that starts the new one anyway is no reason to complain at every start.
        let new = command.map(real);
        let fixed = |at: &Path| Some(real(at)) == new && !at.parent().is_some_and(writable);
        let all = all.into_iter().filter(|at| !fixed(at));
        // Links first. Without what they lead to, nobody can tell whose they are.
        let (links, files): (Vec<_>, Vec<_>) = all.partition(|c| c.is_symlink());
        let kept = links.iter().chain(&files);
        let kept = kept.filter(|at| command.is_none() || !self.away(at));
        let kept: Vec<_> = kept.map(|at| real(at)).collect();
        // Whoever installs only the command keeps the app.
        if command == Some(stays) {
            return vec![];
        }
        let (copies, closed) = self.copies(&real(stays));
        let needed = |copy: &PathBuf| kept.iter().any(|to| to.starts_with(copy));
        for copy in copies.iter().filter(|copy| !needed(copy)) {
            self.away(copy);
        }
        closed
    }
    /// The copies, and the places where macOS would ask the person first.
    fn copies(&self, stays: &Path) -> (BTreeSet<PathBuf>, Vec<&'static str>) {
        let home = |dir: &str| self.home.join(dir);
        let (mut dirs, mut closed) = (vec![home("Applications")], vec![]);
        let mut all: Vec<PathBuf> = vec![];
        if self.mac {
            dirs.extend(["/Applications".into(), stays.with_file_name("")]);
            let query =
                format!("kMDItemCFBundleIdentifier == '{APP_ID}' || kMDItemFSName == 'Zack.app'");
            // At the same time, because each of them takes a moment.
            let known = ask("known", &[APP_ID]);
            let found = begin(Command::new("mdfind").arg(query));
            let rights = [GUARDED[0].1, GUARDED[1].1, GUARDED[2].1, EVERYTHING];
            let allowed = hear(ask("allowed", &rights), 2).unwrap_or_default();
            let allowed: Vec<bool> = serde_json::from_str(&allowed).unwrap_or_default();
            let yes = |n: usize| allowed.get(n) == Some(&true);
            for (n, (dir, _)) in GUARDED.into_iter().enumerate() {
                match yes(n) || yes(GUARDED.len()) {
                    true => dirs.push(home(dir)),
                    false => closed.push(dir),
                }
            }
            let known = hear(known, 2).unwrap_or_default();
            let known: Vec<PathBuf> = serde_json::from_str(&known).unwrap_or_default();
            let found = hear(found, 2).unwrap_or_default();
            let known = known.into_iter().chain(found.lines().map(PathBuf::from));
            all.extend(known.filter(|p| !closed.iter().any(|dir| p.starts_with(home(dir)))));
        } else {
            dirs.extend(["Downloads", "Desktop", "opt", ""].map(home));
            for key in ["DOWNLOAD", "DESKTOP"] {
                let mut named = Command::new("xdg-user-dir");
                let named = hear(begin(named.arg(key).env("HOME", &self.home)), 2);
                dirs.extend(named.map(|dir| dir.trim_end().into()));
            }
        }
        let near = |p: &PathBuf| {
            let name = name(p).to_lowercase();
            name == COMMAND || name == APPS[0] || is_dir(p) && name.starts_with(COMMAND)
        };
        let there = dirs.iter().flat_map(fs::read_dir).flatten().flatten();
        all.extend(there.map(|entry| entry.path()).filter(near));
        let all = all.iter().map(|p| place(p));
        let all = all.filter(|p| self.may_go(p, stays) && is_zack(p));
        (all.collect(), closed)
    }
    /// Only what is the person's, or in the folder of apps. No other disk, no hidden folder, where
    /// caches and backups are, no build, and not the Zack that stays.
    fn may_go(&self, at: &Path, stays: &Path) -> bool {
        let beside = stays.parent().filter(|_| self.mac);
        let dirs = [Some(Path::new("/Applications")), beside, Some(&self.home)];
        let mut below = dirs.into_iter().flatten();
        let below = below.find_map(|dir| at.strip_prefix(dir).ok());
        let hidden = |c: Component| c.as_os_str().to_string_lossy().starts_with('.');
        below.is_some_and(|p| !p.starts_with("Library") && !p.components().any(hidden))
            && !stays.starts_with(at)
            && !at.starts_with(stays)
            && !self.is_source(at)
    }
    /// What the person hears. Nothing, when there was nothing.
    pub fn said(&self) -> Vec<String> {
        let moved: Vec<_> = self
            .moved
            .borrow()
            .iter()
            .map(|p| p.display().to_string())
            .collect();
        let head = format!("Moved to the Trash: {}", moved.join(", "));
        let head = (!moved.is_empty()).then_some(head);
        head.into_iter()
            .chain(self.stays.borrow().clone())
            .collect()
    }
}
/// The next start of the app looks again. It keeps the version that tidied up last in `data`.
pub fn forget(data: &Path) {
    let _ = take(&data.join("tidied"), Ours::File(&|_| true));
}
/// The menu entry of version 1 for Linux. The new app writes its own there.
pub fn old_entry(home: &Path) -> Option<PathBuf> {
    let entry = data(home).join("applications").join(ENTRY);
    is_zack(&entry).then_some(entry)
}
fn data(home: &Path) -> PathBuf {
    let set = env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let set = set.filter(|dir| dir.is_absolute());
    set.unwrap_or_else(|| home.join(".local/share"))
}
pub fn open() -> Error {
    Error::invalid("Zack is open. Quit it, then run this again")
}

/// The Zack that a command belongs to, if it is where an installed one is. Not on a disk image, in
/// Downloads or in a build. `all`: the folder of apps for everybody.
fn proper(home: &Path, exe: &Path, all: &Path) -> Option<PathBuf> {
    let home = real(home);
    if exe.ends_with(Path::new("Zack.app").join(setup::INNER)) {
        // With two of them, the one for everybody stays. It tidies up when it is opened.
        let other = all.join("Zack.app");
        let first = is_app(&other) && is_there(&other.join(setup::INNER));
        let (app, own) = (exe.ancestors().nth(4)?, home.join("Applications"));
        let proper = app.parent() == Some(all) || app.parent() == Some(&own) && !first;
        return proper.then(|| app.into());
    }
    let app = home.join(LINUX_APP);
    exe.starts_with(&app).then_some(app)
}
/// What the person hears, whether something is left for the next start, and where nobody looked. From
/// any other place this is no look, so the next start needs one.
async fn look(home: &Path, store: &Store) -> Result<(Vec<String>, bool, Vec<&'static str>)> {
    let exe = env::current_exe().and_then(fs::canonicalize).at("zack")?;
    let Some(stays) = proper(home, &exe, Path::new("/Applications")) else {
        return Ok((vec![], true, vec![]));
    };
    let _lock = store.lock_clients().await?;
    let receipt = Receipt::of(store)?;
    let tidy = Tidy::new(home, stays.extension().is_some(), &receipt);
    let command = tidy.reach(&exe).unwrap_or_else(|why| {
        let line = format!("The zack command is not the new one yet: {why}");
        tidy.stays.borrow_mut().push(line);
        None
    });
    // The app could not write its own over it, and does that next.
    if let Some(entry) = old_entry(home) {
        tidy.away(&entry);
    }
    let closed = tidy.rest(&stays, command.as_deref());
    let (said, again) = (tidy.said(), !tidy.stays.borrow().is_empty());
    let none = receipt.list().links.is_empty() && receipt.list().unfinished.is_empty();
    if none && !store.made().is_empty() {
        // Zack's folder came with this look and is not needed.
        connect::sweep(store.home())?;
        receipt.close()?;
    }
    Ok((said, again, closed))
}
/// `zack setup tidy`, for the app after its first start and after an update. `json`: for a program.
pub async fn run(home: &Path, store: &Store, json: bool) -> Result<()> {
    let (said, again, _) = look(home, store).await?;
    if json {
        let text = said.join(" ");
        return commands::print_line(&json!({"text": text, "again": again}).to_string());
    }
    said.iter().try_for_each(|line| commands::print_line(line))
}
/// The same for `zack doctor`, which also names what nobody looked at.
pub async fn doctor(home: &Path, store: &Store) -> Result<()> {
    let (mut said, _, closed) = look(home, store).await?;
    if !closed.is_empty() {
        let closed = closed.join(" and ");
        said.push(format!(
            "Zack did not look for older copies in {closed}, because macOS would ask you first"
        ));
    }
    said.iter().try_for_each(|line| commands::print_line(line))
}

/// The program of every process. `None`: nobody can tell.
fn running(mac: bool) -> Option<Vec<PathBuf>> {
    if mac {
        let all = hear(begin(Command::new("ps").args(["-axww", "-o", "comm="])), 2)?;
        let all: Vec<_> = all.lines().map(|line| line.trim().into()).collect();
        return Some(all).filter(|all| !all.is_empty());
    }
    let all = fs::read_dir("/proc").ok()?.flatten();
    Some(
        all.filter_map(|p| fs::read_link(p.path().join("exe")).ok())
            .collect(),
    )
}
fn ask(verb: &str, args: &[&str]) -> Said {
    let mut script = Command::new("osascript");
    script.args(["-l", "JavaScript", "-e", include_str!("tidy/mac.js"), verb]);
    begin(script.args(args))
}
/// What a program says, or why it failed.
type Said = mpsc::Receiver<Result<String, String>>;
/// Starts a program of the system. `hear` gets what it says, unless it takes too long.
fn begin(command: &mut Command) -> Said {
    let command = command.stdin(Stdio::null()).stderr(Stdio::piped());
    let child = command.stdout(Stdio::piped()).spawn();
    let (say, said) = mpsc::channel();
    thread::spawn(move || {
        let text = |bytes| String::from_utf8_lossy(bytes).into_owned();
        let out = child.and_then(|child| child.wait_with_output());
        let _ = say.send(match out {
            Ok(out) if out.status.success() => Ok(text(&out.stdout)),
            Ok(out) => Err(format!("{} ({})", text(&out.stderr).trim(), out.status)),
            Err(e) => Err(e.to_string()),
        });
    });
    said
}
fn hear(said: Said, seconds: u64) -> Option<String> {
    let said = said.recv_timeout(Duration::from_secs(seconds));
    said.ok()?.ok()
}

#[cfg(all(test, unix))]
mod tests;
