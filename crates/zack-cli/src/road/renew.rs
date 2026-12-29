//! A new version for a computer that nobody sits at. Whoever starts this came over the very connection
//! that ends with the old listener, so it goes on by itself, and a new one that finds no way back to
//! the server makes room for the old one again.
use super::log;
use crate::{
    adapters::{Homes, Outcome},
    commands::print_line,
    daemon,
    error::{Error, Result},
    os::{self, service},
    profile::Store,
    receipt::{Receipt, What},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// How long a new listener has to get to the server.
pub const PATIENCE: u64 = 60;

/// A pipe would only say how `sh` ended, and an empty script ends well.
const INSTALL: &str =
    "script=$(curl -fsSL \"$1\") && [ -n \"$script\" ] && printf '%s\\n' \"$script\" | sh";

fn alone(exe: &Path) -> Result<()> {
    if cfg!(windows)
        || fs::canonicalize(exe)
            .is_ok_and(|real| real != std::path::absolute(exe).unwrap_or_default())
    {
        return Err(Error::invalid(
            "Zack came to this computer with the app. Open the app there, it updates both.",
        ));
    }
    Ok(())
}
/// Starts `run` in a session of its own.
pub fn begin(id: &str, exe: &Path) -> Result<()> {
    alone(exe)?;
    let mut command = Command::new(exe);
    command.args(["--profile", id, "road", "renew"]);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let started = os::own_session(&mut command).spawn();
    started.map_err(|e| Error::invalid(format!("The update does not start: {e}")))?;
    print_line(
        "The update goes on by itself, also when this connection ends. If the new version does not get back to the server within a minute, the old one returns. zack computer log says how it went.",
    )
}
pub async fn run(store: &Store, id: &str, exe: &Path, homes: &Homes, seconds: u64) -> Result<()> {
    alone(exe)?;
    let dir = store.profile_dir(id)?;
    let origin = store.load(id)?.origin.clone();
    let old = fs::read(exe).map_err(|e| Error::invalid(format!("{}: {e}", exe.display())))?;
    let bin = exe.parent().unwrap_or(Path::new("/"));
    let mut install = Command::new("sh");
    install
        .args(["-c", INSTALL, "sh"])
        .arg(format!("{origin}/install.sh"))
        .env("ZACK_BIN_DIR", bin)
        // The listener is started below, by one that can take it back.
        .env("ZACK_NO_CONNECT", "1")
        .stdin(Stdio::null());
    let done = install.output().is_ok_and(|out| out.status.success());
    let now = fs::read(exe).unwrap_or_default();
    if now == old {
        log::note(&dir, "Zack", if done { "newest" } else { "not updated" });
        return Ok(());
    }
    if done && start(store, id, exe, homes, seconds).await {
        log::note(&dir, "Zack", "updated");
        return Ok(());
    }
    {
        let _lock = store.lock_clients().await?;
        let placed = Receipt::of(store)?.place(What::Command, exe, &old, 0o755)?;
        if matches!(placed, Outcome::Collision(_)) {
            log::note(&dir, "Zack", "broken");
            return Err(Error::invalid("Somebody else changed the zack command."));
        }
    }
    let back = start(store, id, exe, homes, seconds).await;
    log::note(&dir, "Zack", if back { "went back" } else { "broken" });
    Ok(())
}
/// Starts the listener again with the program that is there now. Whether it got to the server.
async fn start(store: &Store, id: &str, exe: &Path, homes: &Homes, seconds: u64) -> bool {
    let before = pid(store, id).await;
    let own = homes.isolated || service::start(store, id, homes, true, true).await.is_err();
    if own
        && (daemon::stop(store, id).await.is_err()
            || daemon::start_detached(store, id, exe, None).await.is_err())
    {
        return false;
    }
    let until = Instant::now() + Duration::from_secs(seconds);
    while Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let status = status(store, id).await;
        let is = |field: &str| status[field] == true;
        if status["pid"] != before && is("online") && is("reachable") {
            return true;
        }
    }
    false
}
async fn status(store: &Store, id: &str) -> Value {
    let (socket, what) = (store.socket(id), json!({"type":"status"}));
    daemon::ask(&socket, &what).await.unwrap_or_default()
}
async fn pid(store: &Store, id: &str) -> Value {
    status(store, id).await["pid"].take()
}
