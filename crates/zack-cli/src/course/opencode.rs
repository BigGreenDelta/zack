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
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Mutex, PoisonError},
    time::Duration,
};
use zack_proto::{Presence, origin};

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
impl Told {
    /// `lately` is whether it made a call here a moment ago, for a session that does not say more.
    pub fn presence(&self, lately: bool) -> Presence {
        match self.seen.works.unwrap_or(lately) {
            _ if self.prompt.is_some() => Presence::WaitingForHuman,
            true => Presence::Working,
            false => Presence::Idle,
        }
    }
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
    /// Asks what these sessions do and notes it in `said`. One that rests is not asked again. Returns
    /// whether the server answered at all.
    pub async fn ask(&self, seats: Vec<Seat>, said: &Mutex<HashMap<String, Told>>) -> bool {
        let said = || said.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(active) = self.active().await else {
            return false;
        };
        for seat in seats {
            let works = active.contains(&seat.session);
            let mut told = said().get(&seat.session).cloned().unwrap_or_default();
            if !works && told.seen.works == Some(false) {
                continue;
            }
            // This much is certain, also if the session itself is gone by now.
            told.seen.works = Some(works);
            told.prompt = told.prompt.filter(|_| works);
            let more = self.look(&seat, works, told.clone()).await;
            said().insert(seat.session, more.unwrap_or(told));
        }
        true
    }
    /// The sessions that are in the middle of a turn.
    async fn active(&self) -> Option<HashSet<String>> {
        let all = self.get(&["api", "session", "active"], None).await?;
        Some(all.as_object()?.keys().cloned().collect())
    }
    /// What this session does. `before` is what it said last, and holds if nothing new is there.
    async fn look(&self, seat: &Seat, works: bool, before: Told) -> Option<Told> {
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
    /// A session that is closed cannot be asked for its messages, but the server still says that it is
    /// not at work.
    #[tokio::test]
    async fn a_session_that_ended_is_not_at_work_any_more() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let line = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", line.local_addr().unwrap());
        let over = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ended = over.clone();
        tokio::spawn(async move {
            loop {
                let (mut call, _) = line.accept().await.unwrap();
                let (mut head, mut part) = (vec![], [0; 1024]);
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = call.read(&mut part).await.unwrap();
                    head.extend_from_slice(&part[..n]);
                }
                let head = String::from_utf8(head).unwrap();
                let of = |path: &str| head.starts_with(&format!("GET /api/session/{path}"));
                let over = ended.load(std::sync::atomic::Ordering::Relaxed);
                let (status, data) = match () {
                    () if of("active") && over => (200, json!({"ses_2":{}})),
                    () if of("active") => (200, json!({"ses_1":{},"ses_2":{}})),
                    () if of("ses_1") && over => (404, Value::Null),
                    () if of("ses_1/permission") => (200, json!([{"id":"per_1"}])),
                    () => (200, json!([])),
                };
                let data = json!({"data":data}).to_string();
                let size = data.len();
                let reply = format!(
                    "HTTP/1.1 {status} X\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n{data}"
                );
                call.write_all(reply.as_bytes()).await.unwrap();
            }
        });
        let server = Server::at(&url, "opencode".into(), None).unwrap();
        let seats = || {
            let other = Seat {
                session: "ses_2".into(),
                ..seat()
            };
            vec![seat(), other]
        };
        let said: Mutex<HashMap<String, Told>> = Mutex::default();
        // Both made a call just now. What the server says counts more.
        let state = |of: &str| said.lock().unwrap()[of].presence(true);
        assert!(server.ask(seats(), &said).await);
        assert_eq!(state("ses_1"), Presence::WaitingForHuman);
        assert_eq!(state("ses_2"), Presence::Working);
        over.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(server.ask(seats(), &said).await);
        assert_eq!(state("ses_1"), Presence::Idle);
        assert_eq!(state("ses_2"), Presence::Working);
    }
    /// The key of the server goes to nobody else.
    #[test]
    fn only_a_server_on_this_computer_is_asked() {
        let at = |url: &str| Server::at(url, "opencode".into(), None).is_some();
        assert!(at("http://127.0.0.1:4096") && at("http://[::1]:4096"));
        assert!(!at("http://192.168.0.4:4096") && !at("https://example.com") && !at("nothing"));
    }
}
