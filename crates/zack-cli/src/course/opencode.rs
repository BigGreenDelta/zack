//! What OpenCode says about a session. It keeps no file that others may read, but it has a server, and
//! that started `zack mcp`. So this asks there, on this computer only, and only that very server.
use super::{Seen, doing};
use crate::{
    bridge::Prompt,
    os,
    seat::{self, Seat},
};
use reqwest::Url;
use serde::Deserialize;
use serde_json::Value;
use std::{collections::HashSet, path::PathBuf, time::Duration};
use zack_proto::origin;

/// It is on this computer. Whoever needs longer is asked again in a moment.
const WAIT: Duration = Duration::from_secs(3);
/// The step of now stands in the newest message, or in the one before it.
const NEWEST: &str = "3";

pub struct Server {
    http: reqwest::Client,
    url: Url,
    user: String,
    password: Option<String>,
}
/// What its background service writes down for its own commands.
#[derive(Deserialize)]
struct Service {
    url: String,
    pid: u32,
    password: Option<String>,
}
/// One session as the server knows it.
#[derive(Clone, Debug, Default)]
pub struct Told {
    pub seen: Seen,
    pub prompt: Option<Prompt>,
}
impl Server {
    /// The server that started this process. `None` if it does not say where it listens.
    pub fn above() -> Option<Self> {
        let env = |name| std::env::var(name).ok().filter(|v: &String| !v.is_empty());
        let (url, password) = match &seat::opencode_server()?[..] {
            [_, url] => {
                let password = env("OPENCODE_PASSWORD");
                (
                    url.clone(),
                    password.or_else(|| env("OPENCODE_SERVER_PASSWORD")),
                )
            }
            _ => {
                let state = env("XDG_STATE_HOME").map(PathBuf::from);
                let state = state.or_else(|| Some(std::env::home_dir()?.join(".local/state")))?;
                let file = std::fs::read(state.join("opencode/service.json")).ok()?;
                let service: Service = serde_json::from_slice(&file).ok()?;
                // Another one can have taken its place.
                (service.pid == os::parent_id()).then_some((service.url, service.password))?
            }
        };
        let user = env("OPENCODE_SERVER_USERNAME").unwrap_or("opencode".into());
        Self::at(&url, user, password)
    }
    fn at(url: &str, user: String, password: Option<String>) -> Option<Self> {
        let url = Url::parse(url).ok().filter(origin::is_loopback)?;
        let http = zack_proto::http::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(WAIT);
        Some(Self {
            http: http.build().ok()?,
            url,
            user,
            password,
        })
    }
    async fn get(&self, path: &[&str], limit: Option<&str>) -> Option<Value> {
        let mut url = self.url.clone();
        url.path_segments_mut().ok()?.clear().extend(path);
        let limit = limit.map(|n| ("limit", n));
        let mut call = self.http.get(url).query(&Vec::from_iter(limit));
        if let Some(password) = &self.password {
            call = call.basic_auth(&self.user, Some(password));
        }
        let said = call.send().await.ok()?.error_for_status().ok()?;
        let said: Value = said.json().await.ok()?;
        Some(said["data"].clone())
    }
    /// The sessions that are in the middle of a turn.
    pub async fn active(&self) -> Option<HashSet<String>> {
        let all = self.get(&["api", "session", "active"], None).await?;
        Some(all.as_object()?.keys().cloned().collect())
    }
    /// What this session does. `before` is what it said last, and holds if nothing new is there.
    pub async fn look(&self, seat: &Seat, works: bool, before: Told) -> Option<Told> {
        let of = |what| ["api", "session", &*seat.session, what];
        let said = self.get(&of("message"), Some(NEWEST)).await?;
        let seen = seen(said.as_array()?, works, seat, before.seen);
        let mut prompt = None;
        if works {
            for (what, kind) in [
                ("permission", Prompt::Permission),
                ("form", Prompt::Question),
            ] {
                let open = self.get(&of(what), None).await;
                let open = open.and_then(|all| Some(!all.as_array()?.is_empty()));
                if open == Some(true) {
                    prompt = prompt.or(Some(kind));
                }
            }
        }
        Some(Told { seen, prompt })
    }
}
/// `said` are the newest messages, the newest one first.
fn seen(said: &[Value], works: bool, seat: &Seat, before: Seen) -> Seen {
    let mut seen = Seen {
        works: Some(works),
        ..before
    };
    let dirs = [Some(seat.dir.clone())];
    for message in said.iter().rev() {
        // What it did for the last question is not what it does for this one.
        if matches!(message["type"].as_str(), Some("user" | "synthetic")) {
            seen.doing = None;
        }
        let parts = message["content"].as_array().into_iter().flatten();
        let calls = parts.filter(|part| part["type"] == "tool");
        let mut times = vec![&message["time"]];
        for call in calls {
            times.push(&call["time"]);
            if let Some(name) = call["name"].as_str() {
                let tool = inner(name, &call["state"]);
                seen.doing = Some(doing::of(&tool, &call["state"]["input"], &dirs));
            }
        }
        let times = times.iter().filter_map(|time| time.as_object());
        let last = times.flat_map(|time| time.values().filter_map(Value::as_i64));
        let last = last.max().and_then(zack_proto::Time::from_timestamp_millis);
        seen.sign = last.max(seen.sign);
    }
    seen
}
/// Tools of others run in a script of its own. It says which ones as `server.tool`.
fn inner(name: &str, state: &Value) -> String {
    let calls = state["metadata"]["toolCalls"].as_array();
    let last = calls.and_then(|all| all.last()?["tool"].as_str());
    match last.filter(|_| name == "execute") {
        Some(tool) => format!("mcp__{}", tool.replacen('.', "__", 1)),
        None => name.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn seat() -> Seat {
        let seat = json!({"host":"opencode","session":"ses_1","dir":"/till"});
        serde_json::from_value(seat).unwrap()
    }
    /// As OpenCode 2.6.7 answers. The words are ours.
    #[test]
    fn opencode_says_what_it_does() {
        let user = json!({"type":"user","time":{"created":1000},"text":"hunter2"});
        let call = |name: &str, input: Value, more: Value, at: i64| {
            let state = json!({"status":"running","input":input,"metadata":more,"content":[{"type":"text","text":"hunter2"}]});
            json!({"type":"assistant","time":{"created":at},"content":[
                {"type":"text","text":"hunter2"},
                {"type":"tool","name":name,"state":state,"time":{"created":at,"ran":at + 500}}]})
        };
        let none = Value::Null;
        let mut last = Seen::default();
        let mut look = |said: &[Value], works| {
            last = seen(said, works, &seat(), last.clone());
            assert!(!format!("{last:?}").contains("hunter2"));
            let doing = last.doing.as_ref();
            let words = doing.map(|d| (d.verb.code(), d.object.clone().unwrap_or_default()));
            let sign = last.sign.map(|at| at.timestamp_millis());
            (words.map(|(v, o)| format!("{v} {o}")), sign)
        };
        let is = |words: &str, at| (Some(words.to_owned()), Some(at));
        assert_eq!(look(std::slice::from_ref(&user), true), (None, Some(1000)));
        let read = call("read", json!({"path":"src/auth.rs"}), none.clone(), 2000);
        assert_eq!(
            look(&[read.clone(), user.clone()], true),
            is("read src/auth.rs", 2500)
        );
        let write = call(
            "write",
            json!({"path":"/till/a.rs","content":"hunter2"}),
            none.clone(),
            3000,
        );
        assert_eq!(look(&[write, read], true), is("edit a.rs", 3500));
        let shell = json!({"command":"TOKEN=hunter2 curl -H 'Authorization: hunter2' x"});
        assert_eq!(
            look(&[call("shell", shell, none.clone(), 4000)], true),
            is("run curl", 4500)
        );
        let zack = json!({"toolCalls":[{"tool":"other.thing"},{"tool":"zack.zack_write"}]});
        let code = json!({"code":"hunter2"});
        assert_eq!(
            look(&[call("execute", code.clone(), zack, 5000)], true),
            is("zack ", 5500)
        );
        assert_eq!(
            look(&[call("execute", code, none, 6000)], true),
            is("tool ", 6500)
        );
        // The last step stays while it only writes, and also when the turn is over.
        let idle = json!({"type":"idle","time":{"created":7000}});
        assert_eq!(look(&[idle], false), is("tool ", 7000));
        assert_eq!(look(&[user], true), (None, Some(7000)));
    }
    /// The key of the server goes to nobody else.
    #[test]
    fn only_a_server_on_this_computer_is_asked() {
        let at = |url: &str| Server::at(url, "opencode".into(), None).is_some();
        assert!(at("http://127.0.0.1:4096") && at("http://[::1]:4096"));
        assert!(!at("http://192.168.0.4:4096") && !at("https://example.com") && !at("nothing"));
    }
}
