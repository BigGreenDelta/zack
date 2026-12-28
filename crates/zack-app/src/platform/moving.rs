//! On a Mac: a copy that runs from its disk image, or from where macOS puts a download aside, takes
//! itself to Applications, opens there and ejects the image.
use crate::state::{State, ToastAct};
use rune::Tx;
use std::path::{Path, PathBuf};
use std::process::Command;

const AWAY: &str = "This copy of Zack is not in Applications yet";
const APP: &str = "/Applications/Zack.app";
/// Beside the place, so on the same disk.
const NEW: &str = "/Applications/.zack-move";
const IMAGE: &str = "/Volumes/Zack";
pub(super) const MOVED: &str = "--moved";

fn here() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    Some(exe.ancestors().nth(3)?.to_path_buf())
}
/// Our disk image shows Applications beside the app.
fn is_image(folder: &Path) -> bool {
    std::fs::read_link(folder.join("Applications")).is_ok_and(|to| to == Path::new("/Applications"))
}
fn did(command: &mut Command) -> bool {
    command.output().is_ok_and(|o| o.status.success())
}
/// One line with one button, where the move works.
pub(super) fn offer(s: &mut State) {
    let place = here().unwrap_or_default();
    let aside = place.iter().any(|part| part == "AppTranslocation");
    let away = aside || place.parent().is_some_and(is_image);
    if away && std::fs::create_dir(NEW).is_ok_and(|()| std::fs::remove_dir(NEW).is_ok()) {
        s.say(AWAY, ToastAct::Move);
    }
}
/// The button. The window stands still for the second that it takes, and then it closes.
pub(crate) fn go(s: &mut State, tx: &mut Tx) {
    let alone = s.shell.leave.alone();
    let alone = alone.map_err(|_| "Another Zack is open. Quit it, then move this one");
    if let Err(why) = alone.and_then(|()| place()) {
        s.shell.leave.share();
        s.say(why, ToastAct::Move);
        return;
    }
    s.shell.moved = true;
    tx.quit();
}
/// Only a whole Zack that is older gives way, and in one step.
#[cfg(target_os = "macos")]
fn place() -> Result<(), &'static str> {
    use rune_update::{feed::compare_semver, macos::bundle};
    use std::cmp::Ordering::Equal;
    const STUCK: &str = "Put the Zack that is in Applications in the Trash, then move this one";
    let whole = |app| bundle::verify_bundle(app, super::APP_ID, &Default::default(), false).is_ok();
    let (new, to) = (Path::new(NEW), Path::new(APP));
    if to.symlink_metadata().is_ok() {
        let there = bundle::bundle_info(to).ok().filter(|_| whole(to));
        // `None`, no version at all, counts as older.
        if compare_semver(&there.ok_or(STUCK)?.version, super::VERSION) >= Some(Equal) {
            return Ok(());
        }
    }
    let mut copy = Command::new("/usr/bin/ditto");
    // The person allowed this copy a moment ago, so macOS does not ask again for the new one.
    let copied = did(copy.arg("--noqtn").args(here()).arg(new)) && whole(new);
    let placed = copied.then(|| bundle::swap(new, to).map_err(|_| STUCK));
    let _ = std::fs::remove_dir_all(new);
    placed.unwrap_or(Err("Zack could not be copied to Applications"))
}
#[cfg(not(target_os = "macos"))]
fn place() -> Result<(), &'static str> {
    Err("Only a Mac has Applications")
}
/// The last thing of this process. The new one waits until it is gone.
pub(super) fn open() {
    did(Command::new("/usr/bin/open").args(["-n", APP, "--args", MOVED]));
}
/// In the new copy. The system lets go of the image a moment after the old one ended.
pub(super) fn eject() {
    for _ in 0..20 {
        std::thread::sleep(std::time::Duration::from_secs(1));
        if is_image(Path::new(IMAGE)) {
            did(Command::new("/usr/bin/hdiutil").args(["detach", IMAGE]));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stick or another folder is nothing to eject.
    #[test]
    #[cfg(unix)]
    fn only_our_disk_image_is_one() {
        let dir = std::env::temp_dir().join(format!("zack-image-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        assert!(!is_image(&dir));
        let link = dir.join("Applications");
        std::os::unix::fs::symlink("/Applications", &link).unwrap();
        assert!(is_image(&dir));
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink("/tmp", &link).unwrap();
        assert!(!is_image(&dir));
        std::fs::remove_dir_all(dir).unwrap();
    }
    /// On the sign-in screen and in the workspace, until it is pressed or something else is said.
    #[test]
    fn the_line_stays_with_its_button() {
        for screen in [|| State::welcome(None, None), State::mock] {
            let mut s = screen();
            s.freeze();
            let env = rune::Env::new(true, 1.0);
            let mut rt = rune::Runtime::new(s, crate::views::view, (960.0, 600.0), env);
            rt.update(|s, tx| {
                s.say(AWAY, ToastAct::Move);
                s.arm(tx);
            });
            rt.update(|s, tx| {
                s.poll(60.0, tx);
            });
            rt.frame(60.0);
            rt.frame(61.0);
            let all = rt.elements();
            let all = all.iter().filter(|e| e.rect[1] + e.rect[3] <= 600.0);
            let all: Vec<_> = all.filter_map(|e| e.text.as_deref()).collect();
            assert!(all.contains(&AWAY) && all.contains(&"Move to Applications"));
        }
    }
}
