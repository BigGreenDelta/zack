use super::*;
use crate::{dir::Accounts, setup};
use std::os::unix::fs::{PermissionsExt, symlink};

/// Its digest is in `RELEASED`, but only for these tests.
const OLD: &str = "#!/bin/sh\necho 0.1.0\n";
const NEW: &str = "#!/bin/sh\necho 1.0.0\n";
const VERSION_1: &str = "[Desktop Entry]\nType=Application\nName=Zack\nExec=zack-desktop %u\nIcon=io.github.duozokker.zack\nCategories=Office;\nTerminal=false\nMimeType=x-scheme-handler/zack;\n";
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
        let all = entries(&self.at(".local/share/Trash/files"));
        all.iter().map(|p| name(p)).collect()
    }
    fn store(&self) -> Store {
        let home = self.at("");
        let root = self.at(".config/zack");
        Store::open_at_home(root, &home, &Accounts::here(), true).unwrap()
    }
    fn here(&self, mac: bool) -> Here {
        let (stays, inner) = match mac {
            true => ("Applications/Zack.app", "Contents/Resources/bin/zack"),
            false => (LINUX_APP, "bin/zack"),
        };
        Here {
            home: self.at(""),
            stays: self.at(stays),
            command: self.at(stays).join(inner),
        }
    }
    /// One run of the Linux app that stays.
    fn tidy<T>(&self, run: impl FnOnce(&mut Tidy) -> T) -> T {
        let store = self.store();
        let receipt = Receipt::of(&store).unwrap();
        self.put(&format!("{LINUX_APP}/bin/zack"), NEW);
        run(&mut Tidy::new(self.here(false), &receipt))
    }
    fn rest(&self) -> (Vec<String>, bool) {
        self.tidy(|tidy| {
            tidy.rest(true).unwrap();
            (tidy.said(), tidy.again)
        })
    }
    /// A terminal-only install of this program.
    fn install(&self, program: &str) -> Result<()> {
        let from = self.put("../download/zack", program);
        let new = setup::Install {
            from,
            bin: self.at(".local/bin"),
            apps: self.at("Applications"),
            shell: self.at(".profile"),
            origin: "http://127.0.0.1:1".into(),
        };
        let run = tokio::runtime::Runtime::new().unwrap();
        run.block_on(setup::install(&self.store(), &self.at(""), &new))
    }
}

#[test]
fn an_app_is_zack_by_its_identifier_and_its_program() {
    let pc = Computer::new();
    let id = |id: &str| format!("<key>CFBundleIdentifier</key>\n  <string>{id}</string>");
    let program = "<key>CFBundleExecutable</key><string>zack-app</string>";
    for (text, ours) in [
        (plist(APP_ID, "zack-app"), true),
        (plist(APP_ID, "zack-desktop"), true),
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
        assert_eq!(is_old(&pc.at("A.app")), ours, "{text}");
    }
}

#[test]
fn only_the_bytes_and_the_folder_of_a_release_are_ours() {
    let pc = Computer::new();
    assert!(is_old(&pc.put("zack", OLD)) && is_old(&pc.link("a", "zack")));
    for text in ["", NEW, "#!/bin/sh\n# X-Zack-Proof\necho 0.1.0\n"] {
        assert!(
            !is_old(&pc.put("mine/zack", text)) && !is_old(&pc.at("mine")),
            "{text}"
        );
    }
    assert!(!is_old(&pc.link("dead", "gone/zack.mjs")));
    pc.put("both/zack", OLD);
    assert!(!is_old(&pc.at("both")));
    pc.put("both/zack-app", OLD);
    assert!(is_old(&pc.version_1("one")) && is_old(&pc.at("both")));
    assert!(is_old(&pc.link("b", "one/zack-desktop")));
    // One more file, one folder, one file less, or one that somebody changed.
    for (dir, file) in [("one", "notes"), ("both", "notes/a"), ("one", ENTRY)] {
        let at = pc.at(dir).join(file);
        let before = fs::read_to_string(&at).ok();
        pc.put(&format!("{dir}/{file}"), "mine");
        assert!(!is_old(&pc.at(dir)), "{dir}/{file}");
        match before {
            Some(text) => drop(pc.put(&format!("{dir}/{file}"), &text)),
            None if is_dir(at.parent().unwrap()) && at.parent() != Some(&pc.at(dir)) => {
                fs::remove_dir_all(at.parent().unwrap()).unwrap();
            }
            None => fs::remove_file(at).unwrap(),
        }
        assert!(is_old(&pc.at(dir)), "{dir}");
    }
    fs::remove_file(pc.at("one/LICENSE")).unwrap();
    assert!(!is_old(&pc.at("one")));
}

#[test]
fn copies_go_to_the_trash_and_what_nobody_knows_is_not_even_named() {
    let pc = Computer::new();
    pc.version_1("Downloads/Zack");
    pc.version_1("Desktop/Zack");
    pc.put("Down loads/zack", OLD);
    pc.put(
        ".config/user-dirs.dirs",
        "XDG_DOWNLOAD_DIR=\"$HOME/Down loads\"\n",
    );
    pc.put(".local/bin/zack", OLD);
    pc.link("bin/zack", "Down loads/zack");
    let menu = format!(".local/share/applications/{ENTRY}");
    pc.put(&menu, VERSION_1);
    let mine = [
        "opt/.zack-update-mine/previous/notes.txt",
        "opt/zack-notes/LICENSE",
        "opt/zack-notes/zack",
        ".cargo/bin/zack",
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
    // `Downloads` is not the folder of downloads here.
    let said = ["3 older copies of Zack are in the Trash."];
    assert_eq!(pc.rest(), (said.map(String::from).to_vec(), false));
    assert_eq!(pc.trash(), ["Zack", ENTRY, "zack", "zack.2", "zack.3"]);
    for (path, text) in mine.iter().zip(texts) {
        assert_eq!(pc.read(path), text, "{path}");
    }
    let info = pc.read(".local/share/Trash/info/Zack.trashinfo");
    let from = format!(
        "\nPath={}\nDeletionDate=20",
        pc.at("Desktop/Zack").display()
    );
    assert!(info.contains(&from), "{info}");
    let all = ["zack", "zack.2", "zack.3"];
    let info = all.map(|n| pc.read(&format!(".local/share/Trash/info/{n}.trashinfo")));
    assert!(info.concat().contains("/Down%20loads/zack\n"), "{info:?}");
    assert_eq!(pc.rest(), (vec![], false));
}

#[test]
fn source_code_builds_and_other_places_are_never_touched() {
    let pc = Computer::new();
    for mark in [".git", "Cargo.toml", "CACHEDIR.TAG"] {
        pc.put(&format!("Downloads/{mark}"), "x");
        pc.put("Downloads/zack", OLD);
        assert_eq!(pc.rest(), (vec![], false), "{mark}");
        fs::remove_dir_all(pc.at("Downloads")).unwrap();
    }
    let store = pc.store();
    let receipt = Receipt::of(&store).unwrap();
    let here = Tidy::new(pc.here(true), &receipt).here;
    for (path, may) in [
        ("Downloads/Zack.app", true),
        ("Games/Zack.app", true),
        ("work/target/release/Zack.app", false),
        ("Library/Caches/Zack.app", false),
        (".Trash/Zack.app", false),
        ("Applications/.zack-new-1/kept/Zack.app", false),
        // The Zack that stays, and what is in it.
        ("Applications/Zack.app", false),
        ("Applications/Zack.app/Contents/Zack.app", false),
        // Another disk and the home of somebody else.
        ("../backup/Zack.app", false),
        ("../other/Applications/Zack.app", false),
    ] {
        let at = pc.app(path, APP_ID, "zack-app");
        assert_eq!(here.may_go(&Seen::of(&at).unwrap()), may, "{path}");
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
    let (said, again) = pc.rest();
    let line = format!("An older Zack is still in {}: ", old.display());
    assert!(
        again && said.len() == 1 && said[0].starts_with(&line),
        "{said:?}"
    );
    assert_eq!(pc.read("Downloads/zack"), OLD);
    // The one that had the place of the new command waits beside it.
    pc.put(BIN, OLD);
    pc.install(NEW).unwrap();
    assert_eq!(pc.read(BIN), NEW);
    let waits = || {
        entries(&pc.at(".local/bin"))
            .into_iter()
            .find(|p| is_dir(p))
    };
    let kept = waits().unwrap().join("kept/zack");
    assert_eq!(fs::read_to_string(&kept).unwrap(), OLD);
    assert!(fs::read_dir(other.join("info")).unwrap().next().is_none());
    // Now there is a trash.
    fs::remove_dir_all(&other).unwrap();
    fs::remove_file(pc.at(".local/share/Trash")).unwrap();
    assert_eq!(
        pc.tidy(|tidy| tidy.retire().map(|()| tidy.again)).unwrap(),
        false
    );
    assert_eq!(pc.rest().0.len(), 1);
    assert_eq!((waits(), pc.trash().len()), (None, 2));
}

#[test]
fn what_changed_since_somebody_looked_stays() {
    let pc = Computer::new();
    let at = pc.put("Downloads/zack", OLD);
    let to = pc.at("to");
    let seen = Seen::of(&at).unwrap();
    // The same file with other bytes, then another one, then another folder behind the name.
    fs::write(&at, "mine").unwrap();
    assert!(seen.shift(&to).is_err());
    let seen = Seen::of(&at).unwrap();
    fs::rename(&at, pc.at("Downloads/a")).unwrap();
    pc.put("Downloads/zack", "mine");
    assert!(seen.shift(&to).is_err());
    let seen = Seen::of(&at).unwrap();
    fs::rename(pc.at("Downloads"), pc.at("D")).unwrap();
    pc.link("Downloads", "D");
    assert!(seen.shift(&to).is_err() && !to.exists());
    let seen = Seen::of(&at).unwrap();
    pc.put("to", "taken");
    assert!(seen.shift(&to).is_err());
    fs::remove_file(&to).unwrap();
    seen.shift(&to).unwrap();
    assert_eq!(pc.read("to"), "mine");
    // Also between the look of a run and its move.
    let old = pc.put("opt/zack", OLD);
    pc.tidy(|tidy| {
        let seen = Seen::of(&old).unwrap();
        pc.put("opt/zack", "mine");
        tidy.away(&seen, &old);
        assert!(tidy.again && tidy.moved == 0);
    });
    assert_eq!(pc.read("opt/zack"), "mine");
}

#[test]
fn an_install_that_fails_leaves_everything_as_it_was() {
    let pc = Computer::new();
    pc.put(BIN, OLD);
    let broken = "#!/bin/sh\nexit 1\n";
    let why = pc.install(broken).unwrap_err().to_string();
    assert!(why.contains("does not start"), "{why}");
    assert_eq!(pc.read(BIN), OLD);
    assert_eq!(entries(&pc.at(".local/bin")).len(), 1);
    assert!(pc.trash().is_empty());
    // The same where Zack itself was before. It is still on the list.
    pc.install(NEW).unwrap();
    assert_eq!((pc.read(BIN), pc.trash().len()), (NEW.into(), 1));
    let list = pc.read(".config/zack/receipt.json");
    let store = pc.store();
    let receipt = Receipt::of(&store).unwrap();
    let mut swap = Swap::new(&receipt);
    let now = Seen::of(&pc.at(BIN)).unwrap();
    swap.begin(&now.path).unwrap();
    swap.aside(&now).unwrap();
    receipt.link(&now.path, &pc.at("other")).unwrap();
    swap.undo().unwrap();
    assert_eq!(
        (pc.read(BIN), pc.read(".config/zack/receipt.json")),
        (NEW.into(), list)
    );
    // Before the old one moved, nothing in the place is new.
    let mut swap = Swap::new(&receipt);
    swap.begin(&now.path).unwrap();
    swap.undo().unwrap();
    assert_eq!(pc.read(BIN), NEW);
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
    assert!(pc.read(BIN).contains("X-Zack-Proof"));
    // A folder that leads into another home, with an old Zack in it.
    fs::remove_dir_all(pc.at(".local/bin")).unwrap();
    let theirs = pc.put("../other/bin/zack", OLD);
    pc.link(".local/bin", "../other/bin");
    let why = pc.install(NEW).unwrap_err().to_string();
    assert!(
        why.contains("in the home of somebody else, so nothing"),
        "{why}"
    );
    assert_eq!(fs::read_to_string(theirs).unwrap(), OLD);
    let store = pc.store();
    let receipt = Receipt::of(&store).unwrap();
    let here = Tidy::new(pc.here(false), &receipt).here;
    let elsewhere = here.is_elsewhere(&pc.at(".local/bin"));
    assert!(elsewhere && here.is_elsewhere(Path::new("/home/other/bin")));
    assert!(!here.is_elsewhere(&pc.at("bin")) && !here.is_elsewhere(Path::new("/usr/bin")));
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
    assert!(is_old(&pc.at("Downloads/Zack")) && is_old(&pc.at(&menu)));
    assert_eq!(pc.read(".local/bin/zack-app"), OLD);
}

/// The app was opened from its proper place, and nobody made a command for it.
#[test]
fn a_terminal_finds_the_new_command_before_the_last_old_one_goes() {
    let pc = Computer::new();
    let store = pc.store();
    let receipt = Receipt::of(&store).unwrap();
    let tidy = Tidy::new(pc.here(true), &receipt);
    let place = pc.put(".cargo/bin/zack", OLD);
    let old = || vec![Seen::of(&place).unwrap()];
    // It does not start, so the old one is there again.
    assert!(tidy.reach(false, &mut old()).is_err());
    assert_eq!(pc.read(".cargo/bin/zack"), OLD);
    pc.put("Applications/Zack.app/Contents/Resources/bin/zack", NEW);
    let mut some = old();
    tidy.reach(false, &mut some).unwrap();
    assert!(some.is_empty() && tidy.here.is_ours_now(&place));
    assert_eq!(pc.read(".cargo/bin/zack"), NEW);
    // Without any there is one in the usual place.
    fs::remove_file(&place).unwrap();
    tidy.reach(false, &mut vec![]).unwrap();
    assert_eq!(pc.read(BIN), NEW);
}

#[cfg(target_os = "linux")]
#[test]
fn a_program_that_runs_stays_and_so_does_one_that_nobody_can_tell() {
    let pc = Computer::new();
    let dir = pc.at("Downloads/zack-1");
    fs::create_dir_all(&dir).unwrap();
    let mut open = vec![];
    for name in ["zack-app", "zack"] {
        fs::copy("/usr/bin/sleep", dir.join(name)).unwrap();
        let mut run = Command::new(dir.join(name));
        run.arg("30");
        open.push(fork::patiently(|| run.spawn()).unwrap());
    }
    let left = |path: &Path| {
        let seen = Seen::of(path).unwrap();
        pc.tidy(|tidy| tidy.leave(&[&seen]))
    };
    assert_eq!(left(&dir), [dir.clone()].into());
    assert!(left(&dir.join("zack")).is_empty());
    for mut one in open {
        one.kill().unwrap();
        one.wait().unwrap();
    }
    assert!(left(&dir).is_empty());
    // This system has no `ps` that a Mac has, or it takes too long.
    assert_eq!(mac_running("exit 1"), None);
    assert_eq!(mac_running("echo"), None);
    assert_eq!(
        mac_running("echo ' 7 /a/zack-app'"),
        Some(vec![(7, "/a/zack-app".into())])
    );
}
#[cfg(target_os = "linux")]
fn mac_running(ps: &str) -> Option<Vec<(u32, PathBuf)>> {
    mac::processes(Command::new("sh").args(["-c", ps]))
}

#[test]
fn only_a_zack_in_its_proper_place_tidies_up() {
    let pc = Computer::new();
    let (home, all) = (pc.at(""), pc.at("../all"));
    let inner = "Contents/Resources/bin/zack";
    let is = |exe: PathBuf| Here::at(&home, &exe, &all).is_some();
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
    let limit = Duration::from_millis(100);
    assert_eq!(answer(Command::new("sleep").arg("60"), limit), None);
    assert!(start.elapsed() < Duration::from_secs(30));
    let said = answer(Command::new("echo").arg("yes"), Duration::from_secs(30));
    assert_eq!(said.as_deref(), Some("yes\n"));
}
