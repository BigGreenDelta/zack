//! What Zack put on this device, by path and digest, and therefore the only files it removes or
//! replaces. The installer writes the list, an update writes the next one. Whatever else a person or
//! another program left in the folder stays when Zack goes and moves along when Zack is updated.
use crate::store::hex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The list, at the top of the installed folder.
pub const RECORD: &str = "zack-files.json";
/// Rune's own note next to it. Its content changes, its name is reserved.
const RECEIPT: &str = "install.json";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Record {
    /// The app id. A folder of another product never matches.
    product: String,
    /// The folder this list is about. A copy of the folder elsewhere is not this installation.
    root: PathBuf,
    version: String,
    /// Path below the folder, always with `/`, and the SHA-256 of what Zack wrote.
    files: BTreeMap<String, String>,
    /// Files elsewhere: the desktop entry, the icons.
    #[serde(default)]
    pub outside: BTreeMap<PathBuf, String>,
    /// The version that wrote them.
    #[serde(default)]
    shown: String,
}

fn digest(path: &Path) -> io::Result<String> {
    Ok(hex(fs::read(path)?))
}
/// A plain file that still holds exactly these bytes.
fn is(path: &Path, sum: &str) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_file()) && digest(path).is_ok_and(|d| d == sum)
}
pub fn there(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}
/// The folder's one name, also before it exists.
fn real(root: &Path) -> Option<PathBuf> {
    Some(root.parent()?.canonicalize().ok()?.join(root.file_name()?))
}
fn name(rel: &Path) -> Option<String> {
    let parts: Option<Vec<_>> = rel.iter().map(|p| p.to_str()).collect();
    Some(parts?.join("/"))
}

/// Everything below `root` that is no folder with something in it. A folder nobody may read counts
/// as one thing.
fn leaves(root: &Path) -> Vec<PathBuf> {
    fn walk(root: &Path, at: &Path, out: &mut Vec<PathBuf>) {
        let Ok(dir) = fs::read_dir(root.join(at)) else {
            return out.push(at.into());
        };
        let before = out.len();
        for e in dir.flatten() {
            let rel = at.join(e.file_name());
            // A link is one thing too, wherever it leads.
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                walk(root, &rel, out);
            } else {
                out.push(rel);
            }
        }
        if out.len() == before && at != Path::new("") {
            out.push(at.into());
        }
    }
    let mut out = Vec::new();
    walk(root, Path::new(""), &mut out);
    out
}

impl Record {
    /// The list of the installation in this folder, if it is one of ours.
    pub fn of(root: &Path) -> Option<Self> {
        if !fs::symlink_metadata(root).is_ok_and(|m| m.is_dir()) {
            return None;
        }
        let r: Self = serde_json::from_slice(&fs::read(root.join(RECORD)).ok()?).ok()?;
        (r.product == super::APP_ID && Some(&r.root) == real(root).as_ref()).then_some(r)
    }
    /// The files elsewhere are from another version.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn stale(&self) -> bool {
        self.shown != self.version
    }
    /// Everything in `tree`, which holds one unpacked package and will become `root`.
    fn scan(tree: &Path, root: &Path, version: &str) -> io::Result<Self> {
        let mut files = BTreeMap::new();
        for rel in leaves(tree) {
            let path = tree.join(&rel);
            if fs::symlink_metadata(&path)?.is_file()
                && let Some(name) = name(&rel).filter(|n| n != RECORD && n != RECEIPT)
            {
                files.insert(name, digest(&path)?);
            }
        }
        Ok(Self {
            product: super::APP_ID.into(),
            root: real(root).ok_or_else(|| io::Error::other("the folder has no place"))?,
            version: version.into(),
            files,
            ..Self::default()
        })
    }
    fn write(&self, at: &Path) -> io::Result<()> {
        let part = at.join(format!("{RECORD}.part"));
        fs::write(&part, serde_json::to_vec_pretty(self)?)?;
        fs::rename(part, at.join(RECORD))
    }
    /// What in `at` is not ours, or is ours and somebody changed it.
    fn strangers(&self, at: &Path) -> Vec<PathBuf> {
        let ours = |rel: &PathBuf| {
            let Some(name) = name(rel) else { return false };
            if name == RECORD || name == RECEIPT {
                return true;
            }
            match self.files.get(&name) {
                Some(sum) => is(&at.join(rel), sum),
                // One of our folders, emptied by somebody.
                None => {
                    let inside = format!("{name}/");
                    self.files.keys().any(|f| f.starts_with(&inside))
                }
            }
        };
        leaves(at).into_iter().filter(|r| !ours(r)).collect()
    }
    /// Removes our files below `at`, and the folders that leaves empty.
    fn clear(&self, at: &Path) -> bool {
        let mut all = true;
        let mut dirs = BTreeSet::new();
        for (name, sum) in &self.files {
            let path = at.join(name);
            if is(&path, sum) {
                all &= patiently(|| fs::remove_file(&path));
            }
            dirs.extend(Path::new(name).ancestors().skip(1).map(Path::to_path_buf));
        }
        // The longer path is the deeper one, and a folder with something in it does not go.
        for dir in dirs.iter().rev().filter(|d| *d != Path::new("")) {
            let _ = fs::remove_dir(at.join(dir));
        }
        all
    }
}
/// Windows keeps a file for a moment after its program ended.
fn patiently(act: impl Fn() -> io::Result<()>) -> bool {
    for _ in 0..if cfg!(windows) { 40 } else { 1 } {
        match act() {
            Ok(()) => return true,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return true,
            Err(_) => {
                std::thread::sleep(Duration::from_millis(if cfg!(windows) { 250 } else { 0 }))
            }
        }
    }
    false
}

/// A rename that waits for a virus scanner, which looks into new files and blocks their folder.
fn shift(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
    let (from, to) = (from.as_ref(), to.as_ref());
    let mut tries = if cfg!(windows) { 40 } else { 0 };
    loop {
        match fs::rename(from, to) {
            Err(e) if tries > 0 && e.kind() == io::ErrorKind::PermissionDenied => {
                tries -= 1;
                std::thread::sleep(Duration::from_millis(250));
            }
            done => return done,
        }
    }
}

/// A name nobody uses yet: `notes.txt`, then `notes.txt.kept`, then `notes.txt.kept-2`.
fn free(path: PathBuf) -> PathBuf {
    if !there(&path) {
        return path;
    }
    let mut n = 1;
    loop {
        let mut name = path.file_name().unwrap_or_default().to_os_string();
        name.push(".kept");
        if n > 1 {
            name.push(format!("-{n}"));
        }
        let other = path.with_file_name(name);
        if !there(&other) {
            return other;
        }
        n += 1;
    }
}
/// An empty folder that is there already needs no second one.
fn same_folder(a: &Path, b: &Path) -> bool {
    let dir = |p: &Path| fs::symlink_metadata(p).is_ok_and(|m| m.is_dir());
    dir(a) && dir(b) && fs::read_dir(a).is_ok()
}
fn into_place(rel: &Path, to: &Path) -> io::Result<PathBuf> {
    let target = free(to.join(rel));
    if let Some(dir) = target.parent() {
        fs::create_dir_all(dir)?;
    }
    Ok(target)
}
/// A second name for the same file, or a copy where that is not possible.
fn double(from: &Path, to: &Path) -> io::Result<()> {
    let kind = fs::symlink_metadata(from)?.file_type();
    if kind.is_file() {
        return fs::hard_link(from, to).or_else(|_| fs::copy(from, to).map(drop));
    }
    #[cfg(unix)]
    if kind.is_symlink() {
        return std::os::unix::fs::symlink(fs::read_link(from)?, to);
    }
    #[cfg(unix)]
    if kind.is_dir() && fs::read_dir(from).is_ok() {
        return fs::create_dir(to);
    }
    #[cfg(windows)]
    if kind.is_dir() {
        return fs::create_dir(to);
    }
    Err(io::Error::other("neither a file, a link nor a folder"))
}

/// One program at a time changes a folder.
pub fn lock(root: &Path) -> io::Result<fs::File> {
    let dir = root.parent().ok_or_else(|| io::Error::other("no folder"))?;
    fs::create_dir_all(dir)?;
    let file = fs::File::create(dir.join(".zack.lock"))?;
    file.try_lock()
        .map_err(|_| io::Error::other("Zack is being installed or removed already"))?;
    Ok(file)
}

/// Gives the lock back after Zack is gone. The folder around it goes too if nothing else is in it.
pub fn unlock(root: &Path, held: fs::File) {
    drop(held);
    let Some(around) = root.parent() else { return };
    // Rune's locks: empty files next to the folder, with its name.
    let name = root.file_name().unwrap_or_default().to_string_lossy();
    let locks = ["stage", "install"].map(|l| around.join(format!(".{name}.{l}.lock")));
    for lock in [around.join(".zack.lock")].iter().chain(&locks) {
        if fs::symlink_metadata(lock).is_ok_and(|m| m.is_file() && m.len() == 0) {
            let _ = fs::remove_file(lock);
        }
    }
    let _ = fs::remove_dir(around);
}

const PIDS: &str = "pids";
/// Notes this process as one of ours. Rune names what it leaves beside an app by process, so this
/// list tells its leftovers from somebody's file with a similar name.
pub fn sign(dir: &Path) {
    let all = fs::read_to_string(dir.join(PIDS)).unwrap_or_default();
    let mut all: Vec<_> = all.lines().map(str::to_owned).collect();
    all.push(std::process::id().to_string());
    let recent = all[all.len().saturating_sub(200)..].join("\n");
    let done = fs::create_dir_all(dir).and_then(|()| fs::write(dir.join(PIDS), recent));
    if let Err(e) = done {
        tracing::warn!("{}: {e}", dir.display());
    }
}
/// Something beside `app` that Rune would remove as its own leftover, and none of our processes
/// made. Where there is one, Zack does not update in place.
#[cfg_attr(windows, allow(dead_code))]
pub fn stranger_beside(app: &Path, dir: &Path) -> Option<PathBuf> {
    let ours = fs::read_to_string(dir.join(PIDS)).unwrap_or_default();
    let start = format!(".{}.", app.file_name()?.to_str()?);
    let around = fs::read_dir(app.parent()?).ok()?;
    around.flatten().map(|e| e.path()).find(|path| {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        let Some(rest) = name.strip_prefix(&start) else {
            return false;
        };
        let (kind, rest) = rest.split_once('-').unwrap_or((rest, ""));
        if !["update", "previous", "incoming", "failed", "rollback"].contains(&kind) {
            return false;
        }
        let digits = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        let pid = &rest[..digits];
        // `.update-notes` is nothing Rune touches. `.update` alone is, and has no process.
        (rest.is_empty() || !pid.is_empty()) && !ours.lines().any(|p| p == pid)
    })
}

/// Copies what somebody added to a macOS bundle to `to`, before the next version replaces it. The
/// signature lists what belongs there.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn rescue(bundle: &Path, to: &Path) {
    let sealed = fs::read_to_string(bundle.join("Contents/_CodeSignature/CodeResources"));
    let Ok(sealed) = sealed else { return };
    let known = |rel: &Path| {
        let Some(name) = name(rel) else { return false };
        let Some(inner) = name.strip_prefix("Contents/") else {
            return false;
        };
        let plain = inner.replace('&', "&amp;").replace('<', "&lt;");
        ["Info.plist", "PkgInfo", "CodeResources", "MacOS/zack-app"].contains(&inner)
            || inner.starts_with("_CodeSignature/")
            || sealed.contains(&format!("<key>{plain}</key>"))
    };
    for rel in leaves(bundle).iter().filter(|r| !known(r)) {
        let done = into_place(rel, to).and_then(|at| double(&bundle.join(rel), &at));
        if let Err(e) = done {
            tracing::warn!("{} is not kept: {e}", rel.display());
        }
    }
}

/// Whether Zack may be put at `root`: nothing is there, or our own installation. The folder around
/// it is Zack's as well, unless a person `chose` one: there an updater's work would land between
/// somebody's files.
pub fn may_take(root: &Path, chose: bool) -> Result<(), String> {
    let empty = |dir: &Path| fs::read_dir(dir).is_ok_and(|mut d| d.next().is_none());
    let around = root.parent().ok_or("there is no such folder")?;
    if Record::of(root).is_some() {
        return Ok(());
    }
    let ours = |dir: &Path| {
        fs::read_dir(dir).is_ok_and(|d| d.flatten().all(|e| e.file_name() == ".zack.lock"))
    };
    let free = !there(root) || empty(root);
    let shared = chose && there(around) && !ours(around) && !there(root);
    if free && !shared {
        return Ok(());
    }
    // A run that was cut short left our folder under its other name.
    if !there(root) && interrupted(root).next().is_some() {
        return Ok(());
    }
    let at = if there(root) { root } else { around };
    Err(format!(
        "{} holds files Zack did not put there. Nothing was changed. Choose another folder.",
        at.display()
    ))
}

/// Folders beside `root` that once were `root`, from a run that was cut short.
fn interrupted(root: &Path) -> impl Iterator<Item = (PathBuf, Record)> + use<> {
    let place = real(root);
    let around = root.parent().and_then(|d| fs::read_dir(d).ok());
    around.into_iter().flatten().flatten().filter_map(move |e| {
        let old = e.file_name().to_str()?.starts_with(".before-") && e.file_type().ok()?.is_dir();
        let text = old.then(|| fs::read(e.path().join(RECORD)).ok())??;
        let r: Record = serde_json::from_slice(&text).ok()?;
        (r.product == super::APP_ID && Some(&r.root) == place.as_ref()).then(|| (e.path(), r))
    })
}
/// Moves what is not ours from the old folder into the new one and removes the rest.
fn absorb(old: &Path, was: &Record, root: &Path) -> io::Result<()> {
    for rel in was.strangers(old) {
        if !same_folder(&old.join(&rel), &root.join(&rel)) {
            shift(old.join(&rel), into_place(&rel, root)?)?;
        }
    }
    was.clear(old);
    for rest in [RECEIPT, RECORD] {
        patiently(|| fs::remove_file(old.join(rest)));
    }
    // Folders somebody made for what just moved.
    prune(old);
    if there(old) {
        return Err(io::Error::other(format!("{} is left", old.display())));
    }
    Ok(())
}
/// Removes a folder of folders.
fn prune(dir: &Path) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            prune(&e.path());
        }
    }
    patiently(|| match fs::remove_dir(dir) {
        Err(e) if e.kind() == io::ErrorKind::DirectoryNotEmpty => Ok(()),
        done => done,
    });
}

/// Makes `tree`, a freshly unpacked package beside it, the installation at `root`.
pub fn place(tree: &Path, root: &Path, version: &str) -> io::Result<()> {
    let old = Record::of(root);
    if !there(root)
        && let Some((left, _)) = interrupted(root).next()
    {
        shift(left, root)?;
        return place(tree, root, version);
    }
    let mut new = Record::scan(tree, root, version)?;
    if let Some(old) = &old {
        new.outside.clone_from(&old.outside);
    }
    new.write(tree)?;
    let Some(old) = old else {
        // `may_take` allows an empty folder.
        let _ = fs::remove_dir(root);
        return shift(tree, root);
    };
    let unique = uuid::Uuid::new_v4().simple();
    let aside = root.with_file_name(format!(".before-{unique}"));
    shift(root, &aside)?;
    if let Err(e) = shift(tree, root) {
        shift(&aside, root)?;
        return Err(e);
    }
    absorb(&aside, &old, root)?;
    for (left, was) in interrupted(root) {
        absorb(&left, &was, root)?;
    }
    Ok(())
}

/// Before the updater swaps `staged` for `root` and drops the old folder: writes the next list and
/// brings along what is not ours. A file that cannot come moves to a folder beside the installation.
pub fn carry(root: &Path, staged: &Path, version: &str) -> Result<(), String> {
    let old = Record::of(root).ok_or("this is not an installation of ours")?;
    // A swap that failed is tried again with the same folder. Its copies are from the last time.
    let mut new = match serde_json::from_slice::<Record>(
        &fs::read(staged.join(RECORD)).unwrap_or_default(),
    ) {
        Ok(new) if new.product == old.product && new.root == old.root => {
            for rel in new.strangers(staged) {
                let _ = fs::remove_file(staged.join(rel));
            }
            new
        }
        _ => Record::scan(staged, root, version).map_err(|e| e.to_string())?,
    };
    new.outside.clone_from(&old.outside);
    new.shown.clone_from(&old.shown);
    new.write(staged).map_err(|e| e.to_string())?;
    for rel in old.strangers(root) {
        let from = root.join(&rel);
        if same_folder(&from, &staged.join(&rel)) {
            continue;
        }
        let done = into_place(&rel, staged).and_then(|to| double(&from, &to));
        if let Err(e) = done {
            let beside = root.with_file_name("kept");
            let moved = into_place(&rel, &beside).and_then(|to| fs::rename(&from, to));
            tracing::warn!("{} does not move along: {e}, {moved:?}", from.display());
        }
    }
    Ok(())
}

/// Removes the installation and nothing else. Returns what stays in the folder.
pub fn remove(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut ours = Record::of(root).ok_or_else(|| {
        format!(
            "{} is not an installation of Zack. Nothing was changed.",
            root.display()
        )
    })?;
    for (path, sum) in std::mem::take(&mut ours.outside) {
        if is(&path, &sum) {
            let _ = fs::remove_file(path);
        }
    }
    for (left, was) in interrupted(root) {
        absorb(&left, &was, root).map_err(|e| e.to_string())?;
    }
    let left = ours.strangers(root);
    if !ours.clear(root) {
        return Err(format!("{} is still in use", root.display()));
    }
    let _ = fs::remove_file(root.join(RECEIPT));
    if left.is_empty() {
        patiently(|| fs::remove_file(root.join(RECORD)));
        prune(root);
        if there(root) {
            return Err(format!("{} could not be removed", root.display()));
        }
    } else {
        // Still ours to install into, with nothing left to remove.
        ours.files.clear();
        ours.shown.clear();
        ours.write(root).map_err(|e| e.to_string())?;
    }
    Ok(left)
}

/// Brings files elsewhere up to date, such as the desktop entry. A path that holds something else
/// stays as it is and is not ours.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn show(root: &Path, want: Vec<(PathBuf, Vec<u8>)>) -> io::Result<()> {
    let Some(mut r) = Record::of(root) else {
        return Ok(());
    };
    let was = std::mem::take(&mut r.outside);
    let mine = |path: &Path| !there(path) || was.get(path).is_some_and(|sum| is(path, sum));
    let want: Vec<_> = want.into_iter().filter(|(path, _)| mine(path)).collect();
    let new: BTreeMap<_, _> = want
        .iter()
        .map(|(path, bytes)| (path.clone(), hex(bytes)))
        .collect();
    for (path, sum) in was.iter().filter(|(path, _)| !new.contains_key(*path)) {
        if is(path, sum) {
            let _ = fs::remove_file(path);
        }
    }
    // The list first. A file without a list would be nobody's for good.
    r.outside = new;
    r.shown.clone_from(&r.version);
    r.write(root)?;
    for (path, bytes) in want {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let part = path.with_extension("zack-part");
        fs::write(&part, bytes)?;
        fs::rename(part, path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Lab(PathBuf);
    impl Lab {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("zack-owned-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&dir).unwrap();
            Self(dir.canonicalize().unwrap())
        }
        fn put(&self, at: &str, text: &str) {
            let path = self.0.join(at);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        fn get(&self, at: &str) -> Option<String> {
            fs::read_to_string(self.0.join(at)).ok()
        }
        /// An unpacked package.
        fn package(&self, version: &str) -> PathBuf {
            self.put("zack/new/bin/zack-app", version);
            self.put("zack/new/share/icon.png", "icon");
            self.put(
                &format!("zack/new/share/only-{version}"),
                "gone with its version",
            );
            self.put("zack/new/install.json", "{}");
            self.0.join("zack/new")
        }
        fn root(&self) -> PathBuf {
            self.0.join("zack/app")
        }
        fn install(&self, version: &str) {
            may_take(&self.root(), true).unwrap();
            place(&self.package(version), &self.root(), version).unwrap();
        }
        /// What a person leaves in there.
        fn live_in(&self) {
            self.put("zack/app/notes.txt", "mine");
            self.put("zack/app/bin/my tools/run.sh", "mine too");
            self.put("zack/app/share/icon.png", "my own icon");
            fs::create_dir(self.root().join("empty")).unwrap();
            #[cfg(unix)]
            std::os::unix::fs::symlink("/nowhere", self.root().join("link")).unwrap();
        }
        fn still_there(&self) {
            assert_eq!(self.get("zack/app/notes.txt").unwrap(), "mine");
            assert_eq!(
                self.get("zack/app/bin/my tools/run.sh").unwrap(),
                "mine too"
            );
            assert!(self.root().join("empty").is_dir());
            #[cfg(unix)]
            assert_eq!(
                fs::read_link(self.root().join("link")).unwrap(),
                Path::new("/nowhere")
            );
        }
    }
    impl Drop for Lab {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn what_zack_brought_goes_and_nothing_else() {
        let lab = Lab::new();
        lab.install("1");
        assert_eq!(remove(&lab.root()).unwrap(), Vec::<PathBuf>::new());
        assert!(!there(&lab.root()));

        lab.install("1");
        lab.live_in();
        let left = remove(&lab.root()).unwrap();
        assert!(left.len() >= 4, "{left:?}");
        lab.still_there();
        // Also the icon somebody replaced. The program itself is gone.
        assert_eq!(lab.get("zack/app/share/icon.png").unwrap(), "my own icon");
        assert!(!there(&lab.root().join("bin/zack-app")));
        // And Zack may come back to that folder.
        lab.install("2");
        lab.still_there();
        assert_eq!(lab.get("zack/app/bin/zack-app").unwrap(), "2");
    }
    #[test]
    fn a_new_version_over_the_old_one_keeps_the_rest() {
        let lab = Lab::new();
        lab.install("1");
        lab.live_in();
        lab.install("2");
        lab.still_there();
        assert_eq!(lab.get("zack/app/bin/zack-app").unwrap(), "2");
        assert_eq!(lab.get("zack/app/share/icon.png").unwrap(), "icon");
        assert_eq!(
            lab.get("zack/app/share/icon.png.kept").unwrap(),
            "my own icon"
        );
        assert!(!there(&lab.root().join("share/only-1")));
        let around: Vec<_> = fs::read_dir(lab.0.join("zack")).unwrap().collect();
        assert_eq!(around.len(), 1);
    }
    /// The updater swaps the folders itself and drops the old one.
    #[test]
    fn an_update_takes_the_rest_along() {
        let lab = Lab::new();
        lab.install("1");
        lab.live_in();
        let staged = lab.package("2");
        carry(&lab.root(), &staged, "2").unwrap();
        // The swap failed once, and the person changed something meanwhile.
        lab.put("zack/app/notes.txt", "mine, longer");
        fs::remove_file(lab.root().join("bin/my tools/run.sh")).unwrap();
        lab.put("zack/app/bin/my tools/run.sh", "mine too");
        carry(&lab.root(), &staged, "2").unwrap();
        assert_eq!(lab.get("zack/app/notes.txt").unwrap(), "mine, longer");
        fs::remove_dir_all(lab.root()).unwrap();
        fs::rename(&staged, lab.root()).unwrap();
        assert_eq!(lab.get("zack/app/notes.txt").unwrap(), "mine, longer");
        assert!(!there(&lab.root().join("notes.txt.kept")));
        lab.put("zack/app/notes.txt", "mine");
        lab.still_there();
        assert_eq!(
            lab.get("zack/app/share/icon.png.kept").unwrap(),
            "my own icon"
        );
        // The new list names the new files only.
        assert_eq!(Record::of(&lab.root()).unwrap().version, "2");
        remove(&lab.root()).unwrap();
        lab.still_there();
        assert!(!there(&lab.root().join("bin/zack-app")));
    }
    #[test]
    fn a_folder_of_somebody_else_is_not_touched() {
        let lab = Lab::new();
        lab.put("theirs/notes.txt", "theirs");
        lab.put(
            "theirs/install.json",
            "{\"schema\":1,\"channel\":\"stable\"}",
        );
        lab.put("theirs/zack-files.json", "{\"product\":\"another\"}");
        let root = lab.0.join("theirs");
        assert!(may_take(&root, false).is_err() && remove(&root).is_err());
        assert!(may_take(&root.join("app"), true).is_err());
        // A copy of an installation is not that installation.
        lab.install("1");
        fs::rename(lab.root(), lab.0.join("zack/moved")).unwrap();
        assert!(remove(&lab.0.join("zack/moved")).is_err());
        assert!(carry(&lab.0.join("zack/moved"), &root, "2").is_err());
        assert_eq!(lab.get("theirs/notes.txt").unwrap(), "theirs");
        assert_eq!(lab.get("zack/moved/bin/zack-app").unwrap(), "1");
    }
    /// The power went between the two renames.
    #[test]
    fn a_run_cut_short_is_finished_by_the_next_one() {
        let lab = Lab::new();
        lab.install("1");
        lab.live_in();
        fs::rename(lab.root(), lab.0.join("zack/.before-1")).unwrap();
        lab.put("zack/.before-theirs/notes.txt", "no list, not ours");
        lab.install("2");
        lab.still_there();
        assert!(!there(&lab.0.join("zack/.before-1")));
        assert!(lab.get("zack/.before-theirs/notes.txt").is_some());
    }
    #[test]
    fn only_leftovers_of_our_own_processes_are_leftovers() {
        let lab = Lab::new();
        let (app, dir) = (lab.0.join("Zack.app"), lab.0.join("updates"));
        sign(&dir);
        let me = std::process::id();
        fs::create_dir(lab.0.join(format!(".Zack.app.previous-{me}"))).unwrap();
        lab.put(".Zack.app.update-notes", "not touched by Rune either");
        lab.put(".Zack.app.old-7", "nor this");
        assert_eq!(stranger_beside(&app, &dir), None);
        for name in [
            ".Zack.app.previous-1",
            ".Zack.app.update",
            ".Zack.app.rollback-1.bak",
        ] {
            lab.put(name, "theirs");
            assert_eq!(stranger_beside(&app, &dir), Some(lab.0.join(name)));
            fs::remove_file(lab.0.join(name)).unwrap();
        }
    }
    #[test]
    fn what_somebody_put_into_a_bundle_is_kept() {
        let lab = Lab::new();
        let seal = "<key>Resources/zack.icns</key><key>MacOS/zack</key>";
        lab.put("Zack.app/Contents/_CodeSignature/CodeResources", seal);
        for ours in [
            "Info.plist",
            "MacOS/zack-app",
            "MacOS/zack",
            "Resources/zack.icns",
        ] {
            lab.put(&format!("Zack.app/Contents/{ours}"), "ours");
        }
        lab.put("Zack.app/Contents/Resources/notes.txt", "mine");
        rescue(&lab.0.join("Zack.app"), &lab.0.join("kept"));
        assert_eq!(
            leaves(&lab.0.join("kept")),
            [Path::new("Contents/Resources/notes.txt")]
        );
    }
    #[test]
    fn files_elsewhere_are_ours_only_while_nobody_changed_them() {
        let lab = Lab::new();
        lab.install("1");
        lab.put("share/theirs.desktop", "theirs");
        let want = |text: &str| {
            ["zack.desktop", "icon.png", "theirs.desktop"]
                .map(|n| (lab.0.join("share").join(n), text.as_bytes().to_vec()))
                .to_vec()
        };
        show(&lab.root(), want("1")).unwrap();
        assert_eq!(lab.get("share/zack.desktop").unwrap(), "1");
        lab.put("share/icon.png", "my own icon");
        show(&lab.root(), want("2")).unwrap();
        assert_eq!(lab.get("share/zack.desktop").unwrap(), "2");
        remove(&lab.root()).unwrap();
        assert!(!there(&lab.0.join("share/zack.desktop")));
        assert_eq!(lab.get("share/icon.png").unwrap(), "my own icon");
        assert_eq!(lab.get("share/theirs.desktop").unwrap(), "theirs");
    }
}
