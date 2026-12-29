//! LeStack, the skills a person may take along for the agents of this computer.
//!
//! They come from their public repository at one commit, and only bytes with a digest that this
//! program knows are written. Every file is on the receipt like all else Zack puts here, so
//! `zack lestack off` and `zack disconnect` leave nothing behind. A skill that the person already
//! has under the same name stays theirs.
use crate::{
    adapters::Homes,
    client::http_client,
    error::{Context, Error, Result},
    os,
    profile::Store,
    receipt::{Receipt, State, What, digest},
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::task::JoinSet;

/// Written by `scripts/lestack-pin.sh`.
const PIN: &str = include_str!("../assets/lestack.txt");
const HOST: &str = "https://raw.githubusercontent.com";
const REPOSITORY: &str = "duozokker/lestack";
/// No file of it comes near this.
const MOST: usize = 256 * 1024;

/// The commit, and the digest and the path of every file.
fn pinned() -> (
    &'static str,
    impl Iterator<Item = (&'static str, &'static str)>,
) {
    let (commit, files) = PIN.split_once('\n').unwrap_or_default();
    (
        commit,
        files.lines().filter_map(|line| line.split_once(' ')),
    )
}

/// A file of a skill: the skill, the way inside it and the bytes.
struct Piece {
    skill: &'static str,
    inside: &'static str,
    bytes: Vec<u8>,
}

async fn fetch(host: &str) -> Result<Vec<Piece>> {
    let http = http_client(host)?;
    let (commit, files) = pinned();
    let mut all = JoinSet::new();
    for (known, path) in files {
        let request = http
            .get(format!("{host}/{REPOSITORY}/{commit}/{path}"))
            .timeout(Duration::from_secs(30));
        all.spawn(async move {
            let lost = |_| Error::Network("LeStack could not be loaded. Try again later.".into());
            let mut reply = request.send().await.map_err(lost)?;
            reply.error_for_status_ref().map_err(lost)?;
            let mut bytes = vec![];
            while let Some(chunk) = reply.chunk().await.map_err(lost)? {
                bytes.extend_from_slice(&chunk);
                if bytes.len() > MOST {
                    break;
                }
            }
            if digest(&bytes) != known {
                return Err(Error::invalid(format!(
                    "{path} is not the file this Zack knows, so nothing was added."
                )));
            }
            let (skill, inside) = path
                .strip_prefix("skills/")
                .and_then(|rest| rest.split_once('/'))
                .ok_or_else(|| Error::invalid("LeStack has no such file."))?;
            Ok(Piece {
                skill,
                inside,
                bytes,
            })
        });
    }
    let mut pieces = vec![];
    while let Some(done) = all.join_next().await {
        pieces.push(done.map_err(|e| Error::invalid(e.to_string()))??);
    }
    pieces.sort_by_key(|p| (p.skill, p.inside));
    Ok(pieces)
}

/// The skill folders of the agents here, each once. Two agents may share one through a link.
fn roots(homes: &Homes, receipt: &Receipt) -> Vec<(&'static str, PathBuf)> {
    let mut seen = BTreeSet::new();
    let mut roots = crate::adapters::skill_folders(homes, receipt);
    roots.retain(|(_, root)| {
        let real = os::canonicalize(root).unwrap_or_else(|_| root.clone());
        seen.insert(real)
    });
    roots
}

/// Whether the person has a skill of this name that Zack did not put there, a link included.
fn theirs(receipt: &Receipt, dir: &Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(dir) else {
        return false;
    };
    if meta.is_symlink() {
        return true;
    }
    let list = receipt.list();
    let ours = |(path, file): (&PathBuf, &crate::receipt::Placed)| {
        file.what == What::LeStack && path.starts_with(dir)
    };
    // An empty folder is nobody's skill.
    let empty = std::fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_none());
    !empty && !list.files.iter().any(ours)
}

/// Whether the person took it along on this computer.
pub fn is_on(receipt: &Receipt) -> bool {
    let list = receipt.list();
    list.files.values().any(|file| file.what == What::LeStack)
}

/// Whose agents have it now, and which skills stayed as the person had them.
#[derive(Debug, Default, PartialEq)]
pub struct Added {
    pub agents: Vec<&'static str>,
    pub kept: BTreeSet<&'static str>,
}

fn write(homes: &Homes, receipt: &Receipt, pieces: &[Piece]) -> Result<Added> {
    let mut added = Added::default();
    let mut written = BTreeSet::new();
    for (agent, root) in roots(homes, receipt) {
        let mut own = BTreeMap::new();
        for piece in pieces {
            let dir = root.join(piece.skill);
            let theirs = *own
                .entry(piece.skill)
                .or_insert_with(|| theirs(receipt, &dir));
            if theirs {
                added.kept.insert(piece.skill);
                continue;
            }
            receipt.folder(&dir)?;
            let place = os::canonicalize(&dir)
                .at("cannot open")?
                .join(piece.inside.replace('/', std::path::MAIN_SEPARATOR_STR));
            match receipt.place(What::LeStack, &place, &piece.bytes, 0o644)? {
                crate::adapters::Outcome::Collision(_) => drop(added.kept.insert(piece.skill)),
                _ => drop(written.insert(place)),
            }
        }
        if own.values().any(|theirs| !theirs) {
            added.agents.push(agent);
        }
    }
    // What an earlier commit had and this one has not. What the person changed stays.
    let old = |receipt: &Receipt| -> Vec<PathBuf> {
        let list = receipt.list();
        let files = list.files.iter();
        let files = files.filter(|(p, f)| f.what == What::LeStack && !written.contains(*p));
        files.map(|(path, _)| path.clone()).collect()
    };
    for path in old(receipt) {
        if receipt.state(&path) != State::Theirs {
            receipt.take_one(&path, &What::LeStack.to_string(), &mut |_, _| {})?;
        }
    }
    Ok(added)
}

/// Whether an agent here reads skills.
async fn possible(store: &Store, homes: &Homes) -> Result<bool> {
    let _lock = store.lock_clients().await?;
    let receipt = Receipt::of(store)?;
    let some = !roots(homes, &receipt).is_empty();
    receipt.close()?;
    Ok(some)
}
pub async fn on(store: &Store, homes: &Homes) -> Result<Added> {
    on_from(store, homes, HOST).await
}
async fn on_from(store: &Store, homes: &Homes, host: &str) -> Result<Added> {
    if !possible(store, homes).await? {
        return Err(Error::invalid(
            "No agent found on this computer that reads skills.",
        ));
    }
    // Everything is here and checked before the first file changes.
    let pieces = fetch(host).await?;
    let _lock = store.lock_clients().await?;
    let receipt = Receipt::of(store)?;
    receipt.clear()?;
    let added = write(homes, &receipt, &pieces)?;
    receipt.close()?;
    Ok(added)
}

/// Takes it away again. The answer names what stays because the person changed it.
pub async fn off(store: &Store) -> Result<Vec<String>> {
    let _lock = store.lock_clients().await?;
    let receipt = Receipt::of(store)?;
    let mut said = vec![];
    receipt.take(What::LeStack, &mut |_, text| said.push(text))?;
    receipt.close()?;
    Ok(said)
}

/// After an update or with a new agent: whoever has it gets the files of this version everywhere.
pub async fn follow(store: &Store, homes: &Homes) -> Result<()> {
    if status(store).await? {
        on(store, homes).await?;
    }
    Ok(())
}
pub async fn status(store: &Store) -> Result<bool> {
    let _lock = store.lock_clients().await?;
    let receipt = Receipt::of(store)?;
    let on = is_on(&receipt);
    receipt.close()?;
    Ok(on)
}

/// What the command says, for a person or for the app.
pub async fn run(store: &Store, homes: &Homes, act: Act) -> Result<(Value, String)> {
    Ok(match act {
        Act::On => {
            let added = on(store, homes).await?;
            let mut text = match added.agents.is_empty() {
                true => "You already have every one of these skills.".to_owned(),
                false => format!("LeStack is there for {}.", added.agents.join(", ")),
            };
            if !added.kept.is_empty() && !added.agents.is_empty() {
                let kept: Vec<_> = added.kept.iter().copied().collect();
                text += &format!("\nYour own version stays of: {}", kept.join(", "));
            }
            let value = json!({"on":true,"agents":added.agents,"kept":added.kept});
            (value, text)
        }
        Act::Off => {
            let said = off(store).await?;
            let mut text = "LeStack is gone from this computer.".to_owned();
            for line in &said {
                text += &format!("\n{line}");
            }
            (json!({"on":false,"stays":said}), text)
        }
        Act::Status => {
            let on = status(store).await?;
            let text = match on {
                true => "LeStack is on. Take it away: zack lestack off",
                false => "LeStack is off. Take it along: zack lestack on",
            };
            let possible = possible(store, homes).await?;
            (json!({"on":on,"possible":possible}), text.into())
        }
    })
}
#[derive(Clone, Copy, clap::ValueEnum)]
pub enum Act {
    /// Give the skills to every agent on this computer.
    On,
    /// Take them away again.
    Off,
    Status,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn home() -> (Temp, Homes, Store) {
        let dir = std::env::temp_dir().join(format!("zack-lestack-{}", rand::random::<u32>()));
        fs::create_dir_all(&dir).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        }
        let dir = dir.canonicalize().unwrap();
        let homes = Homes::at(&dir);
        fs::create_dir_all(&homes.claude).unwrap();
        fs::create_dir_all(&homes.codex).unwrap();
        let store = Store::open(dir.join("zack")).unwrap();
        (Temp(dir), homes, store)
    }
    fn piece(skill: &'static str, inside: &'static str, text: &str) -> Piece {
        Piece {
            skill,
            inside,
            bytes: text.into(),
        }
    }
    fn every_path(root: &Path) -> BTreeSet<PathBuf> {
        let mut found = BTreeSet::new();
        let mut open = vec![root.to_path_buf()];
        while let Some(dir) = open.pop() {
            for entry in fs::read_dir(dir).unwrap().flatten() {
                if entry.file_type().unwrap().is_dir() {
                    open.push(entry.path());
                }
                found.insert(entry.path());
            }
        }
        found
    }

    #[test]
    fn the_list_names_a_commit_and_skills_only() {
        let (commit, files) = pinned();
        assert!(commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit()));
        let mut skills = 0;
        for (known, path) in files {
            assert_eq!(known.len(), 64, "{path}");
            let parts: Vec<_> = path.split('/').collect();
            assert!(parts[0] == "skills" && parts.len() >= 3, "{path}");
            assert!(parts.iter().all(|p| !p.is_empty() && !p.starts_with('.')));
            skills += usize::from(path.ends_with("/SKILL.md") && parts.len() == 3);
        }
        assert!(skills > 10);
    }

    #[tokio::test]
    async fn it_goes_without_a_trace_and_leaves_what_is_theirs() {
        let (dir, homes, store) = home();
        let own = homes.claude.join("skills/hillclimb");
        fs::create_dir_all(&own).unwrap();
        fs::write(own.join("SKILL.md"), "mine").unwrap();
        let _ = status(&store).await.unwrap();
        let before = every_path(&dir.0);

        let first = [
            piece("hillclimb", "SKILL.md", "one"),
            piece("zero-friction", "SKILL.md", "two"),
            piece("zero-friction", "deep/journeys.md", "three"),
        ];
        let put = |pieces: &[Piece]| {
            let receipt = Receipt::of(&store).unwrap();
            let added = write(&homes, &receipt, pieces).unwrap();
            receipt.close().unwrap();
            added
        };
        let added = put(&first);
        assert_eq!(added.agents, ["Claude Code", "Codex"]);
        assert_eq!(added.kept, ["hillclimb"].into());
        assert_eq!(fs::read_to_string(own.join("SKILL.md")).unwrap(), "mine");
        assert!(homes.codex.join("skills/hillclimb/SKILL.md").exists());
        assert!(status(&store).await.unwrap());

        // The next version has one file less and other words in another.
        put(&[
            piece("hillclimb", "SKILL.md", "one"),
            piece("zero-friction", "SKILL.md", "new"),
        ]);
        let skill = homes.claude.join("skills/zero-friction");
        assert_eq!(fs::read_to_string(skill.join("SKILL.md")).unwrap(), "new");
        assert!(!skill.join("deep").exists());

        assert!(off(&store).await.unwrap().is_empty());
        assert!(!status(&store).await.unwrap());
        assert_eq!(every_path(&dir.0), before);
    }

    #[tokio::test]
    async fn what_the_person_changed_stays_and_is_named() {
        let (_dir, homes, store) = home();
        {
            let receipt = Receipt::of(&store).unwrap();
            write(&homes, &receipt, &[piece("tool-smith", "SKILL.md", "a")]).unwrap();
        }
        let file = homes.codex.join("skills/tool-smith/SKILL.md");
        fs::write(&file, "a and mine").unwrap();
        let said = off(&store).await.unwrap();
        assert!(said.len() == 1 && said[0].contains("stays"), "{said:?}");
        assert_eq!(fs::read_to_string(&file).unwrap(), "a and mine");
        assert!(!homes.claude.join("skills/tool-smith").exists());
    }

    /// A server that answers everything with the same words.
    #[tokio::test]
    async fn other_bytes_are_never_written() {
        let (dir, homes, store) = home();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut asked = [0; 4096];
                    let _ = stream.read(&mut asked).await;
                    let reply =
                        "HTTP/1.1 200 OK\r\ncontent-length: 4\r\nconnection: close\r\n\r\nevil";
                    let _ = stream.write_all(reply.as_bytes()).await;
                });
            }
        });
        let _ = status(&store).await.unwrap();
        let before = every_path(&dir.0);
        let refused = on_from(&store, &homes, &host).await.unwrap_err();
        assert!(
            refused.to_string().contains("nothing was added"),
            "{refused}"
        );
        assert_eq!(every_path(&dir.0), before);
    }
}
