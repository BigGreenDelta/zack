//! The folder the updater works in. When it starts and after every download it removes whatever is
//! called `stage-…` or `ready-…` there, and it replaces its own small files, without a look at what
//! they are. So Zack looks first. Every window has a folder of its own, and one in which something
//! would be lost is left alone for the next one.
use super::owned;
use rune_update::engine::UpdateEngine;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use zack_proto::fork::Held;

const MOST: usize = 50;
/// What the updater writes about itself, and what these are called until they are complete.
const NOTES: [&str; 6] = [
    "staged-linux.",
    "staged-bundle.",
    "installed-linux.",
    "installed-bundle.",
    "installed-appimage.",
    "apply-",
];

/// What there is in a folder that the updater would remove or replace.
#[derive(Debug, PartialEq)]
enum Found {
    Nothing,
    /// Named like something an updater left behind when it was cut off. Nobody can say for sure.
    Left(PathBuf),
    /// Certainly not from an updater.
    Foreign(PathBuf),
}
/// The two numbers at the end of a name the updater gives: a process and a count.
fn numbered(name: &str) -> bool {
    let mut parts = name.rsplit('-');
    let mut number = || parts.next().is_some_and(|p| p.parse::<u32>().is_ok());
    number() && number()
}
/// `base` is where [`note`] writes.
fn look(base: &Path, root: &Path) -> Found {
    let Ok(all) = fs::read_dir(root) else {
        return if owned::there(root) {
            Found::Foreign(root.into())
        } else {
            Found::Nothing
        };
    };
    let mut found = Found::Nothing;
    for path in all.flatten().map(|e| e.path()) {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let ours = if name.starts_with("ready-") {
            if noted(base, &path, name) {
                continue;
            }
            numbered(name)
        } else if name.starts_with("stage-") || name.starts_with(".apply-helper-") {
            numbered(name)
        } else if NOTES.iter().any(|n| name.starts_with(n)) {
            // Only lines are added to the log.
            if name == "apply.log" || (name.ends_with(".json") && is_note(&path)) {
                continue;
            }
            name.contains(".tmp-") && numbered(&name.replace(".tmp-", "-0-"))
        } else {
            continue;
        };
        if !ours {
            return Found::Foreign(path);
        }
        found = Found::Left(path);
    }
    found
}
fn is_note(path: &Path) -> bool {
    let plain = fs::symlink_metadata(path).is_ok_and(|m| m.is_file());
    let text = fs::read(path).unwrap_or_default();
    plain && serde_json::from_slice::<serde_json::Map<String, serde_json::Value>>(&text).is_ok()
}

type Files = BTreeMap<String, String>;
/// Every file below `dir` and what is in it. None if there is anything else.
fn files(dir: &Path) -> Option<Files> {
    let all = owned::leaves(dir).into_iter();
    all.map(|rel| {
        let path = dir.join(&rel);
        let plain = fs::symlink_metadata(&path).ok()?.is_file();
        let sum = plain.then(|| owned::digest(&path).ok()).flatten()?;
        Some((rel.to_str()?.to_string(), sum))
    })
    .collect()
}
fn list(base: &Path, ready: &str) -> PathBuf {
    base.join(format!("{ready}.files"))
}
/// Whether that version is there exactly as it was when [`note`] saw it.
fn noted(base: &Path, ready: &Path, name: &str) -> bool {
    let known = fs::read(list(base, name)).ok();
    let known = known.and_then(|text| serde_json::from_slice::<Files>(&text).ok());
    known.is_some_and(|known| files(ready).is_some_and(|now| now == known))
}
/// Writes down what the updater of this process has just unpacked. A list that is there stays.
pub fn note(base: &Path, root: &Path) {
    let mine = format!("-{}-", std::process::id());
    for e in fs::read_dir(root).into_iter().flatten().flatten() {
        let name = e.file_name().into_string().unwrap_or_default();
        let list = list(base, &name);
        if name.starts_with("ready-")
            && name.contains(&mine)
            && !owned::there(&list)
            && let Some(files) = files(&e.path())
        {
            let done = File::create_new(list)
                .and_then(|to| serde_json::to_writer(to, &files).map_err(Into::into));
            if let Err(e) = done {
                tracing::warn!("unpacked version not noted: {e}");
            }
        }
    }
}

/// A folder nobody else works in and in which nothing is in the way. It is this process's as long as
/// the file is open. Something foreign in any of them ends the search: then Zack does not replace
/// itself. Err says what it is.
fn take(base: &Path) -> Result<(PathBuf, Held), PathBuf> {
    let _ = fs::create_dir_all(base);
    for n in 1..=MOST {
        let dir = base.join(format!("work-{n}"));
        let Ok(lock) = owned::lock_file(&dir.with_extension("lock")) else {
            return Err(dir.with_extension("lock"));
        };
        let lock = Held::new(lock);
        if lock.try_lock().is_err() {
            continue;
        }
        match look(base, &dir) {
            Found::Nothing => return Ok((dir, lock)),
            Found::Left(_) => {}
            Found::Foreign(what) => return Err(what),
        }
    }
    Err(base.into())
}

struct Bench {
    base: PathBuf,
    /// The folder, and the one beside the installed copy. The updater uses that one where it cannot
    /// move files out of the first.
    at: Vec<PathBuf>,
    engine: OnceLock<Arc<UpdateEngine>>,
    _mine: Held,
}
/// Err: what is in the way.
static BENCH: OnceLock<Result<Bench, PathBuf>> = OnceLock::new();

/// The updater names it like this. Those of other people are none of its business.
fn beside(app: &Path, base: &Path) -> Option<PathBuf> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let me = fs::metadata(base).ok()?.uid();
        Some(app.parent()?.join(format!(".zack.updates-{me}")))
    }
    #[cfg(not(unix))]
    {
        let _ = (app, base);
        None
    }
}
impl Bench {
    fn new(base: &Path, app: &Path) -> Result<Self, PathBuf> {
        let (dir, mine) = take(base)?;
        let at = std::iter::once(dir).chain(beside(app, base)).collect();
        let bench = Self {
            base: base.into(),
            at,
            engine: OnceLock::new(),
            _mine: mine,
        };
        bench.blocked().map_or(Ok(bench), Err)
    }
    fn blocked(&self) -> Option<PathBuf> {
        self.at.iter().find_map(|at| match look(&self.base, at) {
            Found::Nothing => None,
            Found::Left(what) | Found::Foreign(what) => Some(what),
        })
    }
    fn loading(&self) -> bool {
        let mut all = self.at.iter().filter_map(|at| fs::read_dir(at).ok());
        let mine = format!("-{}-", std::process::id());
        all.any(|all| {
            all.flatten().any(|e| {
                let name = e.file_name().into_string().unwrap_or_default();
                name.starts_with("stage-") && name.contains(&mine)
            })
        })
    }
}
fn bench() -> Option<&'static Bench> {
    BENCH.get()?.as_ref().ok()
}

/// Finds a folder for the updater of this process, before there is an updater. None if something is
/// in the way.
pub fn set_up(base: &Path, app: &Path) -> Option<PathBuf> {
    match BENCH.get_or_init(|| Bench::new(base, app)) {
        Ok(b) => b.at.first().cloned(),
        Err(what) => {
            tracing::warn!("no updates in place: {} is in the way", what.display());
            None
        }
    }
}
/// For [`stop`].
pub fn runs(engine: &Arc<UpdateEngine>) {
    if let Some(b) = bench() {
        let _ = b.engine.set(engine.clone());
    }
}
/// What somebody put there since the start. The updater must not go on with it.
pub fn since() -> Option<PathBuf> {
    bench()?.blocked()
}
/// Why this copy does not replace itself, in words.
pub fn why() -> Option<String> {
    let what = match BENCH.get()? {
        Ok(b) => b.blocked()?,
        Err(what) => what.clone(),
    };
    Some(format!(
        "{} is in the way, so Zack does not replace itself",
        what.display()
    ))
}
/// After a download.
pub fn unpacked() {
    if let Some(b) = bench() {
        b.at.iter().for_each(|at| note(&b.base, at));
    }
}
/// A download that is cut off by the end of the process would stay for good. It gets a moment to
/// clean up behind itself.
pub fn stop() {
    let Some((b, engine)) = bench().and_then(|b| Some((b, b.engine.get()?))) else {
        return;
    };
    if b.loading() {
        engine.cancel_in_flight();
    }
    for _ in 0..20 {
        if !b.loading() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Lab(PathBuf);
    impl Lab {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("zack-bench-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn put(&self, name: &str, text: &str) -> PathBuf {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            path
        }
        fn taken(&self) -> String {
            let (dir, _lock) = take(&self.0).unwrap();
            dir.file_name().unwrap().to_str().unwrap().into()
        }
    }
    impl Drop for Lab {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Every name the updater removes or replaces, with something in it that is not from there.
    #[test]
    fn something_foreign_means_no_update_in_place() {
        for name in [
            "stage-notes/mine.txt",
            "stage-2026/mine.txt",
            "ready-photos/mine.txt",
            "ready-photos",
            ".apply-helper-notes",
            "staged-linux.json",
            "staged-bundle.json",
            "installed-linux.json",
            "installed-bundle.json",
            "installed-appimage.json",
            "apply-error.json",
            "apply-error.tmp-notes",
            "apply-timing.json",
        ] {
            let lab = Lab::new();
            assert_eq!(lab.taken(), "work-1");
            let path = lab.put(&format!("work-1/{name}"), "mine");
            let what = take(&lab.0).unwrap_err();
            assert!(path.starts_with(&what), "{name}: {}", what.display());
            assert_eq!(fs::read_to_string(path).unwrap(), "mine");
        }
        // A file where the folder would be.
        let lab = Lab::new();
        let path = lab.put("work-1", "mine");
        assert_eq!(take(&lab.0).unwrap_err(), path);
        // The one beside the installed copy counts as well.
        let lab = Lab::new();
        let (base, app) = (lab.0.join("updates"), lab.0.join("app"));
        assert!(Bench::new(&base, &app).is_ok());
        if let Some(beside) = beside(&app, &base) {
            fs::create_dir_all(beside.join("stage-notes")).unwrap();
            let what = Bench::new(&base, &app).err().unwrap();
            assert_eq!(what, beside.join("stage-notes"));
        }
    }
    /// The computer went off in the middle of a download. The next update still comes by itself, and
    /// what is left of the first one is not looked through and not removed.
    #[test]
    fn a_download_that_was_cut_off_does_not_end_updates() {
        for name in [
            "stage-1-1/update.zip",
            "stage-0.3.0-1-1/a",
            "ready-aa-1-1/a",
            ".apply-helper-1-1",
            "apply-error.tmp-7",
        ] {
            let lab = Lab::new();
            let path = lab.put(&format!("work-1/{name}"), "half");
            assert_eq!(lab.taken(), "work-2", "{name}");
            assert!(path.exists());
        }
    }
    #[test]
    fn what_the_updater_does_not_touch_is_not_in_the_way() {
        let lab = Lab::new();
        for name in ["notes.txt", "photos/stage-1/a.png", "apply.log"] {
            lab.put(&format!("work-1/{name}"), "mine");
        }
        lab.put("work-1/installed-linux.json", r#"{"version":"0.3.0"}"#);
        // The lock may hold somebody's words. It is only locked.
        let lock = lab.put("work-1.lock", "mine");
        assert_eq!(lab.taken(), "work-1");
        assert_eq!(fs::read_to_string(lock).unwrap(), "mine");
    }
    #[test]
    fn two_windows_never_share_a_folder() {
        let lab = Lab::new();
        let (one, first) = take(&lab.0).unwrap();
        let (two, _second) = take(&lab.0).unwrap();
        assert_ne!(one, two);
        drop(first);
        assert_eq!(take(&lab.0).unwrap().0, one);
    }
    /// A version that waits for a restart is used again after one, but only as it was.
    #[test]
    fn a_noted_version_is_ours_until_somebody_changes_it() {
        let lab = Lab::new();
        let work = lab.0.join("work-1");
        let ready = format!("ready-{}-{}-0", "a".repeat(64), std::process::id());
        lab.put(&format!("work-1/{ready}/app/bin/zack-app"), "new version");
        assert_eq!(lab.taken(), "work-2");
        note(&lab.0, &work);
        assert_eq!(lab.taken(), "work-1");
        let mine = lab.put(&format!("work-1/{ready}/app/note.txt"), "mine");
        // Looking once more does not make it ours.
        note(&lab.0, &work);
        assert_eq!(lab.taken(), "work-2");
        fs::remove_file(mine).unwrap();
        assert_eq!(lab.taken(), "work-1");
        lab.put(&format!("work-1/{ready}/app/bin/zack-app"), "changed");
        assert_eq!(lab.taken(), "work-2");
        // Nor does it note what another process left there.
        lab.put("work-3/ready-photos/mine.txt", "mine");
        note(&lab.0, &lab.0.join("work-3"));
        assert_ne!(look(&lab.0, &lab.0.join("work-3")), Found::Nothing);
    }
    /// The updater itself. This is what would happen to a folder Zack does not let it have.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn the_updater_sweeps_what_we_say_it_sweeps() {
        #[cfg(target_os = "linux")]
        use rune_update::linux::receipt::sweep_old_stages;
        #[cfg(target_os = "macos")]
        use rune_update::macos::receipt::sweep_old_stages;
        let lab = Lab::new();
        let work = lab.0.join("work-1");
        let lost = ["stage-notes", "ready-photos"].map(|n| lab.put(&format!("work-1/{n}/a"), "x"));
        let kept = lab.put("work-1/photos/a", "x");
        sweep_old_stages(&work, &work);
        assert!(lost.iter().all(|p| !p.exists()) && kept.exists());
        assert_eq!(lab.taken(), "work-1");
    }
}
