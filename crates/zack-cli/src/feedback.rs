//! `zack feedback send`: a report about Zack to whoever looks after the server.
use crate::{
    client::{Client, Reply},
    commands,
    error::{Context, Error, Result},
};
use serde_json::{Value, json};
use std::io::{IsTerminal, Write};
use zack_proto::{
    ErrorCode, FeedbackAbout, FeedbackInfo, Surface, feedback, operation, read_reply,
};

const OP: &str = "feedback.send";
pub const HELP: &str = "zack feedback send --kind bug|idea|other --text <what happened> [--agreed]
                    Tell whoever looks after your Zack server about a problem or an idea

  --agreed    Your person has read exactly this text and wants it sent. In a terminal Zack shows
              it and asks instead
  --json <object>|-         The whole input as JSON, or - to read it from stdin
  --idempotency-key <key>   16 to 128 characters. A retry needs the same key and input, --id included

The report stays on your own server. The versions, the system and the last five operations by name
go along, and nothing that was in them. Mail addresses, links, paths and keys are taken out of the
text. The answer comes to your Inbox, and to your agent in zack prime.

Exact schema: zack ops --name feedback.send";

/// What this program says about itself.
pub fn about(surface: Surface, client: Option<&str>) -> FeedbackAbout {
    let commit = option_env!("ZACK_COMMIT").or(option_env!("GITHUB_SHA"));
    feedback::clean(FeedbackAbout {
        surface,
        version: Some(env!("CARGO_PKG_VERSION").into()),
        commit: commit.map(Into::into),
        os: Some(std::env::consts::OS.into()),
        arch: Some(std::env::consts::ARCH.into()),
        client: client.map(Into::into),
        recent: None,
    })
}
async fn info(client: &Client) -> Result<FeedbackInfo> {
    let bytes = match client.get(feedback::PATH).await {
        Err(e) if e.api_code() == Some(ErrorCode::NotFound) => return Err(older()),
        bytes => bytes?,
    };
    let said: Value = serde_json::from_slice(&bytes).unwrap_or_default();
    read_reply(&said).map_err(|_| Error::Network("The server sent an unreadable reply.".into()))
}
fn older() -> Error {
    Error::invalid(
        "This server is older than zack and takes no feedback yet. Whoever looks after it has to update it first. zack report shows what a report needs, and sends nothing.",
    )
}

pub async fn run(client: impl AsyncFnOnce() -> Result<Client>, args: &[String]) -> Result<()> {
    if args.iter().any(|arg| commands::asks_help(arg)) {
        return commands::print_line(HELP);
    }
    let op = operation(OP).expect("an operation of this version");
    let (mut input, key) = commands::input_of(op, args)?;
    let text = input["text"].as_str().map(feedback::scrub);
    let Some(text) = text.filter(|t| !t.is_empty() && input["kind"].is_string()) else {
        return Err(Error::invalid(format!(
            "zack feedback send needs --kind and --text.\n\n{HELP}"
        )));
    };
    let client = client().await?;
    let info = info(&client).await?;
    // The text goes out as it is shown.
    input["text"] = text.as_str().into();
    let mut about = about(Surface::Cli, None);
    about.recent = Some(feedback::steps(info.recent.clone()));
    // The same call with the same key is the same report, whatever was done since.
    if key.is_some() {
        about.recent = None;
    }
    let details = feedback::details(Some(&about), &info.server, info.recent.clone());
    if input["agreed"] != true {
        if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
            return Err(Error::invalid(format!(
                "Nothing was sent. Show your person this text and what goes along, and add --agreed once they say yes.\n\n{text}\n\n{details}"
            )));
        }
        let to = match info.you {
            true => "you, because you look after this server".into(),
            false => info.to.clone(),
        };
        eprintln!("To: {to}\n\n{text}\n\n{details}\n");
        if !agreed()? {
            return commands::print_line("Nothing was sent.");
        }
        input["agreed"] = true.into();
    }
    if input["about"].is_null() {
        input["about"] = json!(about);
    }
    let reply: Reply = client.call_op(OP, &input, key.as_deref()).await?;
    commands::print_reply(&reply)
}
/// Only a person at the keyboard can say yes.
fn agreed() -> Result<bool> {
    eprint!("Send this? [y/N] ");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).at("your answer")?;
    let line = line.trim().to_lowercase();
    Ok(["y", "yes", "j", "ja"].contains(&&*line))
}
