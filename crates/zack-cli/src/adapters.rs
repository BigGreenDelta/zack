//! Adds the managed `zack` MCP entry and the base skill to installed agent clients.
use crate::{
    dir::{atomic_replace, atomic_write},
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
/// feeds. A file with Windows line endings keeps them.
pub fn edit_file(path: &Path, edit: impl Fn(&str) -> Result<Edit, String>) -> Result<Outcome> {
    let path = &real(path);
    for _ in 0..3 {
        let before = read_text(path)?;
        let text = before.as_deref().unwrap_or_default();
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
            // Client configs may hold other tools' credentials, so the copy stays private.
            atomic_write(&backup_path(path), before.as_bytes(), 0o600)?;
        } else if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).at("cannot create the directory")?;
        }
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
pub fn backup_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".zack.bak");
    path.with_file_name(name)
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
struct Target {
    name: &'static str,
    path: PathBuf,
    form: Form,
}
/// The configuration file of every client that is on this machine.
fn targets(homes: &Homes) -> Vec<Target> {
    let opencode = homes.config.join("opencode");
    let opencode_file = ["opencode.jsonc", "opencode.json"]
        .map(|name| opencode.join(name))
        .into_iter()
        .find(|p| p.exists() || p.is_symlink())
        .unwrap_or_else(|| opencode.join("opencode.json"));
    let gemini = homes.home.join(".gemini");
    let antigravity = gemini.join("antigravity");
    let (cursor, hermes) = (homes.home.join(".cursor"), homes.home.join(".hermes"));
    let servers = Form::Json("mcpServers");
    let shared = gemini.join("config/mcp_config.json");
    let cli = gemini.join("settings.json");
    [
        (
            "Claude Code",
            homes.claude_json.clone(),
            &homes.claude,
            servers,
        ),
        (
            "Codex",
            homes.codex.join("config.toml"),
            &homes.codex,
            Form::Toml,
        ),
        ("Cursor", cursor.join("mcp.json"), &cursor, servers),
        (
            "Antigravity",
            antigravity.join("mcp_config.json"),
            &antigravity,
            servers,
        ),
        // Newer releases share one file between the editor and its command line.
        ("Antigravity", shared.clone(), &shared, servers),
        ("Gemini CLI", cli.clone(), &cli, servers),
        ("OpenCode", opencode_file, &opencode, Form::Argv("mcp")),
        ("Hermes", hermes.join("config.yaml"), &hermes, Form::Yaml),
    ]
    .into_iter()
    .filter(|(_, path, marker, _)| path.exists() || marker.is_dir())
    .map(|(name, path, _, form)| Target { name, path, form })
    .collect()
}
const CLIENTS: &str = "installed-clients.json";
const SKILLS: &str = "installed-skills.json";
type Record = BTreeMap<PathBuf, Installed>;
/// What we wrote into one file.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Installed {
    #[serde(flatten)]
    launch: Launch,
    /// Takes the entry out again byte for byte. Without it the entry goes by its structure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    undo: Option<Undo>,
    /// The file was not there before.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    created: bool,
}
/// One edit as the text that it put in and the text that stood there.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Undo {
    wrote: String,
    was: String,
}
impl Undo {
    fn between(before: &str, after: &str) -> Self {
        let same = |a: &mut dyn Iterator<Item = (char, char)>| -> usize {
            a.take_while(|(a, b)| a == b)
                .map(|(a, _)| a.len_utf8())
                .sum()
        };
        let head = same(&mut before.chars().zip(after.chars()));
        let (was, wrote) = (&before[head..], &after[head..]);
        let tail = same(&mut was.chars().rev().zip(wrote.chars().rev()));
        Self {
            wrote: wrote[..wrote.len() - tail].into(),
            was: was[..was.len() - tail].into(),
        }
    }
    /// The text without the edit, as long as the edit is still there as it was.
    fn apply(&self, text: &str) -> Option<String> {
        let mut found = text.match_indices(&self.wrote);
        let (at, _) = found.next().filter(|_| !self.wrote.is_empty())?;
        found.next().is_none().then(|| {
            let end = at + self.wrote.len();
            [&text[..at], &self.was, &text[end..]].concat()
        })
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
pub fn install_clients(homes: &Homes, store: &Store, launch: &Launch) -> Vec<Report> {
    let mut record: Record = load_record(store, CLIENTS);
    let before = record.clone();
    let mut reports: Vec<Report> = targets(homes)
        .into_iter()
        .map(|Target { name, path, form }| {
            let place = real(&path);
            let known = record.get(&place).cloned();
            let owned = known.as_ref().map(|k| &k.launch);
            let created = known.as_ref().map_or(!place.exists(), |k| k.created);
            let removed = Cell::new(0);
            let undo = RefCell::new(None);
            let result = edit_file(&path, |text| {
                // One edit, so that the backup is the file as it was.
                let (text, edit) = match form {
                    Form::Json(section) => {
                        let (text, n) = jsonc::prune(text, &legacy::old_hooks)?;
                        removed.set(n);
                        let edit = json_edit(&text, section, launch, owned, false)?;
                        (Cow::Owned(text), edit)
                    }
                    Form::Argv(section) => {
                        (text.into(), json_edit(text, section, launch, owned, true)?)
                    }
                    Form::Toml => (text.into(), toml_edit(text, launch, owned)?),
                    Form::Yaml => (text.into(), yaml_edit(text, launch, owned)?),
                };
                if let Edit::Write(after, outcome) = &edit {
                    let clean = match (outcome, &known) {
                        (Outcome::Installed, _) => Some(text),
                        (_, Some(k)) => {
                            let undo = k.undo.as_ref();
                            undo.and_then(|u| u.apply(&text)).map(Cow::Owned)
                        }
                        _ => None,
                    };
                    undo.replace(clean.map(|clean| Undo::between(&clean, after)));
                }
                Ok(edit)
            });
            if matches!(
                result,
                Ok(Outcome::Installed | Outcome::Updated | Outcome::Unchanged)
            ) {
                let installed = Installed {
                    launch: launch.clone(),
                    undo: undo.take(),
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

/// Takes back every entry, skill and backup that `zack connect` made here. An entry or skill
/// that someone changed since stays. Callers hold the `lock_clients` lock.
pub fn remove_clients(homes: &Homes, store: &Store) -> Vec<Report> {
    let record: Record = load_record(store, CLIENTS);
    let mut left = Record::new();
    let mut reports = vec![];
    let mut edited = legacy::files(homes);
    for Target { name, path, form } in targets(homes) {
        let place = real(&path);
        let owned = record.get(&place).cloned();
        let result = edit_file(&path, |text| {
            let Some(Installed { launch, undo, .. }) = &owned else {
                return Ok(Edit::Write(text.into(), Outcome::Unchanged));
            };
            let look = |text: &str| match form {
                Form::Json(section) => json_edit(text, section, launch, Some(launch), false),
                Form::Argv(section) => json_edit(text, section, launch, Some(launch), true),
                Form::Toml => toml_edit(text, launch, Some(launch)),
                Form::Yaml => yaml_edit(text, launch, Some(launch)),
            };
            if !matches!(look(text)?, Edit::Write(_, Outcome::Updated)) {
                return Ok(Edit::Write(text.into(), Outcome::Unchanged));
            }
            // Exactly as before, if what is left is a sound file without the entry.
            if let Some(before) = undo.as_ref().and_then(|u| u.apply(text))
                && matches!(look(&before), Ok(Edit::Write(_, Outcome::Installed)))
            {
                return Ok(Edit::Write(before, Outcome::Updated));
            }
            let text = match form {
                Form::Json(s) | Form::Argv(s) => {
                    jsonc::prune(text, &|path: &[&str], _: &Value| path == [s, "zack"])?.0
                }
                Form::Toml => {
                    toml_section::remove(text, &["mcp_servers", "zack"], "# zack connect: MCP")?
                }
                Form::Yaml => yaml_entry::remove(text)?,
            };
            Ok(Edit::Write(text, Outcome::Updated))
        });
        match result {
            Ok(Outcome::Unchanged) => {}
            Ok(outcome) => {
                let empty = |p: &Path| fs::read(p).is_ok_and(|bytes| bytes.is_empty());
                if owned.is_some_and(|o| o.created) && empty(&place) {
                    let _ = fs::remove_file(&place);
                }
                reports.push(Report {
                    name,
                    path: path.clone(),
                    outcome,
                    removed: 0,
                });
            }
            Err(e) => {
                left.extend(owned.map(|owned| (place, owned)));
                reports.push(Report {
                    name,
                    path,
                    outcome: Outcome::Failed(e.to_string()),
                    removed: 0,
                });
                // Its backup may still be needed.
                continue;
            }
        }
        edited.push(path);
    }
    for path in edited {
        let _ = fs::remove_file(backup_path(&real(&path)));
    }
    for (path, hash) in load_record::<BTreeMap<PathBuf, String>>(store, SKILLS) {
        if fs::read(&path).is_ok_and(|bytes| digest(&bytes) == hash) {
            let _ = fs::remove_file(&path);
            // Only an empty folder goes.
            let _ = path.parent().map(fs::remove_dir);
        }
    }
    let _ = store.home().remove(SKILLS);
    // What could not be edited stays known, so that the next try takes it back.
    let _ = match serde_json::to_vec(&left) {
        Ok(bytes) if !left.is_empty() => store.home().write(CLIENTS, &bytes, 0o600),
        _ => store.home().remove(CLIENTS).at("cannot remove"),
    };
    reports
}
