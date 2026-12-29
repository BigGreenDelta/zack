//! What Claude Code asks in its own window, as a card for its person. The answer goes back into the
//! same window, and whoever answers first, there or in Zack, decides.
//!
//! Claude Code runs `zack hook` with the documented event `PermissionRequest`, while its own dialog is
//! open. On anything unexpected this says nothing, and then only the dialog counts. A question and a
//! plan always come. Whether a command may run is decided here only for as long as a person allowed
//! that on this computer with `zack answers all`, and only if the card shows every letter of it.
//!
//! The way of the hook, how a call is written down and how to see that somebody answered in the window
//! are from Hall Monitor (MIT, see THIRD-PARTY-NOTICES.md).
use crate::{
    asks::{self, Asks, Receipt, Role, What},
    client::Client,
    door::own,
    error::{Context, Error, Result},
    os,
    profile::Store,
    seat::{self, Seat},
    wake,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{
    collections::HashSet,
    fs::File,
    io::{BufRead, BufReader, IsTerminal, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use zack_proto::{
    ErrorCode::{Expired, InvalidTransition, NotFound, StaleRevision},
    Id, Time, card,
};

/// Seconds that Claude Code lets the hook wait. The card ends with it.
pub const PATIENCE: u32 = 12 * 3600;
const LOOK: Duration = Duration::from_millis(400);
/// How often the server is asked when no listener runs that would say it.
const ASK: Duration = Duration::from_secs(10);
/// A longer text is not shown in full on every card, so it is decided in the window.
const ROOM: usize = 16_000;

const RUN: &str = "Allow once";
const REFUSE: &str = "Deny";
const LEAVE: &str = "Ask in the window from now on";
const GO: &str = "Go ahead";
const PLAN: &str = "Keep planning";

// ---- What may be answered from Zack ----

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum Which {
    /// Nothing. Every question waits in its own window.
    Off,
    /// Questions and plans.
    #[default]
    Questions,
    /// Also whether a command may run, until the time is over.
    All,
}
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
struct Consent {
    which: Which,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    until: Option<Time>,
}
const CONSENT: &str = "answers.json";
impl Consent {
    fn of(store: &Store, profile: &str) -> Self {
        let dir = store.profile_dir(profile);
        let read = |bytes: &[u8]| serde_json::from_slice(bytes).ok();
        match dir.and_then(|dir| dir.read_private(CONSENT)) {
            // What nobody can read allows nothing.
            Ok(bytes) => read(&bytes).unwrap_or(Self {
                which: Which::Off,
                until: None,
            }),
            Err(e) if e.is_not_found() => Self::default(),
            Err(_) => Self {
                which: Which::Off,
                until: None,
            },
        }
    }
    fn save(self, store: &Store, profile: &str) -> Result<()> {
        let bytes = serde_json::to_vec(&self).unwrap_or_default();
        own::write(&store.profile_dir(profile)?, CONSENT, &bytes)
    }
    fn questions(self) -> bool {
        self.which != Which::Off
    }
    fn commands(self) -> bool {
        self.which == Which::All && self.until.is_some_and(|until| until > crate::now())
    }
}
/// `zack answers`: what the person may answer from Zack on this computer. Says how it is now.
pub fn answers(store: &Store, profile: &str, which: Option<Which>, hours: u32) -> Result<String> {
    if let Some(which) = which {
        let hours = hours.clamp(1, 24);
        if which == Which::All {
            agreed(hours)?;
        }
        let until = crate::now() + chrono::Duration::hours(hours.into());
        let until = (which == Which::All).then_some(until);
        Consent { which, until }.save(store, profile)?;
    }
    let consent = Consent::of(store, profile);
    let until = consent.until.map(|t| t.with_timezone(&chrono::Local));
    Ok(match until {
        Some(until) if consent.commands() => format!(
            "You can answer questions, plans and permissions of Claude Code from Zack until {}. Only you. Stop it with: zack answers questions",
            until.format("%a %H:%M")
        ),
        _ if consent.questions() => "You can answer questions and plans of Claude Code from Zack. Whether a command may run is decided in its window. To decide that from Zack too, for 12 hours: zack answers all".into(),
        _ => "Claude Code asks only in its own window. Turn it on with: zack answers questions".into(),
    })
}

/// Only a person at a terminal opens this, never a program that runs `zack` for itself, as the shell
/// of an agent does.
fn agreed(hours: u32) -> Result<()> {
    let (input, mut out) = (std::io::stdin(), std::io::stderr());
    if !input.is_terminal() || !out.is_terminal() {
        return Err(Error::invalid(
            "Only you can turn this on. Run it yourself in a terminal: zack answers all",
        ));
    }
    write!(
        out,
        "For {hours} hours you decide in Zack whether a command of Claude Code may run on this computer. Every device where you are signed in to Zack can then allow one. Type yes: "
    )
    .and_then(|()| out.flush())
    .at("stderr")?;
    let mut line = String::new();
    input.read_line(&mut line).at("stdin")?;
    match line.trim().eq_ignore_ascii_case("yes") {
        true => Ok(()),
        false => Err(Error::invalid("Nothing changed.")),
    }
}

// ---- What Claude Code asks ----

#[derive(Deserialize)]
struct Hook {
    hook_event_name: String,
    session_id: String,
    #[serde(default)]
    transcript_path: PathBuf,
    cwd: PathBuf,
    tool_name: String,
    #[serde(default)]
    tool_input: Value,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Questions,
    Plan,
    Command,
}
#[derive(Debug, PartialEq)]
struct Card {
    question: String,
    detail: String,
    options: Vec<String>,
    several: bool,
}
impl Card {
    /// Whether every card can show all of it, letter by letter.
    fn whole(&self) -> bool {
        let texts = [&self.question, &self.detail];
        let mut texts = texts.into_iter().chain(&self.options);
        let unique: HashSet<&String> = self.options.iter().collect();
        self.question.chars().count() <= 4000
            && !self.question.trim().is_empty()
            && self.detail.chars().count() <= ROOM
            && self.options.iter().all(|o| !o.trim().is_empty())
            && unique.len() == self.options.len()
            && !texts.any(|text| card::deceiving(text))
    }
}
/// The cards for one call. `None` if it can only be decided in the window.
fn cards(tool: &str, input: &Value) -> Option<(Kind, Vec<Card>)> {
    let text = |v: &Value| v.as_str().unwrap_or_default().trim().to_owned();
    let (kind, cards) = match tool {
        "AskUserQuestion" => {
            let asked = input["questions"].as_array()?.iter();
            let one = |q: &Value| {
                let options = q["options"].as_array()?.iter();
                let (mut labels, mut about) = (vec![], vec![]);
                for option in options {
                    // The label goes back as it is, so it is not trimmed.
                    let label = option["label"].as_str()?.to_owned();
                    let what = text(&option["description"]);
                    if !what.is_empty() {
                        about.push(format!("{label}: {what}"));
                    }
                    labels.push(label);
                }
                Some(Card {
                    question: q["question"].as_str()?.to_owned(),
                    detail: about.join("\n"),
                    several: q["multiSelect"] == true && labels.len() > 1,
                    options: labels,
                })
            };
            (Kind::Questions, asked.map(one).collect::<Option<Vec<_>>>()?)
        }
        "ExitPlanMode" => {
            let plan = text(&input["plan"]);
            let card = Card {
                question: "Is this plan good?".into(),
                detail: plan,
                options: [GO, PLAN].map(String::from).into(),
                several: false,
            };
            (Kind::Plan, (!card.detail.is_empty()).then_some(vec![card])?)
        }
        _ => {
            let (what, detail) = call(tool, input.as_object()?);
            let card = Card {
                question: format!("May it {what}?"),
                detail,
                options: [RUN, REFUSE, LEAVE].map(String::from).into(),
                several: false,
            };
            (Kind::Command, vec![card])
        }
    };
    let fits = (1..=4).contains(&cards.len()) && cards.iter().all(Card::whole);
    fits.then_some((kind, cards))
}
/// What a tool is about to do in words, and everything that it was given: a command as it is, and
/// then each value on a line with its name.
fn call(tool: &str, input: &Map<String, Value>) -> (String, String) {
    let mut left = input.clone();
    let mut lines = vec![];
    let what = match tool {
        "Bash" | "PowerShell" => "run this command".to_owned(),
        "Edit" | "MultiEdit" | "NotebookEdit" => "change this file".into(),
        "Write" => "write this file".into(),
        "WebFetch" => "open this address".into(),
        _ => match tool.strip_prefix("mcp__").and_then(|t| t.split_once("__")) {
            Some((server, name)) => format!("use “{name}” of {server}"),
            None => format!("use {tool}"),
        },
    };
    if let Some(Value::String(command)) = left.get("command").filter(|_| tool != "Write") {
        lines.push(command.clone());
        left.remove("command");
    }
    for (name, value) in &left {
        let value = match value {
            Value::String(s) if !s.contains('\n') => s.clone(),
            Value::String(s) => format!("\n{s}"),
            // How long it may run, as a person says it.
            Value::Number(ms) if name == "timeout" => match ms.as_u64() {
                Some(ms) if ms >= 60_000 && ms % 60_000 == 0 => format!("{} min", ms / 60_000),
                Some(ms) if ms >= 1000 && ms % 1000 == 0 => format!("{} s", ms / 1000),
                _ => ms.to_string(),
            },
            other => other.to_string(),
        };
        lines.push(format!("{name}: {value}"));
    }
    (what, lines.join("\n"))
}
/// An answer, and the files that came with it.
#[derive(Clone, Debug)]
struct Said {
    text: String,
    files: Vec<(Id, String)>,
}
impl Said {
    /// Only what the person put there is a part of the answer.
    fn of(request: &Value, owner: Id) -> Option<Self> {
        let file = |f: &Value| {
            if f["by"].as_str()?.parse() != Ok(owner) {
                return None;
            }
            let id = f["id"].as_str()?.parse().ok()?;
            Some((id, f["name"].as_str()?.to_owned()))
        };
        let files = request["files"].as_array().into_iter().flatten();
        Some(Self {
            text: request["outcome"]["text"].as_str()?.to_owned(),
            files: files.filter_map(file).collect(),
        })
    }
    /// The words for the session. A file is fetched by its ID, under a name of the session's choice:
    /// its own name is somebody's text and belongs in no command.
    fn words(&self) -> String {
        let mut text = self.text.clone();
        for (id, name) in &self.files {
            text += &format!("\nWith the file “{name}”. Save it with: zack file {id} --to <path>");
        }
        text
    }
}
/// What Claude Code gets for the answers, or nothing if the window decides after all.
fn output(kind: Kind, input: &Value, cards: &[Card], said: &[Said]) -> Option<Value> {
    let words = said.first()?.words();
    let first = said.first()?.text.as_str();
    let decision = match kind {
        Kind::Questions => {
            let answers = cards.iter().zip(said);
            let answers = answers.map(|(card, said)| (card.question.clone(), said.words().into()));
            let mut input = input.clone();
            input["answers"] = Value::Object(answers.collect());
            json!({"behavior":"allow","updatedInput":input})
        }
        Kind::Plan if first == GO => json!({"behavior":"allow","updatedInput":input}),
        Kind::Plan if first == PLAN => {
            json!({"behavior":"deny","message":"Not yet. Keep planning."})
        }
        Kind::Command if first == RUN => json!({"behavior":"allow"}),
        Kind::Command if first == REFUSE => json!({"behavior":"deny","message":"No."}),
        Kind::Command if first == LEAVE => return None,
        // Own words are never a yes.
        Kind::Plan | Kind::Command => json!({"behavior":"deny","message":words}),
    };
    Some(json!({"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":decision}}))
}

// ---- Whether somebody answered in the window ----

/// Reads what is new in the session's own record. The call that asks is in it already, and as soon as
/// it has a result, or the person wrote something else, nobody waits for a card any more.
struct Watch {
    path: PathBuf,
    from: u64,
    tool: String,
    input: Value,
    call: Option<String>,
    open: HashSet<String>,
}
impl Watch {
    fn new(path: &Path, tool: &str, input: &Value) -> Self {
        const BACK: u64 = 1024 * 1024;
        let length = std::fs::metadata(path).map_or(0, |meta| meta.len());
        let mut watch = Self {
            path: path.into(),
            from: length.saturating_sub(BACK),
            tool: tool.into(),
            input: input.clone(),
            call: None,
            open: HashSet::new(),
        };
        // The first line can be half of one. It is not read as JSON then.
        watch.over();
        // The same call from before says nothing about this one.
        watch.call = watch.call.filter(|call| watch.open.contains(call));
        watch
    }
    fn over(&mut self) -> bool {
        let Ok(mut file) = File::open(&self.path) else {
            return false;
        };
        if file.seek(SeekFrom::Start(self.from)).is_err() {
            return false;
        }
        let mut file = BufReader::new(file);
        let (mut line, mut over) = (vec![], false);
        while file.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) && line.ends_with(b"\n") {
            self.from += line.len() as u64;
            over |= self.sees(&serde_json::from_slice(&line).unwrap_or_default());
            line.clear();
        }
        over
    }
    /// Whether nobody waits any more after this line.
    fn sees(&mut self, line: &Value) -> bool {
        // The words that led to the call can get here after the hook has started.
        let asked = self.call.is_some() || !self.open.is_empty();
        let person = asked && line["type"] == "user" && line["isMeta"] != true;
        let content = &line["message"]["content"];
        if content.is_string() {
            return person;
        }
        let mut over = false;
        for block in content.as_array().into_iter().flatten() {
            let id = |name: &str| block[name].as_str().unwrap_or_default().to_owned();
            match block["type"].as_str() {
                Some("tool_use") if block["name"] == self.tool.as_str() => {
                    self.open.insert(id("id"));
                    if block["input"] == self.input {
                        self.call = Some(id("id"));
                    }
                }
                Some("tool_result") => {
                    let id = id("tool_use_id");
                    // Claude Code may have changed the input. Then it is the only one that is open.
                    let only = self.call.is_none() && self.open.len() == 1;
                    let known = self.open.remove(&id);
                    over |= self.call.as_ref() == Some(&id) || only && known;
                }
                Some("text") => over |= person,
                _ => {}
            }
        }
        over
    }
}

// ---- The hook ----

/// `zack hook`. Whatever goes wrong here, Claude Code goes on as if there were no hook.
pub async fn hook(store: Store, profile: &str) {
    let mut text = String::new();
    // It ends with the end of the line of Claude Code. More than this is no question.
    let read = std::io::stdin().take(4 << 20).read_to_string(&mut text);
    let Some(hook) = read.ok().and_then(|_| serde_json::from_str(&text).ok()) else {
        return;
    };
    if let Err(e) = ask(store, profile, &hook).await {
        eprintln!("Zack: this waits in the window only. {e}");
    }
}
async fn ask(store: Store, profile: &str, hook: &Hook) -> Result<()> {
    let consent = Consent::of(&store, profile);
    let Some((kind, cards)) = cards(&hook.tool_name, &hook.tool_input) else {
        return Ok(());
    };
    let allowed = match kind {
        Kind::Command => consent.commands(),
        Kind::Questions | Kind::Plan => consent.questions(),
    };
    if hook.hook_event_name != "PermissionRequest" || !allowed {
        return Ok(());
    }
    let mut stops = os::Stops::new(true)?;
    let mut watch = Watch::new(&hook.transcript_path, &hook.tool_name, &hook.tool_input);
    let config = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from);
    let path = std::env::var("PATH").ok();
    let seat = Seat::claude(hook.session_id.clone(), hook.cwd.clone(), config, path);
    let client = Client::open(store.clone(), profile)?;
    let asks = Asks::open(&store, profile)?;
    let above = seat::born(os::parent_id());
    let work = async {
        let (owner, ids) = send(&client, &asks, &seat, kind, &cards).await?;
        wait(&client, &asks, owner, &ids, &mut watch, above.as_deref()).await
    };
    let said = tokio::select! {
        said = work => said,
        _ = stops.next() => Ok(None),
    };
    // The notes on the disk say what is open, also if this was stopped in the middle.
    let sent = mine(&asks)?;
    let Some(said) = said.as_ref().ok().cloned().flatten() else {
        let mut end = said.map(drop);
        for id in sent {
            // One that stays is no reason to leave the others there.
            end = end.and(withdraw(&client, &asks, id).await);
        }
        return end;
    };
    if kind == Kind::Command && said.first().is_some_and(|s| s.text == LEAVE) {
        let which = Which::Questions;
        Consent { which, until: None }.save(&store, profile)?;
    }
    let reply = output(kind, &hook.tool_input, &cards, &said);
    if let Some(reply) = &reply {
        let mut out = std::io::stdout().lock();
        writeln!(out, "{reply}")
            .and_then(|()| out.flush())
            .at("stdout")?;
    }
    for id in &sent {
        asks.done(*id);
    }
    if reply.is_some() {
        let receipt = |id: &Id| Receipt::new(*id, What::Working, &seat);
        let mut receipts: Vec<Receipt> = sent.iter().map(receipt).collect();
        let told = asks::report(
            &client,
            seat.id(),
            asks.on(seat.id()),
            "working",
            true,
            &mut receipts,
        );
        let _ = tokio::time::timeout(Duration::from_secs(2), told).await;
    }
    Ok(())
}
/// The cards of this process.
fn mine(asks: &Asks) -> Result<Vec<Id>> {
    let me = seat::born(std::process::id());
    let all = asks.list()?.into_iter();
    let own = all.filter(|a| a.hook.is_some() && a.hook == me);
    Ok(own.map(|a| a.request).collect())
}
/// Whom it asked, and the cards in the order of the questions.
async fn send(
    client: &Client,
    asks: &Asks,
    seat: &Seat,
    kind: Kind,
    cards: &[Card],
) -> Result<(Id, Vec<Id>)> {
    let owner = wake::owner(client).await?;
    let mut ids = vec![];
    let deadline = crate::now() + chrono::Duration::seconds(PATIENCE.into());
    for card in cards {
        let id = Id::new_v4();
        let detail = Some(&card.detail).filter(|text| !text.is_empty());
        let mut input = json!({"id":id,"to":owner,"question":card.question,"deadline":deadline});
        if let Some(detail) = detail {
            input["detail"] = json!(detail);
        }
        if !card.options.is_empty() {
            input["options"] = json!(card.options);
        }
        if card.several {
            input["several"] = json!(true);
        }
        if kind == Kind::Command {
            // Enter takes the first one. Nobody runs a command by pressing it once too often.
            input["recommended"] = json!(REFUSE);
        }
        asks.begin(id, Role::Window, true, seat.clone())?;
        asks.change(id, |ask| ask.hook = seat::born(std::process::id()))?;
        match client.call_op("request.ask", &input, None).await {
            Ok(_) => asks.change(id, |ask| ask.known = true)?,
            Err(e) => {
                if e.api_code().is_some() {
                    asks.forget(id);
                }
                return Err(e);
            }
        }
        ids.push(id);
    }
    Ok((owner, ids))
}
/// The answers in the order of the cards, or nothing once the window has decided.
async fn wait(
    client: &Client,
    asks: &Asks,
    owner: Id,
    ids: &[Id],
    watch: &mut Watch,
    above: Option<&str>,
) -> Result<Option<Vec<Said>>> {
    let mut said: Vec<Option<Said>> = vec![None; ids.len()];
    let mut asked = Instant::now();
    loop {
        // After a look at the window, so that an answer there always wins.
        if watch.over() || above.is_some_and(|above| !seat::runs(above)) {
            return Ok(None);
        }
        let late = asked.elapsed() >= ASK;
        for (id, said) in ids.iter().zip(&mut said).filter(|(_, said)| said.is_none()) {
            // The listener notes it at once. Without one the server is asked now and then.
            let noted = asks.get(*id)?.is_none_or(|ask| ask.answered.is_some());
            if !noted && !late {
                continue;
            }
            let reply = client
                .call_op("request.list", &json!({"id":id}), None)
                .await;
            let Ok(reply) = reply else { continue };
            let found = &reply.data()["items"][0];
            match found["state"].as_str() {
                Some("answered") => *said = Said::of(found, owner),
                Some("pending") => {}
                // Withdrawn, or nobody decided.
                _ => return Ok(None),
            }
        }
        if late {
            asked = Instant::now();
        }
        if let Some(all) = said.iter().cloned().collect::<Option<Vec<_>>>() {
            return Ok((!watch.over()).then_some(all));
        }
        tokio::time::sleep(LOOK).await;
    }
}
/// The card goes, because it is decided elsewhere.
pub async fn withdraw(client: &Client, asks: &Asks, id: Id) -> Result<()> {
    let input = json!({"id":id});
    let reply = client.call_op("request.list", &input, None).await?;
    let found = &reply.data()["items"][0];
    if found["state"] == "pending" {
        let input = json!({"id":id,"expected":found["rev"],"reason":"Answered in the window."});
        match client.call_op("request.stop", &input, None).await {
            Ok(_) => {}
            // Decided in the same moment.
            Err(e)
                if matches!(
                    e.api_code(),
                    Some(StaleRevision | InvalidTransition | NotFound | Expired)
                ) => {}
            Err(e) => return Err(e),
        }
    }
    asks.done(id);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn questions() -> Value {
        json!({"questions":[
            {"question":"Which framework?","header":"Framework","multiSelect":false,
             "options":[{"label":"React","description":"Component library"},{"label":"Vue"}]},
            {"question":"Which regions?","header":"Regions","multiSelect":true,
             "options":[{"label":"EU","description":"Frankfurt"},{"label":"US","description":""}]}]})
    }
    #[test]
    fn every_question_is_a_card_and_the_answers_go_back_by_their_question() {
        let input = questions();
        let (kind, cards) = cards("AskUserQuestion", &input).unwrap();
        assert_eq!(kind, Kind::Questions);
        assert_eq!(cards[0].detail, "React: Component library");
        assert_eq!(
            cards.iter().map(|c| c.several).collect::<Vec<_>>(),
            [false, true]
        );
        let said = [only("Vue"), only("EU, US")];
        let out = output(kind, &input, &cards, &said).unwrap();
        let decision = &out["hookSpecificOutput"]["decision"];
        assert_eq!(decision["behavior"], "allow");
        assert_eq!(decision["updatedInput"]["questions"], input["questions"]);
        let answers = json!({"Which framework?":"Vue","Which regions?":"EU, US"});
        assert_eq!(decision["updatedInput"]["answers"], answers);
    }
    fn only(text: &str) -> Said {
        Said {
            text: text.into(),
            files: vec![],
        }
    }
    #[test]
    fn a_file_of_the_person_comes_along_with_the_answer() {
        let (id, person, agent) = (Id::new_v4(), Id::new_v4(), Id::new_v4());
        let said = Said::of(
            &json!({"outcome":{"text":"Like this"},"files":[
                {"id":id,"name":"wanted.png","by":person},
                {"id":Id::new_v4(),"name":"mine.png","by":agent}]}),
            person,
        );
        let words = said.unwrap().words();
        assert!(!words.contains("mine.png"));
        assert!(words.starts_with("Like this\nWith the file “wanted.png”"));
        assert!(words.contains(&format!("zack file {id} --to")));
    }
    #[test]
    fn a_command_is_shown_whole_or_not_at_all() {
        let input = json!({"command":"rm -rf build","description":"Clean","timeout":5});
        let (kind, all) = cards("Bash", &input).unwrap();
        assert_eq!(
            all[0].detail,
            "rm -rf build\ndescription: Clean\ntimeout: 5"
        );
        let says = |said: &str| output(kind, &input, &all, &[only(said)]);
        let decision = |said: &str| says(said).unwrap()["hookSpecificOutput"]["decision"].clone();
        assert_eq!(decision(RUN), json!({"behavior":"allow"}));
        assert_eq!(decision(REFUSE)["behavior"], "deny");
        // Own words are never a yes, whatever they say.
        for words in ["allow once", "yes", "Use make clean"] {
            assert_eq!(decision(words), json!({"behavior":"deny","message":words}));
        }
        assert_eq!(says(LEAVE), None);
        for hidden in ["echo a\u{202e}b", &"x".repeat(ROOM + 1)] {
            assert!(cards("Bash", &json!({"command":hidden})).is_none());
        }
        assert!(cards("Bash", &json!("text")).is_none());
        let (_, tool) = cards("mcp__github__create_issue", &json!({"title":"A"})).unwrap();
        assert_eq!(tool[0].question, "May it use “create_issue” of github?");
    }
    #[test]
    fn a_plan_goes_on_only_with_the_button() {
        let input = json!({"plan":"# Plan\n1. Do it","planFilePath":"/p.md"});
        let (kind, all) = cards("ExitPlanMode", &input).unwrap();
        let says = |said: &str| output(kind, &input, &all, &[only(said)]).unwrap();
        let of = |said: &str| says(said)["hookSpecificOutput"]["decision"].clone();
        assert_eq!(of(GO), json!({"behavior":"allow","updatedInput":input}));
        assert_eq!(of("Add tests")["message"], "Add tests");
        assert!(cards("ExitPlanMode", &json!({})).is_none());
    }
    #[test]
    fn an_answer_in_the_window_is_seen_in_the_record() {
        let path = std::env::temp_dir().join(format!("zack-window-{}", Id::new_v4()));
        let line = |value: Value| format!("{value}\n");
        let input = json!({"command":"ls"});
        let used = |id: &str, input: &Value| {
            line(json!({"type":"assistant","message":{"content":[
                {"type":"tool_use","id":id,"name":"Bash","input":input}]}}))
        };
        let result = |id: &str| {
            line(json!({"type":"user","message":{"content":[
                {"type":"tool_result","tool_use_id":id,"content":"x"}]}}))
        };
        let add = |text: String| {
            let file = std::fs::OpenOptions::new()
                .append(true)
                .create(true)
                .open(&path);
            file.unwrap().write_all(text.as_bytes()).unwrap();
        };
        add(used("before", &input));
        add(result("before"));
        // A quick model: the hook runs before the words of the person are in the record.
        let mut watch = Watch::new(&path, "Bash", &input);
        add(line(json!({"type":"user","message":{"content":"Go"}})));
        assert!(!watch.over());
        add(used("other", &json!({"command":"pwd"})));
        add(used("mine", &input));
        assert!(!watch.over());
        add(result("other"));
        assert!(!watch.over());
        add(result("mine"));
        assert!(watch.over());
        // Or the person writes something else instead.
        add(used("next", &input));
        let mut watch = Watch::new(&path, "Bash", &input);
        add(line(
            json!({"type":"user","isMeta":true,"message":{"content":"Caveat"}}),
        ));
        assert!(!watch.over());
        add(line(
            json!({"type":"user","message":{"content":[{"type":"text","text":"Stop"}]}}),
        ));
        assert!(watch.over());
        std::fs::remove_file(path).unwrap();
    }
}
