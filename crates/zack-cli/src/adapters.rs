//! Adds the managed `zack` MCP entry and the base skill to installed agent clients.
use crate::{
    dir::{atomic_replace, atomic_write},
    error::{Context, Error, Result},
    jsonc,
    profile::Store,
    toml_section::{self, Entry},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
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
/// the one we recorded for that file, or the one we are about to write.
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
    current.is_some() && (current == Some(launch) || current == owned)
}

enum Edit {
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

fn read_text(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).at("cannot read"),
    }
}
/// Edits a config in place of its final target, so dotfile links survive.
fn edit_file(path: &Path, edit: impl Fn(&str) -> Result<Edit, String>) -> Result<Outcome> {
    let path = &fs::canonicalize(path).unwrap_or_else(|_| path.into());
    for _ in 0..3 {
        let before = read_text(path)?;
        let text = before.as_deref().unwrap_or_default();
        let (after, outcome) = match edit(text).map_err(Error::Invalid)? {
            Edit::Collision(what) => return Ok(Outcome::Collision(what)),
            Edit::Write(after, _) if after == text => return Ok(Outcome::Unchanged),
            Edit::Write(after, outcome) => (after, outcome),
        };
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

/// Callers hold the `lock_clients` lock.
pub fn install_clients(homes: &Homes, store: &Store, launch: &Launch) -> Vec<Report> {
    let record_name = "installed-clients.json";
    // Without a readable record, only an entry equal to the new one counts as ours.
    let mut record: BTreeMap<PathBuf, Launch> = store
        .home()
        .read_private(record_name)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let before = record.clone();
    let real = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.into());
    let opencode = homes.config.join("opencode");
    let opencode_file = ["opencode.jsonc", "opencode.json"]
        .map(|name| opencode.join(name))
        .into_iter()
        .find(|p| p.exists())
        .unwrap_or_else(|| opencode.join("opencode.json"));
    let antigravity = homes.home.join(".gemini/antigravity");
    let cursor = homes.home.join(".cursor");
    let targets = [
        (
            "Claude Code",
            homes.claude_json.clone(),
            &homes.claude,
            "mcpServers",
        ),
        ("Codex", homes.codex.join("config.toml"), &homes.codex, ""),
        ("Cursor", cursor.join("mcp.json"), &cursor, "mcpServers"),
        (
            "Antigravity",
            antigravity.join("mcp_config.json"),
            &antigravity,
            "mcpServers",
        ),
        ("OpenCode", opencode_file, &opencode, "mcp"),
    ];
    let mut reports: Vec<Report> = targets
        .into_iter()
        .filter(|(_, path, marker, _)| path.exists() || marker.is_dir())
        .map(|(name, path, _, section)| {
            let owned = record.get(&real(&path)).cloned();
            let owned = owned.as_ref();
            let result = edit_file(&path, |text| match name {
                "Codex" => toml_edit(text, launch, owned),
                _ => json_edit(text, section, launch, owned, name == "OpenCode"),
            });
            if matches!(
                result,
                Ok(Outcome::Installed | Outcome::Updated | Outcome::Unchanged)
            ) {
                record.insert(real(&path), launch.clone());
            }
            Report {
                name,
                path,
                outcome: result.unwrap_or_else(|e| Outcome::Failed(e.to_string())),
            }
        })
        .collect();
    if record != before {
        let saved = serde_json::to_vec(&record)
            .map_err(|_| Error::invalid("record encoding"))
            .and_then(|bytes| store.home().write(record_name, &bytes, 0o600));
        if let Err(e) = saved {
            reports.push(Report {
                name: "Record of installed entries",
                path: store.root().join(record_name),
                outcome: Outcome::Failed(e.to_string()),
            });
        }
    }
    reports
}

/// Installs the base skill once per distinct root. A file with other content stays as it is
/// unless an earlier `zack connect` wrote exactly that content.
pub fn install_skills(homes: &Homes, store: &Store) -> Vec<Report> {
    let manifest_name = "installed-skills.json";
    let mut manifest: BTreeMap<PathBuf, String> = store
        .home()
        .read_private(manifest_name)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let skill = zack_proto::BASE_SKILL_MD.as_bytes();
    let digest = |bytes: &[u8]| hex::encode(Sha256::digest(bytes));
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
            }),
            Err(e) => reports.push(Report {
                name,
                path: root.join("zack/SKILL.md"),
                outcome: Outcome::Failed(Error::to_string(&e)),
            }),
        }
    }
    if let Ok(bytes) = serde_json::to_vec(&manifest) {
        // Losing the record only means a later release leaves the skill alone.
        let _ = store.home().write(manifest_name, &bytes, 0o600);
    }
    reports
}
