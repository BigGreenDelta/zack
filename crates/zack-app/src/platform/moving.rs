//! On a Mac: a copy that runs from its disk image, or from where macOS puts a download aside, connects
//! nobody, because an agent would remember a place that goes away. It takes itself to Applications,
//! opens there and ejects the image. The command that came with it does the placing, see `setup place`
//! in `zack-cli`.
use super::leave;
use crate::state::{State, ToastAct};
use rune::{QuitReason, QuitResponse, Tx};
use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) const AWAY: &str = "This copy of Zack is not in Applications yet";
const STUCK: &str = "Applications is locked. Drag Zack to a folder of your own and open it there";
const APPS: &str = "/Applications";
const APP: &str = "/Applications/Zack.app";
/// With the disk image to eject, if there is one.
const MOVED: &str = "--moved=";

fn here() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    Some(exe.ancestors().nth(3)?.into())
}
/// Our disk image shows Applications beside the app.
fn is_image(folder: &Path) -> bool {
    std::fs::read_link(folder.join("Applications")).is_ok_and(|to| to == Path::new(APPS))
}
/// The image that `app` comes from. A copy that macOS put aside runs from a mount of its own, and
/// `mounts` names what that one shows.
fn image(app: &Path, mounts: &str) -> Option<PathBuf> {
    let shown = |line: &str| {
        let (from, to) = line.split_once(" on ")?;
        app.starts_with(to.rsplit_once(" (")?.0)
            .then(|| PathBuf::from(from))
    };
    let all = mounts.lines().filter_map(shown).chain([app.into()]);
    all.filter_map(|app| Some(app.parent()?.to_path_buf()))
        .find(|folder| is_image(folder))
}
/// At the start: whether this copy has to go somewhere else first.
pub(super) fn look(s: &mut State) {
    let app = here().unwrap_or_default();
    let aside = app.iter().any(|part| part == "AppTranslocation");
    if aside || app.parent().is_some_and(is_image) {
        let mounts = Command::new("/sbin/mount").output();
        let mounts = mounts.map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
        s.shell.away = Some(image(&app, &mounts.unwrap_or_default()).unwrap_or_default());
    }
}
/// One line with one button over a workspace, whenever nothing else is said, until Zack has moved.
pub(super) fn poll(s: &mut State) -> bool {
    if s.shell.away.is_none() || s.welcome.is_some() || s.toast.is_some() || s.holding() {
        return false;
    }
    s.say(AWAY, ToastAct::Move);
    true
}
/// The button. The window stands still for the seconds that it takes, so nobody types meanwhile.
pub(crate) fn go(s: &mut State, tx: &mut Tx) {
    // What the end of Zack asks. Its answer keeps the button.
    if leave::quit(s, QuitReason::Update, tx) == QuitResponse::Defer {
        return s.toast.iter_mut().for_each(|t| t.act = ToastAct::Move);
    }
    let probe = format!("{APPS}/.zack-{}", uuid::Uuid::new_v4());
    let writable = || std::fs::create_dir(&probe).and_then(|()| std::fs::remove_dir(&probe));
    let done = match is_there() {
        true => Ok(()),
        false if writable().is_err() => Err(STUCK.into()),
        false => place(&here().unwrap_or_default()),
    };
    if let Err(why) = done {
        return s.warn(why, ToastAct::None);
    }
    s.shell.moved = true;
    tx.quit();
}
/// A whole Zack that is as new or newer stays and opens.
#[cfg(target_os = "macos")]
fn is_there() -> bool {
    use rune_update::{feed::compare_semver, macos::bundle};
    let app = Path::new(APP);
    let whole = bundle::verify_bundle(app, super::APP_ID, &Default::default(), false).is_ok();
    let new = |v: &str| compare_semver(v, super::VERSION).is_some_and(std::cmp::Ordering::is_ge);
    whole && bundle::bundle_info(app).is_ok_and(|info| new(&info.version))
}
#[cfg(not(target_os = "macos"))]
fn is_there() -> bool {
    false
}
fn place(app: &Path) -> Result<(), String> {
    let mut zack = Command::new(app.join("Contents/Resources/bin/zack"));
    let zack = zack.args(["setup", "place"]).arg(app);
    match zack.args(["--apps", APPS]).output() {
        Ok(run) if run.status.success() => Ok(()),
        Ok(run) => Err(String::from_utf8_lossy(&run.stderr).trim().into()),
        Err(e) => Err(format!("Zack could not be copied to Applications: {e}")),
    }
}
/// The last thing of this process. The new one gets the address that is in the field.
pub(super) fn open(s: &State) {
    if let Some(image) = s.shell.away.as_ref().filter(|_| s.shell.moved) {
        let link = crate::sync::canonical_origin(&s.server.text).ok();
        let link = link.map(|origin| format!("zack://connect?url={origin}"));
        let moved = format!("{MOVED}{}", image.display());
        let mut open = Command::new("/usr/bin/open");
        let open = open.args(["-n", "-a", APP]).args(link);
        let _ = open.args(["--args", &moved]).output();
    }
}
/// In the new copy. The system lets go of the image a moment after the old one ended.
pub(super) fn arrive() {
    let image = std::env::args().find_map(|a| Some(PathBuf::from(a.strip_prefix(MOVED)?)));
    let Some(image) = image else { return };
    std::thread::spawn(move || {
        for _ in (0..20).take_while(|_| is_image(&image)) {
            let mut eject = Command::new("/usr/bin/hdiutil");
            let _ = eject.arg("detach").arg(&image).output();
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Act;
    use rune::TextEdit;

    #[cfg(unix)]
    fn folder() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zack-image-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        dir
    }
    fn said(s: &State) -> Option<(&str, bool)> {
        let t = s.toast.as_ref()?;
        Some((&t.text, t.act == ToastAct::Move))
    }

    /// A stick, another folder or the image of another Zack is nothing to eject.
    #[test]
    #[cfg(unix)]
    fn only_the_disk_image_that_it_came_from_is_ejected() {
        use std::os::unix::fs::symlink;
        let (dir, other) = (folder(), folder());
        let aside = Path::new("/private/var/folders/x/T/AppTranslocation/7F-1/d/Zack.app");
        let mounts = format!(
            "/dev/disk3s1s1 on / (apfs, sealed, local)\n\
             /dev/disk5s1 on {other} (hfs, local)\n\
             {other}/Zack.app on /private/var/folders/x/T/AppTranslocation/9A-2 (nullfs, local)\n\
             {dir}/Zack.app on /private/var/folders/x/T/AppTranslocation/7F-1 (nullfs, local)\n",
            dir = dir.display(),
            other = other.display(),
        );
        let both = |to: Option<&Path>| {
            assert_eq!(image(&dir.join("Zack.app"), &mounts).as_deref(), to);
            assert_eq!(image(aside, &mounts).as_deref(), to);
        };
        symlink("/Applications", other.join("Applications")).unwrap();
        both(None);
        symlink("/tmp", dir.join("Applications")).unwrap();
        both(None);
        std::fs::remove_file(dir.join("Applications")).unwrap();
        symlink("/Applications", dir.join("Applications")).unwrap();
        both(Some(&dir));
        std::fs::remove_dir_all(dir).unwrap();
        std::fs::remove_dir_all(other).unwrap();
    }
    type Screen = rune::Runtime<State>;
    /// Not from its place, in a window.
    fn away(mut s: State) -> Screen {
        s.freeze();
        s.shell.away = Some(PathBuf::new());
        let env = rune::Env::new(true, 1.0);
        rune::Runtime::new(s, crate::views::view, (960.0, 600.0), env)
    }
    /// What can be read a minute after the last look.
    fn read(rt: &mut Screen, now: &mut f64) -> Vec<String> {
        // Later than every message stays.
        rt.update(|s, tx| {
            s.poll(f64::MAX, tx);
            super::super::poll(s, 0.0, tx);
        });
        *now += 60.0;
        rt.frame(*now);
        rt.frame(*now + 1.0);
        let all = rt.elements();
        let all = all.iter().filter(|e| e.rect[1] + e.rect[3] <= 600.0);
        all.filter_map(|e| e.text.clone()).collect()
    }
    fn count(all: &[String], text: &str) -> usize {
        all.iter().filter(|t| *t == text).count()
    }
    const BUTTON: &str = "Move to Applications";

    /// Also after another message, and on the sample.
    #[test]
    fn the_line_stays_with_its_button() {
        let mut rt = away(State::mock());
        let others: [fn(&mut State); 3] = [
            |_| {},
            |s| s.say("Else", ToastAct::None),
            |s| s.apply(Act::Sample),
        ];
        let mut now = 0.0;
        for other in others {
            rt.update(|s, tx| {
                other(s);
                s.arm(tx);
            });
            let all = read(&mut rt, &mut now);
            assert_eq!((count(&all, AWAY), count(&all, BUTTON)), (1, 1), "{all:?}");
        }
    }
    /// An agent would remember a path into the image. So nothing there leads to a sign-in, and the move
    /// stands where the sign-in and the prompt for agents are.
    #[test]
    fn nobody_is_connected_before_the_move() {
        for origin in [None, Some("http://127.0.0.1:1".into())] {
            let mut rt = away(State::welcome(origin, None));
            let mut now = 0.0;
            for _ in 0..2 {
                let all = read(&mut rt, &mut now);
                assert_eq!((count(&all, AWAY), count(&all, BUTTON)), (1, 1), "{all:?}");
                for way in ["Sign in", "Try again", "Use another server"] {
                    assert_eq!(count(&all, way), 0, "{way}");
                }
                assert_eq!(count(&all, "Look around with sample data"), 1);
                // Return in the field of the address.
                rt.update(|s, tx| {
                    s.server = TextEdit::new("http://127.0.0.1:1");
                    s.run(Act::SignIn, tx);
                    let step = &s.welcome.as_ref().unwrap().step;
                    assert_eq!(step, &crate::signin::Step::Failed(AWAY.into()));
                    assert_eq!(s.server.text, "http://127.0.0.1:1", "for the next copy");
                });
            }
        }
        let mut rt = away(State::mock());
        rt.update(|s, tx| s.run(Act::Go(crate::state::Screen::Agents), tx));
        let all = read(&mut rt, &mut 0.0);
        assert_eq!((count(&all, AWAY), count(&all, BUTTON)), (1, 1), "{all:?}");
        assert_eq!(count(&all, "Connect an agent"), 0);
        rt.update(|s, tx| s.run(Act::Palette, tx));
        rt.update(|s, _| s.query = TextEdit::new("connect prompt"));
        let all = read(&mut rt, &mut 60.0);
        assert_eq!(count(&all, "Copy connect prompt"), 0, "{all:?}");
    }
    /// The new copy gets what is in the field, so a look at the sample first may not empty it.
    #[test]
    fn the_address_of_a_link_outlives_the_sample() {
        for away in [true, false] {
            let (mut s, mut tx) = (State::welcome(None, None), Tx::default());
            s.shell.away = away.then(PathBuf::new);
            let link = "zack://connect?url=https%3A%2F%2Fzack.example";
            crate::platform::links::opened(&mut s, link, &mut tx);
            for act in [Act::Sample, Act::ResetDemo] {
                s.run(act, &mut tx);
                let kept = if away { "https://zack.example" } else { "" };
                assert_eq!(s.server.text, kept, "{away}");
            }
        }
    }
    /// The move ends this Zack, so it asks what the end asks, before anything is placed.
    #[test]
    fn unsent_text_stops_the_move_once() {
        let (mut s, mut tx) = (State::mock(), Tx::default());
        s.run(Act::New("Mine".into()), &mut tx);
        go(&mut s, &mut tx);
        let (text, button) = said(&s).unwrap();
        assert!(text.contains("new issue is not sent") && button, "{text}");
        s.draft.title = TextEdit::new("Mine too");
        go(&mut s, &mut tx);
        assert!(
            said(&s).unwrap().0.contains("not sent"),
            "it is another text"
        );
        go(&mut s, &mut tx);
        // There is no such folder where this test runs, so that is how far it gets.
        assert_eq!(said(&s), Some((STUCK, false)));
        assert!(!s.shell.moved && s.draft.title.text == "Mine too");
    }
    /// A dialog with text that was kept says so itself. Any message would end that.
    #[test]
    fn the_line_waits_for_a_dialog_with_kept_text() {
        let (mut s, mut tx) = (State::mock(), Tx::default());
        s.shell.away = Some(PathBuf::new());
        s.run(Act::New("Mine".into()), &mut tx);
        s.run(Act::CloseOverlay, &mut tx);
        s.run(Act::New(String::new()), &mut tx);
        s.toast = None;
        assert!(s.holding() && !poll(&mut s));
        assert!(s.holding() && s.toast.is_none());
        s.run(Act::CloseOverlay, &mut tx);
        s.toast = None;
        assert!(poll(&mut s));
        assert_eq!(said(&s), Some((AWAY, true)));
    }
    #[test]
    #[cfg(unix)]
    fn the_command_that_came_with_it_does_the_placing() {
        use std::os::unix::fs::PermissionsExt;
        let app = folder();
        let bin = app.join("Contents/Resources/bin");
        std::fs::create_dir_all(&bin).unwrap();
        let answer = |script: &str| {
            let zack = bin.join("zack");
            // Written elsewhere first: a program that is open for writing does not start.
            std::fs::write(bin.join("new"), format!("#!/bin/sh\n{script}\n")).unwrap();
            std::fs::set_permissions(bin.join("new"), PermissionsExt::from_mode(0o755)).unwrap();
            std::fs::rename(bin.join("new"), zack).unwrap();
            place(&app)
        };
        let line = format!("setup place {} --apps /Applications", app.display());
        assert_eq!(answer(&format!("[ \"$*\" = '{line}' ]")), Ok(()));
        let why = "/Applications/Zack.app is another app";
        assert_eq!(
            answer(&format!("echo '{why}' >&2; exit 1")),
            Err(why.into())
        );
        std::fs::remove_dir_all(&app).unwrap();
        let none = "Zack could not be copied to Applications: ";
        assert!(place(&app).unwrap_err().starts_with(none));
    }
}
