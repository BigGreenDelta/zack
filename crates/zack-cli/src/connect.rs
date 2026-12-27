//! One command from nothing to a signed-in profile with every local agent client set up.
use crate::{
    adapters::{self, Homes, Launch, Report},
    client::{
        CLIENT_ID, Client, Posted, TokenReply, backoff, http_client, normalize_origin, post_oauth,
    },
    commands, daemon,
    error::{Context, Error, Result},
    profile::{Profile, Store, new_profile_id},
    proof::{ProofKey, pkce},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{path::PathBuf, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    time::Instant,
};
use zack_proto::{ErrorCode, Id, Seq};

pub struct Options {
    pub url: String,
    pub code: bool,
    pub daemon: bool,
    pub label: Option<String>,
    pub exe: PathBuf,
    pub homes: Homes,
    /// Length of one protocol second. Tests shorten it.
    pub second: Duration,
}
#[derive(Deserialize)]
struct Device {
    device_code: String,
    user_code: String,
    verification_uri_complete: String,
    #[serde(default = "default_interval")]
    interval: u32,
    expires_in: u32,
}
const fn default_interval() -> u32 {
    5
}

pub async fn run(store: &Store, options: Options) -> Result<()> {
    let origin = normalize_origin(&options.url)?;
    let id = match reusable(store, &origin).await? {
        Some(id) => id,
        None => sign_in(store, &origin, &options).await?,
    };
    store.set_default(&id)?;
    let client = Client::open(store.clone(), &id)?;
    let profile = client.profile();
    println!(
        "Connected to {origin} as {} ({id})",
        actor_name(&client).await
    );
    println!(
        "Workspace {}  Connection {}",
        profile.workspace_id, profile.connection_id
    );

    let launch = Launch::new(&options.exe, &id, options.code)?;
    let mut reports: Vec<Report>;
    {
        let _lock = store.lock_clients().await?;
        reports = adapters::install_clients(&options.homes, store, &launch);
        reports.extend(adapters::install_skills(&options.homes, store));
    }
    for report in &reports {
        println!("{report}");
    }
    if reports.is_empty() {
        println!("No supported agent client found. Install one and run this command again.");
    }
    match verify(&launch, store, options.code).await {
        Ok(()) => println!("MCP server answers"),
        Err(e) => println!("MCP server check failed. {e}"),
    }
    if options.daemon {
        println!(
            "{}",
            daemon::ensure_running(store, &id, &options.exe, &options.homes).await
        );
    } else {
        println!("Listener not started. New outcomes arrive with the next session.");
    }
    commands::prime(&client, commands::Since::Last, None).await
}

/// A profile that still authenticates. Only a definitive sign-out leads to a new sign-in.
async fn reusable(store: &Store, origin: &str) -> Result<Option<String>> {
    for id in store.list()? {
        let profile = store.load(&id)?;
        if profile.origin != origin || !profile.signed_in() {
            continue;
        }
        let client = Client::open(store.clone(), &id)?;
        match client.call_op("prime", &json!({}), None).await {
            Ok(_) => return Ok(Some(id)),
            Err(Error::Reconnect(_)) => {}
            Err(e) if e.api_code() == Some(ErrorCode::Unauthenticated) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(None)
}
async fn actor_name(client: &Client) -> String {
    let actor = client.profile().actor_id;
    let reply = client
        .call_op("directory", &json!({"actor":actor}), None)
        .await;
    reply
        .ok()
        .and_then(|r| Some(r.data()["items"].get(0)?["name"].as_str()?.to_owned()))
        .unwrap_or_else(|| actor.to_string())
}
fn device_label() -> String {
    let name = std::fs::read_to_string("/proc/sys/kernel/hostname")
        .ok()
        .or_else(|| {
            let output = std::process::Command::new("uname")
                .arg("-n")
                .output()
                .ok()?;
            String::from_utf8(output.stdout).ok()
        })
        .unwrap_or_default();
    match name.trim() {
        "" => "zack".into(),
        name => name.chars().take(80).collect(),
    }
}

/// The link, if it is `/connect/<code>` on the pinned origin and nothing more. Parsing also
/// escapes control characters that could repaint the terminal.
fn sign_in_link(text: &str, origin: &str) -> Option<reqwest::Url> {
    let url = reqwest::Url::parse(text).ok()?;
    let mut path = url.path_segments()?;
    let route = path.next() == Some("connect")
        && path.next().is_some_and(|code| !code.is_empty())
        && path.next().is_none();
    let plain = url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none();
    (route && plain && url.origin().ascii_serialization() == origin).then_some(url)
}
async fn sign_in(store: &Store, origin: &str, options: &Options) -> Result<String> {
    let label = options.label.clone().unwrap_or_else(device_label);
    let http = http_client(origin)?;
    let key = ProofKey::generate();
    let public = key.public_b64();
    let (verifier, challenge) = pkce();
    let reconnect = |why: &str| Error::invalid(format!("{why} Run:\nzack connect --url {origin}"));
    let pairs = [
        ("client_id", CLIENT_ID),
        ("label", &label),
        ("proof_public_key", &public),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
    ];
    let device: Device =
        match post_oauth(&http, origin, "/oauth/device/code", &pairs, &key, "").await? {
            Posted::Ok(device) => device,
            Posted::Refused(e) => {
                return Err(reconnect(&format!("Sign-in was refused: {}.", e.reason())));
            }
        };
    let link = sign_in_link(&device.verification_uri_complete, origin)
        .ok_or_else(|| reconnect("The server sent a sign-in link that is not its own."))?;
    let code: String = device
        .user_code
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    println!("Open {link}\nCode {code}\nWaiting for approval. This continues on its own.");

    let deadline = Instant::now() + options.second * device.expires_in;
    let mut interval = options.second * device.interval.max(1);
    let mut wait = interval;
    let mut failures = 0;
    let pairs = [
        ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ("client_id", CLIENT_ID),
        ("device_code", &device.device_code),
        ("code_verifier", &verifier),
    ];
    let mut token: TokenReply = loop {
        if Instant::now() + wait >= deadline {
            return Err(reconnect("The code expired."));
        }
        tokio::time::sleep(wait).await;
        match post_oauth(&http, origin, "/oauth/token", &pairs, &key, "").await {
            Ok(Posted::Ok(token)) => break token,
            Ok(Posted::Refused(e)) => {
                failures = 0;
                match &*e.code {
                    "authorization_pending" => {}
                    "slow_down" | "rate_limited" => interval += options.second * 5,
                    "access_denied" => return Err(reconnect("Sign-in was declined.")),
                    "expired_token" | "expired" => return Err(reconnect("The code expired.")),
                    _ => return Err(reconnect(&format!("Sign-in failed: {}.", e.reason()))),
                }
                wait = interval.max(e.retry_after.unwrap_or_default());
            }
            Err(Error::Network(_)) => {
                failures += 1;
                wait = interval + backoff(failures);
            }
            Err(e) => return Err(e),
        }
    };
    let (Some(workspace_id), Some(actor_id), Some(connection_id)) =
        (token.workspace_id, token.actor_id, token.connection_id)
    else {
        return Err(reconnect(
            "The server did not name the signed-in connection.",
        ));
    };
    let known = previous(store, origin, workspace_id, actor_id)?;
    let id = known
        .as_ref()
        .map_or_else(|| new_profile_id(origin), |p| p.profile_id.clone());
    let lock = store.lock(&id).await?;
    // Read again under the lock, because a running listener may just have moved a cursor.
    let known = known.and_then(|_| lock.load().ok());
    let same = known
        .as_ref()
        .is_some_and(|p| p.connection_id == connection_id);
    if !same {
        // Results fetched through the previous connection end with it.
        crate::mcp_stdio::purge_offloads(lock.dir(), Duration::ZERO);
    }
    lock.save(&Profile {
        profile_id: id.clone(),
        origin: origin.into(),
        label,
        workspace_id,
        actor_id,
        connection_id,
        access_token: std::mem::take(&mut token.access_token),
        refresh_token: std::mem::take(&mut token.refresh_token),
        token_expires_at: crate::now() + chrono::Duration::seconds(token.expires_in),
        proof_private_key_b64: key.private_b64(),
        proof_public_key_b64: public,
        replica_seq: known.as_ref().map_or(Seq::ZERO, |p| p.replica_seq),
        briefing_seq: known.as_ref().map_or(Seq::ZERO, |p| p.briefing_seq),
        // Signals are acknowledged per connection, so a new one starts from the beginning.
        signal_seq: known
            .as_ref()
            .filter(|_| same)
            .map_or(Seq::ZERO, |p| p.signal_seq),
        refresh_unknown_since: None,
    })?;
    Ok(id)
}
/// Signing in again keeps the profile id, so client entries and the briefing cursor stay valid.
fn previous(store: &Store, origin: &str, workspace: Id, actor: Id) -> Result<Option<Profile>> {
    for id in store.list()? {
        let p = store.load(&id)?;
        if p.origin == origin && p.workspace_id == workspace && p.actor_id == actor {
            return Ok(Some(p));
        }
    }
    Ok(None)
}

/// Starts the installed command the way a client does and checks both handshake replies.
async fn verify(launch: &Launch, store: &Store, code: bool) -> Result<()> {
    let expected = if code {
        zack_proto::MCP_CODE_TOOLS_LIST_JSON
    } else {
        zack_proto::MCP_GROUPED_TOOLS_LIST_JSON
    };
    let mut child = tokio::process::Command::new(&launch.command)
        .args(&launch.args)
        .env("ZACK_HOME", store.root())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .at(&launch.command)?;
    let failed = || Error::invalid(format!("Unexpected reply from {}.", launch.command));
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(failed());
    };
    let exchange = async {
        let init = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
            "protocolVersion":crate::mcp_stdio::VERSIONS[0],"capabilities":{},
            "clientInfo":{"name":"zack-connect","version":env!("CARGO_PKG_VERSION")}}});
        let ready = json!({"jsonrpc":"2.0","method":"notifications/initialized"});
        let list = json!({"jsonrpc":"2.0","id":2,"method":"tools/list"});
        stdin
            .write_all(format!("{init}\n{ready}\n{list}\n").as_bytes())
            .await
            .at("stdin")?;
        let mut lines = BufReader::new(stdout).lines();
        let first = lines.next_line().await.at("stdout")?.unwrap_or_default();
        let hello: Value = serde_json::from_str(&first).unwrap_or_default();
        let second = lines.next_line().await.at("stdout")?.unwrap_or_default();
        let named = hello["result"]["serverInfo"]["name"] == "zack";
        if named && second.contains(expected) {
            Ok(())
        } else {
            Err(failed())
        }
    };
    tokio::time::timeout(Duration::from_secs(10), exchange)
        .await
        .map_err(|_| failed())?
}
