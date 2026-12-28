//! Adds the managed `zack` MCP entry and the base skill to installed agent clients.
use crate::{
    door::{Edit, Form, Ours, Rules, edit_file, take},
    error::{Context, Error, Result},
    jsonc, legacy,
    receipt::{Gone, Receipt, What, digest},
    toml_section::{self, Entry},
    yaml_entry,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
    fmt, fs,
    path::{Path, PathBuf},
};

/// Where each client keeps its user configuration.
pub struct Homes {
    pub home: PathBuf,
    pub claude_json: PathBuf,
    pub claude: PathBuf,
    pub codex: PathBuf,
    /// XDG configuration root.
    pub config: PathBuf,
    /// Set for test homes. No service manager is contacted.
    pub isolated: bool,
}
impl Homes {
    pub fn at(home: impl Into<PathBuf>) -> Self {
        let home = home.into();
        Self {
            claude_json: home.join(".claude.json"),
            claude: home.join(".claude"),
            codex: home.join(".codex"),
            config: home.join(".config"),
            isolated: true,
            home,
        }
    }
    /// `ZACK_TEST_HOME` replaces the home directory and every client-specific override.
    pub fn from_env() -> Result<Self> {
        let var = |name| {
            std::env::var_os(name)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        if let Some(home) = var("ZACK_TEST_HOME") {
            return Ok(Self::at(home));
        }
        let mut homes = Self::at(var("HOME").ok_or_else(|| Error::invalid("Set HOME."))?);
        homes.isolated = false;
        if let Some(dir) = var("CLAUDE_CONFIG_DIR") {
            homes.claude_json = dir.join(".claude.json");
            homes.claude = dir;
        }
        if let Some(dir) = var("CODEX_HOME") {
            homes.codex = dir;
        }
        if let Some(dir) = var("XDG_CONFIG_HOME") {
            homes.config = dir;
        }
        Ok(homes)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Installed,
    Updated,
    Unchanged,
    /// Someone else's entry. The file was not modified.
    Collision(String),
    Failed(String),
}
#[derive(Debug)]
pub struct Report {
    pub name: &'static str,
    pub path: PathBuf,
    pub outcome: Outcome,
    /// Hooks of version 1 that went in the same edit.
    pub removed: usize,
}
impl Report {
    pub fn ok(&self) -> bool {
        !matches!(self.outcome, Outcome::Collision(_) | Outcome::Failed(_))
    }
}
impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = self.path.display();
        match &self.outcome {
            Outcome::Installed => write!(f, "{} added ({path})", self.name),
            Outcome::Updated => write!(f, "{} updated ({path})", self.name),
            Outcome::Unchanged => write!(f, "{} already set up ({path})", self.name),
            Outcome::Collision(what) => {
                write!(
                    f,
                    "{} left unchanged. {path} already has its own {what}",
                    self.name
                )
            }
            Outcome::Failed(why) => write!(f, "{} left unchanged. {path}: {why}", self.name),
        }
    }
}

/// The command and arguments of a managed entry. An entry counts as ours only when it equals
/// one on the receipt for that file, the one we are about to write, or what version 1 wrote.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Launch {
    pub command: String,
    pub args: Vec<String>,
}
impl Launch {
    pub fn new(exe: &Path, profile: &str, code: bool) -> Result<Self> {
        let command = exe
            .to_str()
            .filter(|_| exe.is_absolute())
            .ok_or_else(|| Error::invalid("The zack binary needs an absolute UTF-8 path."))?;
        let mut args = vec!["mcp".to_owned()];
        if code {
            args.push("--code".into());
        }
        args.extend(["--profile".into(), profile.into()]);
        Ok(Self {
            command: command.into(),
            args,
        })
    }
}
fn ours(current: Option<&Launch>, launch: &Launch, known: Option<&Installed>) -> bool {
    current
        .is_some_and(|c| c == launch || known.is_some_and(|k| k.wrote(c)) || legacy::is_server(c))
}

fn json_edit(
    text: &str,
    root: &Value,
    section: &str,
    launch: &Launch,
    known: Option<&Installed>,
    argv: bool,
) -> Result<Edit, String> {
    let entry = &root[section]["zack"];
    let args: Vec<&str> = launch.args.iter().map(String::as_str).collect();
    let mut command = vec![launch.command.as_str()];
    command.extend(&args);
    if entry.is_null() {
        let value = if argv {
            json!({"type":"local","enabled":true,"command":command})
        } else {
            json!({"command":launch.command,"args":args})
        };
        let text = jsonc::set(text, &[section, "zack"], &value)?;
        return Ok(Edit::Write(text, Outcome::Installed));
    }
    let list = |v: &Value| serde_json::from_value::<Vec<String>>(v.clone()).ok();
    let current = if argv {
        list(&entry["command"])
            .filter(|_| entry["type"] == "local")
            .and_then(|argv| {
                let (command, args) = argv.split_first()?;
                Some(Launch {
                    command: command.clone(),
                    args: args.into(),
                })
            })
    } else {
        entry["command"]
            .as_str()
            .zip(list(&entry["args"]))
            .map(|(command, args)| Launch {
                command: command.into(),
                args,
            })
    };
    if !ours(current.as_ref(), launch, known) {
        return Ok(Edit::Collision(format!("{section}.zack")));
    }
    // Neighbouring fields such as env or timeouts belong to the user.
    let mut text = text.to_owned();
    let fields = if argv {
        vec![("command", json!(command))]
    } else {
        vec![("command", json!(launch.command)), ("args", json!(args))]
    };
    for (name, value) in fields {
        if entry[name] != value {
            text = jsonc::set(&text, &[section, "zack", name], &value)?;
        }
    }
    Ok(Edit::Write(text, Outcome::Updated))
}
fn toml_edit(text: &str, launch: &Launch, known: Option<&Installed>) -> Result<Edit, String> {
    let table = ["mcp_servers", "zack"];
    let outcome = match toml_section::read(text, &table)? {
        Entry::Absent => Outcome::Installed,
        Entry::Table { command, args } => {
            let current = command
                .zip(args)
                .map(|(command, args)| Launch { command, args });
            if !ours(current.as_ref(), launch, known) {
                return Ok(Edit::Collision("mcp_servers.zack".into()));
            }
            Outcome::Updated
        }
        Entry::Other => return Ok(Edit::Collision("mcp_servers.zack".into())),
    };
    let text = toml_section::write(text, &table, &launch.command, &launch.args)?;
    Ok(Edit::Write(text, outcome))
}

fn yaml_edit(text: &str, launch: &Launch, known: Option<&Installed>) -> Result<Edit, String> {
    let outcome = match yaml_entry::read(text)? {
        yaml_entry::Entry::Absent => Outcome::Installed,
        yaml_entry::Entry::Found(current) if ours(current.as_ref(), launch, known) => {
            Outcome::Updated
        }
        yaml_entry::Entry::Found(_) => return Ok(Edit::Collision("mcp_servers.zack".into())),
    };
    Ok(Edit::Write(yaml_entry::write(text, launch)?, outcome))
}

/// How one client writes down its servers.
#[derive(Clone, Copy)]
struct Client {
    form: Form,
    section: &'static str,
}
impl Client {
    fn of(name: &str) -> Self {
        let (form, section) = match name {
            "Codex" => (Form::Toml, "mcp_servers"),
            "Hermes" => (Form::Yaml, "mcp_servers"),
            // One `command` list. It reads comments in both of its files.
            "OpenCode" => (Form::Jsonc, "mcp"),
            _ => (Form::Json, "mcpServers"),
        };
        Self { form, section }
    }
    fn put(
        self,
        text: &str,
        data: &Value,
        launch: &Launch,
        known: Option<&Installed>,
    ) -> Result<Edit, String> {
        match self.form {
            Form::Toml => toml_edit(text, launch, known),
            Form::Yaml => yaml_edit(text, launch, known),
            form => json_edit(text, data, self.section, launch, known, form == Form::Jsonc),
        }
    }
    /// Takes the entry out by its structure. `made`: the section came with it.
    fn cut(self, text: &str, made: bool) -> Result<String, String> {
        match self.form {
            Form::Toml => {
                toml_section::remove(text, &["mcp_servers", "zack"], "# zack connect: MCP")
            }
            Form::Yaml => yaml_entry::remove(text, made),
            _ => jsonc::remove(text, self.section, "zack", made),
        }
    }
    /// What the entry holds when nobody added anything to it.
    fn entry(self, launch: &Launch) -> Value {
        let Launch { command, args } = launch;
        if self.form == Form::Jsonc {
            let argv: Vec<_> = std::iter::once(command).chain(args).collect();
            return json!({"type":"local","enabled":true,"command":argv});
        }
        json!({"command":command,"args":args})
    }
    /// Whether the entry in the file starts this launch.
    fn starts(self, entry: &Value, launch: &Launch) -> bool {
        let ours = self.entry(launch);
        ["command", "args"].iter().all(|k| entry[k] == ours[k])
    }
    /// Leaves everything but the entry. An empty section says as much as none.
    fn others(self, data: &mut Value) {
        let Some(root) = data.as_object_mut() else {
            return;
        };
        let section = root.get_mut(self.section).and_then(Value::as_object_mut);
        section.map(|s| s.remove("zack"));
        let blank = |v: &Value| v.is_null() || *v == json!({});
        if root.get(self.section).is_some_and(blank) {
            root.remove(self.section);
        }
    }
}
struct Target {
    name: &'static str,
    path: PathBuf,
}
/// The configuration files of every client that is on this machine.
fn targets(homes: &Homes, receipt: &Receipt) -> Vec<Target> {
    let opencode = homes.config.join("opencode");
    let files = ["opencode.jsonc", "opencode.json"].map(|name| opencode.join(name));
    let read = files.iter().find(|p| p.exists() || p.is_symlink());
    let read = read.unwrap_or(&files[1]).clone();
    // An entry in the file that OpenCode read earlier is still ours.
    let earlier = files
        .into_iter()
        .filter(|p| *p != read && p.exists() && receipt.list().clients.contains_key(&real(p)));
    let gemini = homes.home.join(".gemini");
    let antigravity = gemini.join("antigravity");
    let (cursor, hermes) = (homes.home.join(".cursor"), homes.home.join(".hermes"));
    let shared = gemini.join("config/mcp_config.json");
    let cli = gemini.join("settings.json");
    [
        ("Claude Code", homes.claude_json.clone(), &homes.claude),
        ("Codex", homes.codex.join("config.toml"), &homes.codex),
        ("Cursor", cursor.join("mcp.json"), &cursor),
        (
            "Antigravity",
            antigravity.join("mcp_config.json"),
            &antigravity,
        ),
        // Newer releases share one file between the editor and its command line.
        ("Antigravity", shared.clone(), &shared),
        ("Gemini CLI", cli.clone(), &cli),
        ("OpenCode", read.clone(), &opencode),
    ]
    .into_iter()
    .chain(earlier.map(|path| ("OpenCode", path, &opencode)))
    .chain([("Hermes", hermes.join("config.yaml"), &hermes)])
    .filter(|(_, path, marker)| path.exists() || marker.is_dir())
    .map(|(name, path, _)| Target { name, path })
    .collect()
}
/// What we wrote into one file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Installed {
    client: String,
    launch: Launch,
    /// What stood there before. It still does when the last edit was cut short.
    earlier: Option<Launch>,
    /// The way back to the file without the entry, byte for byte. Without it the entry goes by
    /// its structure.
    back: Option<Undo>,
    /// The section came with the entry.
    made: bool,
    /// The file was not there before.
    created: bool,
}
impl Installed {
    /// What the list of 0.1.0 says about it.
    pub fn earlier(launch: Launch) -> Self {
        Self {
            client: String::new(),
            launch,
            earlier: None,
            back: None,
            made: false,
            created: false,
        }
    }
    fn wrote(&self, launch: &Launch) -> bool {
        self.launch == *launch || self.earlier.as_ref() == Some(launch)
    }
}
/// Takes one edit back, as long as the whole file still is the one that it made.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Undo {
    /// Of the file with the edit.
    digest: String,
    at: usize,
    /// How many bytes the edit put there, and what stood there before.
    wrote: usize,
    was: String,
}
impl Undo {
    fn between(before: &str, after: &str) -> Self {
        let same = |a: &mut dyn Iterator<Item = (char, char)>| -> usize {
            a.take_while(|(a, b)| a == b)
                .map(|(a, _)| a.len_utf8())
                .sum()
        };
        let at = same(&mut before.chars().zip(after.chars()));
        let (was, wrote) = (&before[at..], &after[at..]);
        let tail = same(&mut was.chars().rev().zip(wrote.chars().rev()));
        Self {
            digest: digest(after.as_bytes()),
            at,
            wrote: wrote.len() - tail,
            was: was[..was.len() - tail].into(),
        }
    }
    fn apply(&self, text: &str) -> Option<String> {
        if digest(text.as_bytes()) != self.digest {
            return None;
        }
        let (head, rest) = (text.get(..self.at)?, text.get(self.at + self.wrote..)?);
        Some([head, &self.was, rest].concat())
    }
}
/// The file behind all links. For one that is not there yet, its folder counts.
pub fn real(path: &Path) -> PathBuf {
    let canonical = fs::canonicalize(path).or_else(|e| match (path.parent(), path.file_name()) {
        (Some(dir), Some(name)) => fs::canonicalize(dir).map(|dir| dir.join(name)),
        _ => Err(e),
    });
    canonical.unwrap_or_else(|_| path.into())
}
/// Where a file of a client is now. OpenCode reads its file under two names, so a person may have
/// given it the other one.
fn found(place: &Path) -> Option<PathBuf> {
    if place.exists() {
        return Some(place.into());
    }
    let other = match place.file_name()?.to_str()? {
        "opencode.json" => "opencode.jsonc",
        "opencode.jsonc" => "opencode.json",
        _ => return None,
    };
    Some(place.with_file_name(other)).filter(|p| p.exists())
}

/// Whether the entries on this machine start the two-tool surface.
pub fn uses_code(receipt: &Receipt, profile: &str) -> bool {
    let list = receipt.list();
    list.clients
        .values()
        .map(|i| &i.launch)
        .any(|l| l.args.iter().any(|a| a == "--code") && l.args.iter().any(|a| a == profile))
}

/// Callers hold the `lock_clients` lock.
pub fn install_clients(homes: &Homes, receipt: &Receipt, launch: &Launch) -> Vec<Report> {
    let mut reports = vec![];
    for Target { name, path } in targets(homes, receipt) {
        let removed = Cell::new(0);
        let result = install_client(name, &path, receipt, launch, &removed);
        reports.push(Report {
            name,
            path,
            removed: match &result {
                Ok(Outcome::Installed | Outcome::Updated) => removed.get(),
                _ => 0,
            },
            outcome: result.unwrap_or_else(|e| Outcome::Failed(e.to_string())),
        });
    }
    reports
}
fn install_client(
    name: &'static str,
    path: &Path,
    receipt: &Receipt,
    launch: &Launch,
    removed: &Cell<usize>,
) -> Result<Outcome> {
    let client = Client::of(name);
    let place = real(path);
    // The file may have had its other name when we wrote into it.
    let before = {
        let list = receipt.list();
        let mut clients = list.clients.iter();
        let same = clients.find(|(p, _)| found(p).as_ref() == Some(&place));
        same.map(|(p, k)| (p.clone(), k.clone()))
    };
    let known = before.as_ref().map(|(_, k)| k);
    // Only Gemini CLI has hooks and servers in one file. One edit, so that the copy is the file
    // as it was.
    let hooks = legacy::old_hooks("Gemini CLI");
    let gone = |at: &[&str], value: &Value| name == "Gemini CLI" && hooks(at, value);
    let mine = RefCell::new(Installed {
        client: name.into(),
        launch: launch.clone(),
        earlier: known.map(|k| k.launch.clone()).filter(|l| l != launch),
        back: None,
        made: known.is_some_and(|k| k.made),
        created: known.map_or(!place.exists(), |k| k.created),
    });
    let record = || {
        receipt.note(|list| {
            if let Some((old, _)) = &before {
                list.clients.remove(old);
            }
            list.clients.insert(place.clone(), mine.borrow().clone());
        })
    };
    let rules = Rules {
        form: client.form,
        without: &|data| {
            jsonc::prune_value(data, &mut vec![], &gone);
            client.others(data);
        },
        ready: &|text| {
            if let Some(text) = text {
                receipt.copy(&place, text.as_bytes())?;
            }
            record()
        },
    };
    let outcome = edit_file(receipt, &place, &rules, |text, data| {
        let (text, hooks) = match client.form {
            Form::Json => jsonc::prune(text, &gone)?,
            _ => (text.to_owned(), 0),
        };
        removed.set(hooks);
        let edit = client.put(&text, data, launch, known)?;
        if let Edit::Write(after, outcome) = &edit {
            let entry = &data[client.section]["zack"];
            // The file as it would be without us. An entry of version 1 is not part of that.
            // When the person changed the file since, nobody knows.
            let clean = match (outcome, known) {
                (Outcome::Installed, _) => Some(text),
                (_, Some(k)) => k.back.as_ref().and_then(|b| b.apply(&text)),
                _ if client.starts(entry, launch) => None,
                _ => Some(client.cut(&text, false)?),
            };
            let mut mine = mine.borrow_mut();
            mine.back = clean.map(|clean| Undo::between(&clean, after));
            if *outcome == Outcome::Installed {
                mine.made = data.get(client.section).is_none();
            }
        }
        Ok(edit)
    })?;
    if outcome == Outcome::Unchanged {
        record()?;
    }
    Ok(outcome)
}

/// Installs the base skill once per distinct root. A file with other content stays as it is
/// unless an earlier `zack connect` wrote exactly that content.
pub fn install_skills(homes: &Homes, receipt: &Receipt) -> Vec<Report> {
    let gemini = homes.home.join(".gemini");
    let mut seen = BTreeSet::new();
    let mut reports = vec![];
    for (name, marker, root) in [
        (
            "Claude Code skill",
            &homes.claude,
            homes.claude.join("skills"),
        ),
        ("Codex skill", &homes.codex, homes.codex.join("skills")),
        ("Antigravity skill", &gemini, gemini.join("config/skills")),
    ] {
        if !marker.is_dir() {
            continue;
        }
        let dir = root.join("zack");
        let result = receipt.folder(&dir).and_then(|()| {
            let path = fs::canonicalize(&dir).at("cannot open")?.join("SKILL.md");
            if !seen.insert(path.clone()) {
                return Ok(None);
            }
            let skill = zack_proto::BASE_SKILL_MD.as_bytes();
            // Somebody else put the same words there.
            let outcome = match fs::read(&path) {
                Ok(old) if old == skill => Outcome::Unchanged,
                _ => receipt.place(What::Skill, &path, skill, 0o644)?,
            };
            Ok(Some((path, outcome)))
        });
        let (path, outcome) = match result {
            Ok(None) => continue,
            Ok(Some(done)) => done,
            Err(e) => (dir.join("SKILL.md"), Outcome::Failed(e.to_string())),
        };
        reports.push(Report {
            name,
            path,
            outcome,
            removed: 0,
        });
    }
    reports
}

enum Found {
    Nothing,
    /// The person's own fields that go with the entry.
    Ours(Vec<String>),
    Changed,
}
/// Takes back every entry, skill and copy that `zack connect` made here, and nothing else.
/// Callers hold the `lock_clients` lock.
pub fn remove_clients(receipt: &Receipt) -> Result<Vec<Gone>> {
    let mut gone: Vec<Gone> = vec![];
    let mut say = |stays: bool, text: String| {
        if gone.iter().all(|g| g.text != text) {
            gone.push(Gone { text, stays });
        }
    };
    let clients = receipt.list().clients.clone();
    for (old, mine) in clients {
        let name = match &*mine.client {
            // Version 0.1.0 did not write down the client.
            "" => match old.file_name().and_then(|n| n.to_str()) {
                Some("config.toml") => "Codex",
                Some("opencode.json" | "opencode.jsonc") => "OpenCode",
                _ => "A client",
            },
            name => name,
        };
        let forget = || receipt.note(|list| list.clients.remove(&old));
        let Some(place) = found(&old) else {
            let at = old.display();
            say(
                true,
                format!("{at} is gone. If you moved it, take the zack entry out of it yourself"),
            );
            forget()?;
            continue;
        };
        match remove_client(receipt, name, &place, &mine) {
            Err(e) => {
                let at = place.display();
                say(true, format!("{name} still has its Zack entry. {at}: {e}"));
                continue;
            }
            Ok(Found::Changed) => {
                let at = place.display();
                say(
                    true,
                    format!(
                        "{name} keeps its Zack entry, because it was changed. Remove it from {at}, then run this again"
                    ),
                );
                continue;
            }
            Ok(Found::Nothing) => {}
            Ok(Found::Ours(own)) => {
                if mine.created {
                    take(&place, Ours::File(&|bytes| bytes.is_empty())).at(place.display())?;
                }
                let own = match own.len() {
                    0 => String::new(),
                    1 => format!(", with your own {} setting", own[0]),
                    _ => format!(", with your own settings {}", own.join(", ")),
                };
                say(false, format!("{name} disconnected{own}"));
            }
        }
        forget()?;
    }
    receipt.take(What::Skill, &mut say)?;
    receipt.settle(&mut say)?;
    Ok(gone)
}
/// Entries that start Zack although nothing on the list says so. Only looks.
pub fn unlisted(homes: &Homes, receipt: &Receipt) -> Vec<(&'static str, PathBuf)> {
    let starts = |target: &Target| {
        let client = Client::of(target.name);
        let place = real(&target.path);
        if receipt.list().clients.contains_key(&place) {
            return None;
        }
        let data = client.form.read(&fs::read_to_string(place).ok()?).ok()?;
        let entry = &data[client.section]["zack"];
        let words = [&entry["command"], &entry["args"]];
        let words = words.into_iter().flat_map(|v| match v {
            Value::Array(list) => list.iter().filter_map(Value::as_str).collect(),
            one => Vec::from_iter(one.as_str()),
        });
        let words: Vec<&str> = words.collect();
        // `Launch::new` writes nothing else.
        let (exe, args) = words.split_first()?;
        let ours = matches!(
            args,
            ["mcp", "--profile", _] | ["mcp", "--code", "--profile", _]
        );
        (ours && exe.rsplit('/').next() == Some("zack")).then_some(())
    };
    let all = targets(homes, receipt).into_iter();
    all.filter(|t| starts(t).is_some())
        .map(|t| (t.name, t.path))
        .collect()
}
fn remove_client(receipt: &Receipt, name: &str, place: &Path, mine: &Installed) -> Result<Found> {
    let client = Client::of(name);
    let found = RefCell::new(Found::Nothing);
    let rules = Rules {
        form: client.form,
        without: &|data| client.others(data),
        ready: &|_| Ok(()),
    };
    edit_file(receipt, place, &rules, |text, data| {
        let entry = &data[client.section]["zack"];
        let launches = [Some(&mine.launch), mine.earlier.as_ref()];
        let mut launches = launches.into_iter().flatten();
        let Some(launch) = launches.find(|l| client.starts(entry, l)) else {
            found.replace(match entry.is_null() {
                true => Found::Nothing,
                false => Found::Changed,
            });
            return Ok(Edit::Write(text.into(), Outcome::Unchanged));
        };
        let ours = client.entry(launch);
        let fields = entry.as_object().into_iter().flatten();
        let own = fields.filter(|(k, v)| ours.get(k) != Some(v));
        found.replace(Found::Ours(own.map(|(k, _)| k.clone()).collect()));
        let after = match mine.back.as_ref().and_then(|b| b.apply(text)) {
            Some(before) => before,
            None => client.cut(text, mine.made)?,
        };
        if !client.form.read(&after)?[client.section]["zack"].is_null() {
            return Err("the entry is written in a way that Zack cannot edit safely".into());
        }
        Ok(Edit::Write(after, Outcome::Updated))
    })?;
    Ok(found.into_inner())
}
