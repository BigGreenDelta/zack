//! Adds the managed `zack` MCP entry and the base skill to installed agent clients.
use crate::{
    dir::{Dir, atomic_replace, atomic_write},
    document,
    error::{Context, Error, Result},
    jsonc, legacy,
    profile::Store,
    toml_section::{self, Entry},
    yaml_entry,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    fmt, fs, io,
    os::unix::fs::PermissionsExt,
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
/// the one we recorded for that file, the one we are about to write, or what version 1 wrote.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
fn ours(current: Option<&Launch>, launch: &Launch, owned: Option<&Launch>) -> bool {
    current.is_some_and(|c| c == launch || Some(c) == owned || legacy::is_server(c))
}

pub enum Edit {
    Write(String, Outcome),
    Collision(String),
}
fn json_edit(
    text: &str,
    section: &str,
    launch: &Launch,
    owned: Option<&Launch>,
    argv: bool,
) -> Result<Edit, String> {
    let root = match text.trim() {
        "" => Value::Null,
        _ => jsonc::parse(text)?.to_value(),
    };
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
    if !ours(current.as_ref(), launch, owned) {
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
fn toml_edit(text: &str, launch: &Launch, owned: Option<&Launch>) -> Result<Edit, String> {
    let table = ["mcp_servers", "zack"];
    let outcome = match toml_section::read(text, &table)? {
        Entry::Absent => Outcome::Installed,
        Entry::Table { command, args } => {
            let current = command
                .zip(args)
                .map(|(command, args)| Launch { command, args });
            if !ours(current.as_ref(), launch, owned) {
                return Ok(Edit::Collision("mcp_servers.zack".into()));
            }
            Outcome::Updated
        }
        Entry::Other => return Ok(Edit::Collision("mcp_servers.zack".into())),
    };
    let text = toml_section::write(text, &table, &launch.command, &launch.args)?;
    Ok(Edit::Write(text, outcome))
}

fn yaml_edit(text: &str, launch: &Launch, owned: Option<&Launch>) -> Result<Edit, String> {
    let outcome = match yaml_entry::read(text)? {
        yaml_entry::Entry::Absent => Outcome::Installed,
        yaml_entry::Entry::Found(current) if ours(current.as_ref(), launch, owned) => {
            Outcome::Updated
        }
        yaml_entry::Entry::Found(_) => return Ok(Edit::Collision("mcp_servers.zack".into())),
    };
    Ok(Edit::Write(yaml_entry::write(text, launch)?, outcome))
}

fn read_text(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).at("cannot read"),
    }
}
/// A file that its owner protected, or a link whose file is missing, is not ours to replace.
fn may_replace(path: &Path) -> Result<()> {
    let link = fs::symlink_metadata(path).is_ok_and(|m| m.is_symlink());
    match fs::metadata(path) {
        Err(_) if link => Err(Error::invalid("it is a link to a file that is missing")),
        Err(_) => Ok(()),
        Ok(meta) => {
            let refused = |e: io::Error| {
                use io::ErrorKind::{PermissionDenied, ReadOnlyFilesystem};
                matches!(e.kind(), PermissionDenied | ReadOnlyFilesystem)
            };
            // Opening changes nothing. It also sees other owners and access lists.
            let opened = fs::OpenOptions::new().write(true).open(path);
            if meta.permissions().readonly() || opened.err().is_some_and(refused) {
                return Err(Error::invalid("the file is read-only"));
            }
            Ok(())
        }
    }
}
/// Edits a config in place of its final target, so dotfile links survive. `edit` sees plain line
/// feeds and no byte order mark. A file that has the mark or Windows line endings keeps them.
/// `copies` gets the file as it is now, unless it has an earlier one.
pub fn edit_file(
    path: &Path,
    copies: Option<&Copies>,
    edit: impl Fn(&str) -> Result<Edit, String>,
) -> Result<Outcome> {
    let path = &real(path);
    for _ in 0..3 {
        let before = read_text(path)?;
        let text = before.as_deref().unwrap_or_default();
        let (mark, text) = match text.strip_prefix(MARK) {
            Some(text) => (MARK, text),
            None => ("", text),
        };
        let windows = text.contains('\n') && !text.replace("\r\n", "").contains('\n');
        let plain = match windows {
            true => Cow::Owned(text.replace("\r\n", "\n")),
            false => Cow::Borrowed(text),
        };
        let (after, outcome) = match edit(&plain).map_err(Error::Invalid)? {
            Edit::Collision(what) => return Ok(Outcome::Collision(what)),
            Edit::Write(after, _) if after == plain => return Ok(Outcome::Unchanged),
            Edit::Write(after, outcome) if windows => (after.replace('\n', "\r\n"), outcome),
            Edit::Write(after, outcome) => (after, outcome),
        };
        may_replace(path)?;
        let mode = match fs::metadata(path) {
            Ok(meta) => meta.permissions().mode() & 0o777,
            Err(_) => 0o600,
        };
        if let Some(before) = &before {
            if let Some(copies) = copies {
                copies.keep(path, before.as_bytes())?;
            }
        } else if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).at("cannot create the directory")?;
        }
        let after = [mark, &after].concat();
        let mut raced = false;
        let written = atomic_replace(path, after.as_bytes(), mode, || {
            raced = read_text(path)? != before;
            if raced {
                return Err(Error::invalid(
                    "the client keeps changing this file. Try again",
                ));
            }
            Ok(())
        });
        if raced {
            continue;
        }
        return written.map(|()| outcome);
    }
    Err(Error::invalid(
        "the client keeps changing this file. Try again",
    ))
}
const MARK: &str = "\u{feff}";

/// The files as they were before Zack first changed them. They may hold credentials of other
/// tools, so they are in Zack's own private folder.
pub struct Copies<'a> {
    home: &'a Dir,
    /// The name of the copy of each file.
    names: RefCell<BTreeMap<PathBuf, String>>,
}
const COPIES: &str = "config-backup";
const COPY_NAMES: &str = "config-backup.json";
impl<'a> Copies<'a> {
    pub fn of(store: &'a Store) -> Self {
        Self {
            home: store.home(),
            names: RefCell::new(load_record(store, COPY_NAMES)),
        }
    }
    fn keep(&self, place: &Path, bytes: &[u8]) -> Result<()> {
        let dir = self.home.private_child(COPIES)?;
        let mut names = self.names.borrow_mut();
        if names.get(place).is_some_and(|n| dir.entry(n).is_ok()) {
            return Ok(());
        }
        let name = place.file_name().unwrap_or_default().to_string_lossy();
        names.insert(place.into(), dir.keep(&name, bytes)?);
        self.save(&names)
    }
    fn save(&self, names: &BTreeMap<PathBuf, String>) -> Result<()> {
        let bytes = serde_json::to_vec(names).map_err(|_| Error::invalid("record encoding"))?;
        self.home.write(COPY_NAMES, &bytes, 0o600)
    }
    /// A copy goes once its file has the same bytes again. Every other one stays and is named,
    /// and those of `open` files are still needed. Returns a sentence for the person.
    fn settle(self, open: &Record) -> Result<Option<String>> {
        let (open, done): (BTreeMap<_, _>, BTreeMap<_, _>) = self
            .names
            .take()
            .into_iter()
            .partition(|(place, _)| open.contains_key(place));
        let mut stay = vec![];
        if let Ok(dir) = self.home.child(COPIES) {
            for (place, name) in &done {
                let copy = dir.read_private(name).ok();
                let same = |bytes: Vec<u8>| copy.is_some_and(|copy| *copy == bytes);
                if !fs::read(place).is_ok_and(same) || dir.remove(name).is_err() {
                    stay.push(format!("\n  {} of {}", name, place.display()));
                }
            }
        }
        if open.is_empty() {
            let _ = self.home.remove(COPY_NAMES);
        } else {
            self.save(&open)?;
        }
        let place = self.home.path().join(COPIES);
        // Only an empty folder goes.
        let _ = fs::remove_dir(&place);
        Ok((!stay.is_empty()).then(|| {
            format!(
                "Copies of your files from before Zack stay in {}:{}",
                place.display(),
                stay.concat()
            )
        }))
    }
}

#[derive(Clone, Copy)]
enum Form {
    /// `command` and `args` below this section.
    Json(&'static str),
    /// One `command` list below this section.
    Argv(&'static str),
    Toml,
    Yaml,
}
impl Form {
    /// Every client writes its servers in one way.
    fn of(client: &str) -> Self {
        match client {
            "Codex" => Self::Toml,
            "Hermes" => Self::Yaml,
            "OpenCode" => Self::Argv("mcp"),
            _ => Self::Json("mcpServers"),
        }
    }
    fn section(self) -> &'static str {
        match self {
            Self::Json(section) | Self::Argv(section) => section,
            Self::Toml | Self::Yaml => "mcp_servers",
        }
    }
    /// The whole file, read by a full parser.
    fn data(self, text: &str) -> Result<Value, String> {
        match self {
            Self::Json(_) | Self::Argv(_) => document::json(text),
            Self::Toml => document::toml(text),
            Self::Yaml => document::yaml(text),
        }
    }
    fn put(self, text: &str, launch: &Launch, owned: Option<&Launch>) -> Result<Edit, String> {
        match self {
            Self::Json(section) => json_edit(text, section, launch, owned, false),
            Self::Argv(section) => json_edit(text, section, launch, owned, true),
            Self::Toml => toml_edit(text, launch, owned),
            Self::Yaml => yaml_edit(text, launch, owned),
        }
    }
    /// Takes the entry out by its structure. `made`: the section came with it.
    fn cut(self, text: &str, made: bool) -> Result<String, String> {
        match self {
            Self::Json(section) | Self::Argv(section) => jsonc::remove(text, section, "zack", made),
            Self::Toml => {
                toml_section::remove(text, &["mcp_servers", "zack"], "# zack connect: MCP")
            }
            Self::Yaml => yaml_entry::remove(text, made),
        }
    }
    /// What the entry holds when nobody added anything to it.
    fn entry(self, launch: &Launch) -> Value {
        let Launch { command, args } = launch;
        match self {
            Self::Argv(_) => {
                let argv: Vec<_> = std::iter::once(command).chain(args).collect();
                json!({"type":"local","enabled":true,"command":argv})
            }
            _ => json!({"command":command,"args":args}),
        }
    }
    /// Whether the entry in the file starts this launch.
    fn starts(self, entry: &Value, launch: &Launch) -> bool {
        let ours = self.entry(launch);
        ["command", "args"].iter().all(|k| entry[k] == ours[k])
    }
    /// An edit may change the entry and nothing else. Both texts are read as a whole.
    fn check(self, before: &str, after: &str) -> Result<(), String> {
        let others = |text: &str| -> Result<Value, String> {
            let mut data = self.data(text)?;
            if let Some(root) = data.as_object_mut() {
                let section = root.get_mut(self.section());
                let section = section.and_then(Value::as_object_mut);
                section.map(|s| s.remove("zack"));
                // An empty section says as much as none.
                let blank = |v: &Value| v.is_null() || *v == json!({});
                if root.get(self.section()).is_some_and(blank) {
                    root.remove(self.section());
                }
                if root.is_empty() {
                    return Ok(Value::Null);
                }
            }
            Ok(data)
        };
        if others(before)? == others(after)? {
            return Ok(());
        }
        Err("the file is written in a way that Zack cannot edit safely".into())
    }
}
struct Target {
    name: &'static str,
    path: PathBuf,
}
/// The configuration files of every client that is on this machine.
fn targets(homes: &Homes, record: &Record) -> Vec<Target> {
    let opencode = homes.config.join("opencode");
    let files = ["opencode.jsonc", "opencode.json"].map(|name| opencode.join(name));
    let read = files.iter().find(|p| p.exists() || p.is_symlink());
    let read = read.unwrap_or(&files[1]).clone();
    // An entry in the file that OpenCode read earlier is still ours.
    let earlier = files
        .into_iter()
        .filter(|p| *p != read && p.exists() && record.contains_key(&real(p)));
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
const CLIENTS: &str = "installed-clients.json";
const SKILLS: &str = "installed-skills.json";
type Record = BTreeMap<PathBuf, Installed>;
/// What we wrote into one file.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Installed {
    #[serde(default)]
    client: String,
    #[serde(flatten)]
    launch: Launch,
    /// The way back to the file without the entry, byte for byte. Without it the entry goes by
    /// its structure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    back: Option<Undo>,
    /// The section came with the entry.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    made: bool,
    /// The file was not there before.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    created: bool,
}
/// Takes one edit back, as long as the whole file still is the one that it made.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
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
/// Without a readable record, only an entry equal to the new one counts as ours.
fn load_record<T: Default + serde::de::DeserializeOwned>(store: &Store, name: &str) -> T {
    let bytes = store.home().read_private(name).ok();
    bytes
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}
fn real(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.into())
}

/// Whether the entries on this machine start the two-tool surface.
pub fn uses_code(store: &Store, profile: &str) -> bool {
    load_record::<Record>(store, CLIENTS)
        .values()
        .map(|i| &i.launch)
        .any(|l| l.args.iter().any(|a| a == "--code") && l.args.iter().any(|a| a == profile))
}

/// Callers hold the `lock_clients` lock.
pub fn install_clients(
    homes: &Homes,
    store: &Store,
    copies: &Copies,
    launch: &Launch,
) -> Vec<Report> {
    let mut record: Record = load_record(store, CLIENTS);
    let before = record.clone();
    let mut reports: Vec<Report> = targets(homes, &record)
        .into_iter()
        .map(|Target { name, path }| {
            let form = Form::of(name);
            let place = real(&path);
            let known = record.get(&place).cloned();
            let owned = known.as_ref().map(|k| &k.launch);
            let created = known.as_ref().map_or(!place.exists(), |k| k.created);
            let removed = Cell::new(0);
            let back = RefCell::new((None, false));
            let result = edit_file(&path, Some(copies), |text| {
                // One edit, so that the copy is the file as it was.
                let (text, hooks) = match form {
                    Form::Json(_) => jsonc::prune(text, &legacy::old_hooks)?,
                    _ => (text.to_owned(), 0),
                };
                removed.set(hooks);
                let edit = form.put(&text, launch, owned)?;
                if let Edit::Write(after, outcome) = &edit {
                    form.check(&text, after)?;
                    let data = form.data(&text)?;
                    let entry = &data[form.section()]["zack"];
                    // The file as it would be without us. An entry of version 1 is not part of
                    // that. When the person changed the file since, nobody knows.
                    let clean = match (outcome, &known) {
                        (Outcome::Installed, _) => Some(text),
                        (_, Some(k)) => k.back.as_ref().and_then(|b| b.apply(&text)),
                        _ if form.starts(entry, launch) => None,
                        _ => Some(form.cut(&text, false)?),
                    };
                    let made = match (outcome, &known) {
                        (Outcome::Installed, _) => data.get(form.section()).is_none(),
                        (_, known) => known.as_ref().is_some_and(|k| k.made),
                    };
                    back.replace((clean.map(|clean| Undo::between(&clean, after)), made));
                }
                Ok(edit)
            });
            if matches!(
                result,
                Ok(Outcome::Installed | Outcome::Updated | Outcome::Unchanged)
            ) {
                let (back, made) = back.take();
                let installed = Installed {
                    client: name.into(),
                    launch: launch.clone(),
                    back,
                    made,
                    created,
                };
                // The place of a new file has its final name only now.
                record.insert(real(&path), installed);
            }
            Report {
                name,
                path,
                removed: match &result {
                    Ok(Outcome::Installed | Outcome::Updated) => removed.get(),
                    _ => 0,
                },
                outcome: result.unwrap_or_else(|e| Outcome::Failed(e.to_string())),
            }
        })
        .collect();
    if record != before {
        let saved = serde_json::to_vec(&record)
            .map_err(|_| Error::invalid("record encoding"))
            .and_then(|bytes| store.home().write(CLIENTS, &bytes, 0o600));
        if let Err(e) = saved {
            reports.push(Report {
                name: "Record of installed entries",
                path: store.root().join(CLIENTS),
                outcome: Outcome::Failed(e.to_string()),
                removed: 0,
            });
        }
    }
    reports
}

fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Installs the base skill once per distinct root. A file with other content stays as it is
/// unless an earlier `zack connect` wrote exactly that content.
pub fn install_skills(homes: &Homes, store: &Store) -> Vec<Report> {
    let mut manifest: BTreeMap<PathBuf, String> = load_record(store, SKILLS);
    let skill = zack_proto::BASE_SKILL_MD.as_bytes();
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
        let result = (|| {
            fs::create_dir_all(root.join("zack")).at("cannot create the directory")?;
            let path = fs::canonicalize(root.join("zack"))
                .at("cannot open")?
                .join("SKILL.md");
            if !seen.insert(path.clone()) {
                return Ok(None);
            }
            let old = match fs::read(&path) {
                Ok(bytes) => Some(bytes),
                Err(e) if e.kind() == io::ErrorKind::NotFound => None,
                Err(e) => return Err(e).at("cannot read"),
            };
            let outcome = match &old {
                None => Outcome::Installed,
                Some(old) if old == skill => Outcome::Unchanged,
                Some(old) if manifest.get(&path) == Some(&digest(old)) => Outcome::Updated,
                Some(_) => return Ok(Some((path, Outcome::Collision("zack skill".into())))),
            };
            if outcome != Outcome::Unchanged {
                may_replace(&path)?;
                atomic_write(&path, skill, 0o644)?;
            }
            manifest.insert(path.clone(), digest(skill));
            Ok(Some((path, outcome)))
        })();
        match result {
            Ok(None) => {}
            Ok(Some((path, outcome))) => reports.push(Report {
                name,
                path,
                outcome,
                removed: 0,
            }),
            Err(e) => reports.push(Report {
                name,
                path: root.join("zack/SKILL.md"),
                outcome: Outcome::Failed(Error::to_string(&e)),
                removed: 0,
            }),
        }
    }
    if let Ok(bytes) = serde_json::to_vec(&manifest) {
        // Losing the record only means a later release leaves the skill alone.
        let _ = store.home().write(SKILLS, &bytes, 0o600);
    }
    reports
}

/// What became of one thing that `zack connect` put here.
#[derive(Debug)]
pub struct Gone {
    /// One sentence for the person.
    pub text: String,
    /// It is still there, and a second try may take it away.
    pub stays: bool,
}
enum Found {
    Nothing,
    /// The person's own fields that go with the entry.
    Ours(Vec<String>),
    Changed,
}
/// Takes back every entry and skill that `zack connect` made here, and nothing else. Callers hold
/// the `lock_clients` lock.
pub fn remove_clients(homes: &Homes, store: &Store) -> Vec<Gone> {
    let mut gone: Vec<Gone> = vec![];
    let mut say = |stays: bool, text: String| {
        if gone.iter().all(|g| g.text != text) {
            gone.push(Gone { text, stays });
        }
    };
    let record: Record = match read_record(store, CLIENTS) {
        Ok(record) => record,
        Err(why) => {
            say(true, why);
            return gone;
        }
    };
    let known = targets(homes, &record);
    let mut left = Record::new();
    for (place, mine) in record {
        let mut name = mine.client.clone();
        // Earlier records do not name the client.
        if let Some(t) = known.iter().find(|t| real(&t.path) == place) {
            name = t.name.into();
        }
        let form = Form::of(&name);
        let found = RefCell::new(Found::Nothing);
        let result = edit_file(&place, None, |text| {
            let data = form.data(text)?;
            let entry = &data[form.section()]["zack"];
            let keep = |what| {
                found.replace(what);
                Ok(Edit::Write(text.into(), Outcome::Unchanged))
            };
            if entry.is_null() {
                return keep(Found::Nothing);
            }
            if !form.starts(entry, &mine.launch) {
                return keep(Found::Changed);
            }
            let ours = form.entry(&mine.launch);
            let fields = entry.as_object().into_iter().flatten();
            let own = fields.filter(|(k, v)| ours.get(k) != Some(v));
            found.replace(Found::Ours(own.map(|(k, _)| k.clone()).collect()));
            let after = match mine.back.as_ref().and_then(|b| b.apply(text)) {
                Some(before) => before,
                None => {
                    let after = form.cut(text, mine.made)?;
                    form.check(text, &after)?;
                    after
                }
            };
            if !form.data(&after)?[form.section()]["zack"].is_null() {
                return Err("the entry is written in a way that Zack cannot edit safely".into());
            }
            Ok(Edit::Write(after, Outcome::Updated))
        });
        let at = place.display();
        match (result, found.into_inner()) {
            (Err(e), _) => {
                say(true, format!("{name} still has its Zack entry. {at}: {e}"));
                left.insert(place, mine);
            }
            (_, Found::Changed) => {
                say(
                    true,
                    format!(
                        "{name} keeps its Zack entry, because it was changed. Remove it from {at}, then run this again"
                    ),
                );
                left.insert(place, mine);
            }
            (_, Found::Nothing) => {}
            (_, Found::Ours(own)) => {
                if mine.created && fs::read(&place).is_ok_and(|bytes| bytes.is_empty()) {
                    let _ = fs::remove_file(&place);
                }
                let own = match own.len() {
                    0 => String::new(),
                    1 => format!(", with your own {} setting", own[0]),
                    _ => format!(", with your own settings {}", own.join(", ")),
                };
                say(false, format!("{name} disconnected{own}"));
            }
        }
    }
    match read_record::<BTreeMap<PathBuf, String>>(store, SKILLS) {
        Err(why) => say(true, why),
        Ok(mut skills) => {
            skills.retain(|path, hash| {
                let at = path.display();
                let removed = match fs::read(path) {
                    Ok(bytes) if digest(&bytes) == *hash => fs::remove_file(path),
                    Ok(_) => {
                        say(
                            false,
                            format!("Your own version of the Zack skill stays in {at}"),
                        );
                        return false;
                    }
                    Err(e) => Err(e),
                };
                // Only an empty folder goes.
                let _ = path.parent().map(fs::remove_dir);
                match removed {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => {
                        say(true, format!("The Zack skill is still in {at}: {e}"));
                        true
                    }
                    _ => false,
                }
            });
            save_record(store, SKILLS, &skills, skills.is_empty());
        }
    }
    match Copies::of(store).settle(&left) {
        Ok(text) => text.into_iter().for_each(|text| say(false, text)),
        Err(e) => say(true, e.to_string()),
    }
    // What could not be edited stays known, so that the next try takes it back.
    save_record(store, CLIENTS, &left, left.is_empty());
    gone
}
/// Unlike `load_record`, this does not take an unreadable record for an empty one.
fn read_record<T: Default + serde::de::DeserializeOwned>(
    store: &Store,
    name: &str,
) -> Result<T, String> {
    let why = match store.home().read_private(name) {
        Err(e) if e.is_not_found() => return Ok(T::default()),
        Err(e) => e.to_string(),
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(record) => return Ok(record),
            Err(e) => e.to_string(),
        },
    };
    let path = store.root().join(name);
    Err(format!(
        "Nobody can tell what Zack added here, so it stays. {}: {why}",
        path.display()
    ))
}
fn save_record(store: &Store, name: &str, record: &impl Serialize, empty: bool) {
    let _ = match serde_json::to_vec(record) {
        Ok(bytes) if !empty => store.home().write(name, &bytes, 0o600),
        _ => store.home().remove(name).at("cannot remove"),
    };
}
