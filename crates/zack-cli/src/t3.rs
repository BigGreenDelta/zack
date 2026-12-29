//! T3 Code runs agent clients in threads and shows them to a person. Zack is in every thread
//! through T3 Code's own list of servers, see `adapters`, and wakes one with T3 Code's own command.
//!
//! That command may drive every thread of this computer. So the id of a thread only ever comes from
//! the client above this process and from Zack's own files, and never from the server.
use crate::{
    door::{Form, look},
    os,
    profile::var,
    seat::{self, Host, Seat},
    terms,
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::io::AsyncWriteExt;
use zack_proto::{T3, Time};

pub const NAME: &str = "T3 Code";
/// Below the folder of T3 Code. It is there from its first start on.
pub const STATE: &str = "userdata";
/// Which thread the client above this process works in.
const THREAD: &str = "T3CODE_THREAD_ID";
const HOME: &str = "T3CODE_HOME";
/// The command signs itself in and asks the running T3 Code.
const COMMAND: Duration = Duration::from_secs(30);

/// Where T3 Code keeps everything, unless somebody moved it.
pub fn folder(home: &Path) -> PathBuf {
    home.join(".t3")
}
pub fn moved() -> Option<PathBuf> {
    var(HOME).filter(|dir| dir.is_absolute())
}
pub fn settings(t3: &Path) -> PathBuf {
    t3.join(STATE).join("settings.json")
}

/// A folder of an agent client that T3 Code uses beside the usual one, for another account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub client: &'static str,
    /// What the person calls it in T3 Code.
    pub name: String,
    pub dir: PathBuf,
}
/// Every folder that T3 Code names. A file that nobody can read names none.
pub fn accounts(t3: &Path, home: &Path) -> Vec<Account> {
    let Some(data) = look(&settings(t3), Form::Jsonc) else {
        return vec![];
    };
    let all = data["providerInstances"].as_object();
    let account = |(id, one): (&String, &Value)| {
        let client = match one["driver"].as_str()? {
            "claudeAgent" => "Claude Code",
            "codex" => "Codex",
            _ => return None,
        };
        let dir = one["config"]["homePath"].as_str()?.trim();
        // T3 Code reads the sign of the home folder, and only there.
        let below = dir.strip_prefix('~').map(|rest| (rest, rest.get(1..)));
        let dir = match below {
            Some(("", _)) => home.to_owned(),
            Some((rest, Some(below))) if rest.starts_with(['/', '\\']) => home.join(below),
            _ => PathBuf::from(dir),
        };
        let name = one["displayName"].as_str().map(str::trim);
        dir.is_absolute().then(|| Account {
            client,
            name: name.filter(|n| !n.is_empty()).unwrap_or(id).into(),
            dir,
        })
    };
    all.into_iter().flatten().filter_map(account).collect()
}

/// The thread a session works in. It stays the same when T3 Code starts the client again.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Thread {
    #[serde(deserialize_with = "id")]
    pub id: String,
    /// The folder of the T3 Code that has it.
    pub home: PathBuf,
}
/// It becomes an argument of a command.
fn is_id(id: &str) -> bool {
    (1..=500).contains(&id.len())
        && !id.starts_with('-')
        && id.bytes().all(|b| b.is_ascii_graphic())
}
fn id<'de, D: Deserializer<'de>>(from: D) -> Result<String, D::Error> {
    let id = String::deserialize(from)?;
    match is_id(&id) {
        true => Ok(id),
        false => Err(serde::de::Error::custom("not the id of a thread")),
    }
}
/// How a thread stands right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stand {
    /// It takes a message, now or after its turn.
    Takes,
    /// It waits for a person, and the next message would be the answer.
    Asks,
    /// The person put it away.
    Archived,
}
impl Thread {
    /// The thread of the client above this process. T3 Code tells it to the client, and whatever
    /// the client starts inherits the word. So only the client that T3 Code itself runs counts.
    pub fn here(host: Host, client: u32) -> Option<Self> {
        let id = std::env::var(THREAD).ok();
        let id = id.or_else(|| seat::variable(client, THREAD)?.into_string().ok());
        let id = id.filter(|id| is_id(id))?;
        let own = match host {
            // A terminal in T3 Code has the word too, and so has a second one in the thread's shell.
            Host::Claude => {
                std::env::var_os("CLAUDE_CODE_ENTRYPOINT").is_none_or(|how| how != "cli")
                    && seat::variable(client, "CLAUDECODE").is_none()
            }
            Host::Codex => seat::hosted_codex(&[client]),
            // It is not told.
            Host::Opencode => false,
        };
        // Codex hands on nothing but what its own list says.
        let above = || {
            let dir = PathBuf::from(seat::variable(client, HOME)?);
            dir.is_absolute().then_some(dir)
        };
        let home = || {
            moved()
                .or_else(above)
                .or_else(|| Some(folder(Path::new(&os::home()?))))
        };
        own.then(home).flatten().map(|home| Self { id, home })
    }
    fn command(&self, seat: &Seat) -> Option<tokio::process::Command> {
        command(&self.home, seat.path.clone().map(OsString::from))
    }
    /// Whether there is a command to reach it with.
    pub fn reachable(&self, seat: &Seat) -> bool {
        self.command(seat).is_some()
    }
    async fn show(&self, path: Option<OsString>, messages: u32) -> Option<Value> {
        let messages = messages.to_string();
        let args = [
            "thread",
            "show",
            "--json",
            "--messages",
            &messages,
            "--",
            &self.id,
        ];
        read(&self.home, path, &args.map(OsStr::new)).await
    }
    /// What was said in it, without what T3 Code itself put there.
    pub async fn messages(&self, programs: Option<&Path>) -> Option<Vec<Message>> {
        let shown = self.show(programs.map(Into::into), 1000).await?;
        let one = |m: &Value| {
            let from = match (m["role"].as_str()?, m["createdBy"].as_str()) {
                ("user", Some("agent")) => From::Other,
                ("user", _) => From::Person,
                ("assistant", _) => From::Agent,
                _ => return None,
            };
            let text = m["text"].as_str().filter(|text| !text.trim().is_empty())?;
            Some(Message {
                from,
                text: text.into(),
            })
        };
        Some(
            shown["messages"]
                .as_array()?
                .iter()
                .filter_map(one)
                .collect(),
        )
    }
    /// `None` while T3 Code does not answer.
    pub async fn stand(&self, seat: &Seat) -> Option<Stand> {
        let shown = self.show(seat.path.clone().map(OsString::from), 0).await?;
        let thread = &shown["thread"];
        let asks = thread["pendingRequestCount"].as_u64()? > 0;
        Some(match thread["archived"].as_bool()? {
            true => Stand::Archived,
            false if asks => Stand::Asks,
            false => Stand::Takes,
        })
    }
    /// Whether the thread has this text. `None` while T3 Code does not answer.
    pub async fn has(&self, seat: &Seat, text: &str) -> Option<bool> {
        let shown = self.show(seat.path.clone().map(OsString::from), 50).await?;
        let mut all = shown["messages"].as_array()?.iter();
        Some(all.any(|m| m["role"] == "user" && m["text"].as_str().is_some_and(|t| t == text)))
    }
    /// The thread gets it as its next message. `true` once T3 Code has it, `false` if it may have
    /// arrived all the same. On an error it did not even begin.
    pub async fn send(&self, seat: &Seat, text: &str) -> std::io::Result<bool> {
        let missing = || std::io::Error::from(std::io::ErrorKind::NotFound);
        let mut command = self.command(seat).ok_or_else(missing)?;
        command.args(["thread", "send", "--json", "--", &self.id, "-"]);
        let command = command.stdin(Stdio::piped()).stdout(Stdio::null());
        let mut child = command.spawn()?;
        let sent = async {
            let mut input = child.stdin.take().ok_or_else(missing)?;
            input.write_all(text.as_bytes()).await?;
            drop(input);
            child.wait().await
        };
        let sent = tokio::time::timeout(COMMAND, sent).await;
        Ok(matches!(sent, Ok(Ok(status)) if status.success()))
    }
    /// Which T3 Code this is, for whoever sees the session elsewhere. It says so without a sign-in.
    pub async fn place(&self) -> Option<T3> {
        let origin = running(&self.home)?;
        let http = zack_proto::http::builder().no_proxy();
        let http = http.redirect(reqwest::redirect::Policy::none());
        let http = http.timeout(Duration::from_secs(3)).build().ok()?;
        let url = origin.join("/.well-known/t3/environment").ok()?;
        let said = http.get(url).send().await.ok()?;
        let said = said.error_for_status().ok()?.bytes().await.ok()?;
        let said: Value = serde_json::from_slice(&said).ok()?;
        let label: String = said["label"].as_str()?.trim().chars().take(100).collect();
        Some(T3 {
            environment: said["environmentId"].as_str()?.parse().ok()?,
            thread: self.id.clone(),
            label,
        })
    }
}
/// T3 Code's own command, in these folders first.
fn command(home: &Path, path: Option<OsString>) -> Option<tokio::process::Command> {
    let mut paths = [path, std::env::var_os("PATH")].into_iter().flatten();
    let below = os::home().map(|home| Path::new(&home).join(".local/bin"));
    let program = paths
        .find_map(|path| os::program_in(&path, "t3"))
        .or_else(|| os::program_in(below?.as_os_str(), "t3"))?;
    let mut command = std::process::Command::new(program);
    terms::clean(&mut command);
    command.env(HOME, home).current_dir(home);
    let mut command = tokio::process::Command::from(command);
    command.stderr(Stdio::null()).kill_on_drop(true);
    Some(command)
}
async fn read(home: &Path, path: Option<OsString>, args: &[&OsStr]) -> Option<Value> {
    // Without a running T3 Code the command would only make a folder.
    running(home)?;
    let mut command = command(home, path)?;
    command.args(args).stdin(Stdio::null());
    let shown = tokio::time::timeout(COMMAND, command.output()).await;
    let shown = shown.ok()?.ok().filter(|out| out.status.success())?;
    serde_json::from_slice(&shown.stdout).ok()
}
/// Who wrote a message of a thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
    Person,
    Agent,
    /// An agent in another thread sent it.
    Other,
}
pub struct Message {
    pub from: From,
    pub text: String,
}
pub struct Listed {
    pub id: String,
    pub title: String,
    /// When something last happened in it.
    pub day: String,
}
/// The threads of the project that this folder belongs to, newest first. `None` if T3 Code does not
/// run or has no such project.
pub async fn threads(home: &Path, programs: Option<&Path>, folder: &Path) -> Option<Vec<Listed>> {
    let args = ["thread", "list", "--json", "--project"].map(OsStr::new);
    let shown = read(
        home,
        programs.map(Into::into),
        &[&args[..], &[folder.as_os_str()]].concat(),
    )
    .await?;
    let one = |t: &Value| {
        Some(Listed {
            id: t["threadId"].as_str().filter(|id| is_id(id))?.into(),
            title: t["title"].as_str()?.into(),
            day: t["updatedAt"].as_str()?.get(..10)?.into(),
        })
    };
    Some(shown.as_array()?.iter().filter_map(one).collect())
}
/// Where the T3 Code of this folder listens, if it says that it runs. Only this computer counts.
fn running(home: &Path) -> Option<reqwest::Url> {
    let said = std::fs::read(home.join(STATE).join("server-runtime.json")).ok()?;
    let said: Value = serde_json::from_slice(&said).ok()?;
    let mut url = reqwest::Url::parse(said["origin"].as_str()?).ok()?;
    let port = url.port_or_known_default()?;
    // It may listen on every address of the computer, and then names one of those.
    if !matches!(url.host_str()?, "localhost" | "127.0.0.1" | "[::1]") {
        url.set_host(Some("127.0.0.1")).ok()?;
        url.set_port(Some(port)).ok()?;
    }
    (url.scheme() == "http").then_some(url)
}
/// When T3 Code cannot take it now: how long until the next try, and when nobody tries any more.
pub fn again(since: Time) -> Option<Duration> {
    const DAY: Duration = Duration::from_secs(24 * 60 * 60);
    let age = (crate::now() - since).to_std().unwrap_or_default();
    (age < DAY).then(|| (age / 4).clamp(Duration::from_secs(5), Duration::from_secs(300)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_folder_that_t3_names_is_an_account() {
        let dir = std::env::temp_dir().join(format!("zack-t3-{}", zack_proto::Id::new_v4()));
        std::fs::create_dir_all(dir.join(STATE)).unwrap();
        let far = std::env::temp_dir().join("far");
        let text = serde_json::json!({"providerInstances":{
            "claudeAgent":{"driver":"claudeAgent","config":{}},
            "claude_work":{"driver":"claudeAgent","displayName":"Work","config":{"homePath":" ~/.claude-work "}},
            "claude_far":{"driver":"claudeAgent","config":{"homePath":far}},
            "codex_two":{"driver":"codex","displayName":" ","config":{"homePath":"~/.codex-two"}},
            "other":{"driver":"opencode","config":{"homePath":"~/x"}},
            "strange":{"driver":"claudeAgent","config":{"homePath":"~else/x"}},
            "broken":7}});
        let text = format!("// mine\n{text:#}\n");
        std::fs::write(settings(&dir), text).unwrap();
        let home = Path::new(if cfg!(windows) { "C:\\h" } else { "/h" });
        let mut found = accounts(&dir, home);
        found.sort_by(|a, b| a.name.cmp(&b.name));
        let of = |client, name: &str, dir: PathBuf| Account {
            client,
            name: name.into(),
            dir,
        };
        assert_eq!(
            found,
            [
                of("Claude Code", "Work", home.join(".claude-work")),
                of("Claude Code", "claude_far", far),
                of("Codex", "codex_two", home.join(".codex-two")),
            ]
        );
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(accounts(&dir, home), []);
    }
    #[test]
    fn the_id_of_a_thread_is_one_argument() {
        for id in ["thread:a%3Ab", "7d59d21c-81ff"] {
            assert!(is_id(id), "{id}");
        }
        for id in ["", "-x", "--json", "a b", "a\nb", "ä", &"x".repeat(501)] {
            assert!(!is_id(id), "{id}");
        }
        let other = serde_json::json!({"id":"--all","home":"/h"});
        assert!(serde_json::from_value::<Thread>(other).is_err());
    }
    #[test]
    fn tries_get_rarer_and_end_after_a_day() {
        let ago = |seconds| again(crate::now() - chrono::Duration::seconds(seconds));
        assert_eq!(ago(0), Some(Duration::from_secs(5)));
        assert_eq!(ago(4000), Some(Duration::from_secs(300)));
        assert_eq!(ago(86_500), None);
    }
}
