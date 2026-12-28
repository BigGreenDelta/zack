//! What `install.sh` puts in its place with the real command, and how it takes that back.
use super::{
    CURSOR, chmod,
    home::{COMMAND, Life, Step, VIEWER, plist},
    mode,
};
use std::{fs, os::unix::fs::symlink, path::Path};

const APP: &str = "apps/Zack.app";
impl Life {
    fn left(&self) -> Vec<String> {
        let tree = super::home::tree(&self.home);
        tree.into_keys().filter(|p| p != "apps").collect()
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
            assert_eq!(mode(&command), 0o755);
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

/// Edits that never left this computer stay, and the script says where they are.
#[test]
fn unsent_edits_stay_and_are_named() {
    for (system, data) in [
        ("Linux", ".local/share/zack-app"),
        ("Darwin", "Library/Application Support/zack-app"),
    ] {
        let mut life = Life::new(system, &[]);
        life.ok(&[]);
        let data = life.home.join(data);
        fs::create_dir_all(&data).unwrap();
        for (name, text) in [
            ("aa.sqlite3", "[]"),
            ("aa.sqlite3-wal", ""),
            ("bb.sqlite3", "[{\"op\":1}]"),
            ("theme", "dark"),
            ("notes.sqlite3", "[]"),
        ] {
            fs::write(data.join(name), text).unwrap();
        }
        let said = life.ok(&["--uninstall"]);
        assert!(
            said.contains("bb.sqlite3") && !said.contains("notes"),
            "{said}"
        );
        let mut left: Vec<_> = fs::read_dir(&data).unwrap().collect();
        left.sort_by_key(|e| e.as_ref().unwrap().file_name());
        let left = left.into_iter().map(|e| e.unwrap().file_name());
        assert_eq!(left.collect::<Vec<_>>(), ["bb.sqlite3", "notes.sqlite3"]);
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
        moved: vec![],
        edited: vec![],
        home: life.home.clone(),
        ..life
    };
    std::thread::scope(|scope| {
        scope.spawn(|| second.ok(&[]));
        life.ok(&[]);
    });
    std::mem::forget(second);
    assert_eq!(super::home::tree(&life.home), whole);

    // The other one stopped where the old app is away and the new one is not there yet.
    let staging = life.home.join("apps/.zack-new-1");
    fs::create_dir(&staging).unwrap();
    fs::rename(life.home.join(APP), staging.join("old.app")).unwrap();
    let list = life.read(".config/zack/receipt.json");
    let noted = format!("\"staging\": [\"{}\"]", staging.display());
    let list = list.replace("\"staging\": []", &noted);
    fs::write(life.home.join(".config/zack/receipt.json"), list).unwrap();
    life.ok(&[]);
    assert_eq!(super::home::tree(&life.home), whole);
    life.ok(&["--uninstall"]);
    assert!(life.left().is_empty(), "{:?}", life.left());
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
            let said = life.no(&[]);
            let why = format!("{} is not from this installer, so nothing", place.display());
            assert!(said.contains(&why), "{said}");
            life.no(&["--uninstall"]);
            assert_eq!(life.read(notes), "keep");
            assert_eq!(place.is_symlink(), link);
        }
    }
}

/// Somebody dragged the app out of its disk image before. It is Zack, so it is updated.
#[test]
fn an_app_from_the_disk_image_is_replaced_and_another_one_is_not() {
    let info: &'static str = "apps/Zack.app/Contents/Info.plist";
    let mut life = Life::new("Darwin", &[(info, plist("io.github.duozokker.zack"))]);
    life.ok(&[]);
    assert!(life.home.join(APP).join("Contents/MacOS/zack-app").exists());
    // Now another app has its name.
    fs::remove_dir_all(life.home.join(APP)).unwrap();
    fs::create_dir_all(life.home.join(APP).join("Contents")).unwrap();
    fs::write(life.home.join(info), plist("org.example")).unwrap();
    let said = life.no(&[]);
    assert!(said.contains("is another app"), "{said}");
    assert!(Path::new(&life.home.join(info)).exists());
}
