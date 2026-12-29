//! `zack report`: what somebody who repairs Zack has to know about this computer.
//!
//! It only looks and prints. Nothing leaves the computer. The words are made here from a fixed set:
//! no file is copied into it, and no address, name, path or error text of somebody else, because the
//! person puts it where everybody can read it.
use crate::{
    adapters::{self, Homes},
    client::http_client,
    daemon,
    error::Result,
    lestack,
    profile::Store,
    receipt::Receipt,
};
use serde_json::Value;
use std::time::{Duration, Instant};

/// Where a report belongs. The page opens empty, so the person decides what stands there.
pub const ISSUES: &str = "https://github.com/duozokker/zack/issues/new";

fn system() -> String {
    let named = std::fs::read_to_string("/etc/os-release").ok();
    let named = named.and_then(|text| {
        let line = text.lines().find_map(|l| l.strip_prefix("PRETTY_NAME="))?;
        Some(plain(line.trim_matches('"')))
    });
    let asked = |program: &str, args: &[&str]| {
        let said = std::process::Command::new(program)
            .args(args)
            .output()
            .ok()?;
        Some(plain(String::from_utf8_lossy(&said.stdout).trim())).filter(|s| !s.is_empty())
    };
    let name = match std::env::consts::OS {
        "macos" => asked("sw_vers", &["-productVersion"]).map(|v| format!("macOS {v}")),
        "windows" => asked("cmd", &["/d", "/c", "ver"]),
        _ => named,
    };
    let name = name.unwrap_or_else(|| std::env::consts::OS.into());
    format!("{name}, {}", std::env::consts::ARCH)
}
/// One short line without anything that Markdown or a terminal would act on.
fn plain(text: &str) -> String {
    let fine = |c: &char| c.is_ascii_alphanumeric() || " .,-_()+".contains(*c);
    text.chars().filter(fine).take(60).collect()
}

async fn server(origin: &str) -> String {
    let ask = async {
        let http = http_client(origin).ok()?;
        let start = Instant::now();
        let reply = http.get(format!("{origin}/api/health"));
        let reply = reply.timeout(Duration::from_secs(5)).send().await.ok()?;
        let status = reply.status();
        let meta = reply.json::<Value>().await.unwrap_or_default();
        let known = |key: &str| plain(meta["meta"][key].as_str().unwrap_or("unknown"));
        let commit: String = known("commit").chars().take(9).collect();
        let took = start.elapsed().as_millis();
        let ready = if status.is_success() {
            "ready"
        } else {
            "not ready"
        };
        Some(format!(
            "{} ({commit}), {ready}, {took} ms",
            known("version")
        ))
    };
    ask.await.unwrap_or_else(|| "does not answer".into())
}

pub async fn text(store: &Store, homes: &Homes, profile: Option<&str>) -> Result<String> {
    let mut lines = vec![
        format!("Zack       {}", env!("CARGO_PKG_VERSION")),
        format!("System     {}", system()),
    ];
    let mut say = |name: &str, text: String| lines.push(format!("{name:<10} {text}"));
    match store.select(profile).and_then(|id| store.load(&id)) {
        Err(_) => say("Server", "this computer is not signed in".into()),
        Ok(known) => {
            say("Server", server(&known.origin).await);
            let id = &known.profile_id;
            let listener = daemon::runs(store, id).await;
            say(
                "Listener",
                if listener { "runs" } else { "does not run" }.into(),
            );
        }
    }
    let _lock = store.lock_clients().await?;
    // A list that cannot be read is something to report, not a reason to stop.
    match Receipt::of(store) {
        Err(_) => say(
            "Agents",
            "the list of what Zack installed cannot be read".into(),
        ),
        Ok(receipt) => {
            let agents = adapters::connected(homes, &receipt);
            let agents = agents.iter().map(|(name, yes)| match yes {
                true => format!("{name} connected"),
                false => format!("{name} not connected"),
            });
            let agents: Vec<_> = agents.collect();
            say(
                "Agents",
                match agents.is_empty() {
                    true => "none found".into(),
                    false => agents.join(", "),
                },
            );
            let on = lestack::is_on(&receipt);
            say("LeStack", if on { "on" } else { "off" }.into());
            receipt.close()?;
        }
    }
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_foreign_word_cannot_become_markup() {
        assert_eq!(plain("1.0 <img src=x>\n`rm`"), "1.0 img srcxrm");
        assert!(system().len() < 90);
    }
}
