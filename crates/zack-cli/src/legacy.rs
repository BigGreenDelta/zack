//! Finds and removes what version 1 of `zack connect` left in the files of agent clients. Its
//! hooks start a Node program that no longer answers. Only entries in the exact shape that
//! version 1 wrote count. Everything else keeps its bytes.
use crate::{
    adapters::{Edit, Homes, Launch, Outcome, edit_file},
    dir::{Dir, effective_uid},
    error::{Context, Error, Result},
    jsonc,
};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Component, Path, PathBuf},
    process::Command,
};

/// What happened to the old entries of one client.
#[derive(Debug)]
pub struct Cleaned {
    pub name: &'static str,
    pub removed: usize,
    /// One sentence for each thing that stayed although it is old.
    pub kept: Vec<String>,
}

/// `node …/zack <verb>`, the way version 1 started itself.
fn started<'a>(words: &[&'a str]) -> Option<&'a str> {
    let name = |path: &str| path.rsplit('/').next().unwrap_or_default().to_owned();
    let [runtime, script, verb, ..] = words else {
        return None;
    };
    (matches!(&*name(runtime), "node" | "bun") && matches!(&*name(script), "zack" | "zack.mjs"))
        .then_some(verb)
}
pub fn is_server(launch: &Launch) -> bool {
    let mut words = vec![&*launch.command];
    words.extend(launch.args.iter().map(String::as_str));
    started(&words) == Some("mcp")
}
/// Splits a plain command. Anything a shell would interpret is not from version 1.
fn words(command: &str) -> Option<Vec<String>> {
    let mut words: Vec<String> = vec![];
    let (mut quoted, mut open) = (false, false);
    let mut chars = command.chars();
    while let Some(c) = chars.next() {
        if !quoted && c == ' ' {
            open = false;
            continue;
        }
        if !open {
            words.push(String::new());
            open = true;
        }
        let word = words.last_mut()?;
        match c {
            '\'' => quoted = !quoted,
            _ if quoted => word.push(c),
            '\\' => word.push(chars.next()?),
            _ if c.is_ascii_alphanumeric() || "/._-=:@+,".contains(c) => word.push(c),
            _ => return None,
        }
    }
    (!quoted).then_some(words)
}
fn is_hook(value: &Value) -> bool {
    let Some(command) = value["command"].as_str() else {
        return false;
    };
    let line = match &value["args"] {
        Value::Null => words(command),
        args => serde_json::from_value::<Vec<String>>(args.clone())
            .ok()
            .map(|args| std::iter::once(command.to_owned()).chain(args).collect()),
    };
    line.is_some_and(|line| {
        let line: Vec<&str> = line.iter().map(String::as_str).collect();
        matches!(
            started(&line),
            Some("hook" | "__zack-request-hook" | "__zack-idle-claude")
        )
    })
}
/// Antigravity's hooks have a named set per tool. True when all of this one is ours.
fn only_hooks(set: &Value) -> bool {
    let Some(set) = set.as_object() else {
        return false;
    };
    let mut handlers = set
        .iter()
        .filter(|(key, _)| *key != "enabled")
        .flat_map(|(_, groups)| groups.as_array().into_iter().flatten())
        .flat_map(|group| match group["hooks"].as_array() {
            Some(hooks) => hooks.iter().collect(),
            None => vec![group],
        })
        .peekable();
    handlers.peek().is_some() && handlers.all(is_hook)
}
pub fn old_hooks(path: &[&str], value: &Value) -> bool {
    match path {
        [.., "[]"] => is_hook(value),
        ["zack"] => only_hooks(value),
        _ => false,
    }
}

/// Removes the standing instructions between version 1's markers.
fn without_blocks(text: &str) -> (String, usize) {
    let (mut out, mut count) = (text.to_owned(), 0);
    let mut from = 0;
    while let Some(start) = line_start(&out, from, |l| l.starts_with("<!-- zack:begin v")) {
        let body = start + out[start..].find('\n').map_or(0, |n| n + 1);
        let end = line_start(&out, body, |l| l == "<!-- zack:end -->");
        let next = line_start(&out, body, |l| l.starts_with("<!-- zack:begin"));
        let Some(end) = end.filter(|end| next.is_none_or(|next| next > *end)) else {
            from = start + 1;
            continue;
        };
        let after = out[end..].find('\n').map_or(out.len(), |n| end + n + 1);
        // The blank line in front separated the block.
        let gap = out[..start].ends_with("\n\n")
            && (out[after..].is_empty() || out[after..].starts_with('\n'));
        out.replace_range(start - usize::from(gap)..after, "");
        count += 1;
        from = start - usize::from(gap);
    }
    (out, count)
}
fn line_start(text: &str, from: usize, is: impl Fn(&str) -> bool) -> Option<usize> {
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        if at >= from && is(line.trim_end()) {
            return Some(at);
        }
        at += line.len();
    }
    None
}

#[derive(Deserialize)]
struct Ledger {
    skills: BTreeMap<String, BTreeMap<PathBuf, String>>,
}
const LEDGER: &str = ".zack-skills-ledger.json";
/// Every file below, relative to `dir`. `None` when there is anything but files and folders.
fn files_below(dir: &Path) -> Option<BTreeSet<PathBuf>> {
    let mut found = BTreeSet::new();
    let mut open = vec![dir.to_path_buf()];
    while let Some(next) = open.pop() {
        for entry in fs::read_dir(next).ok()? {
            let entry = entry.ok()?;
            let kind = entry.file_type().ok()?;
            if kind.is_dir() {
                open.push(entry.path());
            } else if kind.is_file() {
                found.insert(entry.path().strip_prefix(dir).ok()?.to_owned());
            } else {
                return None;
            }
        }
    }
    Some(found)
}
/// Removes skills that still are what version 1 downloaded. An edited one belongs to the user.
fn clean_skills(root: &Path, cleaned: &mut Cleaned) {
    for ledger in [root.join(LEDGER), root.join("zack").join(LEDGER)] {
        let Some(old) = fs::read(&ledger)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Ledger>(&bytes).ok())
        else {
            continue;
        };
        let mut all = true;
        for (name, files) in &old.skills {
            let dir = root.join(name);
            let named = matches!(
                Path::new(name).components().collect::<Vec<_>>()[..],
                [Component::Normal(_)]
            );
            if !named || !(name == "zack" || name.starts_with("zack-")) {
                all = false;
                continue;
            }
            if fs::symlink_metadata(&dir).is_err() {
                continue;
            }
            let real = fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir());
            let own = |file: &PathBuf| {
                file == Path::new(LEDGER)
                    || file == Path::new(".zack-skill.json")
                    || files.get(file).is_some_and(|hash| {
                        fs::read(dir.join(file))
                            .is_ok_and(|bytes| hex::encode(Sha256::digest(bytes)) == *hash)
                    })
            };
            let same = real && files_below(&dir).is_some_and(|found| found.iter().all(own));
            if same && fs::remove_dir_all(&dir).is_ok() {
                cleaned.removed += 1;
            } else {
                all = false;
                cleaned.kept.push(format!(
                    "The old skill {} was changed, so it stayed",
                    dir.display()
                ));
            }
        }
        if all {
            let _ = fs::remove_file(ledger);
        }
    }
}

enum Form {
    Hooks,
    Text,
}
/// Where version 1 wrote for one client.
struct Place {
    name: &'static str,
    files: Vec<(PathBuf, Form)>,
    skills: Vec<PathBuf>,
}
fn places(homes: &Homes) -> [Place; 5] {
    let gemini = homes.home.join(".gemini");
    let cursor = homes.home.join(".cursor");
    [
        Place {
            name: "Claude Code",
            files: vec![
                (homes.claude.join("settings.json"), Form::Hooks),
                (homes.claude.join("CLAUDE.md"), Form::Text),
            ],
            skills: vec![homes.claude.join("skills")],
        },
        Place {
            name: "Codex",
            files: vec![
                (homes.codex.join("hooks.json"), Form::Hooks),
                (homes.codex.join("AGENTS.md"), Form::Text),
                (homes.codex.join("AGENTS.override.md"), Form::Text),
            ],
            skills: vec![
                homes.codex.join("skills"),
                homes.home.join(".agents/skills"),
            ],
        },
        Place {
            name: "Cursor",
            files: vec![
                (cursor.join("hooks.json"), Form::Hooks),
                (cursor.join("rules/zack.mdc"), Form::Text),
            ],
            skills: vec![cursor.join("skills")],
        },
        Place {
            name: "Antigravity",
            files: vec![(gemini.join("config/hooks.json"), Form::Hooks)],
            skills: vec![gemini.join("config/skills")],
        },
        Place {
            name: "Gemini CLI",
            files: vec![
                (gemini.join("settings.json"), Form::Hooks),
                (gemini.join("GEMINI.md"), Form::Text),
            ],
            skills: vec![gemini.join("skills")],
        },
    ]
}
/// Every file that `clean` may have edited.
pub fn files(homes: &Homes) -> Vec<PathBuf> {
    let places = places(homes).into_iter();
    places.flat_map(|p| p.files).map(|(path, _)| path).collect()
}

/// Callers hold the `lock_clients` lock. Lists only clients that had something old.
pub fn clean(homes: &Homes) -> Vec<Cleaned> {
    let mut all = vec![];
    for Place {
        name,
        files,
        skills,
    } in places(homes)
    {
        let mut cleaned = Cleaned {
            name,
            removed: 0,
            kept: vec![],
        };
        for (path, form) in files {
            let count = Cell::new(0);
            let edited = edit_file(&path, |text| {
                let (text, n) = match form {
                    Form::Hooks => jsonc::prune(text, &old_hooks)?,
                    Form::Text => without_blocks(text),
                };
                count.set(n);
                Ok(Edit::Write(text, Outcome::Updated))
            });
            match edited {
                Ok(Outcome::Updated) => {
                    cleaned.removed += count.get();
                    remove_if_empty(&path);
                }
                Ok(_) => {}
                Err(e) => cleaned
                    .kept
                    .push(format!("{} was not checked: {e}", path.display())),
            }
        }
        for root in skills {
            clean_skills(&root, &mut cleaned);
        }
        if cleaned.removed > 0 || !cleaned.kept.is_empty() {
            all.push(cleaned);
        }
    }
    all
}
/// Version 1 created some text files only for its block.
fn remove_if_empty(path: &Path) {
    let text = fs::read_to_string(path).unwrap_or_else(|_| "x".into());
    let own_rule = path.ends_with("rules/zack.mdc") && text.trim() == "---\nalwaysApply: true\n---";
    let plain = fs::symlink_metadata(path).is_ok_and(|m| m.is_file());
    if plain && (text.trim().is_empty() || own_rule) {
        let _ = fs::remove_file(path);
    }
}

/// Holds what `retire` took away. Only the person ever deletes it.
pub const KEPT: &str = "v1-backup";

/// Ends the background runner of version 1 and moves its files, and version 1's caches in
/// `home`, to a private folder there. One sentence for the person, or nothing to say.
pub fn retire(homes: &Homes, home: &Dir) -> Option<std::result::Result<String, String>> {
    let place = home.path().join(KEPT);
    let mut ended = 0;
    for (path, service) in runners(homes) {
        if let Err(e) = end(&path, &service, homes, home) {
            return Some(Err(format!(
                "The background runner of version 1 is still set up in {}. {e}",
                path.display()
            )));
        }
        ended += 1;
    }
    let moved = match move_caches(home) {
        Ok(n) => n,
        Err(e) => return Some(Err(format!("Old files of version 1 were not moved. {e}"))),
    };
    match (ended, moved) {
        (0, 0) => None,
        (0, _) => Some(Ok(format!(
            "Old files of version 1 moved to {}",
            place.display()
        ))),
        _ => Some(Ok(format!(
            "The background runner of version 1 is stopped and removed. Its files are in {}",
            place.display()
        ))),
    }
}
/// The services that version 1 wrote, by name and by content, with their service names.
fn runners(homes: &Homes) -> Vec<(PathBuf, String)> {
    let units = homes.home.join(".config/systemd/user");
    let agents = homes.home.join("Library/LaunchAgents");
    let unit = |text: &str| {
        text.contains("\nDescription=Zack background runner\n")
            && text.contains("\nExecStart=:")
            && text.contains(r#" "runner" "start""#)
    };
    let agent = |text: &str| {
        text.contains("<key>Label</key><string>com.zack.runner.")
            && text.contains("<string>runner</string><string>start</string>")
    };
    let mut found = vec![];
    for (dir, prefix, suffix, ours) in [
        (
            units,
            "zack-runner-",
            ".service",
            &unit as &dyn Fn(&str) -> bool,
        ),
        (agents, "com.zack.runner.", ".plist", &agent),
    ] {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let plain = entry.file_type().is_ok_and(|t| t.is_file());
            if plain
                && name.starts_with(prefix)
                && name.ends_with(suffix)
                && fs::read_to_string(entry.path()).is_ok_and(|text| ours(&text))
            {
                let service = name.trim_end_matches(".plist").to_owned();
                found.push((entry.path(), service));
            }
        }
    }
    found.sort();
    found
}
fn end(path: &Path, service: &str, homes: &Homes, home: &Dir) -> Result<()> {
    let bytes = fs::read(path).at(path.display())?;
    keep(home, path, &bytes)?;
    let call = |program: &str, args: &[&str]| -> Result<()> {
        let output = Command::new(program).args(args).output().at(program)?;
        if output.status.success() {
            return Ok(());
        }
        let why = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        Err(Error::invalid(format!(
            "{program} {} failed: {why}",
            args.join(" ")
        )))
    };
    let unit = service.ends_with(".service");
    if !homes.isolated {
        if unit {
            call("systemctl", &["--user", "disable", "--now", service])?;
        } else {
            let target = format!("gui/{}/{service}", effective_uid());
            if call("launchctl", &["print", &target]).is_ok() {
                call("launchctl", &["bootout", &target])?;
            }
        }
    }
    fs::remove_file(path).at(path.display())?;
    if unit && !homes.isolated {
        // It is stopped and disabled already. This only forgets its name.
        let _ = call("systemctl", &["--user", "daemon-reload"]);
    }
    Ok(())
}
/// Copies a file into the private folder. An earlier copy with other content stays too.
fn keep(home: &Dir, path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = home.private_child(KEPT)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    for n in 1.. {
        let name = match n {
            1 => name.clone().into_owned(),
            n => format!("{name}.{n}"),
        };
        match fs::read(dir.path().join(&name)) {
            Ok(old) if old == bytes => break,
            Ok(_) => {}
            Err(_) => return dir.write(&name, bytes, 0o600),
        }
    }
    Ok(())
}
/// `ops-<key>.json` and `version-<key>-<day>`, where a key is 24 hex digits.
fn is_cache(name: &str) -> bool {
    let hex = |s: &str| s.len() == 24 && s.bytes().all(|b| b.is_ascii_hexdigit());
    let ops = name.strip_prefix("ops-");
    let version = name.strip_prefix("version-");
    ops.and_then(|n| n.strip_suffix(".json")).is_some_and(hex)
        || version
            .and_then(|n| n.split_once('-'))
            .is_some_and(|(key, day)| {
                hex(key) && !day.is_empty() && day.bytes().all(|b| b.is_ascii_digit())
            })
}
fn move_caches(home: &Dir) -> Result<usize> {
    let mut moved = 0;
    for name in home.names()? {
        let path = home.path().join(&name);
        let plain = fs::symlink_metadata(&path).is_ok_and(|m| m.is_file());
        if plain && name.to_str().is_some_and(is_cache) {
            keep(home, &path, &fs::read(&path).at(path.display())?)?;
            home.remove(&name).at(path.display())?;
            moved += 1;
        }
    }
    Ok(moved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn knows_only_what_version_one_wrote() {
        for (command, ours) in [
            ("'/a b/node' '/x/bin/zack' 'hook' 'stop' 'claude'", true),
            ("/usr/bin/bun /x/zack.mjs hook stop claude", true),
            (
                "'/n/node' '/x/zack' '__zack-request-hook' 'codex' 'p'",
                true,
            ),
            ("'/n/node' '/x/zack' 'mcp'", false),
            ("'/n/node' '/x/zack' 'hook' 'stop'; rm x", false),
            ("'/n/node' '/x/zack' 'hook' \"$HOME\"", false),
            ("'/n/node' '/x/zack-notes' 'hook'", false),
            ("zack hook stop claude", false),
            ("echo zack is my cat", false),
        ] {
            assert_eq!(is_hook(&json!({ "command": command })), ours, "{command}");
        }
        let idle = json!({"command":"/n/node","args":["/x/zack","__zack-idle-claude"]});
        assert!(is_hook(&idle));
    }
    #[test]
    fn blocks_go_and_neighbours_stay() {
        let block = "<!-- zack:begin v8 (managed) -->\nx\n<!-- zack:end -->\n";
        for (before, after, count) in [
            (format!("a\n\n{block}\nb\n"), "a\n\nb\n".to_owned(), 1),
            (format!("a\n\n{block}"), "a\n".into(), 1),
            (format!("{block}{block}"), String::new(), 2),
            (format!("a\n{block}b\n"), "a\nb\n".into(), 1),
            // Without its end nobody knows how far it reaches.
            (
                "a\n<!-- zack:begin v8 -->\nmine\n".into(),
                "a\n<!-- zack:begin v8 -->\nmine\n".into(),
                0,
            ),
        ] {
            assert_eq!(without_blocks(&before), (after, count), "{before}");
        }
    }
}
