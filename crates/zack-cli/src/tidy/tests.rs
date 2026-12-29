use super::*;
use crate::dir::Accounts;
use std::{
    os::unix::fs::{PermissionsExt, symlink},
    time::Instant,
};

/// Its digest is in `RELEASED`, but only for these tests.
const OLD: &str = "#!/bin/sh\necho 0.1.0\n";
const NEW: &str = "#!/bin/sh\necho 1.0.0\n";
const VERSION_1: &str = "[Desktop Entry]\nType=Application\nName=Zack\nExec=zack-desktop %u\nIcon=io.github.duozokker.zack\nCategories=Office;\nTerminal=false\nMimeType=x-scheme-handler/zack;\n";
/// The command of version 1, from its last release and from its first days.
const NODE: [&str; 2] = [
    "#!/usr/bin/env node\n/*! Zack is MIT-licensed. `zack --licenses` prints the licence. */\nvar a;\n",
    "#!/usr/bin/env node\n/*! Third-party notices for Zack's bundled agent skills\n## MIT License */\n",
];
const BIN: &str = ".local/bin/zack";

fn plist(id: &str, program: &str) -> String {
    let one = |key: &str, value: &str| format!("<key>{key}</key>\n\t<string>{value}</string>\n");
    let id = one("CFBundleIdentifier", id);
    [
        one("CFBundleName", "Zack"),
        id,
        one("CFBundleExecutable", program),
    ]
    .concat()
}
/// A computer with nothing on it but what a test puts there.
struct Computer(PathBuf);
impl Drop for Computer {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Computer {
    fn new() -> Self {
        let dir = env::temp_dir().join(format!("zack-tidy-{:08x}", rand::random::<u32>()));
        fs::create_dir_all(dir.join("home/.local/bin")).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        Self(fs::canonicalize(dir).unwrap())
    }
    fn at(&self, path: &str) -> PathBuf {
        self.0.join("home").join(path)
    }
    fn put(&self, path: &str, text: &str) -> PathBuf {
        let at = self.at(path);
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        fs::write(&at, text).unwrap();
        fs::set_permissions(&at, fs::Permissions::from_mode(0o755)).unwrap();
        at
    }
    fn link(&self, path: &str, to: &str) -> PathBuf {
        let at = self.at(path);
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        symlink(self.at(to), &at).unwrap();
        at
    }
    fn app(&self, path: &str, id: &str, program: &str) -> PathBuf {
        self.put(&format!("{path}/Contents/Info.plist"), &plist(id, program));
        self.at(path)
    }
    /// Unpacked as version 1 was.
    fn version_1(&self, path: &str) -> PathBuf {
        for name in UNPACKED_1 {
            let text = if name == ENTRY { VERSION_1 } else { "x" };
            self.put(&format!("{path}/{name}"), text);
        }
        self.at(path)
    }
    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.at(path)).unwrap_or_default()
    }
    fn trash(&self) -> Vec<String> {
        names(&self.at(".local/share/Trash/files"))
    }
    fn store(&self) -> Store {
        let home = self.at("");
        let root = self.at(".config/zack");
        Store::open_at_home(root, &home, &Accounts::here(), true).unwrap()
    }
    /// One run of the Linux app that stays.
    fn tidy<T>(&self, run: impl FnOnce(&Tidy) -> T) -> T {
        let store = self.store();
        let receipt = Receipt::of(&store).unwrap();
        self.put(&format!("{LINUX_APP}/bin/zack"), NEW);
        run(&Tidy::new(&self.at(""), false, &receipt))
    }
    /// What it says is in the trash, and why something is not.
    fn rest(&self) -> (Vec<PathBuf>, Vec<String>) {
        self.tidy(|tidy| {
            tidy.rest(&self.at(LINUX_APP), Some(&self.at(BIN)));
            (tidy.moved.take(), tidy.stays.take())
        })
    }
    /// A terminal-only install of this program.
    fn install(&self, program: &str) -> Result<()> {
        let from = self.put("../download/zack", program);
        let new = setup::Install {
            from,
            places: setup::Places {
                bin: self.at(".local/bin"),
                apps: self.at("Applications"),
                shell: self.at(".profile"),
            },
            origin: Some("http://127.0.0.1:1".into()),
        };
        let run = tokio::runtime::Runtime::new().unwrap();
        run.block_on(setup::install(&self.store(), &self.at(""), &new))
    }
}

fn names(dir: &Path) -> Vec<String> {
    let all = fs::read_dir(dir).into_iter().flatten().flatten();
    let mut all: Vec<_> = all.map(|e| name(&e.path())).collect();
    all.sort();
    all
}

#[test]
fn an_app_is_zack_by_its_program_and_its_identifier() {
    let pc = Computer::new();
    let id = |id: &str| format!("<key>CFBundleIdentifier</key>\n  <string>{id}</string>");
    let program = "<key>CFBundleExecutable</key><string>zack-app</string>";
    for (text, ours) in [
        (plist(APP_ID, "zack-app"), true),
        (plist(APP_ID, "zack-desktop"), true),
        // Version 1 had another identifier for a while.
        (plist("org.example.earlier", "zack-desktop"), true),
        (format!("<!-- a -->{}{program}", id(APP_ID)), true),
        // Everything is as in ours but the identifier.
        (plist("org.example.other", "zack-app"), false),
        (plist(APP_ID, "other"), false),
        (id(APP_ID), false),
        (plist("io.github.duozokker.zack.notes", "zack-app"), false),
        (
            format!("{program}{}<!--{}-->", id("org.example"), id(APP_ID)),
            false,
        ),
        (
            format!("{program}{}{}", id("org.example"), id(APP_ID)),
            false,
        ),
        (
            format!("{program}<key>Other</key><string>{APP_ID}</string>"),
            false,
        ),
    ] {
        pc.put("A.app/Contents/Info.plist", &text);
        assert_eq!(is_zack(&pc.at("A.app")), ours, "{text}");
    }
}

#[test]
fn only_the_bytes_and_the_folder_of_a_release_are_ours() {
    let pc = Computer::new();
    assert!(is_zack(&pc.put("zack", OLD)) && is_zack(&pc.link("a", "zack")));
    for text in NODE {
        assert!(is_zack(&pc.put("zack.mjs", text)), "{text}");
        assert!(is_zack(&pc.link("node_modules/.bin/zack", "zack.mjs")));
        fs::remove_file(pc.at("node_modules/.bin/zack")).unwrap();
    }
    let about = "#!/usr/bin/env node\n// Talks to Zack is MIT-licensed. \n";
    let mine = ["", NEW, "#!/bin/sh\n# X-Zack-Proof\necho 0.1.0\n", about];
    for text in mine.into_iter().chain([&NODE[0][1..], &NODE[0][..40]]) {
        assert!(
            !is_zack(&pc.put("mine/zack", text)) && !is_zack(&pc.at("mine")),
            "{text}"
        );
    }
    assert!(!is_zack(&pc.link("dead", "gone/zack.mjs")));
    pc.put("both/zack", OLD);
    assert!(!is_zack(&pc.at("both")));
    pc.put("both/zack-app", OLD);
    assert!(is_zack(&pc.version_1("one")) && is_zack(&pc.at("both")));
    assert!(is_zack(&pc.link("b", "one/zack-desktop")));
    // One more file, one folder, one file less, or one that somebody changed.
    for (dir, file) in [("one", "notes"), ("both", "notes/a"), ("one", ENTRY)] {
        let at = pc.at(dir).join(file);
        let before = fs::read_to_string(&at).ok();
        pc.put(&format!("{dir}/{file}"), "mine");
        assert!(!is_zack(&pc.at(dir)), "{dir}/{file}");
        match before {
            Some(text) => drop(pc.put(&format!("{dir}/{file}"), &text)),
            None if is_dir(at.parent().unwrap()) && at.parent() != Some(&pc.at(dir)) => {
                fs::remove_dir_all(at.parent().unwrap()).unwrap();
            }
            None => fs::remove_file(at).unwrap(),
        }
        assert!(is_zack(&pc.at(dir)), "{dir}");
    }
    fs::remove_file(pc.at("one/LICENSE")).unwrap();
    assert!(!is_zack(&pc.at("one")));
}

#[test]
fn copies_go_to_the_trash_and_what_nobody_knows_is_not_even_named() {
    let pc = Computer::new();
    pc.version_1("Downloads/Zack");
    pc.version_1("Desktop/Zack");
    let unpacked = pc.put("Downloads/zack", OLD);
    pc.link("bin/zack", "Downloads/zack");
    let before = pc.put(".cargo/bin/zack", OLD);
    let mine = [
        "opt/.zack-update-mine/previous/notes.txt",
        "opt/zack-notes/LICENSE",
        "opt/zack-notes/zack",
        BIN,
        "opt/Zack.app/Contents/Info.plist",
    ];
    let texts = [
        "a",
        "mine",
        NEW,
        "#!/bin/sh\n# __zack-request-hook\n",
        &plist("org.example", "zack-app"),
    ];
    for (path, text) in mine.iter().zip(texts) {
        pc.put(path, text);
    }
    let all = ["Desktop/Zack", "Downloads/Zack"].map(|p| pc.at(p));
    let (moved, stays) = pc.rest();
    // The link went, too, but it is no copy.
    let all = [&[before][..], &all, std::slice::from_ref(&unpacked)].concat();
    assert_eq!((moved, stays), (all, vec![]));
    assert_eq!(pc.trash(), ["Zack", "Zack.2", "zack", "zack.2", "zack.3"]);
    for (path, text) in mine.iter().zip(texts) {
        assert_eq!(pc.read(path), text, "{path}");
    }
    let info = pc.read(".local/share/Trash/info/Zack.trashinfo");
    let from = pc.at("Desktop/Zack");
    let from = format!("\nPath={}\nDeletionDate=20", from.display());
    assert!(info.contains(&from), "{info}");
    assert_eq!(pc.rest(), (vec![], vec![]));
    // A place with a space, and a thing that changed since somebody looked.
    let at = pc.put("Down loads/zack", OLD);
    let data = pc.at("data");
    assert!(trash::give(&data, &at, 0, "now").is_err());
    assert_eq!(pc.read("Down loads/zack"), OLD);
    assert!(names(&data.join("Trash/info")).is_empty());
    trash::give(&data, &at, trash::inode(&at).unwrap(), "now").unwrap();
    let info = pc.read("data/Trash/info/zack.trashinfo");
    assert!(info.contains("/Down%20loads/zack\n"), "{info}");
}

#[test]
fn source_code_builds_and_other_places_are_never_touched() {
    let pc = Computer::new();
    for mark in [".git", "Cargo.toml", "CACHEDIR.TAG"] {
        pc.put(&format!("Downloads/{mark}"), "x");
        pc.put("Downloads/zack", OLD);
        // A command of a checkout is on the PATH.
        pc.put(&format!(".cargo/{mark}"), "x");
        pc.put(".cargo/bin/zack", OLD);
        assert_eq!(pc.rest(), (vec![], vec![]), "{mark}");
        fs::remove_dir_all(pc.at("Downloads")).unwrap();
        fs::remove_dir_all(pc.at(".cargo")).unwrap();
    }
    let store = pc.store();
    let receipt = Receipt::of(&store).unwrap();
    let tidy = Tidy::new(&pc.at(""), true, &receipt);
    for (path, may) in [
        ("Downloads/Zack.app", true),
        ("Games/Zack.app", true),
        ("work/target/release/Zack.app", false),
        ("Library/Caches/Zack.app", false),
        (".Trash/Zack.app", false),
        ("Applications/.zack-new-1/Zack.app", false),
        // The Zack that stays, and what is in it.
        ("Applications/Zack.app", false),
        ("Applications/Zack.app/Contents/Zack.app", false),
        // Another disk and the home of somebody else.
        ("../backup/Zack.app", false),
        ("../other/Applications/Zack.app", false),
    ] {
        let at = place(&pc.app(path, APP_ID, "zack-app"));
        let stays = pc.at("Applications/Zack.app");
        assert_eq!(tidy.may_go(&at, &stays), may, "{path}");
    }
}

/// `/dev/shm` is another disk than the home.
#[cfg(target_os = "linux")]
#[test]
fn what_the_trash_does_not_take_stays_and_gets_another_try() {
    let pc = Computer::new();
    let other = Path::new("/dev/shm").join(name(&pc.0));
    fs::create_dir(&other).unwrap();
    fs::create_dir(pc.at(".local/share")).unwrap();
    symlink(&other, pc.at(".local/share/Trash")).unwrap();
    let old = pc.put("Downloads/zack", OLD);
    let (moved, stays) = pc.rest();
    let line = format!("An older Zack stays in {} until", old.display());
    assert!(moved.is_empty() && stays[0].starts_with(&line), "{stays:?}");
    assert_eq!((stays.len(), pc.read("Downloads/zack")), (1, OLD.into()));
    // In the place of the new one it stops the install, and nothing is different.
    pc.put(BIN, OLD);
    let why = pc.install(NEW).unwrap_err().to_string();
    assert!(why.contains("so it stays as it is"), "{why}");
    assert_eq!(pc.read(BIN), OLD);
    assert_eq!(names(&pc.at(".local/bin")), ["zack"]);
    assert!(names(&other.join("info")).is_empty());
    // Now there is a trash.
    fs::remove_dir_all(&other).unwrap();
    fs::remove_file(pc.at(".local/share/Trash")).unwrap();
    assert_eq!(pc.rest(), (vec![old], vec![]));
}

#[test]
fn an_install_that_fails_leaves_everything_as_it_was() {
    let pc = Computer::new();
    pc.put(BIN, OLD);
    // The old one is in the trash already, and the new one does not get there.
    pc.tidy(|tidy| {
        let fail = || Err(Error::invalid("no space"));
        let why = tidy.replace(&pc.at(BIN), fail).unwrap_err().to_string();
        let back = format!(
            "no space. The older Zack is back in {}",
            pc.at(BIN).display()
        );
        assert_eq!((why, tidy.moved.take()), (back, vec![]));
    });
    assert_eq!((pc.read(BIN), pc.trash().len()), (OLD.into(), 0));
    pc.install(NEW).unwrap();
    assert_eq!((pc.read(BIN), pc.trash().len()), (NEW.into(), 1));
}

/// Everybody who had version 1 has it in the very place where the new one goes.
#[test]
fn the_command_of_version_1_makes_room_for_the_new_one() {
    for text in NODE {
        let pc = Computer::new();
        pc.put(BIN, text);
        pc.put("bin/zack", text);
        pc.install(NEW).unwrap();
        assert_eq!((pc.read(BIN), pc.trash()), (NEW.into(), names_of(2)));
        assert!(!pc.at("bin/zack").exists());
        assert_eq!(pc.read(".local/share/Trash/files/zack"), text);
        pc.install(NEW).unwrap();
        assert_eq!(pc.trash(), names_of(2));
    }
}
fn names_of(copies: usize) -> Vec<String> {
    let more = (2..=copies).map(|n| format!("zack.{n}"));
    ["zack".into()].into_iter().chain(more).collect()
}

#[test]
fn a_command_of_somebody_else_stops_the_install() {
    let pc = Computer::new();
    pc.put(BIN, "#!/bin/sh\n# X-Zack-Proof\n");
    let why = pc.install(NEW).unwrap_err().to_string();
    assert!(
        why.contains("is not from this installer, so nothing"),
        "{why}"
    );
    let at = pc.at(BIN).display().to_string();
    assert!(why.ends_with(&format!("\n  mv '{at}' '{at}-old'")), "{why}");
    assert!(pc.read(BIN).contains("X-Zack-Proof"));
}

/// The folder of the commands, of the menu or of the trash can be a link.
#[test]
fn a_folder_that_leads_into_another_home_is_left_out() {
    let pc = Computer::new();
    let theirs = pc.put("../other/bin/zack", OLD);
    pc.link("bin", "../other/bin");
    pc.put("Downloads/zack", OLD);
    fs::create_dir_all(pc.at("../other/Trash")).unwrap();
    fs::create_dir_all(pc.at(".local/share")).unwrap();
    pc.link(".local/share/Trash", "../other/Trash");
    let (moved, stays) = pc.rest();
    assert!(moved.is_empty() && stays.len() == 1, "{stays:?}");
    assert!(stays[0].contains("home of somebody else"), "{stays:?}");
    fs::remove_dir_all(pc.at(".local/bin")).unwrap();
    for there in [true, false] {
        if !there {
            fs::remove_file(&theirs).unwrap();
        }
        let _ = fs::remove_file(pc.at(".local/bin"));
        pc.link(".local/bin", "../other/bin");
        let why = pc.install(NEW).unwrap_err().to_string();
        assert!(why.contains("in the home of somebody else"), "{why}");
        let command = pc.put("Applications/Zack.app/Contents/Resources/bin/zack", NEW);
        let store = pc.store();
        let receipt = Receipt::of(&store).unwrap();
        let tidy = Tidy::new(&pc.at(""), true, &receipt);
        assert!(tidy.reach(&command).is_err());
        assert_eq!(theirs.exists(), there);
    }
    assert!(names(&pc.at("../other/bin")).is_empty() && pc.read(".zprofile").is_empty());
}

#[test]
fn whoever_installs_only_the_command_keeps_the_app() {
    let pc = Computer::new();
    let menu = format!(".local/share/applications/{ENTRY}");
    pc.put(&menu, VERSION_1);
    pc.version_1("Downloads/Zack");
    pc.put(".local/bin/zack-app", OLD);
    pc.put(BIN, OLD);
    pc.put("bin/zack", OLD);
    pc.install(NEW).unwrap();
    assert_eq!(pc.trash(), ["zack", "zack.2"]);
    assert!(is_zack(&pc.at("Downloads/Zack")) && is_zack(&pc.at(&menu)));
    assert_eq!(pc.read(".local/bin/zack-app"), OLD);
}

/// The app was opened from its proper place, and nobody made a command for it.
#[test]
fn a_new_terminal_finds_the_new_command_before_an_old_one_goes() {
    let pc = Computer::new();
    let store = pc.store();
    let receipt = Receipt::of(&store).unwrap();
    let tidy = Tidy::new(&pc.at(""), true, &receipt);
    let inner = "Applications/Zack.app/Contents/Resources/bin/zack";
    pc.put(BIN, OLD);
    // It does not start, so the old one stays.
    assert!(
        tidy.reach(&pc.put(inner, OLD.replace("echo", "exit 1 #").as_str()))
            .is_err()
    );
    assert_eq!(pc.read(BIN), OLD);
    fs::remove_dir_all(pc.at(".local/bin")).unwrap();
    let command = pc.put(inner, NEW);
    assert_eq!(tidy.reach(&command).unwrap(), Some(pc.at(BIN)));
    assert_eq!(fs::read_link(pc.at(BIN)).unwrap(), command);
    let line = format!("export PATH=\"{}:$PATH\"", pc.at(".local/bin").display());
    assert!(pc.read(".zprofile").contains(&line));
    // A person who has something of their own there hears nothing.
    fs::remove_file(pc.at(BIN)).unwrap();
    pc.put(BIN, "mine");
    assert_eq!(tidy.reach(&command).unwrap(), None);
    // On Linux nobody gets a command who had none.
    fs::remove_file(pc.at(BIN)).unwrap();
    pc.tidy(|tidy| tidy.reach(&pc.at(LINUX_APP).join("bin/zack")).unwrap());
    assert!(!is_there(&pc.at(BIN)));
}

/// The link cannot be changed, so what it leads to stays, too.
#[test]
fn a_link_that_cannot_go_keeps_what_it_leads_to() {
    let pc = Computer::new();
    let link = pc.link("bin/zack", "Downloads/Zack/zack-desktop");
    pc.version_1("Downloads/Zack");
    let mode = |mode| {
        let dir = pc.at("bin");
        fs::set_permissions(dir, fs::Permissions::from_mode(mode)).unwrap();
    };
    mode(0o555);
    let (moved, stays) = pc.rest();
    mode(0o755);
    assert!(moved.is_empty() && stays.len() == 1, "{stays:?}");
    assert!(stays[0].contains(link.to_str().unwrap()), "{stays:?}");
    assert_eq!(pc.rest(), (vec![pc.at("Downloads/Zack")], vec![]));
    // One that starts the new one anyway is no reason to complain.
    pc.link(BIN, &format!("{LINUX_APP}/bin/zack"));
    pc.link("bin/zack", &format!("{LINUX_APP}/bin/zack"));
    mode(0o555);
    assert_eq!(pc.rest(), (vec![], vec![]));
    mode(0o755);
}

#[cfg(target_os = "linux")]
#[test]
fn an_app_is_open_and_a_command_is_not() {
    let pc = Computer::new();
    let store = pc.store();
    let receipt = Receipt::of(&store).unwrap();
    let dir = pc.at("Downloads/zack-1");
    fs::create_dir_all(&dir).unwrap();
    let open = || Tidy::new(&pc.at(""), false, &receipt).is_open(&dir);
    for (name, is) in [("zack-app", true), ("zack", false)] {
        fs::copy("/usr/bin/sleep", dir.join(name)).unwrap();
        let mut run = Command::new(dir.join(name));
        run.arg("30");
        let mut run = fork::patiently(|| run.spawn()).unwrap();
        assert_eq!(open(), is, "{name}");
        run.kill().unwrap();
        run.wait().unwrap();
        assert!(!open());
    }
}

#[test]
fn only_a_zack_in_its_proper_place_tidies_up() {
    let pc = Computer::new();
    let (home, all) = (pc.at(""), pc.at("../all"));
    let inner = "Contents/Resources/bin/zack";
    let is = |exe: PathBuf| proper(&home, &exe, &all).is_some();
    pc.app("../all/Zack.app", APP_ID, "zack-desktop");
    let own = pc.at("Applications/Zack.app").join(inner);
    assert!(is(all.join("Zack.app").join(inner)));
    assert!(is(own.clone()), "the other one is of version 1");
    // The one for everybody stays, and it tidies up itself.
    pc.put(&format!("../all/Zack.app/{inner}"), NEW);
    assert!(!is(own));
    for place in [
        "Downloads/Zack.app",
        "../volume/Zack.app",
        "work/target/Zack.app",
    ] {
        assert!(!is(pc.at(place).join(inner)), "{place}");
    }
    assert!(is(pc.at(LINUX_APP).join("bin/zack")));
    assert!(!is(pc.at("Downloads/Zack/bin/zack")));
    assert!(!is(pc.at("work/target/debug/zack")));
}

#[test]
fn a_system_that_does_not_answer_holds_nobody_up() {
    let start = Instant::now();
    assert_eq!(hear(begin(Command::new("sleep").arg("60")), 0), None);
    assert!(start.elapsed() < Duration::from_secs(30));
    assert_eq!(hear(begin(&mut Command::new("false")), 30), None);
    assert_eq!(hear(begin(&mut Command::new("no such program")), 30), None);
    let said = hear(begin(Command::new("echo").arg("yes")), 30);
    assert_eq!(said.as_deref(), Some("yes\n"));
}
