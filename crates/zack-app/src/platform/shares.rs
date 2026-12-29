//! The folders that this computer hands out. `zack share` in `zack-cli` puts them on a list, and the
//! app shows them with a Stop as long as they are open.
use crate::signin;
use crate::state::State;
use rune::{AppHandle, Tx};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use zack_proto::Time;

const EVERY: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shared {
    /// The sign-in of the command that it belongs to.
    pub profile: String,
    pub folder: String,
}
#[derive(serde::Deserialize)]
struct List {
    folders: Vec<One>,
}
#[derive(serde::Deserialize)]
struct One {
    path: String,
    until: Time,
}
/// Those that are open now, in the private folder of Zack.
fn open(root: &Path, now: Time) -> Vec<Shared> {
    let profiles = std::fs::read_dir(root.join("profiles"));
    let mut all = vec![];
    for profile in profiles.into_iter().flatten().flatten() {
        let Ok(text) = std::fs::read(profile.path().join("shares/folders.json")) else {
            continue;
        };
        let list = serde_json::from_slice::<List>(&text).ok();
        let folders = list.into_iter().flat_map(|list| list.folders);
        all.extend(folders.filter(|one| one.until > now).map(|one| Shared {
            profile: profile.file_name().to_string_lossy().into_owned(),
            folder: one.path,
        }));
    }
    all.sort_by(|a, b| a.folder.cmp(&b.folder));
    all
}
pub(super) fn start(app: AppHandle<State>) {
    let Some(root) = signin::root(|name| std::env::var_os(name)) else {
        return;
    };
    std::thread::spawn(move || {
        let mut shown = vec![];
        loop {
            let now = open(&root, Time::from(std::time::SystemTime::now()));
            if now != shown {
                shown.clone_from(&now);
                app.update(move |s: &mut State, _: &mut Tx| s.shell.shared = now);
            }
            std::thread::sleep(EVERY);
        }
    });
}
/// Asks the command to stop it. The error is for the person.
pub(crate) fn stop(one: &Shared) -> Result<(), String> {
    let by_hand = || "Did not stop. Run zack share --stop in a terminal.".to_owned();
    let cli = signin::cli().ok_or_else(by_hand)?;
    let mut run = signin::behind(cli);
    run.args(["--profile", &one.profile, "share", "--stop", "--"]);
    let quiet = run.arg(&one.folder).stdin(Stdio::null());
    let done = quiet.stdout(Stdio::null()).stderr(Stdio::null()).status();
    match done.is_ok_and(|status| status.success()) {
        true => Ok(()),
        false => Err(by_hand()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_folders_that_are_open_now_are_shown() {
        let root = std::env::temp_dir().join(format!("zack-shares-{}", uuid::Uuid::new_v4()));
        let shares = root.join("profiles/one/shares");
        std::fs::create_dir_all(&shares).unwrap();
        std::fs::create_dir_all(root.join("profiles/two")).unwrap();
        let list = r#"{"folders":[
            {"path":"/home/ada/Old","until":"2026-01-01T00:00:00Z"},
            {"path":"/home/ada/Contracts","until":"2026-01-09T00:00:00Z"}]}"#;
        std::fs::write(shares.join("folders.json"), list).unwrap();
        let now = "2026-01-02T00:00:00Z".parse().unwrap();
        let one = Shared {
            profile: "one".into(),
            folder: "/home/ada/Contracts".into(),
        };
        assert_eq!(open(&root, now), [one]);
        assert!(open(&root.join("nothing"), now).is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }
}
