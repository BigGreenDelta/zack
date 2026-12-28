//! Another program saves in the very moment between the last look of `put` and its step.
use super::*;
use crate::{
    adapters::{self, Homes, Launch, Wish},
    profile::Store,
    receipt::What,
};
use std::{cell::Cell, rc::Rc};

struct Home {
    dir: PathBuf,
    store: Store,
}
impl Home {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("zack-door-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        // Whatever the umask is: nobody else can write there.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        }
        let dir = os::canonicalize(&dir).unwrap();
        let store = Store::open(dir.join("z")).unwrap();
        Self { dir, store }
    }
    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.dir.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }
    fn homes(&self) -> Homes {
        let mut homes = Homes::at(&self.dir);
        homes.t3_wish = Wish::SetUp;
        homes
    }
    fn connect(&self) -> Vec<adapters::Report> {
        let launch = Launch::new(&self.dir.join("bin/zack"), "zack-0a1b2c3d").unwrap();
        let receipt = Receipt::of(&self.store).unwrap();
        adapters::install_clients(&self.homes(), &receipt, &launch)
    }
    fn disconnect(&self) -> Vec<crate::receipt::Gone> {
        adapters::remove_clients(&Receipt::of(&self.store).unwrap()).unwrap()
    }
    /// Nothing of `put` lies beside the file, and nothing of it is on the list.
    fn is_clean(&self, file: &Path) {
        let real = os::canonicalize(file).unwrap_or(file.into());
        let names = fs::read_dir(real.parent().unwrap()).unwrap();
        let names = names.map(|e| e.unwrap().file_name().into_string().unwrap());
        let left: Vec<_> = names.filter(|n| n.starts_with('.') && is_ours(n)).collect();
        assert_eq!(left, Vec::<String>::new());
        let receipt = Receipt::of(&self.store).unwrap();
        assert!(receipt.list().unfinished.is_empty());
    }
}
fn is_ours(name: &str) -> bool {
    [".tmp", ".old", ".back"].iter().any(|e| name.ends_with(e))
}
impl Drop for Home {
    fn drop(&mut self) {
        hook::end();
        let _ = fs::remove_dir_all(&self.dir);
    }
}
/// Like a program that writes a new file and gives it the name.
fn save(place: &Path, text: &str) {
    let half = place.with_file_name("half");
    fs::write(&half, text).unwrap();
    fs::rename(half, place).unwrap();
}
/// Somebody saves the first `texts.len()` times that there is a moment for it. Returns how often
/// there was one.
fn meanwhile(texts: Vec<String>, how: fn(&Path, &str)) -> Rc<Cell<usize>> {
    let (count, seen) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let shared = count.clone();
    hook::set(move |place| {
        if let Some(text) = texts.get(seen.get()) {
            how(place, text);
        }
        seen.set(seen.get() + 1);
        shared.set(seen.get());
    });
    count
}
/// With and without the single step that not every system has.
fn on_every_system(test: impl Fn()) {
    test();
    #[cfg(unix)]
    {
        hook::plain();
        test();
        hook::end();
    }
}
fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

#[test]
fn an_account_saved_at_the_last_moment_survives_connect_and_disconnect() {
    const NAME: &str = ".t3/userdata/settings.json";
    let with = |name: &str| {
        format!(
            "{{\n  // mine\n  \"providerInstances\": {{\"{name}\": {{\"driver\": \"codex\"}}}}\n}}\n"
        )
    };
    let in_place = |path: &Path, text: &str| fs::write(path, text).unwrap();
    on_every_system(|| {
        for (before, link) in [(true, false), (true, true), (false, false)] {
            for how in [save, in_place] {
                if link && cfg!(windows) {
                    continue;
                }
                let home = Home::new();
                let path = home.dir.join(NAME);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                if link {
                    let real = home.write("dotfiles/t3.json", &with("a"));
                    os::symlink(&real, &path).unwrap();
                } else if before {
                    home.write(NAME, &with("a"));
                }
                let count = meanwhile(vec![with("new")], how);
                let reports = home.connect();
                assert!(reports.len() == 1 && reports[0].ok(), "{reports:?}");
                assert!(count.get() >= 2, "it was tried again");
                let now = look(&path, Form::Jsonc).unwrap();
                assert_eq!(now["providerInstances"]["new"]["driver"], "codex");
                assert!(now["mcpServers"]["zack"].is_object());
                assert_eq!(path.is_symlink(), link);
                home.is_clean(&path);

                let text = read(&path).replace("\"new\"", "\"newer\"");
                meanwhile(vec![text], how);
                let gone = home.disconnect();
                assert!(gone.iter().all(|g| !g.stays), "{gone:?}");
                let now = look(&path, Form::Jsonc).unwrap();
                assert_eq!(now["providerInstances"]["newer"]["driver"], "codex");
                assert!(now["mcpServers"]["zack"].is_null());
                assert_eq!(path.is_symlink(), link);
                home.is_clean(&path);
                hook::set(|_| {});
            }
        }
    });
}
/// The same writer stands behind every client and every whole file.
#[test]
fn no_client_loses_what_it_saves_at_the_last_moment() {
    let files = [
        (".claude.json", "{\"theme\": 1}\n", "{\"theme\": 2}\n"),
        (".codex/config.toml", "model = \"a\"\n", "model = \"b\"\n"),
        (".cursor/mcp.json", "{\"theme\": 1}\n", "{\"theme\": 2}\n"),
        (
            ".gemini/settings.json",
            "{\"theme\": 1}\n",
            "{\"theme\": 2}\n",
        ),
        (
            ".gemini/config/mcp_config.json",
            "{\"theme\": 1}\n",
            "{\"theme\": 2}\n",
        ),
        (
            ".config/opencode/opencode.json",
            "{\"theme\": 1}\n",
            "{\"theme\": 2}\n",
        ),
        (".hermes/config.yaml", "theme: 1\n", "theme: 2\n"),
        (
            ".t3/userdata/settings.json",
            "{\"theme\": 1}\n",
            "{\"theme\": 2}\n",
        ),
    ];
    for (name, before, after) in files {
        let home = Home::new();
        let path = home.write(name, before);
        meanwhile(vec![after.into()], save);
        let reports = home.connect();
        assert!(reports.iter().all(adapters::Report::ok), "{reports:?}");
        assert!(read(&path).contains("zack"), "{name}");
        hook::set(|_| {});
        home.disconnect();
        assert_eq!(read(&path), after, "{name}");
        home.is_clean(&path);
    }
    // A whole file: nothing was there, or the one of Zack.
    let home = Home::new();
    let path = home.dir.join("SKILL.md");
    let receipt = Receipt::of(&home.store).unwrap();
    let place = |text: &str| receipt.place(What::Skill, &path, text.as_bytes(), 0o644);
    for before in [None, Some("of Zack")] {
        if let Some(text) = before {
            fs::remove_file(&path).unwrap();
            place(text).unwrap();
        }
        meanwhile(vec!["mine".into()], save);
        let why = place("newer").unwrap_err().to_string();
        assert!(why.contains("somebody else changed"), "{why}");
        assert_eq!(read(&path), "mine");
        hook::set(|_| {});
    }
    home.is_clean(&path);
}
#[test]
fn whoever_does_not_stop_saving_keeps_the_file() {
    on_every_system(|| {
        let home = Home::new();
        let path = home.write(".claude.json", "{}\n");
        let texts: Vec<String> = (0..40).map(|n| format!("{{\"n\": {n}}}\n")).collect();
        // Every second moment is the way back, and there nobody saves.
        let every = texts.iter().flat_map(|t| [t.clone(), t.clone()]);
        let quiet = |path: &Path, text: &str| {
            if !read(path).contains("zack") {
                save(path, text);
            }
        };
        let count = meanwhile(every.collect(), quiet);
        let reports = home.connect();
        let why = reports[0].to_string();
        assert!(why.contains("stays as the client wrote it"), "{why}");
        assert!(count.get() < 20 && read(&path).starts_with("{\"n\": "));
        assert!(!read(&path).contains("zack"));
        home.is_clean(&path);
    });
}
/// Without a single step there is a moment with nothing in the place. Whoever saves right then has
/// the place, and Zack begins again.
#[test]
fn a_save_between_the_two_steps_survives() {
    #[cfg(unix)]
    hook::plain();
    let home = Home::new();
    let path = home.write(".claude.json", "{\"n\": 1}\n");
    let came = Rc::new(Cell::new(false));
    let seen = came.clone();
    hook::set_between(move |place| {
        assert!(!place.exists());
        save(place, "{\"n\": 2}\n");
        seen.set(true);
    });
    let reports = home.connect();
    assert!(came.get() && reports[0].ok(), "{reports:?}");
    let now = look(&path, Form::Jsonc).unwrap();
    assert!(now["n"] == 2 && now["mcpServers"]["zack"].is_object());
    home.is_clean(&path);

    // On the way back, too. Then the place has the last one, and the one before is kept.
    drop(home);
    #[cfg(unix)]
    hook::plain();
    let home = Home::new();
    meanwhile(vec!["{\"n\": 3}\n".into()], save);
    let path = home.write(".cursor/mcp.json", "{}\n");
    let steps = Rc::new(Cell::new(0));
    fn again(steps: Rc<Cell<usize>>) {
        hook::set_between(move |place| {
            steps.set(steps.get() + 1);
            match steps.get() {
                2 => save(place, "{\"n\": 4}\n"),
                _ => again(steps.clone()),
            }
        });
    }
    again(steps);
    let reports = home.connect();
    let why = reports[0].to_string();
    assert_eq!(read(&path), "{\"n\": 4}\n", "{why}");
    let aside = why.rsplit(' ').next().unwrap();
    assert_eq!(read(Path::new(aside)), "{\"n\": 3}\n", "{why}");
}
/// The second save comes over the file of Zack, while the first one is on its way back.
#[test]
fn of_two_saves_the_last_one_counts_and_the_other_is_kept() {
    on_every_system(|| {
        let home = Home::new();
        let path = home.write(".claude.json", "{}\n");
        let texts = ["{\"n\": 1}\n", "{\"n\": 2}\n"];
        meanwhile(texts.map(String::from).into(), save);
        let why = home.connect()[0].to_string();
        assert_eq!(read(&path), texts[1]);
        let aside = why.rsplit(' ').next().unwrap();
        assert_eq!(read(Path::new(aside)), texts[0], "{why}");
        // It is the person's now.
        let receipt = Receipt::of(&home.store).unwrap();
        assert!(receipt.list().unfinished.is_empty());
        assert_eq!(receipt.clear().unwrap(), Vec::<String>::new());
        assert!(Path::new(aside).exists());
    });
}
/// Stopped in the middle, for example when the power went. What each file is says its name.
#[test]
fn what_a_stopped_change_leaves_behind_is_known() {
    let (new, old) = (Was::File(b"new".into()), Was::File(b"old".into()));
    let name = |end: &str| format!(".a.json.0.{}-{}{end}", new.mark(), old.mark());
    // What is in the place, what lies beside it, and both after the next start.
    for (place, aside, then, left) in [
        // Before the step, and after it.
        (Some("old"), "new", Some("old"), false),
        (Some("new"), "old", Some("new"), false),
        // Between two steps nothing is in the place.
        (None, "old", Some("old"), false),
        (None, "theirs", Some("theirs"), false),
        (Some("new"), "theirs", Some("new"), true),
        (None, "new", None, false),
    ] {
        for end in ASIDE {
            let home = Home::new();
            let (path, beside) = (home.dir.join("a.json"), home.write(&name(end), aside));
            if let Some(text) = place {
                fs::write(&path, text).unwrap();
            }
            let receipt = Receipt::of(&home.store).unwrap();
            let noted = |list: &mut crate::receipt::List| list.unfinished.insert(beside.clone());
            receipt.note(noted).unwrap();
            let said = receipt.clear().unwrap();
            assert_eq!(fs::read_to_string(&path).ok().as_deref(), then, "{aside}");
            assert_eq!((beside.exists(), said.len()), (left, usize::from(left)));
            assert!(receipt.list().unfinished.is_empty());
            if left {
                assert!(said[0].contains(&*beside.to_string_lossy()), "{said:?}");
            }
        }
    }
}
