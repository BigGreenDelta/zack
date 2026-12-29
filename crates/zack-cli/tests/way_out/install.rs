//! What `install.sh` puts in its place with the real command, and how it takes that back.
use super::{
    CLIENTS, CODEX, CURSOR, HERMES, OPENCODE, SETTINGS, chmod,
    home::{COMMAND, Life, Step, VIEWER, plist, seal},
    mode,
};
use std::{
    fs,
    os::unix::fs::{MetadataExt, symlink},
    path::Path,
    process::Command,
};

const APP: &str = "apps/Zack.app";
impl Life {
    fn left(&self) -> Vec<String> {
        let tree = super::home::tree(&self.home);
        tree.into_keys()
            .filter(|p| !["", "apps"].contains(&p.as_str()))
            .collect()
    }
    fn ok(&mut self, args: &[&str]) -> String {
        self.said.clear();
        assert!(self.script(args), "{}", self.story);
        self.said.clone()
    }
    fn no(&mut self, args: &[&str]) -> String {
        self.said.clear();
        assert!(!self.script(args), "{}", self.story);
        self.said.clone()
    }
}

#[test]
fn an_install_is_an_update_in_place_and_leaves_nothing_behind() {
    for system in ["Linux", "Darwin"] {
        let mut life = Life::new(system, &[]);
        let said = life.ok(&[]);
        assert!(
            said.contains("New terminals know the zack command"),
            "{said}"
        );
        let once = super::home::tree(&life.home);
        let command = life.home.join(COMMAND);
        if system == "Darwin" {
            let app = life.home.join(APP);
            let target = app.join("Contents/Resources/bin/zack");
            assert_eq!(fs::read_link(&command).unwrap(), target);
            assert!(said.starts_with("Zack is in "), "{said}");
        } else {
            let program = fs::read_link(life.home.join(VIEWER)).unwrap();
            let target = program.with_file_name("zack");
            assert_eq!(fs::read_link(&command).unwrap(), target);
            assert_eq!(mode(&fs::canonicalize(&command).unwrap()), 0o755);
            assert!(life.home.join(VIEWER).is_file(), "{said}");
        }
        let root = life.home.join(".config/zack");
        assert_eq!((mode(&root), mode(&root.join("server"))), (0o700, 0o600));
        life.ok(&[]);
        assert_eq!(super::home::tree(&life.home), once, "the same again");
        assert!(life.ok(&["--uninstall"]).ends_with("Zack is removed\n"));
        assert!(life.left().is_empty(), "{:?}", life.left());
    }
}

/// The app's own folder may hold edits that never left this computer. The person decides.
#[test]
fn the_files_of_the_app_stay_and_are_named() {
    for (system, data) in [
        ("Linux", ".local/share/zack-app"),
        ("Darwin", "Library/Application Support/zack-app"),
    ] {
        let mut life = Life::new(system, &[]);
        life.ok(&[]);
        let data = life.home.join(data);
        fs::create_dir_all(&data).unwrap();
        for name in ["aa.sqlite3", "theme", "tidied"] {
            fs::write(data.join(name), "x").unwrap();
        }
        // The second time nothing else is there, and that is no fault.
        for _ in 0..2 {
            let said = life.ok(&["--uninstall"]);
            let line = format!("stay in {}. Delete", data.display());
            assert!(said.contains(&line), "{said}");
            // When the same version comes back, it has to make its command again.
            assert!(!data.join("tidied").exists());
        }
        assert_eq!(fs::read_dir(&data).unwrap().count(), 2);
    }
}

#[test]
fn what_cannot_be_changed_is_named_and_a_second_try_finishes() {
    // A read-only shell profile. The install goes on without it.
    let mut life = Life::new("Linux", &[(".profile", "umask 077\n".into())]);
    let profile = life.home.join(".profile");
    chmod(&profile, 0o444);
    let said = life.ok(&[]);
    let line = format!("{} stays as it is", profile.display());
    assert!(said.contains(&line), "{said}");
    assert_eq!(life.read(".profile"), "umask 077\n");
    // It became read-only later. The command waits until it can finish.
    chmod(&profile, 0o644);
    life.ok(&[]);
    let with = life.read(".profile");
    chmod(&profile, 0o444);
    let said = life.no(&["--uninstall"]);
    assert!(said.contains(&*profile.to_string_lossy()), "{said}");
    assert_eq!(life.read(".profile"), with);
    assert!(life.home.join(COMMAND).exists());
    chmod(&profile, 0o644);
    life.ok(&["--uninstall"]);
    assert_eq!(life.left(), [".profile"]);

    // A client file that cannot be changed keeps everything, or nobody could finish.
    let mut life = Life::new("Darwin", &[(CURSOR, "{}".into())]);
    life.ok(&[]);
    life.step(&Step::Connect);
    let cursor = life.home.join(CURSOR);
    chmod(&cursor, 0o444);
    let said = life.no(&["--uninstall"]);
    assert!(said.contains("Cursor still has its Zack entry."), "{said}");
    assert!(life.home.join(APP).exists() && life.home.join(COMMAND).exists());
    chmod(&cursor, 0o644);
    // So does an app in a folder that cannot be changed.
    let apps = life.home.join("apps");
    chmod(&apps, 0o555);
    let said = life.no(&["--uninstall"]);
    assert!(said.contains(APP), "{said}");
    assert!(life.home.join(APP).join("Contents/Info.plist").exists());
    chmod(&apps, 0o755);
    life.ok(&["--uninstall"]);
    assert_eq!(life.left(), [".cursor", CURSOR]);

    // And the command in one. It is not gone, so nobody says that it is.
    for system in ["Linux", "Darwin"] {
        let mut life = Life::new(system, &[]);
        life.ok(&[]);
        let bin = life.home.join(".local/bin");
        chmod(&bin, 0o555);
        let said = life.no(&["--uninstall"]);
        assert!(said.contains(COMMAND), "{said}");
        assert!(!said.contains("Zack is removed"), "{said}");
        // The link still leads to its app, so the second try needs no new installation.
        assert!(life.home.join(COMMAND).exists(), "{said}");
        chmod(&bin, 0o755);
        life.ok(&["--uninstall"]);
        assert!(life.left().is_empty(), "{:?}", life.left());
    }
}

/// The app takes away what only it knows. What it says about that reaches the person, and as long as
/// it fails everything is there for another try.
#[test]
fn the_app_says_what_stays_and_why_it_cannot_go() {
    let mut life = Life::new("Linux", &[]);
    life.ok(&[]);
    let before = super::home::tree(&life.home);
    let refuse = life.home.join("refuse");
    fs::write(
        &refuse,
        "zack-app: Zack is being installed or removed already\n",
    )
    .unwrap();
    let said = life.no(&["--uninstall"]);
    assert!(said.contains("removed already"), "{said}");
    assert!(!said.contains("Zack is removed"), "{said}");
    fs::remove_file(&refuse).unwrap();
    let after = super::home::tree(&life.home);
    for path in [COMMAND, VIEWER, ".config/zack/receipt.json"] {
        assert!(life.home.join(path).exists(), "{path}");
        assert!(before.contains_key(path) && after.contains_key(path));
    }
    // A menu entry that the person changed.
    let says = life.home.join("says");
    fs::write(
        &says,
        "Your own version of the menu entry stays\nThe app is gone.\n",
    )
    .unwrap();
    let said = life.ok(&["--uninstall"]);
    assert!(said.contains("menu entry stays\n"), "{said}");
    assert!(!said.contains("The app is gone"), "{said}");
    assert!(!said.contains("Zack is removed"), "{said}");
    assert!(said.ends_with("What is named above stays\n"), "{said}");
    fs::remove_file(&says).unwrap();
    assert!(life.left().is_empty(), "{:?}", life.left());
}

#[test]
fn an_app_that_cannot_be_unpacked_says_why() {
    let mut life = Life::new("Darwin", &[]);
    let full = life.home.join("full");
    fs::write(&full, "").unwrap();
    let said = life.no(&[]);
    assert!(
        said.contains("could not be unpacked. ditto: No space left"),
        "{said}"
    );
    fs::remove_file(&full).unwrap();
    assert!(life.left().is_empty(), "{:?}", life.left());
}

/// Without its program nobody can take the rest of the app away.
#[test]
fn an_app_without_its_program_is_not_called_removed() {
    let mut life = Life::new("Linux", &[]);
    life.ok(&[]);
    let program = fs::read_link(life.home.join(VIEWER)).unwrap();
    let root = program.ancestors().nth(2).unwrap();
    let list = |links: serde_json::Value| {
        serde_json::json!({ "product": "io.github.duozokker.zack", "root": root,
            "files": { "bin/zack-app": "0" }, "links": links })
        .to_string()
    };
    fs::write(root.join("zack-files.json"), list(serde_json::json!({}))).unwrap();
    fs::remove_file(&program).unwrap();
    let said = life.no(&["--uninstall"]);
    assert!(said.contains("Install Zack again"), "{said}");
    life.ok(&[]);
    life.ok(&["--uninstall"]);
    assert!(life.left().is_empty(), "{:?}", life.left());
}

/// A link of the same name to the same place was made by somebody, unless a list says that it is ours.
#[test]
fn a_link_to_the_app_that_was_there_before_is_not_zacks() {
    for listed in [false, true] {
        let mut life = Life::new("Linux", &[]);
        let (link, root) = (
            life.home.join(VIEWER),
            life.home.join(".local/lib/zack-app/app"),
        );
        let program = root.join("bin/zack-app");
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        symlink(&program, &link).unwrap();
        if listed {
            // Somebody installed the app by hand.
            fs::create_dir_all(&root).unwrap();
            let list = serde_json::json!({ "product": "io.github.duozokker.zack", "root": root,
                "files": {}, "links": { link.to_str().unwrap(): program } });
            fs::write(root.join("zack-files.json"), list.to_string()).unwrap();
            life.ok(&[]);
            life.ok(&["--uninstall"]);
            assert!(!link.is_symlink());
            continue;
        }
        let said = life.no(&[]);
        assert!(
            said.contains(VIEWER) && said.contains("Move it away"),
            "{said}"
        );
        assert_eq!(fs::read_link(&link).unwrap(), program);
        assert_eq!(life.left(), [".local", ".local/bin", VIEWER]);
    }
}

/// Stopped after the command went and before the list did.
#[test]
fn a_list_without_its_command_is_finished_by_one_more_install() {
    for system in ["Linux", "Darwin"] {
        let mut life = Life::new(system, &[]);
        life.ok(&[]);
        fs::remove_file(life.home.join(COMMAND)).unwrap();
        let before = super::home::tree(&life.home);
        let said = life.no(&["--uninstall"]);
        assert!(said.contains("Run the install line once, then"), "{said}");
        assert_eq!(super::home::tree(&life.home), before);
        life.ok(&[]);
        life.ok(&["--uninstall"]);
        assert!(life.left().is_empty(), "{:?}", life.left());
    }
}

/// Nothing but these is left, and no list. Both kinds start Zack again after the next sign-in.
#[test]
fn a_listener_without_a_list_is_named_with_the_way_to_stop_it() {
    for (file, line) in [
        (
            ".config/systemd/user/zack-local-12345678.service",
            "systemctl --user disable --now zack-local-12345678.service",
        ),
        (
            "Library/LaunchAgents/io.github.duozokker.zack.listener.test-00000001.plist",
            "/io.github.duozokker.zack.listener.test-00000001\n",
        ),
    ] {
        let mut life = Life::new("Linux", &[(file, "x".into())]);
        let said = life.no(&["--uninstall"]);
        assert!(said.contains(file) && said.contains(line), "{said}");
        assert!(life.home.join(file).exists());
    }
}

/// A list of a later version, half of one, or one with more in it than this version knows.
#[test]
fn a_list_that_is_not_understood_changes_nothing() {
    let mut life = Life::new("Linux", &[]);
    life.ok(&[]);
    let path = life.home.join(".config/zack/receipt.json");
    let whole: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let change = |name: &str, value: serde_json::Value| {
        let mut list = whole.clone();
        list[name] = value;
        list.to_string()
    };
    let files = serde_json::json!({ "files": whole["files"] }).to_string();
    let mut unversioned = whole.clone();
    unversioned.as_object_mut().unwrap().remove("version");
    for (text, why) in [
        (change("version", 99.into()), "Update Zack first"),
        (change("future", "x".into()), "unknown field"),
        (change("files", ().into()), "invalid type"),
        (unversioned.to_string(), "missing field"),
        (files, "missing field"),
        ("{".into(), "EOF"),
    ] {
        fs::write(&path, text).unwrap();
        let before = super::home::tree(&life.home);
        life.no(&["--uninstall"]);
        life.no(&[]);
        life.said.clear();
        assert!(!life.zack(&["setup", "uninstall", "--data", "none"]));
        assert!(life.said.contains(why), "{}", life.said);
        assert_eq!(super::home::tree(&life.home), before);
    }
    fs::write(&path, serde_json::to_string_pretty(&whole).unwrap()).unwrap();
    life.ok(&["--uninstall"]);
    assert!(life.left().is_empty(), "{:?}", life.left());
}

#[test]
fn two_installs_at_once_and_one_that_died_leave_one_whole_app() {
    let mut life = Life::new("Darwin", &[]);
    life.ok(&[]);
    let whole = super::home::tree(&life.home);
    let mut second = Life {
        said: String::new(),
        story: String::new(),
        own: Default::default(),
        edited: vec![],
        wrong: vec![],
        home: life.home.clone(),
        ..life
    };
    std::thread::scope(|scope| {
        scope.spawn(|| second.ok(&[]));
        life.ok(&[]);
    });
    std::mem::forget(second);
    assert_eq!(super::home::tree(&life.home), whole);

    // The other one stopped where the old app is in the trash and the new one is not there yet.
    let staging = life.home.join("apps/.zack-new-1");
    fs::create_dir(&staging).unwrap();
    fs::rename(life.home.join(APP), staging.join("Zack.app")).unwrap();
    let list = life.read(".config/zack/receipt.json");
    let other = life.home.join(".local/bin/.zack.0.tmp");
    fs::write(&other, "half of a comm").unwrap();
    let noted = format!(
        "\"unfinished\": [\"{}\",\"{}\"]",
        staging.display(),
        other.display()
    );
    let list = list.replace("\"unfinished\": []", &noted);
    fs::write(life.home.join(".config/zack/receipt.json"), list).unwrap();
    life.ok(&[]);
    assert_eq!(super::home::tree(&life.home), whole);
    life.ok(&["--uninstall"]);
    assert!(life.left().is_empty(), "{:?}", life.left());
}

/// Stopped for real, in the middle of writing the command. No name is a guess: the list has it.
#[test]
fn half_of_a_file_is_on_the_list_before_it_is_on_the_disk() {
    for again in [&[][..], &["--uninstall"]] {
        let mut life = Life::new("Linux", &[]);
        let big = life.home.with_extension("big");
        fs::write(&big, vec![b'x'; 1 << 20]).unwrap();
        // The system ends a program that writes a longer file than this.
        let line = "ulimit -f 64; exec \"$0\" setup install \"$1\" --bin \"$HOME/.local/bin\" \
                    --apps \"$HOME/apps\" --shell \"$HOME/.profile\" --origin http://127.0.0.1:1";
        let zack = env!("CARGO_BIN_EXE_zack");
        let ended = life.run(Command::new("sh").args(["-c", line, zack]).arg(&big));
        fs::remove_file(&big).unwrap();
        assert!(!ended);
        let half = life.left().into_iter().find(|p| p.ends_with(".tmp"));
        let half = half.unwrap_or_else(|| panic!("{}", life.story));
        assert!(life.read(".config/zack/receipt.json").contains(&half));
        if again.is_empty() {
            life.ok(again);
        } else {
            assert!(life.no(again).contains("Run the install line once"));
            life.ok(&[]);
        }
        assert!(!life.home.join(&half).exists(), "{}", life.story);
        life.ok(&["--uninstall"]);
        assert!(life.left().is_empty(), "{:?}", life.left());
    }
}

/// Some computers have the home folders on another disk, behind a link.
#[test]
fn a_home_behind_a_link_is_a_home() {
    let mut life = Life::new("Linux", &[(".profile", "export EDITOR=vi\n".into())]);
    let real = life.home.with_extension("real");
    let before = super::home::tree(&life.home);
    fs::rename(&life.home, &real).unwrap();
    symlink(&real, &life.home).unwrap();
    life.ok(&[]);
    life.ok(&["--uninstall"]);
    let after = super::home::tree(&real);
    let link = life.home.is_symlink();
    fs::remove_dir_all(&real).unwrap();
    assert_eq!(after, before);
    assert!(link);
}

/// A folder where the command should be is somebody else's, also behind a link.
#[test]
fn a_folder_with_the_name_of_the_command_stops_the_install() {
    for (system, place) in [("Linux", COMMAND), ("Linux", VIEWER), ("Darwin", COMMAND)] {
        for link in [false, true] {
            let mine = if link { "mine" } else { place };
            let notes: &'static str = format!("{mine}/notes").leak();
            let mut life = Life::new(system, &[(notes, "keep".into())]);
            let place = life.home.join(place);
            if link {
                fs::create_dir_all(place.parent().unwrap()).unwrap();
                symlink(life.home.join("mine"), &place).unwrap();
            }
            let before = super::home::tree(&life.home);
            let said = life.no(&[]);
            let why = format!("{} is not from this installer, so nothing", place.display());
            assert!(said.contains(&why), "{said}");
            assert_eq!(super::home::tree(&life.home), before);
            life.no(&["--uninstall"]);
            assert_eq!(life.read(notes), "keep");
            assert_eq!(place.is_symlink(), link);
        }
    }
}

/// Somebody dragged the app out of its disk image before, and maybe changed it. Whatever is not on
/// the list goes to the trash as it is, and never away for good.
#[test]
fn an_app_that_the_installer_did_not_put_there_can_come_back() {
    for more in ["", "Contents/notes.txt"] {
        let info: &'static str = "apps/Zack.app/Contents/Info.plist";
        let mut life = Life::new("Darwin", &[(info, plist("io.github.duozokker.zack"))]);
        let app = life.home.join(APP);
        seal(&app);
        if !more.is_empty() {
            fs::write(app.join(more), "mine").unwrap();
        }
        let before = super::home::tree(&app);
        let said = life.ok(&[]);
        let line = format!("Moved to the Trash: {}\n", app.display());
        assert!(said.contains(&line), "{said}");
        let trash = life.home.join(".Trash/Zack.app");
        assert_eq!(super::home::tree(&trash), before);
        assert!(app.join("Contents/MacOS/zack-app").exists());
        let said = life.ok(&[]);
        assert!(!said.contains("Trash"), "{said}");
        // Whoever takes Zack away keeps an app that somebody changed.
        fs::write(app.join("Contents/notes.txt"), "mine").unwrap();
        let changed = super::home::tree(&app);
        let said = life.ok(&["--uninstall"]);
        assert!(said.contains(APP), "{said}");
        assert_eq!(super::home::tree(&app), changed);
    }
}

/// It has our name, our program and a whole seal, and it is where Zack was.
#[test]
fn an_app_of_somebody_else_is_never_replaced_or_removed() {
    let mut life = Life::new("Darwin", &[]);
    let app = life.home.join(APP);
    for installed in [false, true] {
        if installed {
            fs::remove_dir_all(&app).unwrap();
            life.ok(&[]);
            fs::remove_dir_all(&app).unwrap();
        }
        fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        fs::write(app.join("Contents/MacOS/zack-app"), "theirs").unwrap();
        fs::write(app.join("Contents/Info.plist"), plist("org.example.other")).unwrap();
        seal(&app);
        let before = super::home::tree(&life.home);
        for _ in 0..2 {
            let said = life.no(&[]);
            assert!(
                said.contains("is another app, so nothing was installed"),
                "{said}"
            );
            assert_eq!(super::home::tree(&life.home), before);
        }
    }
    // The command was in the app, so the script says what is left.
    let before = super::home::tree(&life.home);
    let said = life.no(&["--uninstall"]);
    assert!(said.contains("the zack command is gone"), "{said}");
    assert_eq!(super::home::tree(&life.home), before);
}

/// Paths and what is in them.
type Files = Vec<(&'static str, String)>;

fn version_1() -> String {
    plist("io.github.duozokker.zack").replace("zack-app", "zack-desktop")
}
/// The folder that version 1 for Linux came in.
fn unpacked(dir: &str) -> Vec<(&'static str, String)> {
    let names = [
        "LICENSE",
        "OFL-GeistMono.txt",
        "OFL-InstrumentSans.txt",
        "THIRD_PARTY_NOTICES.txt",
        "io.github.duozokker.zack.png",
        "zack-desktop",
    ];
    let mut all: Vec<_> = names
        .map(|name| (format!("{dir}/{name}"), "x".into()))
        .into();
    all.push((
        format!("{dir}/io.github.duozokker.zack.desktop"),
        ENTRY.into(),
    ));
    let all = all.into_iter();
    all.map(|(path, text)| (&*path.leak(), text)).collect()
}
const ENTRY: &str = "[Desktop Entry]\nType=Application\nName=Zack\nExec=zack-desktop %u\nIcon=io.github.duozokker.zack\nCategories=Office;\nTerminal=false\nMimeType=x-scheme-handler/zack;\n";
/// How the command of version 1 begins.
const NODE: &str =
    "#!/usr/bin/env node\n/*! Zack is MIT-licensed. `zack --licenses` prints it. */\n";
const MENU: &str = ".local/share/applications/io.github.duozokker.zack.desktop";
/// Copies of version 1 in the places where people had them, and things that only look like one.
fn earlier(system: &str) -> (Files, Files) {
    let mut theirs = vec![
        ("Downloads/zack/.git/HEAD", "ref".into()),
        (
            "Downloads/zack/target/release/zack-app",
            "X-Zack-Proof".into(),
        ),
        (
            "Downloads/.zack-update-mine/previous/notes.txt",
            "mine".into(),
        ),
        ("Downloads/Zack notes.txt", "mine".into()),
        (".config/zack/config.json", "{}".into()),
    ];
    let mut old = vec![];
    if system == "Darwin" {
        let info = |at: &str| -> &'static str { format!("{at}/Contents/Info.plist").leak() };
        for place in [APP, "Applications/Zack.app", "Downloads/Zack.app"] {
            old.push((info(place), version_1()));
        }
        theirs.push((info("Desktop/Zack.app"), plist("org.example.other")));
    } else {
        old.extend(unpacked("Downloads/Zack"));
        old.extend(unpacked("opt/Zack"));
        old.push((MENU, ENTRY.into()));
    }
    (old, theirs)
}
#[test]
fn after_an_install_there_is_one_zack_and_the_older_ones_are_in_the_trash() {
    for system in ["Linux", "Darwin"] {
        let (old, theirs) = earlier(system);
        let command = vec![(COMMAND, NODE.to_owned())];
        let mut life = Life::new(system, &[&*old, &*theirs, &*command].concat());
        let said = life.ok(&[]);
        let (places, trash) = match system {
            "Darwin" => (
                &[APP, COMMAND, "Applications/Zack.app", "Downloads/Zack.app"][..],
                ".Trash",
            ),
            _ => (
                &[COMMAND, "Downloads/Zack", "opt/Zack"][..],
                ".local/share/Trash/files",
            ),
        };
        let places = places
            .iter()
            .map(|p| life.home.join(p).display().to_string());
        let line = format!(
            "Moved to the Trash: {}\n",
            places.collect::<Vec<_>>().join(", ")
        );
        assert!(said.ends_with(&line), "{said}");
        let stays = |life: &Life| {
            for (path, text) in &theirs {
                assert_eq!(life.read(path), *text, "{path}");
            }
        };
        stays(&life);
        for (path, _) in old.iter().filter(|(path, _)| !path.starts_with(APP)) {
            assert!(!life.home.join(path).exists(), "{path}");
        }
        let command = fs::read_link(life.home.join(COMMAND)).unwrap();
        assert!(command.is_file(), "{command:?}");
        let trash = fs::read_dir(life.home.join(trash)).unwrap();
        assert_eq!(trash.count(), 4);
        // The second time there is nothing to do and nothing to say.
        let once = super::home::tree(&life.home);
        let said = life.ok(&[]);
        assert!(!said.contains("Trash"), "{said}");
        assert_eq!(super::home::tree(&life.home), once);
        life.ok(&["--uninstall"]);
        stays(&life);
    }
}

/// The app put itself there and found the menu entry of version 1, which it does not write over, and
/// its command.
#[test]
fn the_first_start_takes_the_old_menu_entry_and_the_old_command_away() {
    let mut old = unpacked("Downloads/Zack");
    old.extend([(MENU, ENTRY.into()), (COMMAND, NODE.into())]);
    let mut life = Life::new("Linux", &old);
    let bin = life.home.join(".local/lib/zack-app/app/bin");
    fs::create_dir_all(&bin).unwrap();
    fs::copy(env!("CARGO_BIN_EXE_zack"), bin.join("zack")).unwrap();
    let mut tidy = Command::new(bin.join("zack"));
    assert!(life.run(tidy.args(["setup", "tidy", "--json"])));
    assert!(life.said.contains(r#""again":false"#), "{}", life.said);
    for gone in ["Downloads/Zack", MENU] {
        assert!(!life.home.join(gone).exists(), "{gone}");
    }
    let command = fs::read_link(life.home.join(COMMAND)).unwrap();
    assert_eq!(command, bin.join("zack"));
    let trash = fs::read_dir(life.home.join(".local/share/Trash/files"));
    assert_eq!(trash.unwrap().count(), 3);
}

/// Nobody asks it to quit, because only the person knows what is not saved.
#[test]
fn an_open_zack_stops_the_install_or_stays_where_it_is() {
    for ours in [false, true] {
        let mut life = Life::new(
            "Darwin",
            if ours { vec![] } else { earlier("Darwin").0 }.as_slice(),
        );
        if ours {
            life.ok(&[]);
            chmod(&life.home.join(APP).join("Contents/Info.plist"), 0o600);
        }
        let open = |life: &Life, app: &str| {
            let app = life.home.join(app).join("Contents/MacOS/zack-app");
            fs::write(life.home.join("open"), format!("{}\n", app.display())).unwrap();
        };
        // When nobody can tell, it is open.
        let silent = life.home.join("silent");
        fs::write(&silent, "").unwrap();
        let said = life.no(&[]);
        assert!(said.contains("Zack is open. Quit it, then run"), "{said}");
        fs::remove_file(silent).unwrap();
        open(&life, APP);
        let before = super::home::tree(&life.home);
        let said = life.no(&[]);
        assert!(said.contains("Zack is open. Quit it, then run"), "{said}");
        assert_eq!(super::home::tree(&life.home), before);
        if ours {
            continue;
        }
        open(&life, "Applications/Zack.app");
        let said = life.ok(&[]);
        let at = life.home.join("Applications/Zack.app");
        let line = format!("stays in {} until Zack starts again", at.display());
        assert!(said.contains(&line) && at.exists(), "{said}");
        assert!(!life.home.join("Downloads/Zack.app").exists());
        fs::remove_file(life.home.join("open")).unwrap();
        life.ok(&[]);
        assert!(!at.exists());
    }
}

/// The app moves itself out of its disk image.
#[test]
fn an_app_that_moves_in_takes_the_place_of_the_old_one() {
    let info: &'static str = "apps/Zack.app/Contents/Info.plist";
    let mut life = Life::new("Darwin", &[(info, version_1())]);
    let place = |life: &mut Life, from: &Path| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_zack"));
        command.args(["setup", "place"]).arg(from).arg("--apps");
        let apps = life.home.join("apps");
        life.run(command.arg(apps))
    };
    let old = super::home::tree(&life.home.join(APP));
    // Half an app.
    let half = life.home.join("half/Zack.app");
    fs::create_dir_all(half.join("Contents")).unwrap();
    let list = plist("io.github.duozokker.zack");
    fs::write(half.join("Contents/Info.plist"), list).unwrap();
    assert!(!place(&mut life, &half));
    assert_eq!(super::home::tree(&life.home.join(APP)), old);
    fs::remove_dir_all(life.home.join("half")).unwrap();

    let image = super::home::bundle();
    assert!(place(&mut life, &image), "{}", life.story);
    let new = super::home::tree(&life.home.join(APP));
    assert_eq!(new, super::home::tree(&image));
    assert_eq!(super::home::tree(&life.home.join(".Trash/Zack.app")), old);
    assert_eq!(fs::read_dir(life.home.join("apps")).unwrap().count(), 1);
}

/// The place of the app is a link to an older one. The new one is not taken for the old one.
#[test]
fn an_app_behind_a_link_gives_way() {
    let old: &'static str = "Applications/Zack.app/Contents/Info.plist";
    let mut life = Life::new("Darwin", &[(old, version_1())]);
    fs::create_dir_all(life.home.join("apps")).unwrap();
    let app = life.home.join(APP);
    symlink(life.home.join("Applications/Zack.app"), &app).unwrap();
    life.ok(&[]);
    assert!(app.join("Contents/MacOS/zack-app").exists() && !app.is_symlink());
    assert!(!life.home.join(old).exists());
    assert!(
        fs::canonicalize(life.home.join(COMMAND))
            .unwrap()
            .starts_with(&app)
    );
}

/// macOS would ask the person whether this terminal may look into Downloads.
#[test]
fn where_macos_would_ask_nothing_is_touched() {
    let mut life = Life::new("Darwin", &earlier("Darwin").0);
    fs::write(life.home.join("ask"), "").unwrap();
    let before = super::home::tree(&life.home.join("Downloads"));
    let said = life.ok(&[]);
    assert!(
        said.contains("Applications/Zack.app\n") && !said.contains("Downloads"),
        "{said}"
    );
    assert_eq!(super::home::tree(&life.home.join("Downloads")), before);
}

/// Its helper can end after the old app has moved. Then nobody may say that it stays.
#[test]
fn a_helper_of_macos_that_dies_too_late_changes_nothing() {
    let mut life = Life::new("Darwin", &earlier("Darwin").0);
    fs::write(life.home.join("dies"), "").unwrap();
    let said = life.ok(&[]);
    assert!(!said.contains("stays"), "{said}");
    assert!(life.home.join(".Trash/Zack.app").exists(), "{said}");
    assert!(life.home.join(APP).exists(), "{said}");
}

/// Somebody else looks after this computer. Nothing is different, or the old ones stay beside the
/// new one, and the next run tries it again.
#[test]
fn what_macos_does_not_let_go_stays_and_is_named() {
    let mut life = Life::new("Darwin", &earlier("Darwin").0);
    let locked = life.home.join("locked");
    fs::write(&locked, "").unwrap();
    let app = super::home::tree(&life.home.join(APP));
    let said = life.no(&[]);
    assert!(said.contains("cannot be replaced, so it stays"), "{said}");
    assert!(said.contains("You have no permission"), "{said}");
    assert_eq!(super::home::tree(&life.home.join(APP)), app);
    assert_eq!(fs::read_dir(life.home.join("apps")).unwrap().count(), 1);

    fs::remove_dir_all(life.home.join(APP)).unwrap();
    let data = life.home.join("Library/Application Support/zack-app");
    fs::create_dir_all(&data).unwrap();
    fs::write(data.join("tidied"), "x").unwrap();
    let said = life.ok(&[]);
    assert!(!data.join("tidied").exists(), "the app does not try again");
    let at = life.home.join("Applications/Zack.app");
    let line = format!(
        "stays in {} until Zack starts again: You have",
        at.display()
    );
    assert!(said.contains(&line) && at.exists(), "{said}");
    assert!(!said.contains("Moved to the Trash"), "{said}");
    fs::remove_file(locked).unwrap();
    life.ok(&[]);
    assert!(!at.exists());
}

/// A new folder in the old place is an app that the system does not know yet, and a running one loses
/// its files. So only another version is swapped, or one that lost a mode.
#[test]
fn the_same_app_stays_where_it_is() {
    let mut life = Life::new("Darwin", &[]);
    let said = life.ok(&[]);
    // This system has no such tool. That is said and stops nothing.
    assert!(
        said.contains("until you open the app once. lsregister: "),
        "{said}"
    );
    let app = life.home.join(APP);
    let place = || fs::metadata(&app).unwrap().ino();
    let (first, whole) = (place(), super::home::tree(&app));
    life.ok(&[]);
    assert_eq!(place(), first);

    chmod(&app.join("Contents/MacOS/zack-app"), 0o644);
    life.ok(&[]);
    assert_ne!(place(), first);
    assert_eq!(super::home::tree(&app), whole);
    // The one before is there for the person, and nothing else.
    fs::remove_dir_all(life.home.join(".Trash")).unwrap();
    life.ok(&["--uninstall"]);
    assert!(life.left().is_empty(), "{:?}", life.left());
}

/// A whole app takes a while to delete. Whoever is stopped halfway has no half app in its place,
/// and the next run finishes without asking who changed it.
#[test]
fn half_of_a_deleted_app_is_finished_by_the_next_run() {
    let mut life = Life::new("Darwin", &[]);
    life.ok(&[]);
    let app = life.home.join(APP);
    let locked = |at: &Path| at.join("Contents/Resources");
    // This folder cannot be emptied, so the deletion stops there.
    chmod(&locked(&app), 0o555);
    life.no(&["--uninstall"]);
    let apps = fs::read_dir(life.home.join("apps")).unwrap();
    let mut rest = apps.map(|e| e.unwrap().path());
    let rest = rest.find(|p| *p != app).unwrap();
    assert!(!app.exists() && rest.join("over.app").exists());
    let at = rest.to_str().unwrap();
    assert!(life.read(".config/zack/receipt.json").contains(at));
    assert!(life.said.contains(at), "{}", life.said);
    chmod(&locked(&rest.join("over.app")), 0o755);
    life.ok(&[]);
    assert!(!rest.exists() && app.join("Contents/Info.plist").exists());
    life.ok(&["--uninstall"]);
    assert!(life.left().is_empty(), "{:?}", life.left());
}

/// The shell profile that the installer made is the person's as soon as it is anywhere else.
#[test]
fn an_empty_profile_goes_only_where_the_installer_made_it() {
    for (system, name) in [("Linux", ".profile"), ("Darwin", ".zprofile")] {
        for case in ["untouched", "moved", "back", "linked", "own"] {
            for again in [false, true] {
                let what = format!("{system}, {case}, installed again: {again}");
                let mut life = Life::new(system, &[]);
                life.ok(&[]);
                let (at, other) = (life.home.join(name), life.home.join("dot"));
                match case {
                    "moved" | "back" => fs::rename(&at, &other).unwrap(),
                    "linked" | "own" => {
                        fs::remove_file(&at).unwrap();
                        let empty = if case == "own" { &at } else { &other };
                        fs::write(empty, "").unwrap();
                        chmod(empty, 0o640);
                    }
                    _ => {}
                }
                if other.exists() {
                    symlink("dot", &at).unwrap();
                }
                if case == "back" {
                    life.ok(&[]);
                    fs::remove_file(&at).unwrap();
                    fs::rename(&other, &at).unwrap();
                }
                if again {
                    life.ok(&[]);
                }
                life.ok(&["--uninstall"]);
                // Back in its place it is the file of the list again.
                let gone = matches!(case, "untouched" | "back");
                assert_eq!(at.exists(), !gone, "{what}");
                if at.exists() {
                    assert_eq!(fs::read(&at).unwrap(), b"", "{what}");
                }
                let link = matches!(case, "moved" | "linked");
                assert_eq!(at.is_symlink(), link, "{what}");
            }
        }
    }
}

/// The list has the other place, so the line is not ours to take.
#[test]
fn a_line_in_a_profile_that_was_moved_is_named() {
    let files = [
        (".profile", "-> dot/profile".into()),
        ("dot/profile", "a\n".into()),
    ];
    let mut life = Life::new("Linux", &files);
    life.ok(&[]);
    let at = life.home.join(".profile");
    fs::remove_file(&at).unwrap();
    fs::rename(life.home.join("dot/profile"), &at).unwrap();
    let before = life.read(".profile");
    let said = life.ok(&["--uninstall"]);
    let line = format!("{} was moved, so the line", at.display());
    assert!(said.contains(&line), "{said}");
    assert_eq!(life.read(".profile"), before);
}

/// The files of agents came back from a backup, and nothing else of Zack did. A command from the
/// release looks into them. Without one the script says what nobody checked.
#[test]
fn agents_that_start_zack_are_named_without_a_command_and_a_list() {
    let exe = "/home/x/.local/bin/zack";
    let args = ["mcp", "--code", "--profile", "example-01234567"];
    let entry = |file: &str| {
        let one = serde_json::json!({ "command": exe, "args": args });
        let all: Vec<&str> = [exe].into_iter().chain(args).collect();
        let text = match file {
            CODEX => format!("[mcp_servers.zack]\ncommand = {exe:?}\nargs = {args:?}\n"),
            HERMES => format!("mcp_servers:\n  zack:\n    command: {exe}\n    args: {args:?}\n"),
            SETTINGS => {
                let args = ["hook", "--profile", "example-01234567"];
                let one = serde_json::json!({"type":"command","command":exe,"args":args});
                let event = serde_json::json!({"PermissionRequest":[{"hooks":[one]}]});
                format!("{}\n", serde_json::json!({"hooks":event}))
            }
            f if f.contains("opencode") => {
                let one = serde_json::json!({"type":"local","enabled":true,"command":all});
                format!("// personal\n{}\n", serde_json::json!({"mcp":{"zack":one}}))
            }
            _ => format!("{}\n", serde_json::json!({"mcpServers":{"zack":one}})),
        };
        format!("\u{feff}{}", text.replace('\n', "\r\n"))
    };
    let raw = concat!(env!("CARGO_MANIFEST_DIR"), "/../zack-server/src/install.sh");
    for system in ["Linux", "Darwin"] {
        let files = CLIENTS.map(|f| (f, entry(f)));
        let mut life = Life::new(system, &files);
        for (n, file) in CLIENTS.into_iter().enumerate() {
            let to = life.home.join(format!("dot-{n}"));
            fs::rename(life.home.join(file), &to).unwrap();
            symlink(&to, life.home.join(file)).unwrap();
        }
        let before = super::home::tree(&life.home);
        let checked = life.no(&["--uninstall"]);
        life.said.clear();
        assert!(!life.run(Command::new("sh").args([raw, "--uninstall"])));
        for (said, has) in [
            (&checked, "Agents still start Zack"),
            (&life.said, "nobody checked them"),
        ] {
            assert!(
                said.contains(has) && !said.contains("Zack is removed"),
                "{said}"
            );
            for file in CLIENTS {
                let at = life.home.join(file).display().to_string();
                assert!(said.lines().any(|l| l.ends_with(&at)), "{file}: {said}");
            }
        }
        assert!(!checked.contains("nobody checked"), "{checked}");
        assert_eq!(super::home::tree(&life.home), before);

        // The word alone starts nothing, and nobody can tell with half of a file.
        let files = [
            (CURSOR, "{\"theme\": \"zack\"}".to_owned()),
            (OPENCODE, "{\"mcp\": {\"zack\": ".into()),
        ];
        let mut life = Life::new(system, &files);
        let said = life.no(&["--uninstall"]);
        assert!(said.contains("nobody can read"), "{said}");
        assert!(said.contains(OPENCODE) && !said.contains(CURSOR), "{said}");
        fs::remove_file(life.home.join(OPENCODE)).unwrap();
        let before = super::home::tree(&life.home);
        assert_eq!(life.ok(&["--uninstall"]), "Zack is removed\n");
        assert_eq!(super::home::tree(&life.home), before);
    }
}

/// The app for Linux replaces itself and writes that down in its own list. The installer's list still
/// has the first one.
#[test]
fn an_app_that_updated_itself_goes_and_a_changed_one_stays() {
    for case in ["updated", "changed", "changed after the update", "copied"] {
        let mut life = Life::new("Linux", &[]);
        life.ok(&[]);
        let program = fs::read_link(life.home.join(VIEWER)).unwrap();
        let root = program.ancestors().nth(2).unwrap();
        let mut bytes = fs::read(&program).unwrap();
        bytes.extend(b"# newer\n");
        fs::write(&program, &bytes).unwrap();
        if case != "changed" {
            let of = if case == "copied" {
                Path::new("/elsewhere")
            } else {
                root
            };
            let list = serde_json::json!({
                "product": "io.github.duozokker.zack",
                "root": of,
                "version": "9.9.9",
                "files": { "bin/zack-app": zack_cli::receipt::digest(&bytes) },
            });
            fs::write(root.join("zack-files.json"), list.to_string()).unwrap();
        }
        if case == "changed after the update" {
            bytes.extend(b"# mine\n");
            fs::write(&program, &bytes).unwrap();
        }
        let said = life.ok(&["--uninstall"]);
        let stays = format!("Your own version of the app stays in {}", program.display());
        assert_eq!(said.contains(&stays), case != "updated", "{case}: {said}");
        if case == "updated" {
            assert!(life.left().is_empty(), "{:?}", life.left());
        } else {
            assert_eq!(fs::read(&program).unwrap(), bytes, "{case}");
        }
    }
}

/// Agents and the listener start the link, which leads to the command of the app also after an
/// update. A command from before the app was a file, and it becomes the link.
#[test]
fn the_command_is_the_one_of_the_app() {
    let mut life = Life::new("Linux", &[(CURSOR, "{}".into())]);
    let bare = life.home.with_extension("bare");
    fs::copy(env!("CARGO_BIN_EXE_zack"), &bare).unwrap();
    let line = "exec \"$0\" setup install \"$0\" --bin \"$HOME/.local/bin\" --apps \"$HOME/apps\" \
                --shell \"$HOME/.profile\" --origin http://127.0.0.1:1";
    assert!(life.run(Command::new("sh").args(["-c", line]).arg(&bare)));
    let command = life.home.join(COMMAND);
    assert!(!command.is_symlink());
    life.ok(&[]);
    let program = fs::read_link(&command).unwrap();
    assert!(program.starts_with(life.home.join(".local/lib")));
    fs::rename(&bare, &program).unwrap();
    // Signs in with the command of the test, then the installed one looks after it.
    life.step(&Step::Connect);
    life.run(Command::new(&command).arg("doctor"));
    let entry: serde_json::Value = serde_json::from_str(&life.read(CURSOR)).unwrap();
    let entry = entry["mcpServers"]["zack"]["command"].as_str().unwrap();
    assert_eq!(Path::new(entry), command, "{}", life.story);
}
