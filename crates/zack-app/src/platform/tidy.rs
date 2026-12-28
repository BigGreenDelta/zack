//! One Zack on this computer. After the first start in its proper place and after an update, the
//! command that came with the app moves older copies to the trash. It knows how, see `tidy.rs` in
//! `zack-cli`. Here is only when, and the line that the person reads.
use crate::signin::cli_beside;
use crate::state::{State, ToastAct};
use rune::{AppHandle, Tx};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Holds the version that tidied up last. `forget` in `zack-cli` takes it away with an uninstall and
/// when an older copy stays.
const DONE: &str = "tidied";

fn is_done(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join(DONE)).is_ok_and(|v| v == super::VERSION)
}
/// What to say, and whether the next start looks again.
fn heard(out: &[u8]) -> Option<(String, bool)> {
    let said: Value = serde_json::from_slice(out).ok()?;
    let text = said["text"].as_str()?.to_owned();
    Some((text, said["again"].as_bool()?))
}

/// In the background, and once for each version. A copy that is not where an installed one is does
/// nothing. An older Zack that did not quit gets another try at the next start.
pub(super) fn start(app: AppHandle<State>, dir: Option<PathBuf>) {
    std::thread::spawn(move || {
        let dir = dir.filter(|dir| !is_done(dir))?;
        let exe = std::env::current_exe().and_then(std::fs::canonicalize);
        let mut run = Command::new(cli_beside(&exe.ok()?)?);
        run.args(["setup", "tidy", "--json"]);
        let out = run.stdin(Stdio::null()).stderr(Stdio::null()).output();
        let (text, again) = heard(&out.ok()?.stdout)?;
        // The entry of an older version was in the way.
        #[cfg(target_os = "linux")]
        super::install::refresh(true);
        if !again && let Err(e) = super::owned::put(&dir.join(DONE), super::VERSION.as_bytes()) {
            tracing::warn!("Zack will look for older copies again: {e}");
        }
        if !text.is_empty() {
            app.update(move |s: &mut State, tx: &mut Tx| {
                s.say(text, ToastAct::None);
                s.arm(tx);
            });
        }
        Some(())
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_runs_once_for_a_version_and_only_the_command_beside_it() {
        let dir = std::env::temp_dir().join(format!("zack-tidy-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        assert!(!is_done(&dir));
        std::fs::write(dir.join(DONE), "0.0.1").unwrap();
        assert!(!is_done(&dir), "after an update it looks again");
        std::fs::write(dir.join(DONE), crate::platform::VERSION).unwrap();
        assert!(is_done(&dir));

        let exe = dir.join("bin/zack-app");
        assert_eq!(cli_beside(&exe), None);
        std::fs::write(dir.join("bin/zack"), "").unwrap();
        assert_eq!(cli_beside(&exe), Some(dir.join("bin/zack")));
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn a_command_that_fails_says_nothing() {
        assert_eq!(heard(b""), None);
        assert_eq!(heard(b"zack: no such command"), None);
        let said = heard(br#"{"text":"1 older copy","again":true}"#);
        assert_eq!(said, Some(("1 older copy".into(), true)));
    }
}
