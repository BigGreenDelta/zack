//! The screens of this person's computers, for their agents. The `zack` command beside this app does all of it: the
//! listener of each computer decides, and this window only shows what is asked and passes on what the person says.
use crate::{app::wake, signin, state::State};
use serde_json::{Value, json};
use std::{io::Write, process::Stdio, sync::mpsc};
use zack_proto::{
    Id,
    road::Computer,
    screen::{Screen, Turn, TurnState},
};

#[derive(Clone, Debug, PartialEq)]
pub enum ScreenAct {
    /// Whether agents may ask for the screen of this computer.
    Switch(bool),
    /// For how long the next yes counts.
    Hours(u8),
    Yes {
        act: bool,
        on: Option<String>,
        id: Id,
    },
    /// A no to a question, or the end of what an agent does.
    Stop { on: Option<String>, id: Id },
}
/// What `zack` on this computer said.
enum Said {
    List(Value),
    Done(Result<String, String>),
}
#[derive(Default)]
pub struct Screens {
    /// The name of this computer, once `zack` has said it.
    pub here: Option<String>,
    /// The computers as the listener here knows them, until the server says it.
    known: Vec<(String, Screen)>,
    /// 1, or 8.
    pub long: bool,
    /// Turning it on takes a while the first time.
    pub turning: bool,
    /// Turns that the person answered a moment ago.
    pub answered: Vec<Id>,
    said: Option<(mpsc::Sender<Said>, mpsc::Receiver<Said>)>,
    asked: bool,
}
/// One agent at one screen.
pub struct Shown<'a> {
    /// `None`: this computer.
    pub on: Option<&'a str>,
    pub turn: &'a Turn,
}

impl State {
    /// Every agent that asks for a screen or has one, those that ask first.
    pub fn turns(&self) -> Vec<Shown<'_>> {
        let here = self.screens.here.as_deref();
        let shown = |(name, screen)| shown(here, name, screen);
        let mut all: Vec<Shown<'_>> = match &self.computers {
            Some(all) => {
                let there = all.iter().filter(|c| !c.removed);
                let there = there.map(|c: &Computer| (&*c.name, &c.screen));
                there.filter_map(shown).collect()
            }
            None => {
                let known = self.screens.known.iter().map(|(name, s)| (&**name, s));
                known.filter_map(shown).collect()
            }
        };
        // Only the question goes at once. What the yes started has the same id, and its Stop has to be there.
        let asks = |s: &Shown<'_>| s.turn.state == TurnState::Asks;
        all.retain(|s| !asks(s) || !self.screens.answered.contains(&s.turn.id));
        all.sort_by_key(|s| s.turn.state as u8);
        all
    }
    /// Whether agents may ask for this one. `None`: nobody knows yet, or this computer has no `zack`.
    pub fn screen_here(&self) -> Option<bool> {
        let here = self.screens.here.as_deref()?;
        let there = self.computers.as_ref().and_then(|all| {
            let mut all = all.iter().filter(|c| !c.removed);
            all.find(|c| c.name == here).map(|c| c.screen.on)
        });
        there.or_else(|| {
            let known = self.screens.known.iter().find(|(name, _)| name == here);
            known.map(|(_, screen)| screen.on)
        })
    }
    pub(crate) fn screen(&mut self, act: ScreenAct) {
        let hours = if self.screens.long { 8 } else { 1 };
        let word = match act {
            ScreenAct::Hours(hours) => {
                self.screens.long = hours > 1;
                return;
            }
            ScreenAct::Switch(on) => {
                self.screens.turning = on;
                json!({"do":if on { "on" } else { "off" }})
            }
            ScreenAct::Yes { act, on, id } => {
                self.screens.answered.push(id);
                json!({"do":"answer","on":on,"id":id,"yes":{"act":act,"hours":hours}})
            }
            ScreenAct::Stop { on, id } => json!({"do":"stop","on":on,"id":id}),
        };
        self.screens.say(word);
    }
}
fn shown<'a>(here: Option<&str>, name: &'a str, screen: &'a Screen) -> Option<Shown<'a>> {
    Some(Shown {
        on: (Some(name) != here).then_some(name),
        turn: screen.turn.as_ref()?,
    })
}
impl Screens {
    fn say(&mut self, word: Value) {
        let (to, _) = self.said.get_or_insert_with(mpsc::channel);
        let to = to.clone();
        std::thread::spawn(move || {
            let lists = word["do"] == "list";
            let said = run(&word);
            let _ = to.send(match (lists, said) {
                (true, Ok(text)) => Said::List(serde_json::from_str(&text).unwrap_or_default()),
                (true, Err(_)) => Said::List(Value::Null),
                (false, said) => Said::Done(said),
            });
            wake();
        });
    }
}
/// Runs `zack screen say`. Its words are for the person.
fn run(word: &Value) -> Result<String, String> {
    let missing = || t!("screens.app_without_zack").to_owned();
    let cli = signin::cli().ok_or_else(missing)?;
    let mut command = signin::behind(cli);
    command
        .args(["screen", "say"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    if let Some(mut input) = child.stdin.take() {
        let _ = input.write_all(format!("{word}\n").as_bytes());
    }
    let done = child.wait_with_output().map_err(|e| e.to_string())?;
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim().to_owned();
    match done.status.success() {
        true => Ok(text(&done.stdout)),
        false => {
            let why = text(&done.stderr);
            let last = why.lines().next_back().unwrap_or_default();
            Err(match last.split_once(": ") {
                Some(("Error", why)) => why.to_owned(),
                _ => last.to_owned(),
            })
        }
    }
}
/// Runs after every poll of the state. Whether anything on screen changed.
pub fn poll(s: &mut State) -> bool {
    if s.live.is_none() || s.locked.is_some() {
        return false;
    }
    if !std::mem::replace(&mut s.screens.asked, true) {
        s.screens.say(json!({"do":"list"}));
    }
    let said: Vec<Said> = s
        .screens
        .said
        .as_ref()
        .map(|(_, said)| said.try_iter().collect())
        .unwrap_or_default();
    let any = !said.is_empty();
    for said in said {
        match said {
            Said::List(list) => heard(s, &list),
            Said::Done(done) => {
                s.screens.turning = false;
                match done {
                    Ok(text) if text.is_empty() => {}
                    Ok(text) => s.say(text, crate::state::ToastAct::None),
                    Err(why) => {
                        // The question is still open.
                        s.screens.answered.clear();
                        s.warn(why, crate::state::ToastAct::None);
                    }
                }
                // The listener knows it at once, the server a moment later.
                s.screens.say(json!({"do":"list"}));
            }
        }
    }
    any
}
pub(crate) fn heard(s: &mut State, list: &Value) {
    let none = vec![];
    let all = list["computers"].as_array().unwrap_or(&none);
    let name = |c: &Value| c["name"].as_str().unwrap_or_default().to_owned();
    s.screens.here = all.iter().find(|c| c["me"] == true).map(name);
    let screen = |c: &Value| serde_json::from_value(c["screen"].clone()).unwrap_or_default();
    s.screens.known = all.iter().map(|c| (name(c), screen(c))).collect();
    // What the listener says about its own computer is newer than what the server heard.
    let (here, known) = (&s.screens.here, &s.screens.known);
    let mine = known.iter().find(|(name, _)| Some(name) == here.as_ref());
    if let (Some((name, screen)), Some(all)) = (mine, &mut s.computers)
        && let Some(me) = all.iter_mut().find(|c| !c.removed && c.name == *name)
    {
        me.screen = screen.clone();
    }
}
