//! One Zack on this computer. Finds the copies that earlier versions left, asks the open ones to
//! quit and moves them to the trash. Texts, sign-ins and data stay.
//!
//! Nothing is guessed. A copy is an app with Zack's identifier and one of its programs, a file that
//! has the bytes of a release, a folder as such a release was packed, or a link to one of these.
//! Everything else is somebody's, whatever its name is, and nobody hears about it.
//!
//! It looks at the places where people put apps, and asks the system for more. It never walks
//! through a disk, and where macOS would ask the person for access first, it does not look.
//! Everything that only one system can do is in `mac.rs` and `linux.rs`.
use crate::{
    adapters::Homes,
    commands, connect,
    door::{is_there, trash::Seen},
    error::{Context, Error, Result},
    profile::Store,
    receipt::{Receipt, State, digest},
    swap::{self, Swap},
};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    io::{self, Read},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};
use zack_proto::{
    fork,
    place::{APP_ID, LINUX_APP},
};

mod linux;
mod mac;

/// How long an open Zack has to save its text and leave.
const LEAVE: Duration = Duration::from_secs(10);
const COMMAND: &str = "zack";
/// Every identifier of an app for the Mac that was ever public.
const IDS: [&str; 1] = [APP_ID];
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
/// Both have to be right. Anybody can call an app Zack, or a program.
pub fn is_app(app: &Path) -> bool {
    let is = |name: &str, of: &[&str]| key(app, name).is_some_and(|now| of.contains(&&*now));
    is_dir(app) && is("CFBundleIdentifier", &IDS) && is("CFBundleExecutable", &APPS)
}
fn has(file: &Path, digests: &[&str]) -> bool {
    let plain = fs::symlink_metadata(file).is_ok_and(|m| m.is_file());
    plain && fs::read(file).is_ok_and(|bytes| digests.contains(&&*digest(&bytes)))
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
/// Whether this is one of ours from before.
pub fn is_old(path: &Path) -> bool {
    let itself = |path: &Path| match is_dir(path) {
        true => is_app(path) || is_unpacked(path),
        false => has(path, RELEASED) || name(path) == ENTRY && has(path, &[ENTRY_1]),
    };
    match path.is_symlink() {
        true => fs::canonicalize(path).is_ok_and(|to| to.ancestors().any(itself)),
        false => itself(path),
    }
}

pub fn name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}
/// Without links on the way, also when nothing has this name yet.
fn real(path: &Path) -> PathBuf {
    let above = || Some(real(path.parent()?).join(path.file_name()?));
    let there = fs::canonicalize(path).ok();
    there.or_else(above).unwrap_or(path.into())
}
pub fn entries(dir: &Path) -> Vec<PathBuf> {
    let all = fs::read_dir(dir).into_iter().flatten().flatten();
    let mut all: Vec<PathBuf> = all.map(|e| e.path()).collect();
    all.sort();
    all
}
pub fn is_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}
/// Whether a command starts at all.
pub fn works(command: &Path) -> Result<()> {
    let out = fork::patiently(|| Command::new(command).arg("--version").output());
    let out = out.at(command.display())?;
    match out.status.success() {
        true => Ok(()),
        false => Err(Error::invalid("the new zack command does not start")),
    }
}

/// What a run knows about the person and the Zack that stays.
pub struct Here {
    pub home: PathBuf,
    /// `Zack.app`, the folder of the app on Linux, or only the command.
    pub stays: PathBuf,
    /// The command that starts it.
    pub command: PathBuf,
}
impl Here {
    fn mac(&self) -> bool {
        self.stays.extension().is_some_and(|x| x == "app")
    }
    /// The Zack that this program belongs to, if it is where an installed one is. Not on a disk
    /// image, in Downloads or in a build.
    fn of(home: &Path) -> Option<Self> {
        let exe = fs::canonicalize(env::current_exe().ok()?).ok()?;
        Self::at(home, &exe, Path::new("/Applications"))
    }
    fn at(home: &Path, exe: &Path, all: &Path) -> Option<Self> {
        let home = fs::canonicalize(home).ok()?;
        let own = home.join("Applications");
        let app = exe.ancestors().nth(4).unwrap_or(exe);
        let here = |stays: &Path| Self {
            home: home.clone(),
            stays: stays.into(),
            command: exe.into(),
        };
        if exe.ends_with("Zack.app/Contents/Resources/bin/zack") {
            // With two of them, the one for everybody stays. It tidies up when it is opened.
            let other = all.join("Zack.app");
            let first = is_app(&other) && other.join("Contents/Resources/bin/zack").exists();
            let proper = app.parent() == Some(all) || app.parent() == Some(&own) && !first;
            return proper.then(|| here(app));
        }
        let app = home.join(LINUX_APP);
        exe.starts_with(&app).then(|| here(&app))
    }
    /// A folder with source code, or what somebody built from it.
    fn is_source(&self, path: &Path) -> bool {
        let built = |c: Component| c.as_os_str() == "target";
        let marks = [".git", "Cargo.toml", "CACHEDIR.TAG"];
        path.components().any(built)
            || path
                .ancestors()
                .skip(1)
                .take_while(|dir| *dir != self.home && dir.starts_with(&self.home))
                .any(|dir| marks.iter().any(|mark| is_there(&dir.join(mark))))
    }
    /// The home of somebody else. After `sudo` the PATH can lead there, and so can a link.
    pub fn is_elsewhere(&self, dir: &Path) -> bool {
        let (real, home) = (real(dir), real(&self.home));
        let homes = home.parent().filter(|dir| dir.parent().is_some());
        let mut homes = homes
            .into_iter()
            .chain([Path::new("/home"), Path::new("/Users")]);
        !real.starts_with(&home) && homes.any(|homes| real.starts_with(homes))
    }
    /// Only what is the person's, or in the folder of apps. No other disk, no hidden folder, where
    /// caches and backups are, no build, and not the Zack that stays.
    fn may_go(&self, old: &Seen) -> bool {
        let real = old.dir.join(name(&old.path));
        let below = |dir: &Path| real.strip_prefix(dir).ok().map(Path::to_path_buf);
        let place = below(Path::new("/Applications"))
            .or_else(|| below(self.stays.parent().filter(|_| self.mac())?))
            .or_else(|| below(&self.home).filter(|rest| !rest.starts_with("Library")));
        let hidden = |c: Component| c.as_os_str().to_string_lossy().starts_with('.');
        place.is_some_and(|rest| !rest.components().any(hidden))
            && !self.stays.starts_with(&real)
            && !real.starts_with(&self.stays)
            && !self.is_source(&real)
    }
    /// The commands `zack` of this person, in the order in which a terminal looks for them.
    fn commands(&self) -> Vec<PathBuf> {
        let path = env::var_os("PATH").unwrap_or_default();
        let mut dirs: Vec<PathBuf> = env::split_paths(&path)
            .filter(|d| d.is_absolute())
            .collect();
        dirs.extend([".local/bin", "bin", ".cargo/bin"].map(|dir| self.home.join(dir)));
        dirs.push("/usr/local/bin".into());
        let mut seen = BTreeSet::new();
        dirs.retain(|dir| !self.is_elsewhere(dir) && seen.insert(real(dir)));
        dirs.iter().map(|dir| dir.join(COMMAND)).collect()
    }
    fn is_ours_now(&self, command: &Path) -> bool {
        let to = real(command);
        is_there(command) && (to.starts_with(&self.stays) || to == real(&self.command))
    }
}

/// One run, and what the person hears about it.
pub struct Tidy<'a> {
    pub here: Here,
    receipt: &'a Receipt<'a>,
    moved: usize,
    gone: BTreeSet<PathBuf>,
    /// What stays, and what the person can do about it.
    notes: Vec<String>,
    /// Places that nobody looked at.
    closed: Vec<&'static str>,
    /// Something is left to do, so the next start tries it.
    again: bool,
}
impl<'a> Tidy<'a> {
    pub fn new(here: Here, receipt: &'a Receipt<'a>) -> Self {
        let here = Here {
            home: real(&here.home),
            stays: real(&here.stays),
            command: here.command,
        };
        Self {
            here,
            receipt,
            moved: 0,
            gone: BTreeSet::new(),
            notes: vec![],
            closed: vec![],
            again: false,
        }
    }
    /// What has the place of something new, if it may go. The error says why nothing can go there.
    pub fn in_the_way(&self, place: &Path) -> Result<Option<Seen>> {
        let dir = place.parent().unwrap_or(place);
        let no = |why: &str| {
            let at = place.display();
            let text =
                format!("{at} {why}, so nothing was installed. Move it away, then run this again");
            Err(Error::invalid(text))
        };
        if self.here.is_elsewhere(dir) {
            return no("is in the home of somebody else");
        }
        match self.receipt.state(place) {
            State::Gone => return Ok(None),
            State::Ours => {}
            State::Theirs if is_old(place) => {}
            State::Theirs if place.extension().is_some() => return no("is another app"),
            State::Theirs => return no("is not from this installer"),
        }
        Seen::of(place).at(place.display()).map(Some)
    }
    /// Asks an old one to quit before its place is taken.
    pub fn close(&self, old: &Seen) -> Result<()> {
        if self.receipt.state(&old.path) == State::Ours || self.leave(&[old]).is_empty() {
            return Ok(());
        }
        Err(Error::invalid(format!(
            "An older Zack is still open: {}. Quit it, then run this again",
            old.path.display()
        )))
    }
    /// The new one works, so what waited beside it goes to the trash.
    pub fn retire(&mut self) -> Result<()> {
        let receipt = self.receipt;
        swap::finish(receipt, &mut |old, place| self.away(old, place))
    }
    /// Everything else. Whatever does not work is named and stops nothing. `known`: a new terminal
    /// finds the new command.
    pub fn rest(&mut self, known: bool) -> Result<()> {
        let mut commands = self.found(self.here.commands(), |_| true);
        if let Err(why) = self.reach(known, &mut commands) {
            self.again = true;
            self.notes
                .push(format!("The zack command is still an older one: {why}"));
            commands.clear();
        }
        let mut found = commands;
        // Whoever installs only the command keeps the app.
        if self.here.stays != real(&self.here.command) {
            let copies = self.copies();
            found.extend(self.found(copies, |old| self.here.may_go(old)));
            found.extend(self.old_entry());
        }
        // Links first. Without what they lead to, nobody can tell whose they are.
        found.sort_by_key(|old| (!old.path.is_symlink(), old.clone()));
        found.dedup();
        self.retire()?;
        let open = self.leave(&found.iter().collect::<Vec<_>>());
        for old in found {
            if !open.contains(&old.path) {
                self.away(&old, &old.path);
                continue;
            }
            self.again = true;
            self.notes.push(format!(
                "An older Zack is still open: {}. Quit it, then run zack doctor",
                old.path.display()
            ));
        }
        if self.here.mac() && !self.gone.is_empty() {
            mac::point(&self.here.stays, &self.gone);
        }
        // What is gone is no longer on the list.
        self.receipt.note(|list| {
            for path in self.gone.iter().filter(|path| !is_there(path)) {
                list.files.remove(path);
                list.links.remove(path);
            }
        })
    }
    fn found(&self, all: Vec<PathBuf>, may: impl Fn(&Seen) -> bool) -> Vec<Seen> {
        let all = all.into_iter().filter(|p| !self.here.is_ours_now(p));
        let all = all.filter_map(|p| Seen::of(&p).ok());
        all.filter(|old| may(old) && is_old(&old.path)).collect()
    }
    /// Before the last old command goes, a terminal finds the new one, if need be in its place.
    fn reach(&self, known: bool, old: &mut Vec<Seen>) -> Result<()> {
        let path = env::var_os("PATH").unwrap_or_default();
        let on_path = |c: &PathBuf| env::split_paths(&path).any(|dir| c.parent() == Some(&dir));
        let now: Vec<_> = self.here.commands();
        let mut now = now
            .into_iter()
            .filter(|c| self.here.is_ours_now(c))
            .peekable();
        let there = now.peek().is_some();
        if there && (known || old.is_empty()) || now.any(|c| on_path(&c)) {
            return Ok(());
        }
        let usual = self.here.home.join(".local/bin").join(COMMAND);
        let first = (!old.is_empty()).then(|| old.remove(0));
        let place = first.as_ref().map_or(&usual, |old| &old.path);
        if first.is_none() && (!self.here.mac() || is_there(place)) {
            return Ok(());
        }
        let mut swap = Swap::new(self.receipt);
        let done = self.receipt.folder(place.parent().unwrap_or(place));
        let done = done.and_then(|()| self.link(&mut swap, place, first.as_ref()));
        done.or_else(|why| swap.undo().and(Err(why)))
    }
    /// The command becomes a link to the new one, and it starts.
    pub fn link(&self, swap: &mut Swap, place: &Path, old: Option<&Seen>) -> Result<()> {
        if fs::read_link(place).is_ok_and(|to| to == self.here.command) {
            return works(place);
        }
        swap.begin(place)?;
        old.map_or(Ok(()), |old| swap.aside(old))?;
        self.receipt.link(place, &self.here.command)?;
        works(place)
    }
    /// The menu entry of version 1 for Linux. The new app writes its own there.
    pub fn old_entry(&self) -> Option<Seen> {
        let entry = linux::data(&self.here.home)
            .join("applications")
            .join(ENTRY);
        let old = !self.here.mac() && is_old(&entry);
        Seen::of(&entry).ok().filter(|_| old)
    }
    /// Where an old copy can be. Not every one of these is one.
    fn copies(&mut self) -> Vec<PathBuf> {
        let home = &self.here.home;
        let mut places = vec![home.join("Applications")];
        let mut all = vec![];
        if self.here.mac() {
            places.push("/Applications".into());
            places.extend(self.here.stays.parent().map(Path::to_path_buf));
            let looked = mac::look(home);
            places.extend(looked.open);
            self.closed = looked.closed.iter().map(|(name, _)| *name).collect();
            let closed = |p: &PathBuf| looked.closed.iter().any(|(_, dir)| p.starts_with(dir));
            all.extend(looked.known.into_iter().filter(|p| !closed(p)));
        } else {
            places.extend(linux::places(home));
        }
        let near = |p: &PathBuf| {
            let name = name(p).to_lowercase();
            name == COMMAND || name == APPS[0] || is_dir(p) && name.starts_with(COMMAND)
        };
        all.extend(places.iter().flat_map(|dir| entries(dir)).filter(near));
        all
    }
    /// Asks what is open to quit and waits. Returns what did not, or may not have.
    fn leave(&self, all: &[&Seen]) -> BTreeSet<PathBuf> {
        let paths: Vec<&PathBuf> = all.iter().map(|old| &old.path).collect();
        // macOS starts an app from Downloads in a copy that nobody sees.
        let copied = |program: &Path| {
            let app = program.ancestors().nth(3).unwrap_or(program);
            let hidden = |c: Component| c.as_os_str() == "AppTranslocation";
            app.components().any(hidden) && is_app(app)
        };
        let of = |program: &Path| -> Vec<PathBuf> {
            // Most programs here have a short name, and only these can be the app.
            let short = !program.is_absolute() && APPS.contains(&&*name(program));
            let loose = short || copied(program);
            let is = |old: &&&Seen| {
                program.starts_with(old.dir.join(name(&old.path)))
                    || loose && !old.dir.starts_with("/Applications")
            };
            all.iter().filter(is).map(|old| old.path.clone()).collect()
        };
        // `None`: nobody can tell, so all of them are.
        let open = || -> Option<BTreeMap<u32, Vec<PathBuf>>> {
            let all = match self.here.mac() {
                true => mac::running()?,
                false => linux::running()?,
            };
            // The command works on from the trash. Whoever started it gets the new one next time.
            let all = all
                .into_iter()
                .filter(|(_, program)| name(program) != COMMAND);
            let all = all.map(|(pid, program)| (pid, of(&program)));
            Some(all.filter(|(_, of)| !of.is_empty()).collect())
        };
        let mut now = if paths.is_empty() {
            Some(BTreeMap::new())
        } else {
            open()
        };
        if let Some(some) = now
            .as_ref()
            .filter(|now| !now.is_empty() && self.here.mac())
        {
            mac::quit(some.keys());
            let until = Instant::now() + LEAVE;
            while now.as_ref().is_none_or(|now| !now.is_empty()) && Instant::now() < until {
                sleep(Duration::from_millis(250));
                now = open();
            }
        }
        match now {
            Some(now) => now.into_values().flatten().collect(),
            None => paths.into_iter().cloned().collect(),
        }
    }
    /// Moves a copy to the trash and counts it. `from`: where the person knows it. A link or a menu
    /// entry is no copy.
    fn away(&mut self, old: &Seen, from: &Path) {
        let copy = !old.path.is_symlink() && name(from) != ENTRY;
        // What waited beside the new one was looked at before it got there.
        let moved = match old.path != from || is_old(&old.path) {
            false => Err("somebody changed it just now".into()),
            true if self.here.mac() => mac::trash(old),
            true => linux::trash(&self.here.home, old, from).map_err(|e| e.to_string()),
        };
        match moved {
            Ok(()) => {
                self.moved += usize::from(copy);
                self.gone.insert(from.into());
            }
            Err(why) => {
                self.again = true;
                self.notes.push(format!(
                    "An older Zack is still in {}: {why}. Zack tries it again at its next start",
                    old.path.display()
                ));
            }
        }
    }
    /// What the person hears. Nothing, when there was nothing.
    pub fn said(&self) -> Vec<String> {
        let copies = match self.moved {
            0 => None,
            1 => Some("1 older copy of Zack is in the Trash.".into()),
            n => Some(format!("{n} older copies of Zack are in the Trash.")),
        };
        copies
            .into_iter()
            .chain(self.notes.iter().cloned())
            .collect()
    }
}

/// `None`: from any other place this was no look, so the next start needs one.
async fn look<T>(home: &Path, store: &Store, say: impl Fn(&Tidy) -> T) -> Result<Option<T>> {
    let Some(here) = Here::of(home) else {
        return Ok(None);
    };
    let _lock = store.lock_clients().await?;
    let receipt = Receipt::of(store)?;
    let mut tidy = Tidy::new(here, &receipt);
    // One that was stopped, or a new app whose old one waited until this one starts.
    tidy.retire()?;
    tidy.rest(false)?;
    let said = say(&tidy);
    let none = receipt.list().links.is_empty() && receipt.list().unfinished.is_empty();
    if none && !store.made().is_empty() {
        // Zack's folder came with this look and is not needed.
        connect::sweep(store.home())?;
        receipt.close()?;
    }
    Ok(Some(said))
}
/// `zack setup tidy`, for the app after its first start and after an update. `json`: for a program.
pub async fn run(homes: &Homes, json: bool) -> Result<()> {
    let store = Store::from_env_for_setup(&homes.home)?;
    let said = look(&homes.home, &store, |tidy| (tidy.said(), tidy.again)).await?;
    let (lines, again) = said.unwrap_or((vec![], true));
    if json {
        let text = lines.join(" ");
        return commands::print_line(&json!({"text": text, "again": again}).to_string());
    }
    lines.iter().try_for_each(|line| commands::print_line(line))
}
/// The same for `zack doctor`, which also names what nobody looked at.
pub async fn doctor(home: &Path, store: &Store) -> Result<()> {
    let said = look(home, store, |tidy| (tidy.said(), tidy.closed.join(" and "))).await?;
    let (mut lines, closed) = said.unwrap_or_default();
    if !closed.is_empty() {
        lines.push(format!(
            "Zack did not look for older copies in {closed}, because macOS would ask you first"
        ));
    }
    lines.iter().try_for_each(|line| commands::print_line(line))
}

/// What a program of the system says, unless it takes too long.
fn answer(command: &mut Command, limit: Duration) -> Option<String> {
    let command = command.stdin(Stdio::null()).stderr(Stdio::null());
    let mut child = command.stdout(Stdio::piped()).spawn().ok()?;
    let mut out = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        out.read_to_string(&mut text).map(|_| text)
    });
    let until = Instant::now() + limit;
    let good = loop {
        match child.try_wait().ok()? {
            Some(status) => break status.success(),
            None if Instant::now() > until => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            None => sleep(Duration::from_millis(10)),
        }
    };
    let text = reader.join().ok()?.ok()?;
    good.then_some(text)
}

#[cfg(test)]
mod tests;
