//! The part of `tidy.rs` that is different on a Linux desktop.
use super::{APPS, answer, entries, name};
use crate::door::trash::{Seen, give};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

fn folder(home: &Path, name: &str, usual: &str) -> PathBuf {
    let set = env::var_os(name).map(PathBuf::from);
    set.filter(|dir| dir.is_absolute())
        .unwrap_or_else(|| home.join(usual))
}
pub fn data(home: &Path) -> PathBuf {
    folder(home, "XDG_DATA_HOME", ".local/share")
}
/// Where people unpack things. The names of these folders are in the person's language.
pub fn places(home: &Path) -> Vec<PathBuf> {
    let config = folder(home, "XDG_CONFIG_HOME", ".config");
    let list = fs::read_to_string(config.join("user-dirs.dirs")).unwrap_or_default();
    let named = |key: &str, usual: &str| {
        let line = list.lines().find_map(|l| l.trim().strip_prefix(key));
        let dir = line.map(|l| {
            l.trim_matches('"')
                .replace("$HOME", &home.to_string_lossy())
        });
        let dir = dir.map(PathBuf::from).filter(|dir| dir.is_absolute());
        dir.unwrap_or_else(|| home.join(usual))
    };
    vec![
        named("XDG_DOWNLOAD_DIR=", "Downloads"),
        named("XDG_DESKTOP_DIR=", "Desktop"),
        home.join("opt"),
        home.to_path_buf(),
    ]
}
/// Every process with its program. One of Zack's whose place nobody may read has only a name.
pub fn running() -> Option<Vec<(u32, PathBuf)>> {
    fs::read_dir("/proc").ok()?;
    let one = |dir: &PathBuf| {
        let pid = name(dir).parse().ok()?;
        let exe = fs::read_link(dir.join("exe")).ok();
        let named = || {
            let name = fs::read_to_string(dir.join("comm")).ok()?;
            APPS.contains(&name.trim()).then(|| name.trim().into())
        };
        Some((pid, exe.or_else(named)?))
    };
    Some(entries(Path::new("/proc")).iter().filter_map(one).collect())
}
pub fn trash(home: &Path, old: &Seen, from: &Path) -> io::Result<()> {
    let mut date = Command::new("date");
    let now = answer(date.arg("+%Y-%m-%dT%H:%M:%S"), Duration::from_secs(2));
    give(&data(home), old, from, now.unwrap_or_default().trim())
}
