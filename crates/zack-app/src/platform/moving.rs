//! On a Mac: a copy that runs from its disk image, or from where macOS puts a download aside, takes
//! itself to Applications, opens there and ejects the image. The command that came with it does the
//! placing, see `setup place` in `zack-cli`.
use super::leave;
use crate::state::{State, ToastAct};
use rune::{QuitReason, QuitResponse, Tx};
use std::path::{Path, PathBuf};
use std::process::Command;

const AWAY: &str = "This copy of Zack is not in Applications yet";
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
/// At the start, so before anybody signs in. Only where the move can work.
pub(super) fn offer(s: &mut State) {
    let app = here().unwrap_or_default();
    let aside = app.iter().any(|part| part == "AppTranslocation");
    let probe = format!("{APPS}/.zack-{}", uuid::Uuid::new_v4());
    let writable = || std::fs::create_dir(&probe).and_then(|()| std::fs::remove_dir(&probe));
    if (aside || app.parent().is_some_and(is_image)) && writable().is_ok() {
        let mounts = Command::new("/sbin/mount").output();
        let mounts = mounts.map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
        s.shell.away = Some(image(&app, &mounts.unwrap_or_default()).unwrap_or_default());
    }
}
/// One line with one button, whenever nothing else is said, until Zack has moved.
pub(super) fn poll(s: &mut State) -> bool {
    let quiet = s.shell.away.is_some() && s.toast.is_none() && !s.holding();
    if quiet {
        s.say(AWAY, ToastAct::Move);
    }
    quiet
}
/// The button. The window stands still for the seconds that it takes, so nobody types meanwhile.
pub(crate) fn go(s: &mut State, tx: &mut Tx) {
    if s.signing_in() {
        return s.warn("Finish or cancel the sign-in first", ToastAct::Move);
    }
    // What the end of Zack asks. Its answer keeps the button.
    if leave::quit(s, QuitReason::Update, tx) == QuitResponse::Defer {
        return s.toast.iter_mut().for_each(|t| t.act = ToastAct::Move);
    }
    if !is_there()
        && let Err(why) = place(&here().unwrap_or_default())
    {
        return s.warn(why, ToastAct::Move);
    }
    s.shell.moved = s.shell.away.take();
    tx.quit();
}
/// A whole Zack that is as new or newer stays and opens.
#[cfg(target_os = "macos")]
fn is_there() -> bool {
    use rune_update::{feed::compare_semver, macos::bundle};
    let app = Path::new(APP);
    let whole = bundle::verify_bundle(app, super::APP_ID, &Default::default(), false).is_ok();
    let version = bundle::bundle_info(app).ok().filter(|_| whole);
    version.is_some_and(|i| {
        compare_semver(&i.version, super::VERSION) >= Some(std::cmp::Ordering::Equal)
    })
}
#[cfg(not(target_os = "macos"))]
fn is_there() -> bool {
    false
}
fn place(app: &Path) -> Result<(), String> {
    let mut zack = Command::new(app.join("Contents/Resources/bin/zack"));
    let zack = zack.args(["setup", "place"]).arg(app);
    let run = zack.args(["--apps", APPS]).output().ok();
    if run.as_ref().is_some_and(|run| run.status.success()) {
        return Ok(());
    }
    let why = run.map(|run| String::from_utf8_lossy(&run.stderr).trim().to_owned());
    let why = why.filter(|why| !why.is_empty());
    Err(why.unwrap_or_else(|| "Zack could not be copied to Applications".into()))
}
/// The last thing of this process.
pub(super) fn open(image: &Path) {
    let moved = format!("{MOVED}{}", image.display());
    did(Command::new("/usr/bin/open").args(["-n", APP, "--args", &moved]));
}
fn did(command: &mut Command) {
    let _ = command.output();
}
/// In the new copy. An agent that was connected from the image starts the command there, so the
/// command here takes over first. The system lets go of the image a moment after the old copy ended.
pub(super) fn arrive() {
    let image = std::env::args().find_map(|a| Some(PathBuf::from(a.strip_prefix(MOVED)?)));
    let Some(image) = image else { return };
    std::thread::spawn(move || {
        if let Some(zack) = crate::signin::cli() {
            did(Command::new(zack).arg("doctor"));
        }
        for _ in (0..20).take_while(|_| is_image(&image)) {
            did(Command::new("/usr/bin/hdiutil").arg("detach").arg(&image));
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
    /// On every screen, also on the one that a sign-in or the sample brings, and after every other
    /// message.
    #[test]
    fn the_line_stays_with_its_button() {
        for screen in [|| State::welcome(None, None), State::mock] {
            let mut s = screen();
            s.freeze();
            s.shell.away = Some(PathBuf::new());
            let env = rune::Env::new(true, 1.0);
            let mut rt = rune::Runtime::new(s, crate::views::view, (960.0, 600.0), env);
            let mut now = 0.0;
            let others: [fn(&mut State); 3] = [
                |_| {},
                |s| s.say("Else", ToastAct::None),
                |s| s.apply(Act::Sample),
            ];
            for other in others {
                rt.update(|s, tx| {
                    other(s);
                    super::super::poll(s, now, tx);
                    s.arm(tx);
                });
                // Later than every message stays.
                rt.update(|s, tx| {
                    s.poll(f64::MAX, tx);
                    super::super::poll(s, now, tx);
                });
                now += 60.0;
                rt.frame(now);
                rt.frame(now + 1.0);
                let all = rt.elements();
                let all = all.iter().filter(|e| e.rect[1] + e.rect[3] <= 600.0);
                let all: Vec<_> = all.filter_map(|e| e.text.as_deref()).collect();
                assert!(all.contains(&AWAY) && all.contains(&"Move to Applications"));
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
        // No command is where this test runs, so that is how far it gets.
        let end = ("Zack could not be copied to Applications", true);
        assert_eq!(said(&s), Some(end));
        assert!(s.shell.moved.is_none() && s.draft.title.text == "Mine too");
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
    fn a_sign_in_on_its_way_comes_first() {
        let (mut s, mut tx) = (State::welcome(None, None), Tx::default());
        s.welcome.as_mut().unwrap().step = crate::signin::Step::Agents(vec![], None);
        go(&mut s, &mut tx);
        let why = "Finish or cancel the sign-in first";
        assert_eq!(said(&s), Some((why, true)));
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
        let none = "Zack could not be copied to Applications";
        assert_eq!(answer("exit 1"), Err(none.into()));
        std::fs::remove_dir_all(app).unwrap();
    }
}
