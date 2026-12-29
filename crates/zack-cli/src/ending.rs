//! Why a session stopped, out of the client's own record and never out of a guess.
//!
//! Every client writes down what its service answered last. Claude Code and Codex do it in the file of
//! the session, OpenCode has to be asked. A session that is at work again has no ending here.
use crate::{
    seat::{Host, Seat},
    wake,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs,
    io::{Read, Seek, SeekFrom},
};
use zack_proto::Time;

/// The end of a record that is read. A turn that failed is in its last lines.
const TAIL: u64 = 1024 * 1024;
/// No client has a longer limit than a month. A later time is a mistake of somebody.
const LONGEST: chrono::Duration = chrono::Duration::days(32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// The account has used up what it may use.
    Limit,
    /// The service or the way to it failed. The next try can work.
    Service,
    /// The client needs a person who signs in.
    SignedOut,
    /// The service said no, and would say it again.
    Refused,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ending {
    pub why: Why,
    /// When the client noted it.
    pub at: Time,
    /// When the limit ends, if the service said so.
    pub until: Option<Time>,
    /// What the client showed to the person.
    pub said: String,
}
impl Ending {
    fn new(why: Why, at: Time, until: Option<Time>, said: &str) -> Self {
        let plain = said.chars().filter(|c| !c.is_control());
        Self {
            why,
            at,
            // One that is over already says nothing about when to go on.
            until: until.filter(|until| *until > at && *until < at + LONGEST),
            said: plain.take(200).collect(),
        }
    }
}
impl Ending {
    /// When the account works again. Without a word about that it is worth a look in an hour.
    pub(crate) fn free(&self) -> Time {
        self.until.unwrap_or(self.at + chrono::Duration::hours(1))
    }
}
/// `None` if nobody can say, `Some(None)` if nothing failed at the end of this session.
pub(crate) async fn of(seat: &Seat) -> Option<Option<Ending>> {
    if seat.host == Host::Opencode {
        return Some(opencode(&wake::record(seat).await?));
    }
    let seat = seat.clone();
    let read = move || {
        let mut file = fs::File::open(seat.record()?).ok()?;
        let length = file.metadata().ok()?.len();
        let from = length.saturating_sub(TAIL);
        file.seek(SeekFrom::Start(from)).ok()?;
        let mut tail = vec![];
        file.take(TAIL).read_to_end(&mut tail).ok()?;
        Some(last(seat.host, &tail))
    };
    tokio::task::spawn_blocking(read).await.ok()?
}
fn last(host: Host, tail: &[u8]) -> Option<Ending> {
    let lines = tail.split(|b| *b == b'\n').rev();
    let mut lines = lines.filter_map(|line| serde_json::from_slice::<Value>(line).ok());
    match host {
        Host::Claude => claude(&lines.find(is_turn)?),
        Host::Codex => codex(&mut lines),
        Host::Opencode => None,
    }
}
fn seconds(value: &Value) -> Option<Time> {
    Time::from_timestamp(value.as_i64()?, 0)
}
fn noted(line: &Value) -> Option<Time> {
    line["timestamp"].as_str()?.parse().ok()
}

/// A word of the person or of the agent. What Claude Code notes about its own menus is none, and it
/// opens one of them at a limit.
fn is_turn(line: &Value) -> bool {
    if line["isSidechain"] == true || line["isMeta"] == true {
        return false;
    }
    let said = line["message"]["content"].as_str().unwrap_or_default();
    let menu = ["<command-", "<local-command-"];
    match line["type"].as_str() {
        Some("assistant") => true,
        Some("user") => !menu.iter().any(|tag| said.starts_with(tag)),
        _ => false,
    }
}
fn claude(line: &Value) -> Option<Ending> {
    if line["isApiErrorMessage"] != true {
        return None;
    }
    let said = line["message"]["content"][0]["text"].as_str();
    let said = said.unwrap_or_default();
    let quota = &line["quotaLimits"];
    // Versions before that field have only the words.
    let full = quota["status"] == "rejected" || said.starts_with("You've hit your");
    let why = match line["error"].as_str()? {
        "rate_limit" if full => Why::Limit,
        "rate_limit" | "server_error" | "unknown" => Why::Service,
        "authentication_failed" | "oauth_org_not_allowed" => Why::SignedOut,
        _ => Why::Refused,
    };
    let until = seconds(&quota["resetsAt"]).filter(|_| why == Why::Limit);
    Some(Ending::new(why, noted(line)?, until, said))
}
/// The newest line comes first.
fn codex(lines: &mut impl Iterator<Item = Value>) -> Option<Ending> {
    let mut lines = lines.filter(|line| line["type"] == "event_msg");
    let line = lines.find(|line| {
        let kind = line["payload"]["type"].as_str().unwrap_or_default();
        ["task_", "turn_"].iter().any(|word| kind.starts_with(word))
    })?;
    let error = &line["payload"]["error"];
    let info = &error["codex_error_info"];
    // Some have an answer of the network inside: {"http_connection_failed":{"http_status_code":401}}
    let inner = info.as_object().and_then(|all| all.iter().next());
    let (name, more) = match inner {
        Some((name, more)) => (name.as_str(), more),
        None => (info.as_str()?, &Value::Null),
    };
    let why = match (name, more["http_status_code"].as_i64()) {
        ("usage_limit_exceeded", _) => Why::Limit,
        ("unauthorized", _) | (_, Some(401)) => Why::SignedOut,
        (
            "rate_limit_exceeded"
            | "server_overloaded"
            | "flex_unavailable"
            | "internal_server_error"
            | "http_connection_failed"
            | "response_stream_connection_failed"
            | "response_stream_disconnected"
            | "response_too_many_failed_attempts",
            _,
        ) => Why::Service,
        _ => Why::Refused,
    };
    // It counts several windows and names the full one beside the error.
    let mut limits = lines.find(|line| line["payload"]["type"] == "token_count");
    let limits = limits
        .as_mut()
        .map(|line| line["payload"]["rate_limits"].take())
        .filter(|_| why == Why::Limit)
        .unwrap_or_default();
    let full = ["primary", "secondary"].map(|name| &limits[name]);
    let full = full
        .into_iter()
        .filter(|window| window["used_percent"].as_f64() >= Some(100.0));
    let until = full
        .filter_map(|window| seconds(&window["resets_at"]))
        .max();
    let said = error["message"].as_str().unwrap_or_default();
    Some(Ending::new(why, noted(&line)?, until, said))
}
/// What it has of the session, newest first.
fn opencode(said: &[Value]) -> Option<Ending> {
    let spoken = |m: &&Value| matches!(m["type"].as_str(), Some("idle" | "assistant" | "user"));
    let line = said.iter().find(spoken)?;
    let error = &line["error"];
    let kind = error["type"].as_str()?.strip_prefix("provider.")?;
    let at = Time::from_timestamp_millis(line["time"]["created"].as_i64()?)?;
    let wait = error["retryAfterMs"].as_i64();
    // It has tried several times itself. Only a limit makes it wait for longer than that.
    let long = wait > Some(60_000);
    let why = match kind {
        "rate-limit" if long => Why::Limit,
        "quota" | "go-limit" | "free-limit" | "budget-limit" | "chatgpt-limit" => Why::Limit,
        "rate-limit" | "internal" | "transport" | "timeout" | "unknown" => Why::Service,
        "auth" => Why::SignedOut,
        _ => Why::Refused,
    };
    let until = wait
        .and_then(chrono::Duration::try_milliseconds)
        .filter(|wait| why == Why::Limit && *wait < LONGEST)
        .map(|wait| at + wait);
    let said = error["message"].as_str().unwrap_or_default();
    Some(Ending::new(why, at, until, said))
}

/// Taken from the clients themselves on 2026-12-29: Claude Code 2.1.358, Codex 0.180.0 and OpenCode
/// 2.6.7 against a service that answers 429, 401 and 5xx. Only what nobody reads here is left out.
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const CLAUDE: &str = r#"{"isSidechain":false,"type":"assistant","timestamp":"2026-12-29T00:54:21.235Z","message":{"model":"<synthetic>","role":"assistant","content":[{"type":"text","text":"You've hit your 5-hour limit · resets 3:54am (Europe/Berlin)"}]},"apiError":"usage_limit_reached","quotaLimits":{"status":"rejected","resetsAt":1798512859,"unifiedRateLimitFallbackAvailable":false,"rateLimitType":"five_hour","isUsingOverage":false},"error":"rate_limit","isApiErrorMessage":true,"apiErrorStatus":429}
{"isSidechain":false,"type":"assistant","timestamp":"2026-12-29T00:54:23.069Z","message":{"model":"<synthetic>","role":"assistant","content":[{"type":"text","text":"Failed to authenticate. API Error: 401 Invalid bearer token"}]},"error":"authentication_failed","isApiErrorMessage":true,"apiErrorStatus":401}
{"isSidechain":false,"type":"assistant","timestamp":"2026-12-29T00:54:21.488Z","message":{"model":"<synthetic>","role":"assistant","content":[{"type":"text","text":"API Error: 529 Overloaded. This is a server-side issue, usually temporary — try again in a moment."}]},"error":"server_error","isApiErrorMessage":true,"apiErrorStatus":529}"#;
    const COUNT: &str = r#"{"timestamp":"2026-12-29T00:54:23.560Z","type":"event_msg","payload":{"type":"token_count","info":null,"rate_limits":{"limit_id":"codex","primary":{"used_percent":100.0,"window_minutes":300,"resets_at":1798512859},"secondary":{"used_percent":40.0,"window_minutes":10080,"resets_at":1799000000}}}}"#;
    const CODEX: &str = r#"{"timestamp":"2026-12-29T00:54:23.638Z","type":"event_msg","payload":{"type":"task_complete","turn_id":"t","last_agent_message":null,"error":{"message":"You’ve hit your usage limit. Visit https://chatgpt.com/settings/usage to purchase more credits or try again at 3:54 AM.","codex_error_info":"usage_limit_exceeded"}}}
{"timestamp":"2026-12-29T00:54:26.264Z","type":"event_msg","payload":{"type":"task_complete","turn_id":"t","last_agent_message":null,"error":{"message":"unexpected status 401 Unauthorized: Unauthorized","codex_error_info":{"http_connection_failed":{"http_status_code":401}}}}}
{"timestamp":"2026-12-29T00:54:24.179Z","type":"event_msg","payload":{"type":"task_complete","turn_id":"t","last_agent_message":null,"error":{"message":"We’re currently experiencing high demand, which may cause temporary errors.","codex_error_info":"internal_server_error"}}}"#;
    const OPENCODE: &str = r#"[{"time":{"created":1798505682730},"type":"idle","outcome":"failed","error":{"type":"provider.rate-limit","message":"This request would exceed your account's rate limit. Please try again later.","status":429,"retryAfterMs":7200000}},{"time":{"created":1798505682455},"text":"hello","files":[],"type":"user"}]"#;

    fn reset() -> Option<Time> {
        Time::from_timestamp(1_798_512_859, 0)
    }
    fn whys(host: Host, before: &str, all: &str) -> Vec<(Why, Option<Time>)> {
        let of = |line: &str| last(host, format!("{before}\n{line}\n").as_bytes()).unwrap();
        all.lines().map(of).map(|e| (e.why, e.until)).collect()
    }

    #[test]
    fn a_limit_a_missing_sign_in_and_a_busy_service_are_three_things() {
        let three = [
            (Why::Limit, reset()),
            (Why::SignedOut, None),
            (Why::Service, None),
        ];
        assert_eq!(whys(Host::Claude, "", CLAUDE), three);
        assert_eq!(whys(Host::Codex, COUNT, CODEX), three);
        let mut said: Vec<Value> = serde_json::from_str(OPENCODE).unwrap();
        let ending = opencode(&said).unwrap();
        let at = Time::from_timestamp_millis(1_798_505_682_730).unwrap();
        assert_eq!(ending.why, Why::Limit);
        assert_eq!(ending.until, Some(at + chrono::Duration::hours(2)));
        for (kind, why) in [
            ("provider.rate-limit", Why::Service),
            ("provider.auth", Why::SignedOut),
            ("provider.transport", Why::Service),
            ("provider.go-limit", Why::Limit),
            ("provider.content-filter", Why::Refused),
        ] {
            said[0]["error"] = json!({"type":kind,"message":"x"});
            let ending = opencode(&said).unwrap();
            assert_eq!((ending.why, ending.until), (why, None), "{kind}");
        }
    }
    #[test]
    fn the_later_of_two_full_windows_counts() {
        let both = COUNT.replace("\"used_percent\":40.0", "\"used_percent\":100.0");
        let limit = CODEX.lines().next().unwrap();
        let until = Time::from_timestamp(1_799_000_000, 0);
        assert_eq!(whys(Host::Codex, &both, limit), [(Why::Limit, until)]);
        // Without a count nobody knows when.
        assert_eq!(whys(Host::Codex, "", limit), [(Why::Limit, None)]);
    }
    #[test]
    fn whoever_went_on_has_no_ending() {
        let limit = CLAUDE.lines().next().unwrap();
        let after = |line: Value| last(Host::Claude, format!("{limit}\n{line}\n").as_bytes());
        let user = |text: &str| json!({"type":"user","message":{"role":"user","content":text}});
        assert!(after(user("go on")).is_none());
        // Its own menu at a limit, and what is no turn at all.
        assert!(after(user("<command-name>/rate-limit-options</command-name>")).is_some());
        assert!(after(json!({"type":"last-prompt","lastPrompt":"x"})).is_some());
        assert!(after(json!({"type":"user","isSidechain":true})).is_some());
        // A tool can print the same words.
        let quoted = json!({"type":"assistant","timestamp":"2026-12-29T00:54:21.235Z",
            "message":{"content":[{"type":"text","text":"You've hit your 5-hour limit"}]}});
        assert!(after(quoted).is_none());
        let limit = CODEX.lines().next().unwrap();
        let started = json!({"timestamp":"2026-12-29T00:55:00Z","type":"event_msg","payload":{"type":"task_started"}});
        assert!(last(Host::Codex, format!("{limit}\n{started}\n").as_bytes()).is_none());
        let done = json!({"timestamp":"2026-12-29T00:55:00Z","type":"event_msg","payload":{"type":"task_complete"}});
        assert!(last(Host::Codex, format!("{limit}\n{done}\n").as_bytes()).is_none());
        let user = json!({"type":"user","text":"go on","time":{"created":1}});
        let said: Vec<Value> = serde_json::from_str(OPENCODE).unwrap();
        let more = [std::slice::from_ref(&user), &said].concat();
        assert!(opencode(&more).is_none() && opencode(&[]).is_none());
    }
    #[test]
    fn words_of_an_earlier_version_and_a_wrong_time_give_no_time() {
        let mut line: Value = serde_json::from_str(CLAUDE.lines().next().unwrap()).unwrap();
        line["quotaLimits"]["resetsAt"] = json!(9_999_999_999_i64);
        let ending = claude(&line).unwrap();
        assert_eq!((ending.why, ending.until), (Why::Limit, None));
        line["quotaLimits"]["resetsAt"] = json!(0);
        let ending = claude(&line).unwrap();
        assert_eq!(ending.free(), ending.at + chrono::Duration::hours(1));
        let mut said: Vec<Value> = serde_json::from_str(OPENCODE).unwrap();
        said[0]["error"]["type"] = json!("provider.quota");
        said[0]["error"]["retryAfterMs"] = json!(0);
        let ending = opencode(&said).unwrap();
        assert_eq!((ending.why, ending.until), (Why::Limit, None));
        line.as_object_mut().unwrap().remove("quotaLimits");
        assert_eq!(claude(&line).unwrap().why, Why::Limit);
        // Too many calls in a minute with a key of one's own.
        line["message"]["content"][0]["text"] = json!("API Error: 429 Too many requests");
        assert_eq!(claude(&line).unwrap().why, Why::Service);
        line["error"] = json!("billing_error");
        assert_eq!(claude(&line).unwrap().why, Why::Refused);
    }
}
