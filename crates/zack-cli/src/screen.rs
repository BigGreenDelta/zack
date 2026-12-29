//! The screens of a person's computers, for their agents. docs/SCREENS.md says who can say yes and what ends it.
pub mod agent;
pub mod desk;
pub mod driver;
pub mod escape;
pub mod fence;
pub mod session;

use crate::{
    commands::print_line,
    daemon,
    error::{Error, Result},
    os,
    profile::Store,
    road::{self, listener, person},
};
use desk::{Word, Yes};
use serde_json::{Value, json};
use std::path::Path;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use zack_proto::{
    Id,
    screen::{LONGEST_HOURS, Turn, TurnState},
};

/// What a person does.
pub enum Do {
    On,
    Off,
    List,
    Allow {
        on: Option<String>,
        hours: u8,
    },
    No(Option<String>),
    Stop(Option<String>),
    /// From the app, as one line of JSON on the input.
    Say,
}

/// Brings the app forward when an agent asks. Without the app nothing happens, and the question is in `zack screen`.
fn show() {
    #[cfg(debug_assertions)]
    if cfg!(test) || std::env::var_os("ZACK_TEST_SCREEN_DRIVER").is_some() {
        return;
    }
    tokio::spawn(async {
        let session = session::find().await.unwrap_or_default();
        let link = "zack://agents";
        let mut open = match std::env::consts::OS {
            "macos" => tokio::process::Command::new("/usr/bin/open"),
            "windows" => tokio::process::Command::new(os::program("explorer.exe")),
            _ => tokio::process::Command::new(os::program("xdg-open")),
        };
        // Its place is behind the program in which somebody types, if the system can do that.
        if cfg!(target_os = "macos") {
            open.arg("-g");
        }
        let null = std::process::Stdio::null;
        open.arg(link).envs(session);
        let _ = open.stdin(null()).stdout(null()).stderr(null()).spawn();
    });
}

/// The name of an agent as a person reads it.
pub fn name(agent: &str) -> String {
    zack_proto::screen::plain(agent, Turn::LONGEST_AGENT)
}

// ---- The line to the listener ----

type Reader = Box<dyn AsyncBufRead + Send + Unpin>;
type Writer = Box<dyn AsyncWrite + Send + Unpin>;
/// A line to the screen of a computer, `None`: of this one.
async fn line(
    store: &Store,
    id: &str,
    exe: &Path,
    to: Option<&str>,
    word: &Word,
) -> Result<(Reader, Writer)> {
    let socket = listener(store, id, exe).await?;
    let gone = |_| Error::invalid("The listener does not answer. Run zack doctor.");
    let line = os::connect(&socket).await.map_err(gone)?;
    if !os::same_user(&line) {
        return Err(Error::invalid("The listener belongs to another account."));
    }
    let (read, mut write) = line.into_split();
    let mut read = BufReader::new(read);
    let request = json!({"type":"screen","to":to,"word":word});
    write
        .write_all(format!("{request}\n").as_bytes())
        .await
        .map_err(gone)?;
    let mut first = String::new();
    read.read_line(&mut first).await.map_err(gone)?;
    let first: Value = serde_json::from_str(&first)
        .map_err(|_| Error::invalid("The listener is from another version. Run zack doctor."))?;
    match first["error"].as_str() {
        Some(why) => Err(Error::invalid(why)),
        None => Ok((Box::new(read), Box::new(write))),
    }
}
async fn say(store: &Store, id: &str, exe: &Path, what: Value) -> Result<Value> {
    let socket = listener(store, id, exe).await?;
    let request = json!({"type":"screens","do":what});
    let reply = daemon::ask_for(&socket, &request, 60).await?;
    match reply["error"].as_str() {
        Some(why) => Err(Error::invalid(why)),
        None => Ok(reply),
    }
}
/// Ends the turn that the person saw. One that came after it stays.
async fn stop(store: &Store, id: &str, exe: &Path, on: Option<&str>, turn: Id) -> Result<()> {
    let what = json!({"stop":{"on":on,"id":turn}});
    say(store, id, exe, what).await.map(drop)
}
async fn answer(
    store: &Store,
    id: &str,
    exe: &Path,
    to: Option<&str>,
    turn: Id,
    yes: Option<Yes>,
) -> Result<()> {
    let word = Word::Answer { id: turn, yes };
    let (mut read, _write) = line(store, id, exe, to, &word).await?;
    let mut said = String::new();
    let _ = read.read_line(&mut said).await;
    let said: Value = serde_json::from_str(&said)
        .map_err(|_| Error::invalid("That computer did not answer. Try again."))?;
    match said["error"].as_str() {
        Some(why) => Err(Error::invalid(why)),
        None => Ok(()),
    }
}

// ---- For a person ----

/// An agent runs commands in the name of its person, too. This tells the two apart where it can.
fn not_an_agent() -> Result<()> {
    match road::in_agent() {
        true => Err(Error::invalid(daemon::ONLY_A_PERSON)),
        false => Ok(()),
    }
}
/// Everything that is needed before an agent can ask for this screen. Tells its person what is missing.
async fn set_up(store: &Store) -> Result<Vec<String>> {
    #[allow(unused_mut)]
    let mut notes = vec![];
    let program = driver::install(store).await?;
    #[cfg(target_os = "macos")]
    {
        let home = store.home().private_child("screen")?;
        let home = home.private_child("state")?;
        let screen = driver::mac::Service::start(&program, home.path(), &vec![]).await?;
        if !screen.allowed().await {
            eprintln!(
                "macOS asks for two switches now, one after the other: Accessibility and Screen Recording. A panel shows both. Turn CuaDriver on in each."
            );
        }
        let until = std::time::Instant::now() + std::time::Duration::from_secs(600);
        while !screen.allowed().await {
            if std::time::Instant::now() > until {
                return Err(Error::invalid(
                    "The two switches are not on yet. Turn CuaDriver on in System Settings, Privacy & Security, under Accessibility and under Screen Recording. Then run this again.",
                ));
            }
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        }
        screen.sees(store).await?;
        screen.end().await;
    }
    #[cfg(target_os = "linux")]
    {
        let found = session::find().await.map_err(Error::invalid)?;
        let has = |name: &str| found.iter().any(|(n, _)| n == name);
        if has("WAYLAND_DISPLAY") {
            notes.push("This desktop runs on Wayland. An agent sees and uses the programs that run through X11 here, and only on GNOME, KDE, Sway and Hyprland some of the others. Escape may not reach Zack, so end it with Stop. For everything, choose the X11 session when you sign in.".into());
        }
        if !has("DBUS_SESSION_BUS_ADDRESS") {
            notes.push(
                "There is no session bus, so an agent sees pictures and no names of buttons."
                    .into(),
            );
        }
    }
    let _ = program;
    Ok(notes)
}
async fn turn_on(store: &Store, id: &str, exe: &Path) -> Result<String> {
    let notes = set_up(store).await?;
    say(store, id, exe, json!({"switch":true})).await?;
    let mut text = "Your agents may ask for the screen of this computer now. Each job needs your yes. Escape twice ends it, or zack screen stop.\nAgents on your other computers also need this, in a terminal here: zack computer agents on".to_owned();
    for note in notes {
        text += &format!("\n\n{note}");
    }
    Ok(text)
}

/// One computer, with what goes on at its screen.
struct Seen {
    name: String,
    here: bool,
    on: bool,
    turn: Option<Turn>,
}
async fn all(store: &Store, id: &str, exe: &Path) -> Result<Vec<Seen>> {
    let all = say(store, id, exe, json!("list")).await?;
    let none = vec![];
    let computers = all["computers"].as_array().unwrap_or(&none);
    let seen = computers.iter().map(|c| Seen {
        name: c["name"].as_str().unwrap_or_default().into(),
        here: c["me"] == true,
        on: c["screen"]["on"] == true,
        turn: serde_json::from_value(c["screen"]["turn"].clone()).unwrap_or_default(),
    });
    Ok(seen.collect())
}
/// The computer with this name, or the only one where the state fits.
fn pick(all: Vec<Seen>, on: Option<&str>, asks: bool) -> Result<(Option<String>, Turn)> {
    let fits = |turn: &Turn| !asks || turn.state == TurnState::Asks;
    let mut found: Vec<(Option<String>, Turn)> = all
        .into_iter()
        .filter(|c| on.is_none_or(|on| on == c.name))
        .filter_map(|c| {
            let turn = c.turn.filter(fits)?;
            Some(((!c.here).then_some(c.name), turn))
        })
        .collect();
    match found.len() {
        1 => Ok(found.remove(0)),
        0 if asks => Err(Error::invalid("No agent asks for a screen now.")),
        0 => Err(Error::invalid("No agent has a screen now.")),
        _ => Err(Error::invalid(
            "There is more than one. Name the computer, see zack screen list.",
        )),
    }
}
fn told(turn: &Turn) -> String {
    let what = match turn.state {
        TurnState::Asks => "asks for it",
        TurnState::Looks => "looks at it",
        TurnState::Acts => "uses it",
    };
    let end = turn.until.with_timezone(&chrono::Local).format("%H:%M");
    let end = match (turn.stopping, turn.state) {
        (true, _) => "stop requested".to_owned(),
        (_, TurnState::Asks) => format!("waits until {end}"),
        _ => format!("until {end}"),
    };
    format!(
        "{} on {} {what}, {end}: {}",
        turn.agent, turn.from, turn.job
    )
}
pub async fn run(store: &Store, id: &str, exe: &Path, what: Do) -> Result<()> {
    match what {
        Do::On => {
            person("turn this on")?;
            not_an_agent()?;
            print_line(&turn_on(store, id, exe).await?)
        }
        Do::Off => {
            say(store, id, exe, json!({"switch":false})).await?;
            print_line("Off. No agent gets to the screen of this computer.")
        }
        Do::List => {
            let all = all(store, id, exe).await?;
            let width = all.iter().map(|c| c.name.len()).max().unwrap_or(0);
            for c in all {
                let state = match (&c.turn, c.on) {
                    (Some(turn), _) => told(turn),
                    (None, true) => "agents may ask for it".into(),
                    (None, false) => "off".into(),
                };
                print_line(&format!("{:width$}  {state}", c.name))?;
            }
            Ok(())
        }
        Do::Allow { on, hours } => {
            person("let an agent use a screen")?;
            not_an_agent()?;
            let (on, turn) = pick(all(store, id, exe).await?, on.as_deref(), true)?;
            let place = on.as_deref().unwrap_or("this computer");
            let typed = road::question(&format!(
                "{} on {} wants to use the screen of {place}:\n\n    {}\n\nIt sees everything that is open there.\n\nEnter: it may look, for {hours} h.\na and Enter: it may look and act, for {hours} h.\nn and Enter: no.",
                turn.agent, turn.from, turn.job
            ))?;
            let said = match typed {
                Some(mut typed) => road::answer(&mut typed, &["", "a", "n"]).await,
                None => None,
            };
            let yes = match said {
                Some("") => Some(Yes { act: false, hours }),
                Some("a") => Some(Yes { act: true, hours }),
                _ => None,
            };
            answer(store, id, exe, on.as_deref(), turn.id, yes).await?;
            print_line(match yes {
                Some(Yes { act: true, .. }) => {
                    "It may act there now. Escape twice at that computer ends it, or zack screen stop."
                }
                Some(_) => {
                    "It may look there now. Escape twice at that computer ends it, or zack screen stop."
                }
                None => "No. Nothing was opened.",
            })
        }
        Do::No(on) => {
            let (on, turn) = pick(all(store, id, exe).await?, on.as_deref(), true)?;
            stop(store, id, exe, on.as_deref(), turn.id).await?;
            print_line("No. Nothing was opened.")
        }
        Do::Stop(on) => {
            let (on, turn) = pick(all(store, id, exe).await?, on.as_deref(), false)?;
            stop(store, id, exe, on.as_deref(), turn.id).await?;
            print_line(match on {
                None => "Stopped.",
                Some(_) => "Stop requested. zack screen list says when it has stopped.",
            })
        }
        Do::Say => {
            not_an_agent()?;
            let mut said = String::new();
            let mut input = BufReader::new(tokio::io::stdin());
            input.read_line(&mut said).await.ok();
            let what: Said = serde_json::from_str(&said)
                .map_err(|_| Error::invalid("The app and zack are from two versions."))?;
            match what {
                Said::List => print_line(&say(store, id, exe, json!("list")).await?.to_string()),
                Said::On => print_line(&turn_on(store, id, exe).await?),
                Said::Off => say(store, id, exe, json!({"switch":false})).await.map(drop),
                Said::Stop { on, id: turn } => stop(store, id, exe, on.as_deref(), turn).await,
                Said::Answer { on, id: turn, yes } => {
                    answer(store, id, exe, on.as_deref(), turn, yes).await
                }
            }
        }
    }
}
/// What the app says. `on`: another computer than this one.
#[derive(serde::Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
enum Said {
    List,
    On,
    Off,
    Stop {
        on: Option<String>,
        id: Id,
    },
    Answer {
        on: Option<String>,
        id: Id,
        yes: Option<Yes>,
    },
}
pub const HOURS: std::ops::RangeInclusive<i64> = 1..=LONGEST_HOURS as i64;
