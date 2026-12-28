//! What `zack disconnect` leaves behind: the person's files as if Zack had never been there. It
//! takes away only what Zack put there, and says what it could not take away.
#![cfg(unix)]
#![allow(clippy::disallowed_methods)]
mod home;
mod install;
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::{DirBuilderExt, PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::{Command, Output},
};
use zack_cli::{
    adapters::{self, Homes, Launch},
    dir::{Accounts, Dir},
    document, jsonc, legacy,
    profile::{Profile, Store},
    proof::ProofKey,
    receipt::Receipt,
};
use zack_proto::{Id, Seq};

const PROFILE: &str = "test-0a1b2c3d";
const CODEX: &str = ".codex/config.toml";
const HERMES: &str = ".hermes/config.yaml";
const CURSOR: &str = ".cursor/mcp.json";
const OPENCODE: &str = ".config/opencode/opencode.json";

struct Home(PathBuf);
impl Home {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("zo{:08x}", rand::random::<u32>()));
        fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
        Self(path)
    }
    fn at(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
    fn write(&self, name: &str, text: impl AsRef<[u8]>) -> PathBuf {
        let path = self.at(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }
    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.at(name)).unwrap()
    }
    fn root(&self) -> PathBuf {
        self.at("zack")
    }
    fn store(&self) -> Store {
        Store::open(self.root()).unwrap()
    }
    fn homes(&self) -> Homes {
        Homes::at(&self.0)
    }
    /// The part of `zack connect` that touches files. Every client has to be connected.
    fn connect(&self, code: bool) {
        let (homes, store) = (self.homes(), self.store());
        let launch = Launch::new(Path::new("/opt/zack/bin/zack"), PROFILE, code).unwrap();
        let receipt = Receipt::of(&store).unwrap();
        let reports = adapters::install_clients(&homes, &receipt, &launch);
        assert!(reports.iter().all(|r| r.ok()), "{reports:?}");
        legacy::clean(&homes, &receipt);
        adapters::install_skills(&homes, &receipt);
    }
    /// The whole command. Without a sign-in it asks no server.
    fn disconnect(&self) -> (bool, String) {
        let output = self.zack(&["disconnect"]);
        let text = [output.stdout, output.stderr].concat();
        (output.status.success(), String::from_utf8(text).unwrap())
    }
    fn zack(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_zack"))
            .args(args)
            .env_clear()
            .env("ZACK_TEST_HOME", &self.0)
            .env("ZACK_HOME", self.root())
            .output()
            .unwrap()
    }
}
impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
/// Saves a sign-in as `zack connect` would.
fn sign_in(store: &Store, origin: &str) {
    let key = ProofKey::generate();
    let now: zack_proto::Time = std::time::SystemTime::now().into();
    let profile = Profile {
        profile_id: PROFILE.into(),
        origin: origin.into(),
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
fn chmod(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}
fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o7777
}

#[test]
fn what_the_person_added_behind_the_entry_stays_whole() {
    let home = Home::new();
    // Neither file ends with a line break.
    let codex = home.write(CODEX, "model = \"o3\"");
    let hermes = home.write(HERMES, "name: bot");
    home.connect(false);
    home.connect(false);
    let table = "[profiles.test]\nmodel = \"o4\"\n";
    fs::write(&codex, home.read(CODEX) + table).unwrap();
    fs::write(&hermes, home.read(HERMES) + "language: en\n").unwrap();
    let (gone, said) = home.disconnect();
    assert!(gone, "{said}");
    assert_eq!(home.read(CODEX), format!("model = \"o3\"\n\n{table}"));
    assert_eq!(home.read(HERMES), "name: bot\nlanguage: en\n");
    // The copies from before stay, because these files are not as they were.
    let copies = home.root().join("config-backup");
    let line = format!(
        "Copies of your files from before Zack stay in {}",
        copies.display()
    );
    assert!(said.contains(&line), "{said}");
    let copy = |name: &str| fs::read_to_string(copies.join(name)).unwrap();
    assert_eq!(copy("config.toml"), "model = \"o3\"");
    assert_eq!(copy("config.yaml"), "name: bot");
    assert_eq!(
        (mode(&copies), mode(&copies.join("config.toml"))),
        (0o700, 0o600)
    );
}

#[test]
fn backups_of_somebody_else_are_not_read_replaced_or_removed() {
    let home = Home::new();
    let notes = [
        home.write(".claude/CLAUDE.md.zack.bak", "my notes"),
        home.write(".cursor/mcp.json.zack.bak", "my notes too"),
    ];
    home.write(CURSOR, "{\"theme\":1}");
    home.connect(false);
    let beside = |dir: &str| fs::read_dir(home.at(dir)).unwrap().count();
    assert_eq!(beside(".cursor"), 2, "Zack puts nothing next to the file");
    let (gone, said) = home.disconnect();
    assert!(gone, "{said}");
    assert_eq!(fs::read_to_string(&notes[0]).unwrap(), "my notes");
    assert_eq!(fs::read_to_string(&notes[1]).unwrap(), "my notes too");
    assert_eq!(home.read(CURSOR), "{\"theme\":1}");
    assert!(!home.root().exists(), "the copy went with the way back");
}

/// The person wrote into the copy, and it happens to be what the file is now.
#[test]
fn an_edited_copy_stays() {
    let home = Home::new();
    home.write(CURSOR, "{}");
    home.connect(false);
    let mut now = document::json(&home.read(CURSOR)).unwrap();
    now["theme"] = json!("custom");
    home.write(CURSOR, now.to_string());
    let copy = home.write("zack/config-backup/mcp.json", r#"{"theme":"custom"}"#);
    chmod(&copy, 0o600);
    let (gone, said) = home.disconnect();
    assert!(gone && said.contains("mcp.json of "), "{said}");
    assert_eq!(home.read(CURSOR), r#"{"theme":"custom"}"#);
    assert!(copy.exists());
}

/// Whoever loses the list still learns which clients start Zack.
#[test]
fn entries_without_a_list_are_named_and_not_touched() {
    let home = Home::new();
    for file in [CODEX, HERMES, CURSOR, OPENCODE] {
        home.write(file, "");
    }
    // Somebody's own server of that name.
    let own = r#"{"mcpServers":{"zack":{"command":"/opt/zack","args":["serve"]}}}"#;
    home.write(".claude/settings.json", "{}");
    home.connect(false);
    home.write(".claude.json", own);
    let with = [CODEX, HERMES, CURSOR, OPENCODE].map(|file| home.read(file));
    fs::remove_file(home.root().join("receipt.json")).unwrap();
    let (gone, said) = home.disconnect();
    assert!(!gone, "{said}");
    for (file, with) in [CODEX, HERMES, CURSOR, OPENCODE].into_iter().zip(with) {
        assert!(said.contains(file), "{file}: {said}");
        assert_eq!(home.read(file), with);
    }
    assert!(!said.contains(".claude.json"), "{said}");
}

/// Both ways to set the listener up ask the same list.
#[test]
fn a_changed_listener_stays() {
    let home = Home::new();
    sign_in(&home.store(), "http://127.0.0.1:1");
    let unit = ".config/systemd/user/zack-test-0a1b2c3d.service";
    let agent = "Library/LaunchAgents/io.github.duozokker.zack.listener.test-0a1b2c3d.plist";
    let file = if cfg!(target_os = "macos") {
        agent
    } else {
        unit
    };
    let install = || home.zack(&["daemon", "--install-service"]);
    assert!(install().status.success() && install().status.success());
    let changed = home.read(file) + "# my change\n";
    home.write(file, &changed);
    let output = install();
    assert!(!output.status.success());
    let said = String::from_utf8(output.stderr).unwrap();
    assert!(said.contains("is not as Zack left it"), "{said}");
    assert_eq!(home.read(file), changed);
    let (gone, said) = home.disconnect();
    assert!(!gone && said.contains(file), "{said}");
    assert_eq!(home.read(file), changed);
}

/// Old instructions break agents, so a block of version 1 goes also when somebody wrote into it.
/// Then the whole file is kept beside it. Another marker is not one of version 1.
#[test]
fn a_changed_block_goes_and_the_file_is_kept_beside() {
    let home = Home::new();
    let block = "head\n<!-- zack:begin v4 -->\nmy notes\n<!-- zack:end -->\nfoot\n";
    let other = "head\n<!-- zack:begin v8 personal example -->\nmy notes\n<!-- zack:end -->\n";
    let file = home.write(".codex/AGENTS.md", block);
    home.write(".claude/CLAUDE.md", other);
    home.write(".codex/AGENTS.md.zack-old", "an older one");
    let store = home.store();
    let receipt = Receipt::of(&store).unwrap();
    let cleaned = legacy::clean(&home.homes(), &receipt);
    assert_eq!(cleaned.len(), 1, "{cleaned:?}");
    let place = fs::canonicalize(&file).unwrap();
    let copy = format!("{}.zack-old.2", place.display());
    assert!(cleaned[0].kept[0].contains(&copy), "{cleaned:?}");
    assert_eq!(home.read(".codex/AGENTS.md"), "head\nfoot\n");
    assert_eq!(home.read(".claude/CLAUDE.md"), other);
    let (gone, said) = home.disconnect();
    assert!(gone, "{said}");
    assert_eq!(home.read(".codex/AGENTS.md.zack-old"), "an older one");
    assert_eq!(fs::read_to_string(copy).unwrap(), block);
}

#[test]
fn an_unreadable_earlier_copy_is_never_replaced() {
    let home = Home::new();
    let store = home.store();
    let name = "ops-0123456789abcdef01234567.json";
    let kept = home.root().join("v1-backup");
    let retire = || {
        let dir = Dir::open(store.root()).unwrap();
        legacy::retire(&home.homes(), &dir)
    };
    home.write(&format!("zack/{name}"), "old");
    assert!(matches!(retire(), Some(Ok(_))));
    chmod(&kept.join(name), 0o000);
    let source = home.write(&format!("zack/{name}"), "new");
    assert!(matches!(retire(), Some(Ok(_))));
    chmod(&kept.join(name), 0o600);
    let copy = |name: String| fs::read_to_string(kept.join(name)).unwrap();
    assert_eq!(copy(name.into()), "old");
    assert_eq!(copy(format!("{name}.2")), "new");
    assert!(!source.exists());

    // Whatever has the name is not followed.
    let outside = home.write("outside", "mine");
    fs::remove_file(kept.join(name)).unwrap();
    symlink(&outside, kept.join(name)).unwrap();
    home.write(&format!("zack/{name}"), "newer");
    retire();
    assert_eq!(home.read("outside"), "mine");
    assert_eq!(copy(format!("{name}.3")), "newer");
}

#[test]
fn own_settings_go_with_the_entry_and_are_named() {
    let home = Home::new();
    home.write(CURSOR, "{\n  \"theme\": 1\n}\n");
    home.write(CODEX, "model = \"o3\"\n");
    home.connect(false);
    let more = home
        .read(CURSOR)
        .replace("\"args\"", "\"timeout\": 123,\n      \"args\"");
    home.write(CURSOR, more);
    let more = home.read(CODEX) + "startup_timeout_sec = 45\n\n[mcp_servers.zack.env]\nA = \"1\"\n";
    home.write(CODEX, more);
    let (gone, said) = home.disconnect();
    assert!(gone, "{said}");
    assert!(
        said.contains("Cursor disconnected, with your own timeout setting\n"),
        "{said}"
    );
    let line = "Codex disconnected, with your own settings env, startup_timeout_sec\n";
    assert!(said.contains(line), "{said}");
    let cursor = document::json(&home.read(CURSOR)).unwrap();
    assert_eq!(cursor, json!({"theme":1}));
    let codex = document::toml(&home.read(CODEX)).unwrap();
    assert_eq!(
        codex,
        json!({"model":"o3"}),
        "nothing moved to another place"
    );
}

/// Release 0.1.0 wrote down its entries and skills, without the name of the client.
#[test]
fn the_lists_of_the_first_release_still_count() {
    let home = Home::new();
    home.write(CODEX, "");
    let cursor = home.write(CURSOR, "{\"theme\":1}");
    home.write(".claude/settings.json", "{}");
    home.connect(false);
    let launch = json!({"command":"/opt/zack/bin/zack","args":["mcp","--profile",PROFILE]});
    let real = |name: &str| {
        let path = fs::canonicalize(home.at(name)).unwrap();
        path.to_str().unwrap().to_owned()
    };
    let skill = real(".claude/skills/zack/SKILL.md");
    let digest = zack_cli::receipt::digest(&fs::read(&skill).unwrap());
    let old = |name: &str, list: Value| {
        let path = home.write(&format!("zack/{name}"), list.to_string());
        chmod(&path, 0o600);
    };
    old(
        "installed-clients.json",
        json!({ (real(CODEX)): launch, (real(CURSOR)): launch }),
    );
    old("installed-skills.json", json!({ (skill.clone()): digest }));
    fs::remove_file(home.root().join("receipt.json")).unwrap();
    // That release would have listed this one too.
    fs::remove_file(home.at(".claude.json")).unwrap();
    let (gone, said) = home.disconnect();
    assert!(gone, "{said}");
    assert!(said.contains("Codex disconnected\n"), "{said}");
    assert_eq!(home.read(CODEX).trim(), "");
    let cursor = document::strict_json(&fs::read_to_string(cursor).unwrap()).unwrap();
    assert_eq!(cursor["mcpServers"]["zack"], Value::Null);
    assert!(!Path::new(&skill).exists());
}

#[test]
fn a_changed_entry_stays_and_is_named() {
    let home = Home::new();
    home.write(CODEX, "");
    home.connect(false);
    let mine = home.read(CODEX).replace(PROFILE, "other-0a1b2c3d");
    home.write(CODEX, &mine);
    let (gone, said) = home.disconnect();
    assert!(!gone, "{said}");
    let line = "Codex keeps its Zack entry, because it was changed. Remove it from ";
    assert!(said.contains(line) && said.contains(CODEX), "{said}");
    assert_eq!(home.read(CODEX), mine);
    // Once the person took it out, nothing is left to do.
    home.write(CODEX, "");
    let (gone, said) = home.disconnect();
    assert!(gone, "{said}");
}

#[test]
fn a_byte_order_mark_does_not_hide_the_servers() {
    let home = Home::new();
    let before = "\u{feff}mcp_servers:\n  other:\n    url: https://x.test\n";
    home.write(HERMES, before);
    home.connect(false);
    let text = home.read(HERMES);
    assert_eq!(text.matches("mcp_servers:").count(), 1, "{text}");
    let data = document::yaml(text.strip_prefix('\u{feff}').unwrap()).unwrap();
    let servers: Vec<_> = data["mcp_servers"].as_object().unwrap().keys().collect();
    assert_eq!(servers, ["other", "zack"]);
    assert!(home.disconnect().0);
    assert_eq!(home.read(HERMES), before);
}

#[test]
fn both_files_of_opencode_are_looked_at() {
    let home = Home::new();
    home.write(OPENCODE, "{\"theme\":1}");
    home.connect(false);
    let newer = home.write(".config/opencode/opencode.jsonc", "{}");
    let (gone, said) = home.disconnect();
    assert!(gone, "{said}");
    assert_eq!(home.read(OPENCODE), "{\"theme\":1}");
    assert_eq!(fs::read_to_string(&newer).unwrap(), "{}");

    // Connected again in between, both have an entry and both lose it.
    fs::remove_file(&newer).unwrap();
    home.connect(false);
    fs::write(&newer, "{}").unwrap();
    home.connect(true);
    assert!(home.read(OPENCODE).contains("--code"));
    assert!(fs::read_to_string(&newer).unwrap().contains("--code"));
    assert!(home.disconnect().0);
    assert_eq!(home.read(OPENCODE), "{\"theme\":1}");
    assert_eq!(fs::read_to_string(&newer).unwrap(), "{}");
}

#[test]
fn disconnect_fails_as_long_as_something_stays() {
    let home = Home::new();
    let cursor = home.write(CURSOR, "{\"mcpServers\":{}}");
    home.write(CODEX, "");
    home.connect(false);
    chmod(&cursor, 0o444);
    for _ in 0..2 {
        let (gone, said) = home.disconnect();
        assert!(!gone, "{said}");
        assert!(said.contains("Cursor still has its Zack entry."), "{said}");
        assert!(said.contains("the file is read-only"), "{said}");
        assert!(said.contains("run zack disconnect again"), "{said}");
    }
    assert_eq!(home.read(CODEX), "", "the others go on");
    chmod(&cursor, 0o644);
    let (gone, said) = home.disconnect();
    assert!(gone, "{said}");
    assert_eq!(home.read(CURSOR), "{\"mcpServers\":{}}");
    assert!(!home.root().exists());

    // Without its list Zack can prove nothing, so it takes nothing and says so.
    home.connect(false);
    let list = home.read("zack/receipt.json");
    home.write("zack/receipt.json", "{ cut");
    let before = home.read(CURSOR);
    let (gone, said) = home.disconnect();
    assert!(!gone && said.contains("receipt.json"), "{said}");
    assert_eq!(home.read(CURSOR), before);
    home.write("zack/receipt.json", list);
    assert!(home.disconnect().0);
}

/// A person who writes the same name twice has a file that no parser reads.
#[test]
fn a_file_that_became_invalid_is_left_alone_until_it_is_repaired() {
    let home = Home::new();
    let twice = [
        (
            "Hermes",
            HERMES,
            "mcp_servers:\n  mine:\n    url: u\n",
            "  mine:\n    url: u\n",
        ),
        (
            "Codex",
            CODEX,
            "[mcp_servers.mine]\nurl = \"u\"\n",
            "[mcp_servers.mine]\nurl = \"u\"\n",
        ),
    ];
    for (_, file, text, _) in twice {
        home.write(file, text);
    }
    // JSON has a parser that reads this, but only the last of the two sections.
    let own = "{\"mcpServers\":{\"mine\":{\"url\":\"u\"}}}";
    home.write(CURSOR, own);
    home.connect(false);
    let cursor = home.read(CURSOR);
    let both = format!("{},{}", &own[..own.len() - 1], &cursor[1..]);
    home.write(CURSOR, &both);
    let good = twice.map(|(_, file, ..)| home.read(file));
    let broken = twice.map(|(_, file, _, again)| {
        home.write(file, home.read(file) + again);
        home.read(file)
    });
    let (gone, said) = home.disconnect();
    assert!(
        !gone && said.contains("Cursor still has its Zack entry."),
        "{said}"
    );
    assert_eq!(home.read(CURSOR), both);
    home.write(CURSOR, &cursor);
    for (n, (client, file, ..)) in twice.into_iter().enumerate() {
        let line = format!("{client} still has its Zack entry.");
        assert!(said.contains(&line), "{said}");
        assert_eq!(home.read(file), broken[n]);
        home.write(file, &good[n]);
    }
    let (gone, said) = home.disconnect();
    assert!(gone, "{said}");
    for (_, file, text, _) in twice {
        assert_eq!(home.read(file), text);
    }
    assert_eq!(home.read(CURSOR), own);
}

/// The same before Zack comes: nothing is written, and the line names the file and the reason.
#[test]
fn a_file_that_was_invalid_before_stays_byte_for_byte() {
    let home = Home::new();
    let broken = [
        (
            HERMES,
            "mcp_servers:\n  mine:\n    url: a\n  mine:\n    url: b\n",
        ),
        (
            CODEX,
            "[mcp_servers.mine]\nurl = \"a\"\n[mcp_servers.mine]\nurl = \"b\"\n",
        ),
        (
            CURSOR,
            "{\"mcpServers\":{\"mine\":{\"url\":\"a\"},\"mine\":{\"url\":\"b\"}}}\n",
        ),
    ];
    for (file, text) in broken {
        home.write(file, text);
    }
    let store = home.store();
    let launch = Launch::new(Path::new("/opt/zack/bin/zack"), PROFILE, false).unwrap();
    let receipt = Receipt::of(&store).unwrap();
    let reports = adapters::install_clients(&home.homes(), &receipt, &launch);
    for (file, text) in broken {
        let path = home.at(file);
        let report = reports.iter().find(|r| r.path == path).unwrap();
        let line = report.to_string();
        assert!(!report.ok(), "{line}");
        let place = format!("left unchanged. {}: ", path.display());
        assert!(
            line.contains(&place) && line.contains("duplicate"),
            "{line}"
        );
        assert_eq!(home.read(file), text);
    }
}

/// Somebody emptied every file by hand. Nothing of Zack is in them, so nothing stays.
#[test]
fn an_emptied_file_is_done_and_stays_empty() {
    let home = Home::new();
    let files = [CODEX, HERMES, CURSOR, OPENCODE];
    for file in files {
        home.write(file, "");
    }
    home.connect(false);
    for (n, file) in files.into_iter().enumerate() {
        home.write(file, ["", "\n"][n % 2]);
    }
    let (gone, said) = home.disconnect();
    assert!(gone, "{said}");
    for file in files {
        assert_eq!(home.read(file).trim(), "", "{file}");
    }
}

/// The person's own group can write to the home, which is how some systems set it up.
#[test]
fn a_home_open_to_its_own_group_is_accepted_as_it_is() {
    let home = Home::new();
    let person = home.at("person");
    let config = person.join(".config");
    fs::create_dir_all(&config).unwrap();
    chmod(&config, 0o755);
    chmod(&person, 0o775);
    let zack = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_zack"));
        let command = command.args(args).env_clear().env("HOME", &person);
        String::from_utf8(command.output().unwrap().stderr).unwrap()
    };
    let meta = fs::metadata(&person).unwrap();
    use std::os::unix::fs::MetadataExt;
    if !Accounts::here().only(meta.uid(), meta.gid()) {
        // For example a Mac, where every account has the group staff.
        assert!(zack(&["prime"]).contains("chmod go-w"));
        return;
    }
    // Setup gets as far as the server, and every other command as far as the missing sign-in.
    let said = zack(&["connect", "--url", "http://127.0.0.1:1"]);
    assert!(
        said.contains("127.0.0.1:1") && !said.contains("chmod"),
        "{said}"
    );
    // Offline it names the server and both ways on.
    let ways = "Try again:\nzack connect --url http://127.0.0.1:1\nOr use another server:";
    assert!(said.contains(ways), "{said}");
    let said = zack(&["prime"]);
    assert!(!said.contains("chmod"), "{said}");
    assert_eq!((mode(&person), mode(&config)), (0o775, 0o755));
    assert_eq!(mode(&config.join("zack")), 0o700);
}

// Any file, any edit

/// Small numbers from a seed, so that a failure can be repeated.
struct Dice(u64);
impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        // SplitMix64
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) % sides
    }
    fn yes(&mut self) -> bool {
        self.roll(2) == 0
    }
    /// Some of the pieces, in their order.
    fn some(&mut self, pieces: &[&str]) -> String {
        let taken = pieces.iter().filter(|_| self.yes());
        taken.copied().collect()
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Json,
    Toml,
    Yaml,
}
impl Kind {
    fn section(self, file: &str) -> &'static str {
        match self {
            Kind::Json if file == OPENCODE => "mcp",
            Kind::Json => "mcpServers",
            _ => "mcp_servers",
        }
    }
    fn read(self, text: &str) -> Result<Value, String> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        match self {
            Kind::Json => document::json(text),
            Kind::Toml => document::toml(text),
            Kind::Yaml => document::yaml(text),
        }
    }
    fn data(self, text: &str) -> Value {
        self.read(text).unwrap_or_else(|e| panic!("{e}\n{text}"))
    }
    /// A file that a person may have. `word` is something that an edit changes later.
    fn file(self, dice: &mut Dice, section: &str) -> String {
        let strict = !reads_comments(section);
        let mut text = match self {
            Kind::Json => {
                let servers = match dice.roll(5) {
                    0 => String::new(),
                    1 => format!("  \"{section}\": {{}},\n"),
                    2 => format!("  \"{section}\": {{\n  }},\n"),
                    3 => format!(
                        "  \"{section}\": {{\n    // mine\n    \"other\": {{ \"url\": \"u\", \"l\": [1, 2] }} // too\n  }},\n"
                    ),
                    _ => format!(
                        "  \"{section}\": {{\"a\": {{}}, \"zacky\": {{\"command\": \"zack\"}}}},\n"
                    ),
                };
                let first =
                    dice.some(&["  // top\n", "  \"word\": \"alpha\",\n", "  \"n\": 1.50,\n"]);
                let last = dice.some(&[
                    "  \"zack\": {\"x\": [\"zack\"]},\n",
                    "  /* block */\n",
                    "  \"t\": \"a // b, \\\" }\",\n",
                ]);
                let mut text = format!("{{\n{first}{servers}{last}}}\n");
                if strict {
                    for comment in ["  // top\n", "    // mine\n", " // too", "  /* block */\n"] {
                        text = text.replace(comment, "");
                    }
                }
                // JSON itself has no comma after the last member, and no comments.
                if (dice.yes() || strict)
                    && let Some(at) = text.rfind(",\n")
                {
                    text.remove(at);
                }
                match dice.roll(6) {
                    0 => String::new(),
                    1 => "{}".into(),
                    2 => json!({"word":"alpha", section:{"other":{"command":"x"}}}).to_string(),
                    _ => text,
                }
            }
            Kind::Toml => dice.some(&[
                "# top\n",
                "word = \"alpha\"\n",
                "at = 1979-05-27T07:32:00Z # when\n",
                "list = [\n  \"[mcp_servers.zack]\", # one\n  'b',\n]\n",
                "text = \"\"\"\n[mcp_servers.zack]\ncommand = 1\n\"\"\"\n",
                "\n",
                "[mcp_servers]\n",
                "[mcp_servers.other] # mine\ncommand = 'x'\n",
                "[mcp_servers.other.env]\nA = \"1\"\n\n",
                "\n# about fast\n",
                "[profiles.fast]\nf = 1.0\n",
                "[[rules]]\nx = { a = 1 }\n[[rules]]\n",
                "\n\n",
                "# end\n",
            ]),
            Kind::Yaml => {
                let servers = [
                    "mcp_servers:\n",
                    "mcp_servers: # mine\n  # first\n  other:\n    url: https://x.test\n",
                    "mcp_servers:\n    other:\n        command: x\n        args: [a, 'b # c']\n\n",
                    "mcp_servers:\n  zacky:\n    command: zack\n  # last\n",
                    "",
                ];
                let first = dice.some(&[
                    "# top\n",
                    "word: alpha\n",
                    "text: |\n  mcp_servers:\n    zack:\n      command: x\n\n",
                    "\n",
                ]);
                let last = dice.some(&[
                    "list:\n- a\n- zack: 1\n",
                    "\n# about n\n",
                    "n: 1.50\n",
                    "'q': \"a: # b\"\n",
                    "\n\n",
                ]);
                let servers = servers[dice.roll(5) as usize];
                format!("{first}{servers}{last}")
            }
        };
        if dice.roll(3) == 0 {
            text.truncate(text.trim_end().len());
        }
        if dice.roll(4) == 0 {
            text = text.replace('\n', "\r\n");
        }
        if dice.roll(4) == 0 {
            text.insert(0, '\u{feff}');
        }
        text
    }
    /// Something that a person does to the file, never inside our entry. It means the same in the
    /// file with and without us.
    fn edit(self, what: u64, text: &str, section: &str) -> String {
        let (mark, text) = match text.strip_prefix('\u{feff}') {
            Some(text) => ("\u{feff}", text),
            None => ("", text),
        };
        let windows = text.contains("\r\n");
        let mut text = text.replace("\r\n", "\n");
        let line_end = |text: &mut String| {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
        };
        // A second one of the same name would make the person's own file invalid.
        let there = match what {
            1 => text.contains("[later]") || text.contains("later:"),
            2 => text.contains("mcp_servers.mine]") || text.contains(" mine:"),
            _ => false,
        };
        match (what, self) {
            _ if there => {}
            (0, _) => text = text.replace("alpha", "beta"),
            (1, Kind::Json) => text = jsonc::set(&text, &["later"], &json!([1])).unwrap(),
            (1, _) => {
                line_end(&mut text);
                text += match self {
                    Kind::Toml => "[later]\nx = 1\n",
                    _ => "later: 1\n",
                };
            }
            (2, Kind::Json) => {
                text = jsonc::set(&text, &[section, "mine"], &json!({"url":"u"})).unwrap();
            }
            (2, Kind::Toml) => {
                line_end(&mut text);
                text += "[mcp_servers.mine]\nurl = \"u\"";
            }
            (2, Kind::Yaml) => {
                // Behind the header, as deep as the servers that are there.
                let lines: Vec<&str> = text.split_inclusive('\n').collect();
                let header = lines.iter().position(|l| l.starts_with("mcp_servers:"));
                match header {
                    None => {
                        line_end(&mut text);
                        text += "mcp_servers:\n  mine:\n    url: u\n";
                    }
                    Some(n) => {
                        let body = lines[n + 1..].iter();
                        let mut body =
                            body.filter(|l| !l.trim().is_empty() && !l.trim().starts_with('#'));
                        let first = body.next().copied().unwrap_or_default();
                        let pad = match first.len() - first.trim_start().len() {
                            0 => 2,
                            pad => pad,
                        };
                        let pad = " ".repeat(pad);
                        let mut head = lines[..=n].concat();
                        line_end(&mut head);
                        text = format!(
                            "{head}{pad}mine:\n{pad}  url: u\n{}",
                            lines[n + 1..].concat()
                        );
                    }
                }
            }
            (3, Kind::Json) if !reads_comments(section) => {}
            (3, Kind::Json) => text = text.replacen('{', "{\n// new\n", 1),
            (3, _) => text = format!("# new\n{text}"),
            (4, Kind::Json) => text += "\n\n",
            (4, _) => {
                line_end(&mut text);
                text += "\n# last words";
            }
            (5, _) => text.truncate(text.trim_end().len()),
            (6, Kind::Json) => text = jsonc::remove(&text, section, "other", false).unwrap(),
            _ => {}
        }
        if windows != (what == 7) {
            text = text.replace('\n', "\r\n");
        }
        format!("{mark}{text}")
    }
}
/// Only OpenCode. The other JSON clients could not read their own file any more.
fn reads_comments(section: &str) -> bool {
    section == "mcp"
}
/// Everything but blanks, commas and the byte order mark, comments included.
fn words(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, ',' | '\u{feff}'))
        .collect()
}

#[test]
fn any_file_with_any_edit_reads_as_if_zack_had_never_been_there() {
    let number = |name: &str| std::env::var(name).ok()?.parse::<u64>().ok();
    // More of them: ZACK_CASES=5000 TMPDIR=/dev/shm cargo test --test way_out any_file
    let cases = number("ZACK_CASES").unwrap_or(300);
    let first = number("ZACK_SEED").unwrap_or(1);
    let files = [
        (CURSOR, Kind::Json),
        (OPENCODE, Kind::Json),
        (CODEX, Kind::Toml),
        (HERMES, Kind::Yaml),
    ];
    for seed in first..first + cases {
        let dice = &mut Dice(seed);
        let home = Home::new();
        // What the person has without Zack.
        let mut plain = files.map(|(file, kind)| {
            let text = kind.file(dice, kind.section(file));
            kind.data(&text);
            home.write(file, &text);
            text
        });
        let before = plain.clone();
        home.connect(dice.yes());
        let edits = dice.roll(4);
        let mut moved = [false; 4];
        for _ in 0..edits {
            if dice.roll(4) == 0 {
                home.connect(dice.yes());
            }
            for (n, (file, kind)) in files.into_iter().enumerate() {
                let mut what = dice.roll(9);
                let section = kind.section(file);
                let own = kind.data(&plain[n]);
                if matches!(kind, Kind::Json) && own.is_null() && matches!(what, 3 | 6) {
                    // A blank file has no braces to write a comment into, and no servers.
                    what = 8;
                }
                // Added into the section that Zack made, it stands elsewhere than without Zack.
                moved[n] |= what == 2 && own[section].is_null();
                plain[n] = kind.edit(what, &plain[n], section);
                // What the person writes is valid without us.
                kind.data(&plain[n]);
                home.write(file, kind.edit(what, &home.read(file), section));
            }
        }
        if dice.yes() {
            home.connect(dice.yes());
        }
        let with = files.map(|(file, _)| home.read(file));
        let (gone, said) = home.disconnect();
        assert!(gone, "seed {seed}: {said}\n{}", with.join("\n----\n"));
        for (n, (file, kind)) in files.into_iter().enumerate() {
            let left = home.read(file);
            let story = format!(
                "seed {seed}, {file}\nwith Zack:\n{}\nafter:\n{left}\nwithout:\n{}",
                with[n], plain[n]
            );
            let own = words(&plain[n]);
            if file == CURSOR && !own.is_empty() {
                document::strict_json(left.trim_start_matches('\u{feff}')).expect(&story);
            }
            // A blank JSON file that was edited in between may be left as `{}`, which says the same.
            if matches!(kind, Kind::Json) && own.is_empty() {
                assert!(["", "{}"].contains(&&*words(&left)), "{story}");
            } else {
                assert_eq!(kind.data(&left), kind.data(&plain[n]), "{story}");
                let sorted = |text: &str| {
                    let mut all: Vec<char> = text.chars().collect();
                    all.sort_unstable();
                    all
                };
                if moved[n] {
                    assert_eq!(sorted(&words(&left)), sorted(&own), "{story}");
                } else {
                    assert_eq!(words(&left), own, "{story}");
                }
            }
            if edits == 0 {
                assert_eq!(left, before[n], "{story}");
            }
        }
    }
}
