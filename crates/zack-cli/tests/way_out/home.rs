//! A whole home folder instead of one file. The real `install.sh` and the real `zack` run in a
//! home full of files that are not Zack's, in and around every place that Zack touches. The person
//! works on in between. Afterwards everything of theirs is as they left it, down to the byte, the
//! mode and the link, and whatever of Zack is still there was named.
//!
//! Only programs that belong to another system or to the network are replaced.
use super::{CODEX, CURSOR, Dice, HERMES, Kind, OPENCODE, PROFILE, chmod, words};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};
use zack_cli::{
    profile::{Profile, Store},
    proof::ProofKey,
};
use zack_proto::{Id, Seq};

const NEWER: &str = ".config/opencode/opencode.jsonc";
pub const COMMAND: &str = ".local/bin/zack";
pub const VIEWER: &str = ".local/bin/zack-app";
const SKILL: &str = ".claude/skills/zack/SKILL.md";
const HOOK: &str = "node /opt/bin/zack hook stop claude";

/// A signed release and stand-ins for the network and the other system.
struct Release {
    dir: PathBuf,
    /// A server that knows this sign-in.
    origin: String,
}
fn program(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, format!("#!/bin/sh\n{text}\n")).unwrap();
    chmod(path, 0o755);
}
pub fn plist(id: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict>\n<key>CFBundleName</key><string>Zack</string>\n<key>CFBundleIdentifier</key>\n<string>{id}</string>\n</dict></plist>\n"
    )
}
fn sh(dir: &Path, line: &str) -> String {
    let out = Command::new("sh")
        .args(["-ec", line])
        .current_dir(dir)
        .output();
    let out = out.unwrap();
    let why = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{line}: {why}");
    String::from_utf8(out.stdout).unwrap()
}
fn server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut reader = BufReader::new(&stream);
                let (mut first, mut length) = (String::new(), 0);
                let _ = reader.read_line(&mut first);
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) < 3 {
                        break;
                    }
                    let line = line.to_lowercase();
                    if let Some(n) = line.strip_prefix("content-length:") {
                        length = n.trim().parse().unwrap();
                    }
                }
                let _ = reader.take(length).read_to_end(&mut vec![]);
                let brief = json!({"actor":Id::from_u128(2),"through":"1","open":[],"unread":[],"changes":[],"more":false});
                let (status, body) = match first.split(' ').nth(1).unwrap_or_default() {
                    "/api/v1/op/prime" => (200, json!({"data":brief,"event_id":null,"seq":"1"})),
                    "/oauth/revoke" => (200, json!({})),
                    _ => (
                        404,
                        json!({"error":{"code":"not_found","message":"no","next_step":"no"}}),
                    ),
                };
                let body = body.to_string();
                let _ = write!(
                    &stream,
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            });
        }
    });
    origin
}
fn release() -> &'static Release {
    static ONE: OnceLock<Release> = OnceLock::new();
    ONE.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("zack-release-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let release = dir.join("release");
        let zack = format!("exec '{}' \"$@\"", env!("CARGO_BIN_EXE_zack"));
        // Like the real one, it looks after its own files and refuses those of others.
        let app = r#"lib="$HOME/.local/lib/zack-app" bin="$HOME/.local/bin/zack-app"
case $1 in
--install-linux)
  mkdir -p "$lib/bin" "$HOME/.local/bin"; cp "$0" "$lib/bin/zack-app"
  if [ -e "$bin" ] && [ "$(readlink "$bin")" != "$lib/bin/zack-app" ]; then echo refusing >&2; exit 0; fi
  ln -sfn "$lib/bin/zack-app" "$bin";;
--uninstall-linux)
  if [ "$(readlink "$bin")" = "$lib/bin/zack-app" ]; then rm -f "$bin"; fi
  rm -rf "$lib"; rmdir "$HOME/.local/lib" 2>/dev/null || :;;
--unsent) cat "$2";;
esac"#;
        program(&release.join("zack-x86_64-unknown-linux-gnu"), &zack);
        program(&release.join("Zack/bin/zack"), &zack);
        program(&release.join("Zack/bin/zack-app"), app);
        let bundle = release.join("mac/Zack.app/Contents");
        program(&bundle.join("MacOS/zack-app"), app);
        program(&bundle.join("Resources/bin/zack"), &zack);
        fs::write(bundle.join("Info.plist"), plist("io.github.duozokker.zack")).unwrap();
        sh(
            &release,
            "tar -czf Zack-linux-x64.tar.gz Zack; tar -cf Zack-macos.zip -C mac Zack.app
             sha256sum zack-* Zack-* >SHA256SUMS
             openssl genpkey -algorithm ed25519 -out ../key.pem 2>/dev/null
             openssl pkeyutl -sign -inkey ../key.pem -rawin -in SHA256SUMS -out SHA256SUMS.sig",
        );
        let bin = dir.join("bin");
        program(
            &bin.join("curl"),
            &format!(
                "while [ $# -gt 0 ]; do case $1 in -o) out=$2; shift;; https://*) url=$1;; esac; shift; done\ncp '{}'/\"${{url##*/}}\" \"$out\"",
                release.display()
            ),
        );
        let system = "case $1 in -s) echo $SYSTEM;; *) echo x86_64;; esac";
        program(&bin.join("uname"), system);
        let ditto = "[ \"$1\" != -x ] || { mkdir -p \"$4\"; exec tar -xf \"$3\" -C \"$4\"; }\nexec cp -R \"$1\" \"$2\"";
        program(&bin.join("ditto"), ditto);
        for (name, text) in [("open", ""), ("nohup", ""), ("sysctl", "exit 1"), ("pgrep", "exit 1")] {
            program(&bin.join(name), text);
        }
        let key = sh(&dir, "openssl pkey -in key.pem -pubout");
        let origin = server();
        let text = include_str!("../../../zack-server/src/install.sh")
            .replace("@BASE@", "https://release.example")
            .replace("@KEY@", key.trim_end())
            .replace("@SSH_KEY@", "")
            .replace("@ORIGIN@", &origin);
        fs::write(dir.join("install.sh"), text).unwrap();
        Release { dir, origin }
    })
}

/// One thing of a home: a folder, a link or a file, with its mode.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Folder(u32),
    Link(PathBuf),
    File(u32, String),
}
pub type Tree = BTreeMap<String, Item>;
pub fn tree(root: &Path) -> Tree {
    let mut found = Tree::new();
    let mut open = vec![root.to_path_buf()];
    while let Some(dir) = open.pop() {
        for entry in fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let meta = fs::symlink_metadata(&path).unwrap();
            let mode = meta.permissions().mode() & 0o7777;
            let item = if meta.is_symlink() {
                Item::Link(fs::read_link(&path).unwrap())
            } else if meta.is_dir() {
                open.push(path.clone());
                Item::Folder(mode)
            } else {
                let bytes = fs::read(&path).unwrap_or_default();
                Item::File(mode, String::from_utf8_lossy(&bytes).into_owned())
            };
            let name = path.strip_prefix(root).unwrap().to_str().unwrap();
            found.insert(name.into(), item);
        }
    }
    found
}
fn kind(path: &str) -> Option<Kind> {
    match path {
        CODEX => Some(Kind::Toml),
        HERMES => Some(Kind::Yaml),
        CURSOR
        | OPENCODE
        | NEWER
        | ".claude.json"
        | ".gemini/settings.json"
        | ".gemini/antigravity/mcp_config.json"
        | ".gemini/config/mcp_config.json" => Some(Kind::Json),
        _ => None,
    }
}
fn section(path: &str) -> &'static str {
    match path {
        OPENCODE | NEWER => "mcp",
        CODEX | HERMES => "mcp_servers",
        _ => "mcpServers",
    }
}

#[derive(Clone, Debug)]
pub enum Step {
    Install,
    Connect,
    /// One of the edits of `Kind::edit`, to a file of a client.
    Edit(&'static str, u64),
    /// More text at the end.
    More(&'static str),
    /// Another folder in the line that the installer wrote.
    Line,
    /// The person's own file, new or in place of the one that is there.
    Own(&'static str),
    Rename(&'static str, &'static str),
}
/// A home while a person works in it, with Zack and, in `own`, as it would be without.
pub struct Life {
    pub system: &'static str,
    pub home: PathBuf,
    pub own: Tree,
    /// Files whose words may stand in another order, see `any_file_with_any_edit…`.
    pub moved: Vec<&'static str>,
    pub edited: Vec<&'static str>,
    pub said: String,
    pub story: String,
}
impl Drop for Life {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.home);
    }
}
impl Life {
    /// `before`: the files of the person, or a link for `-> target`.
    pub fn new(system: &'static str, before: &[(&'static str, String)]) -> Self {
        let home = std::env::temp_dir().join(format!("zh{:08x}", rand::random::<u32>()));
        fs::create_dir_all(home.join("apps")).unwrap();
        for (path, text) in before {
            let path = home.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            match text.strip_prefix("-> ") {
                Some(target) => symlink(target, &path).unwrap(),
                None => fs::write(&path, text).unwrap(),
            }
        }
        // Zack's own folder is private, whoever made it.
        for (path, item) in tree(&home) {
            let private = path.starts_with(".config/zack");
            match item {
                Item::Folder(_) => chmod(&home.join(path), if private { 0o700 } else { 0o755 }),
                Item::File(..) => chmod(&home.join(path), if private { 0o600 } else { 0o644 }),
                Item::Link(_) => {}
            }
        }
        chmod(&home, 0o755);
        let own = tree(&home);
        Self {
            system,
            home,
            own,
            moved: vec![],
            edited: vec![],
            said: String::new(),
            story: format!("{system}, before: {before:#?}\n"),
        }
    }
    fn profile(&self) -> &'static str {
        match self.system {
            "Darwin" => ".zprofile",
            _ => ".profile",
        }
    }
    pub fn read(&self, path: &str) -> String {
        fs::read_to_string(self.home.join(path)).unwrap_or_default()
    }
    fn run(&mut self, command: &mut Command) -> bool {
        let release = release();
        let path = format!("{}:/usr/bin:/bin", release.dir.join("bin").display());
        let out = command
            .current_dir(&self.home)
            .env_clear()
            .env("HOME", &self.home)
            .env("ZACK_TEST_HOME", &self.home)
            .env("ZACK_HOME", self.home.join(".config/zack"))
            .env("ZACK_APPS_DIR", self.home.join("apps"))
            .env("ZACK_NO_CONNECT", "1")
            .env("SYSTEM", self.system)
            .env("DISPLAY", ":0")
            .env("PATH", path)
            .output()
            .unwrap();
        let text = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
        self.story += &format!("{command:?}\n  {}\n{text}", out.status);
        self.said += &text;
        out.status.success()
    }
    fn zack(&mut self, args: &[&str]) -> bool {
        self.run(Command::new(env!("CARGO_BIN_EXE_zack")).args(args))
    }
    pub fn script(&mut self, args: &[&str]) -> bool {
        self.run(
            Command::new("sh")
                .arg(release().dir.join("install.sh"))
                .args(args),
        )
    }
    /// Files on the disk and in `own` change in the same way.
    fn change(&mut self, path: &str, edit: impl Fn(&str) -> String) {
        let real = self.home.join(path);
        if real.is_file() {
            fs::write(&real, edit(&self.read(path))).unwrap();
        }
        // Through the link, if there is one.
        let mut name = path.to_owned();
        while let Some(Item::Link(to)) = self.own.get(&name) {
            name = to.to_str().unwrap().into();
        }
        if let Some(Item::File(_, text)) = self.own.get_mut(&name) {
            *text = edit(text);
        } else if self.home.join(&name).is_file() {
            // Zack made the file. From now on it holds something of the person.
            let mode = self.mode(&name);
            self.own.insert(name, Item::File(mode, edit("")));
        }
    }
    fn mode(&self, path: &str) -> u32 {
        let meta = fs::metadata(self.home.join(path)).unwrap();
        meta.permissions().mode() & 0o7777
    }
    pub fn step(&mut self, step: &Step) {
        self.story += &format!("{step:?}\n");
        match *step {
            Step::Install => {
                self.script(&[]);
            }
            Step::Connect => {
                if !self.home.join(".config/zack").exists() {
                    // Zack makes its folder itself, or it cannot know that it was its own.
                    self.zack(&["doctor"]);
                }
                let store = Store::open(self.home.join(".config/zack")).unwrap();
                if store.list().unwrap().is_empty() {
                    let key = ProofKey::generate();
                    let now: zack_proto::Time = std::time::SystemTime::now().into();
                    let profile = Profile {
                        profile_id: PROFILE.into(),
                        origin: release().origin.clone(),
                        label: "test".into(),
                        workspace_id: Id::from_u128(1),
                        actor_id: Id::from_u128(2),
                        connection_id: Id::from_u128(3),
                        access_token: "at".into(),
                        refresh_token: "rt".into(),
                        token_expires_at: now + chrono::Duration::hours(2),
                        proof_private_key_b64: key.private_b64(),
                        proof_public_key_b64: key.public_b64(),
                        replica_seq: Seq::ZERO,
                        briefing_seq: Seq::ZERO,
                        signal_seq: Seq::ZERO,
                        refresh_unknown_since: None,
                    };
                    store.save(&profile).unwrap();
                }
                self.zack(&["doctor"]);
            }
            Step::Edit(path, what) => {
                let kind = kind(path).unwrap();
                let there = |t: &Tree| matches!(t.get(path), Some(Item::File(..) | Item::Link(_)));
                if !there(&self.own) || !self.home.join(path).is_file() {
                    return;
                }
                let read = |t: &str| kind.read(t).ok();
                let own = match &self.own[path] {
                    Item::File(_, text) => text.clone(),
                    _ => self.read(&format!("dot/{}", path.rsplit('/').next().unwrap())),
                };
                // What nobody can read, nobody edits by its structure either.
                let (Some(data), Some(_)) = (read(&own), read(&self.read(path))) else {
                    return;
                };
                let blank = kind == Kind::Json && data.is_null();
                // A strict reader knows no comments.
                let comment = kind == Kind::Json && what == 3 && section(path) != "mcp";
                if comment || blank && matches!(what, 3 | 6) {
                    return;
                }
                if what == 2 && data[section(path)].is_null() {
                    self.moved.push(path);
                }
                self.edited.push(path);
                self.change(path, |text| kind.edit(what, text, section(path)));
            }
            Step::More(path) => self.change(path, |text| {
                let end = if text.is_empty() || text.ends_with('\n') {
                    ""
                } else {
                    "\n"
                };
                format!("{text}{end}export MORE=1\n")
            }),
            Step::Line => {
                let profile = self.profile();
                let before = self.read(profile);
                let after = before.replace("export PATH=\"", "export PATH=\"/opt/mytools:");
                if after != before {
                    fs::write(self.home.join(profile), &after).unwrap();
                    let mode = self.mode(profile);
                    let mut name = profile.to_owned();
                    while let Some(Item::Link(to)) = self.own.get(&name) {
                        name = to.to_str().unwrap().into();
                    }
                    self.own.insert(name, Item::File(mode, after));
                }
            }
            Step::Own(path) => {
                let real = self.home.join(path);
                // Not into a folder that is not there, and not over a folder.
                if !real.parent().unwrap().is_dir() || real.is_dir() {
                    return;
                }
                let _ = fs::remove_file(&real);
                fs::write(&real, format!("my own {path}\n")).unwrap();
                chmod(&real, 0o600);
                let text = format!("my own {path}\n");
                self.own.insert(path.into(), Item::File(0o600, text));
                // Every folder with a file of the person in it has to stay.
                for dir in Path::new(path).ancestors().skip(1) {
                    let name = dir.to_str().unwrap().to_owned();
                    if !name.is_empty() && !self.own.contains_key(&name) {
                        let mode = self.mode(&name);
                        self.own.insert(name, Item::Folder(mode));
                    }
                }
            }
            Step::Rename(from, to) => {
                let (old, new) = (self.home.join(from), self.home.join(to));
                if old.is_file() && !new.exists() && self.own.contains_key(from) {
                    fs::rename(old, new).unwrap();
                    let item = self.own.remove(from).unwrap();
                    self.own.insert(to.into(), item);
                    if self.edited.contains(&from) {
                        self.edited.push(to);
                    }
                    if self.moved.contains(&from) {
                        self.moved.push(to);
                    }
                }
            }
        }
    }
    /// Ends it the way a person does. Everything that is wrong afterwards, one line each.
    fn end(mut self) -> Vec<String> {
        self.said.clear();
        self.zack(&["disconnect"]);
        let gone = self.script(&["--uninstall"]);
        let left = tree(&self.home);
        let mut wrong = vec![];
        for (path, own) in &self.own {
            let now = left.get(path);
            if now == Some(own) {
                continue;
            }
            // A client's file reads the same, with the same words. Only blanks may differ, and
            // only if the person changed it in the meantime.
            if let (Some(Item::File(mode, now)), Item::File(was, own)) = (now, own)
                && mode == was
                && let Some(kind) = kind(path).or_else(|| kind(self.links_to(path)?))
                && self
                    .edited
                    .iter()
                    .any(|e| e.rsplit('/').next() == path.rsplit('/').next())
                && let (Ok(a), Ok(b)) = (kind.read(now), kind.read(own))
            {
                let sorted = |text: &str| {
                    let mut all: Vec<char> = words(text).chars().collect();
                    all.sort_unstable();
                    all
                };
                let moved = self
                    .moved
                    .iter()
                    .any(|m| m.rsplit('/').next() == path.rsplit('/').next());
                let blank = |v: &Value| v.is_null() || *v == json!({});
                let same = match moved {
                    _ if words(own).is_empty() => blank(&a) && blank(&b),
                    true => a == b && sorted(now) == sorted(own),
                    false => a == b && words(now) == words(own),
                };
                if same {
                    continue;
                }
            }
            // The line may stay if Zack says so.
            if let (Some(Item::File(mode, now)), Item::File(was, own)) = (now, own)
                && mode == was
                && self.said.contains("the line in ")
            {
                let mark = "# added by the Zack installer\n";
                let end = now.find(mark).map_or(0, |i| i + mark.len());
                let start = now[..end].trim_end().rfind('\n').unwrap_or(0);
                // It came with an empty line, and with a line feed if the last line had none.
                let mut heads = [Some(&now[..start]), now[..start].strip_suffix('\n')].into_iter();
                if heads.any(|h| h.is_some_and(|h| *own == format!("{h}{}", &now[end..]))) {
                    continue;
                }
            }
            wrong.push(format!("{path} was {own:?} and is {now:?}"));
        }
        let root = self.home.to_str().unwrap();
        let named = |path: &str| {
            // Whoever names a folder names what is in it.
            Path::new(path)
                .ancestors()
                .take_while(|p| *p == Path::new(path) || p.components().count() > 1)
                .any(|p| self.said.contains(&format!("{root}/{}", p.display())))
        };
        // An agent that is still connected needs everything else.
        if !self.said.contains("Zack stays for now") {
            for (path, item) in &left {
                let folder = matches!(item, Item::Folder(_));
                let filled = left.keys().any(|k| k.starts_with(&format!("{path}/")));
                if !self.own.contains_key(path) && !(folder && filled) && !named(path) {
                    wrong.push(format!("{path} stayed and nobody said so"));
                }
            }
        }
        for line in self.said.lines() {
            if let Some((name, _)) = line.trim().split_once(" of /")
                && line.starts_with("  ")
                && !left.contains_key(&format!(".config/zack/config-backup/{name}"))
            {
                wrong.push(format!("the copy {name} was named and is gone"));
            }
        }
        // `gone` is a promise.
        if gone && left.contains_key(".config/zack/profiles/test-0a1b2c3d/profile.json") {
            wrong.push("the sign-in stayed".into());
        }
        if !wrong.is_empty() {
            wrong.push(std::mem::take(&mut self.story));
        }
        wrong
    }
    /// The place that leads to this file through a link.
    fn links_to(&self, path: &str) -> Option<&str> {
        let links = self.own.iter();
        let mut links = links.filter(|(_, i)| matches!(i, Item::Link(to) if to.ends_with(path) || Path::new(path).ends_with(to.file_name().unwrap())));
        links.next().map(|(from, _)| from.as_str())
    }
}
fn live(system: &'static str, before: &[(&'static str, &str)], steps: &[Step]) {
    let before: Vec<_> = before.iter().map(|(p, t)| (*p, t.to_string())).collect();
    let mut life = Life::new(system, &before);
    for step in steps {
        life.step(step);
    }
    let wrong = life.end();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

// What the reviews found, each as one life.

#[test]
fn a_file_with_a_name_twice_is_touched_by_no_path() {
    let text =
        format!(r#"{{"theme":"night","theme":"day","hooks":{{"Stop":[{{"command":"{HOOK}"}}]}}}}"#);
    let files = [".gemini/settings.json", ".claude/settings.json"].map(|p| (p, &*text));
    live("Linux", &files, &[Step::Connect]);
}
#[test]
fn text_that_looks_like_a_hook_stays_outside_of_the_hooks() {
    let example = format!(r#"[{{"command":"{HOOK}","name":"my sample"}}]"#);
    let files = [
        (CURSOR, format!(r#"{{"examples":{example},"theme":"blue"}}"#)),
        (
            ".claude/settings.json",
            format!(r#"{{"mine":{{"presets":{example}}},"theme":"dark"}}"#),
        ),
        (
            ".gemini/settings.json",
            r#"{"user_data":[{"command":"node","args":["/opt/bin/zack","hook","custom"]},{"command":"echo"}]}"#.into(),
        ),
    ];
    let files = files.each_ref().map(|(p, t)| (*p, t.as_str()));
    live("Linux", &files, &[Step::Connect]);
}
#[test]
fn a_copy_that_was_there_before_is_not_zacks() {
    let copy = ".config/zack/config-backup/mcp.json";
    live("Linux", &[(CURSOR, "{}"), (copy, "{}")], &[Step::Connect]);
}
#[test]
fn two_files_of_one_name_have_two_copies() {
    let (first, second) = (
        ".gemini/antigravity/mcp_config.json",
        ".gemini/config/mcp_config.json",
    );
    let steps = [Step::Connect, Step::Edit(first, 1)];
    live("Linux", &[(first, "{}"), (second, "{}")], &steps);
}
#[test]
fn an_edited_line_and_an_empty_profile_stay() {
    for system in ["Linux", "Darwin"] {
        for before in ["", "export A=1", "export A=1\n"] {
            let profile = if system == "Darwin" {
                ".zprofile"
            } else {
                ".profile"
            };
            live(system, &[(profile, before)], &[Step::Install, Step::Line]);
            live(system, &[(profile, before)], &[Step::Install]);
            live(
                system,
                &[(profile, before)],
                &[Step::Install, Step::More(profile)],
            );
        }
    }
}
#[test]
fn an_app_with_a_similar_name_stays() {
    let id = plist("io.github.duozokker.zack.notes");
    let note = "<!-- io.github.duozokker.zack -->";
    for folder in ["Applications", "apps"] {
        for text in [id.clone(), plist("org.example") + note] {
            let info: &'static str = format!("{folder}/Zack.app/Contents/Info.plist").leak();
            let notes: &'static str = format!("{folder}/Zack.app/Contents/notes").leak();
            let files = [(info, &*text), (notes, "personal")];
            live("Darwin", &files, &[]);
            live("Darwin", &files, &[Step::Install]);
        }
    }
}
#[test]
fn a_command_that_nobody_installed_stays() {
    for system in ["Linux", "Darwin"] {
        for place in [COMMAND, VIEWER] {
            live(system, &[(place, "my command")], &[]);
            live(system, &[(place, "my command")], &[Step::Install]);
        }
        live(system, &[], &[Step::Install, Step::Own(COMMAND)]);
    }
}
#[test]
fn own_files_in_zacks_folder_stay() {
    let names = [
        ".config/zack/profiles/notes.txt",
        ".config/zack/app/notes.txt",
        ".config/zack/default-profile/notes.txt",
        ".config/zack/daemon-notes.sock",
    ];
    live("Linux", &names.map(|n| (n, "text")), &[]);
}
#[test]
fn a_renamed_file_of_opencode_is_found_again() {
    live(
        "Linux",
        &[(NEWER, "{}")],
        &[Step::Connect, Step::Rename(NEWER, OPENCODE)],
    );
}

/// `ZACK_HOMES=500 ZACK_SEED=1 TMPDIR=/dev/shm cargo test --test way_out any_home`
#[test]
fn any_home_with_any_life_is_the_persons_again() {
    let number = |name: &str| std::env::var(name).ok()?.parse::<u64>().ok();
    let homes = number("ZACK_HOMES").unwrap_or(40);
    let first = number("ZACK_SEED").unwrap_or(1);
    release();
    let bad: Vec<String> = std::thread::scope(|scope| {
        let part = |n: u64| {
            let seeds = (first..first + homes).filter(move |s| s % 4 == n);
            seeds.filter_map(random).collect::<Vec<_>>()
        };
        let parts: Vec<_> = (0..4).map(|n| scope.spawn(move || part(n))).collect();
        parts.into_iter().flat_map(|p| p.join().unwrap()).collect()
    });
    // All of them, so that one run shows every kind of failure.
    assert!(bad.is_empty(), "{} homes\n{}", bad.len(), bad.join("\n"));
}
fn random(seed: u64) -> Option<String> {
    let dice = &mut Dice(seed);
    let system = if dice.roll(3) == 0 { "Darwin" } else { "Linux" };
    let profile = if system == "Darwin" {
        ".zprofile"
    } else {
        ".profile"
    };
    let mut before: Vec<(&'static str, String)> = vec![];
    if dice.roll(4) > 0 {
        let texts = [
            "",
            "export A=1",
            "export A=1\n",
            "a\n\n",
            "# added by the Zack installer, says my note\n",
        ];
        let text = texts[dice.roll(5) as usize].to_owned();
        if dice.roll(4) == 0 {
            before.push(("dot/profile", text));
            before.push((profile, "-> dot/profile".into()));
        } else {
            before.push((profile, text));
        }
    }
    // The files of the clients: good ones, broken ones, and ones with something like a hook.
    let hook = [
        format!(r#""examples":[{{"command":"{HOOK}"}}]"#),
        format!(r#""hooks":{{"Mine":[{{"hooks":[{{"command":"{HOOK}"}}]}}]}}"#),
        format!(
            r#""hooks":{{"Stop":[{{"hooks":[{{"type":"command","command":"{HOOK}","note":"mine"}}]}}]}}"#
        ),
        r#""hooks":{"Stop":[{"hooks":[{"type":"command","command":"echo node zack hook"}]}]}"#
            .into(),
    ];
    let opencode = if dice.yes() { OPENCODE } else { NEWER };
    for path in [
        CODEX,
        HERMES,
        CURSOR,
        opencode,
        ".claude.json",
        ".gemini/settings.json",
        ".gemini/antigravity/mcp_config.json",
        ".gemini/config/mcp_config.json",
        ".claude/settings.json",
        ".cursor/hooks.json",
        ".codex/hooks.json",
    ] {
        let hook = &hook[dice.roll(4) as usize];
        let kind = kind(path).unwrap_or(Kind::Json);
        let text = match dice.roll(8) {
            0 | 1 => continue,
            2 if kind == Kind::Json => format!("{{\"word\":\"alpha\",\"word\":\"b\",{hook}}}"),
            2 => "word: [alpha\nword = 1\n".into(),
            3 if kind == Kind::Json => format!("{{\"word\":\"alpha\",{hook},}}"),
            4 if kind == Kind::Json => format!("{{\n  \"word\": \"alpha\",\n  {hook}\n}}"),
            5 => ["", "{}"][usize::from(kind == Kind::Json)].into(),
            _ if section(path) == "mcp" || kind != Kind::Json => kind.file(dice, section(path)),
            _ => json!({"word":"alpha", section(path):{"other":{"command":"x"}}}).to_string(),
        };
        if kind == Kind::Json && dice.roll(8) == 0 && path == CURSOR {
            before.push(("dot/mcp.json", text));
            before.push((path, "-> ../dot/mcp.json".into()));
        } else {
            before.push((path, text));
        }
    }
    // Names that Zack uses too.
    for (path, one_in) in [
        (COMMAND, 10),
        (VIEWER, 10),
        ("Applications/Zack.app/Contents/Info.plist", 5),
        ("apps/Zack.app/Contents/Info.plist", 10),
        ("apps/.zack-new.1/mine", 6),
        (".config/zack/notes.txt", 4),
        (".config/zack/profiles/notes.txt", 4),
        (".config/zack/app/notes.txt", 4),
        (".config/zack/daemon-notes.sock", 4),
        (".config/zack/config-backup/mcp.json", 3),
        (".config/zack/config-backup/config.toml", 3),
        (".config/zack/config-backup/mcp_config.json.2", 4),
        (".config/zack/v1-backup/mine", 4),
        (".config/systemd/user/zack-mine.service", 4),
        (".cursor/mcp.json.zack.bak", 4),
        (".claude/CLAUDE.md", 3),
        (".claude/skills/mine/SKILL.md", 3),
        (SKILL, 8),
        (".claude/skills/zack/mine.md", 5),
        (".codex/AGENTS.md", 3),
        (".local/share/zack-app/mine.txt", 4),
        (".local/share/zack-app/mine.sqlite3", 4),
    ] {
        if dice.roll(one_in) == 0 {
            let text = match path {
                p if p.ends_with(".plist") => plist("io.github.duozokker.zack.notes"),
                // The same bytes that Zack keeps, which prove nothing.
                p if p.contains("mcp") && dice.yes() => "{}".into(),
                p if p.contains("config.toml") && dice.yes() => String::new(),
                p if p.ends_with(".md") && dice.yes() => String::new(),
                p => format!("mine: {p}"),
            };
            before.push((path, text));
        }
    }
    let mut life = Life::new(system, &before);
    let installed = dice.roll(4) > 0;
    if installed {
        life.step(&Step::Install);
    }
    if dice.roll(6) > 0 {
        life.step(&Step::Connect);
    }
    for _ in 0..dice.roll(6) {
        let files = [
            CODEX,
            HERMES,
            CURSOR,
            opencode,
            ".claude.json",
            ".gemini/settings.json",
        ];
        let step = match dice.roll(12) {
            0 if installed => Step::Install,
            1 => Step::Connect,
            2 => Step::Line,
            3 => Step::More(profile),
            4 => {
                let places = [
                    SKILL,
                    COMMAND,
                    ".claude/skills/zack/mine.md",
                    ".config/zack/app/later.txt",
                    ".config/zack/profiles/test-0a1b2c3d/later.txt",
                    ".config/zack/config-backup/later.txt",
                    ".codex/skills/zack/later.txt",
                ];
                Step::Own(places[dice.roll(7) as usize])
            }
            5 if opencode == NEWER => Step::Rename(NEWER, OPENCODE),
            _ => Step::Edit(files[dice.roll(6) as usize], dice.roll(9)),
        };
        life.step(&step);
    }
    let wrong = life.end();
    (!wrong.is_empty()).then(|| format!("seed {seed}: {}", wrong.join("\n")))
}
