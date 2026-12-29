//! git without anything that the repository could run by itself. What the person's own settings say
//! about their remote stays valid: whoever can write those is that person already.
use crate::{
    error::{Context, Error, Result},
    terms,
};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::io::AsyncWriteExt;

const LIMIT: Duration = Duration::from_secs(120);

/// What it says, without the end of the line.
pub(crate) async fn git(dir: &Path, args: &[&str]) -> Result<String> {
    git_with(dir, &[], args).await
}
pub(crate) async fn git_with(dir: &Path, env: &[(&str, &str)], args: &[&str]) -> Result<String> {
    let said = raw(dir, env, args, b"").await?;
    Ok(String::from_utf8_lossy(&said).trim().to_owned())
}
/// Names of files, each ended by a zero byte.
pub(crate) async fn names(dir: &Path, env: &[(&str, &str)], args: &[&str]) -> Result<Vec<String>> {
    let said = raw(dir, env, args, b"").await?;
    said.split(|b| *b == 0)
        .filter(|name| !name.is_empty())
        .map(|name| String::from_utf8(name.to_vec()))
        .collect::<Result<_, _>>()
        .map_err(|_| Error::invalid("a file has a name that is not text"))
}
/// Files keep their bytes, whatever this computer does with the ends of their lines. Only the rules of
/// the repository count.
const BYTES: [&str; 4] = [
    "core.autocrlf=false",
    "core.eol=lf",
    "core.safecrlf=false",
    "core.attributesFile=",
];
/// Every byte it says.
pub(crate) async fn raw(
    dir: &Path,
    env: &[(&str, &str)],
    args: &[&str],
    input: &[u8],
) -> Result<Vec<u8>> {
    let mut command = std::process::Command::new("git");
    terms::clean(&mut command)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .envs(env.iter().copied());
    for set in [
        "core.hooksPath=/dev/null",
        "core.fsmonitor=false",
        "submodule.recurse=false",
    ] {
        command.args(["-c", set]);
    }
    // Who asks for the rules wants to know those of this computer too: one of them can name a program.
    if args.first() != Some(&"check-attr") {
        command.env("GIT_ATTR_NOSYSTEM", "1");
        command.args(BYTES.iter().flat_map(|set| ["-c", set]));
    }
    command
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut command = tokio::process::Command::from(command);
    let mut child = command.kill_on_drop(true).spawn().at(dir.display())?;
    let into = child.stdin.take();
    let says = async {
        if let Some(mut into) = into {
            // Whoever does not read it has said why.
            let _ = into.write_all(input).await;
        }
    };
    let both = async { tokio::join!(says, child.wait_with_output()).1 };
    let output = tokio::time::timeout(LIMIT, both)
        .await
        .map_err(|_| Error::invalid(format!("git {} took too long", args[0])))?
        .at(dir.display())?;
    match output.status.success() {
        true => Ok(output.stdout),
        false => {
            let why = String::from_utf8_lossy(&output.stderr);
            // The address of a remote can have a password in it.
            Err(Error::invalid(
                zack_proto::secrets::censor(why.trim(), "***").0,
            ))
        }
    }
}
