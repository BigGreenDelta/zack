//! The part of `tidy.rs` that only macOS can answer or do.
use super::{IDS, answer};
use crate::door::trash::Seen;
use serde_json::Value;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

const TOOL: &str = "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";
/// Folders that macOS guards, with the right that opens each.
const GUARDED: [(&str, &str); 3] = [
    ("Downloads", "kTCCServiceSystemPolicyDownloadsFolder"),
    ("Desktop", "kTCCServiceSystemPolicyDesktopFolder"),
    ("Documents", "kTCCServiceSystemPolicyDocumentsFolder"),
];
const EVERYTHING: &str = "kTCCServiceSystemPolicyAllFiles";

fn ask(limit: u64, verb: &str, args: &[&str]) -> Option<Value> {
    let mut script = Command::new("osascript");
    script.args(["-l", "JavaScript", "-e", include_str!("mac.js"), verb]);
    let said = answer(script.args(args), Duration::from_secs(limit))?;
    serde_json::from_str(&said).ok()
}
fn text(path: &Path) -> &str {
    path.to_str().unwrap_or_default()
}

pub struct Looked {
    /// What Spotlight and LaunchServices know by the identifier.
    pub known: Vec<PathBuf>,
    pub open: Vec<PathBuf>,
    /// Places where the person would have to answer a question first.
    pub closed: Vec<(&'static str, PathBuf)>,
}
pub fn look(home: &Path) -> Looked {
    let query = IDS.map(|id| format!("kMDItemCFBundleIdentifier == '{id}'"));
    // At the same time, because each of them takes a moment.
    let (known, found, allowed) = std::thread::scope(|scope| {
        let known = scope.spawn(|| ask(2, "known", &IDS));
        let mut mdfind = Command::new("mdfind");
        mdfind.arg(query.join(" || "));
        let found = scope.spawn(move || answer(&mut mdfind, Duration::from_secs(2)));
        let rights = [GUARDED[0].1, GUARDED[1].1, GUARDED[2].1, EVERYTHING];
        let allowed = ask(2, "allowed", &rights);
        (known.join(), found.join(), allowed)
    });
    let found = found.ok().flatten().unwrap_or_default();
    let mut all: BTreeSet<PathBuf> = found.lines().map(PathBuf::from).collect();
    let known = known.ok().flatten();
    let known = known.iter().filter_map(Value::as_array).flatten();
    all.extend(known.filter_map(Value::as_str).map(PathBuf::from));
    let yes = |n: usize| allowed.as_ref().is_some_and(|all| all[n] == true);
    let places = GUARDED.iter().enumerate();
    let (open, closed): (Vec<_>, Vec<_>) = places
        .map(|(n, (name, _))| (n, *name, home.join(name)))
        .partition(|(n, ..)| yes(*n) || yes(GUARDED.len()));
    Looked {
        known: all.into_iter().collect(),
        // Nobody keeps apps in Documents, so only what the system knows there counts.
        open: open.into_iter().filter(|p| p.0 < 2).map(|p| p.2).collect(),
        closed: closed
            .into_iter()
            .map(|(_, name, dir)| (name, dir))
            .collect(),
    }
}
/// Every process of this computer with its program. `None`: nobody can tell.
pub fn running() -> Option<Vec<(u32, PathBuf)>> {
    processes(Command::new("ps").args(["-axww", "-o", "pid=", "-o", "comm="]))
}
pub fn processes(ps: &mut Command) -> Option<Vec<(u32, PathBuf)>> {
    let all = answer(ps, Duration::from_secs(2));
    let all = all.filter(|all| !all.trim().is_empty())?;
    let one = |line: &str| {
        let (pid, program) = line.trim().split_once(' ')?;
        Some((pid.parse().ok()?, PathBuf::from(program.trim())))
    };
    Some(all.lines().filter_map(one).collect())
}
pub fn quit<'a>(pids: impl Iterator<Item = &'a u32>) {
    let pids: Vec<String> = pids.map(u32::to_string).collect();
    let pids: Vec<&str> = pids.iter().map(String::as_str).collect();
    let _ = ask(5, "quit", &pids);
}
/// The script looks again whether it is the same thing, because it takes a moment to start.
pub fn trash(old: &Seen) -> Result<(), String> {
    old.is_still().map_err(|e| e.to_string())?;
    let args = [text(&old.path), &old.inode().to_string()];
    let why = ask(20, "trash", &args).ok_or("macOS did not answer")?;
    match why.as_str() {
        None => Ok(()),
        Some(why) => Err(why.trim_end_matches('.').into()),
    }
}
/// The Dock and `zack://` lead to the app that stays.
pub fn point(stays: &Path, gone: &BTreeSet<PathBuf>) {
    let limit = Duration::from_secs(5);
    let apps = gone
        .iter()
        .filter(|p| p.extension().is_some_and(|x| x == "app"));
    let apps: Vec<&str> = apps.map(|p| text(p)).collect();
    if apps.is_empty() {
        return;
    }
    for app in apps.iter().filter(|app| Path::new(app) != stays) {
        let _ = answer(Command::new(TOOL).arg("-u").arg(app), limit);
    }
    let changed = ask(5, "dock", &[&[text(stays)], &*apps].concat());
    if changed.is_some_and(|n| n.as_u64() > Some(0)) {
        // It reads its list only when it starts, and macOS starts it again at once.
        let _ = answer(Command::new("killall").arg("Dock"), limit);
    }
}
