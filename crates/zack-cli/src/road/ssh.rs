//! What the `ssh` of this computer has to know: that names with `.zack` at the end go through Zack.
use super::is_in;
use crate::{
    adapters::{Homes, Outcome},
    dir::Dir,
    door::{Edit, Form, Rules, Spot, edit_file, is_there, own},
    error::{Error, Result},
    os,
    profile::Store,
    receipt::{Line, Receipt},
    setup::MARK,
};
use std::path::{Path, PathBuf};

pub const FILE: &str = "ssh_config";
/// How our own file begins.
pub const HEAD: &str = "# From Zack, for the names that end with .zack.";

/// The command that carries a connection. `id`: with this sign-in, else with the usual one. `agent`: it carries one,
/// whoever sits in front of it.
pub fn proxy(exe: &Path, id: Option<&str>, agent: bool) -> Result<String> {
    let exe = std::path::absolute(exe).ok();
    let plain = |exe: &&str| !exe.contains(['"', '\n', '\\', '$', '`']) || cfg!(windows);
    let exe = exe.as_deref().and_then(Path::to_str).filter(plain);
    let exe =
        exe.ok_or_else(|| Error::invalid("The folder of the zack command has a special name."))?;
    let id = id.map(|id| format!(" --profile {id}")).unwrap_or_default();
    let agent = if agent { " --agent" } else { "" };
    Ok(format!(
        "\"{}\"{id} road to{agent} %n",
        exe.replace('%', "%%")
    ))
}
fn text(proxy: &str) -> String {
    // The road has proven the computer before `ssh` says a word, so the key of its server says nothing.
    // The road also outlasts a break that `ssh` would give up on.
    format!(
        "{HEAD}\nHost *.zack\n  ProxyCommand {proxy}\n  StrictHostKeyChecking no\n  UserKnownHostsFile /dev/null\n  GlobalKnownHostsFile /dev/null\n  LogLevel ERROR\n  ServerAliveInterval 0\n"
    )
}
/// Writes our own file and says where it is.
pub fn write(store: &Store, exe: &Path) -> Result<PathBuf> {
    let text = text(&proxy(exe, None, false)?);
    let home: &Dir = store.home();
    if home
        .read_private(FILE)
        .ok()
        .is_none_or(|old| *old != text.as_bytes())
    {
        own::write(home, FILE, text.as_bytes())?;
    }
    Ok(store.root().join(FILE))
}
/// Has every `ssh` of this user read that file. It is the first line, because what comes first counts.
pub async fn set_up(store: &Store, homes: &Homes, exe: &Path) -> Result<()> {
    if !store.list()?.iter().any(|id| is_in(store, id)) {
        return Ok(());
    }
    let file = write(store, exe)?;
    let place = file.to_str().filter(|at| !at.contains(['"', '\n']));
    let place = place.ok_or_else(|| Error::invalid("The folder of Zack has a special name."))?;
    let place = if cfg!(windows) {
        place.replace('\\', "/")
    } else {
        place.into()
    };
    let _lock = store.lock_clients().await?;
    let receipt = Receipt::of(store)?;
    let folder = homes.home.join(".ssh");
    if !is_there(&folder) {
        receipt.folder(&folder)?;
        os::only_mine(&folder)?;
    }
    let config = folder.join("config");
    let spot = Spot::of(&config)?;
    let line = format!("Include \"{place}\"");
    let rules = Rules {
        form: Form::Text,
        without: &|_| {},
        ready: &|_| Ok(()),
    };
    let created = !is_there(spot.place());
    let edited = edit_file(&receipt, &spot, &rules, |text, _| {
        if text.lines().any(|l| l.trim() == line) {
            return Ok(Edit::Write(text.into(), Outcome::Unchanged));
        }
        let ours = Line {
            text: format!("{MARK}\n{line}\n\n"),
            created,
        };
        let new = format!("{}{text}", ours.text);
        let noted = receipt.note(|list| list.lines.insert(spot.place().into(), ours));
        noted.map_err(|e| e.to_string())?;
        Ok(Edit::Write(new, Outcome::Updated))
    });
    edited.map(drop).map_err(|e| {
        Error::invalid(format!(
            "{} stays as it is: {e}. Until then use zack on NAME.",
            config.display()
        ))
    })
}
