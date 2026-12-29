//! Who has the screen of this computer. The listener of the computer itself holds the switch, the question, the yes and
//! the clock, and nobody else does: the server and the other computers only ask, or take away.
//!
//! One agent at a time. Its right lives as long as its line, in memory: after a restart of the listener, a lost line or
//! a stop there is none, and the program that sees the screen has ended with it.
use super::{
    driver::{self, Driver},
    escape::{self, Presses},
    fence,
    session::{self, Session},
};
use crate::{
    dir::Dir,
    door::own,
    error::{Error, Result},
    profile::{Lock, Store},
    road::log,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    sync::{mpsc, watch},
};
use zack_hands::Clock;
use zack_proto::{
    Id, Time,
    screen::{ASK_MINUTES, Ended, LONGEST_HOURS, Past, Screen, ScreenTool, Turn, TurnState, plain},
};

/// How long a call waits for a yes before it says that it waits. Agents give up on longer calls.
const PATIENT: Duration = Duration::from_secs(40);
/// How long an act waits until the server knows about it.
const HEARD: Duration = Duration::from_secs(10);
/// After a no or a stop nobody is asked again for so long.
const PEACE: Duration = Duration::from_secs(if cfg!(debug_assertions) { 3 } else { 60 });
/// A line of the agent. What it types is the longest part.
const LINE: u64 = 1024 * 1024;
const FILE: &str = "screen.json";
/// What a person hears who opens something at a computer on which an agent acts.
pub const NOT_HERE: &str = "An agent uses this computer now, so no yes counts from here. Say it on another computer, or stop the agent first.";

const BUSY: &str = "Another agent uses that computer now. Try again later.";

/// The first line of whoever comes to the screen of a computer.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum Word {
    /// An agent wants to do a job. Its calls follow on this line.
    Use { agent: String, job: String },
    /// What a person says to a question.
    Answer { id: Id, yes: Option<Yes> },
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Yes {
    /// Look and act. Otherwise only look.
    pub act: bool,
    pub hours: u8,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Call {
    id: u64,
    tool: ScreenTool,
    args: Map<String, Value>,
}
/// Who is at the other end of a line.
pub struct From {
    pub name: String,
    /// This very computer, or a person at one that may work here. Only they can say yes.
    pub decides: bool,
    /// An agent, let in as one.
    pub asks: bool,
}

/// Why nobody has the screen any more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    No,
    Escape,
    /// The button, here or in a browser.
    Stop,
    Off,
    Time,
    /// Nobody answered.
    Silence,
    /// The agent says it is done, or its line is gone.
    Left,
    Unheard,
}
impl Why {
    fn text(self) -> &'static str {
        match self {
            Self::No => "Your person said no. Do not ask again for this. Tell them what you need.",
            Self::Escape => {
                "The person at that computer pressed Escape twice. Stop here and ask them how to go on."
            }
            Self::Stop => "Your person stopped this. Do not go on. Ask them how to go on.",
            Self::Off => "Your person turned the screen of that computer off for agents.",
            Self::Time => "The time is over. A new call asks your person again.",
            Self::Silence => "Nobody answered the question on that computer. Tell your person.",
            Self::Left => "Done. That computer is free again.",
            Self::Unheard => {
                "The Zack server did not answer that computer, so nobody may act there now. Try again later."
            }
        }
    }
    /// The same for the person's history.
    fn told(self) -> Ended {
        match self {
            Self::No => Ended::Refused,
            Self::Escape => Ended::Escape,
            Self::Stop => Ended::Stopped,
            Self::Off => Ended::Off,
            Self::Time => Ended::Time,
            Self::Silence => Ended::Unanswered,
            Self::Left => Ended::Left,
            Self::Unheard => Ended::Unheard,
        }
    }
    /// A person did it, so there is peace for a while.
    fn is_said(self) -> bool {
        matches!(self, Self::No | Self::Escape | Self::Stop)
    }
}

struct Held {
    turn: Turn,
    since: Clock,
    time: Duration,
    /// The yes counts from here on.
    open: bool,
    presses: Presses,
    /// Somebody reads the key already. Two would count every press twice.
    listens: bool,
    over: watch::Sender<Option<Why>>,
}
#[derive(Default)]
struct Now {
    on: bool,
    held: Option<Held>,
    /// How the turn before ended.
    last: Option<Past>,
    peace: Option<(Instant, Why)>,
    /// What the server knows about this computer.
    heard: Option<Screen>,
}
pub struct Desk {
    store: Store,
    dir: Dir,
    now: Mutex<Now>,
    changed: watch::Sender<u64>,
}
/// What came of a call.
enum Came {
    Done(Value),
    Waits,
}

impl Desk {
    pub fn new(store: Store, dir: Dir) -> Arc<Self> {
        let saved = dir.read_private(FILE).ok();
        let saved: Option<Value> = saved.and_then(|bytes| serde_json::from_slice(&bytes).ok());
        let now = Now {
            on: saved.is_some_and(|saved| saved["on"] == true),
            ..Now::default()
        };
        Arc::new(Self {
            store,
            dir,
            now: Mutex::new(now),
            changed: watch::channel(0).0,
        })
    }
    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }
    fn tell(&self) {
        self.changed.send_modify(|n| *n += 1);
    }
    /// Bumped with every change.
    pub fn changes(&self) -> watch::Receiver<u64> {
        self.changed.subscribe()
    }
    /// What is true here, for the server and for the person.
    pub fn screen(&self) -> Screen {
        let now = self.now();
        Screen {
            on: now.on,
            turn: now.held.as_ref().map(|held| held.turn.clone()),
            last: now.last.clone(),
        }
    }
    /// The server said what it knows. It is right, or it gets what `screen` says next.
    pub fn heard(&self, screen: &Screen) {
        let mut now = self.now();
        if now.heard.as_ref() != Some(screen) {
            now.heard = Some(screen.clone());
            drop(now);
            self.tell();
        }
    }
    /// An agent acts here now, so nobody can tell whose hand says yes.
    pub fn is_driven(&self) -> bool {
        let now = self.now();
        let held = now.held.as_ref();
        held.is_some_and(|held| held.turn.state == TurnState::Acts)
    }

    // ---- What a person does here ----

    pub fn switch(&self, on: bool) -> Result<()> {
        if on {
            driver::installed(&self.store)?;
        }
        own::write(&self.dir, FILE, json!({"on":on}).to_string().as_bytes())?;
        {
            let mut now = self.now();
            now.on = on;
            if !on {
                self.end_in(&mut now, None, Why::Off);
            }
        }
        self.tell();
        Ok(())
    }
    /// Ends the turn with this id, and no other one that came after it. Everybody may. `false`: it was over.
    pub fn stop(&self, id: Id) -> bool {
        let mut now = self.now();
        if now.held.as_ref().is_none_or(|held| held.turn.id != id) {
            return false;
        }
        let asks = |held: &Held| held.turn.state == TurnState::Asks;
        let why = match now.held.as_ref().is_some_and(asks) {
            true => Why::No,
            false => Why::Stop,
        };
        self.end_in(&mut now, Some(id), why);
        true
    }
    /// The turn with this id if its time is not over. The clock is read here, because after a sleep whoever asks can be
    /// faster than `watch`.
    fn current<'a>(&self, now: &'a mut Now, id: Id) -> Option<&'a mut Held> {
        self.on_time(now);
        now.held.as_mut().filter(|held| held.turn.id == id)
    }
    /// Ends what is over by the clock.
    fn on_time(&self, now: &mut Now) {
        let over = |held: &&Held| held.since.elapsed() >= held.time;
        let Some(held) = now.held.as_ref().filter(over) else {
            return;
        };
        let why = match held.turn.state {
            TurnState::Asks => Why::Silence,
            _ => Why::Time,
        };
        self.end_in(now, None, why);
    }
    /// The server is gone for too long, or this computer is none of its person's any more. Nobody far away could stop an
    /// agent here now.
    pub fn lost(&self) {
        self.end_in(&mut self.now(), None, Why::Unheard);
    }
    fn end(&self, id: Id, why: Why) {
        self.end_in(&mut self.now(), Some(id), why);
    }
    fn end_in(&self, now: &mut Now, id: Option<Id>, why: Why) {
        if now
            .held
            .as_ref()
            .is_none_or(|held| id.is_some_and(|id| id != held.turn.id))
        {
            return;
        }
        let Some(held) = now.held.take() else { return };
        if why.is_said() {
            now.peace = Some((Instant::now(), why));
        }
        held.over.send_replace(Some(why));
        let what = match (held.turn.state, why) {
            (_, Why::No) => "screen refused",
            (TurnState::Asks, _) => "screen unanswered",
            (_, Why::Escape | Why::Stop | Why::Off) => "screen stopped",
            _ => "screen left",
        };
        now.last = Some(Past {
            id: held.turn.id,
            from: held.turn.from.clone(),
            agent: held.turn.agent.clone(),
            how: why.told(),
        });
        log::agent(&self.dir, &held.turn.from, &held.turn.agent, what);
        self.tell();
    }
    /// `yes`: what a person allows. `None` is a no, which everybody may say.
    async fn answer(&self, from: &From, id: Id, yes: Option<Yes>) -> Result<()> {
        let Some(yes) = yes else {
            self.stop(id);
            return Ok(());
        };
        if !from.decides {
            return Err(Error::invalid(
                "Say yes on that computer itself. This one may not work there.",
            ));
        }
        if !(1..=LONGEST_HOURS).contains(&yes.hours) {
            return Err(Error::invalid("An agent gets 1 to 8 hours."));
        }
        let gone = || Error::invalid("This question is over.");
        let (state, what) = match yes.act {
            true => (TurnState::Acts, "screen acts"),
            false => (TurnState::Looks, "screen looks"),
        };
        let mut over = {
            let mut now = self.now();
            let held = self.current(&mut now, id).ok_or_else(gone)?;
            if held.turn.state != TurnState::Asks {
                return Err(gone());
            }
            held.turn.state = state;
            held.time = Duration::from_secs(u64::from(yes.hours) * 3600);
            held.since = Clock::now();
            held.turn.until = until(held.time);
            log::agent(&self.dir, &held.turn.from, &held.turn.agent, what);
            held.over.subscribe()
        };
        self.tell();
        // The server refuses every yes from this computer while an agent acts here. So it has to know first.
        let known = self.is_known(id);
        let known = tokio::select! {
            known = tokio::time::timeout(HEARD, known) => known.is_ok(),
            _ = over.wait_for(Option::is_some) => return Err(gone()),
        };
        if !known && yes.act {
            self.end(id, Why::Unheard);
            return Err(Error::invalid(Why::Unheard.text()));
        }
        {
            let mut now = self.now();
            self.current(&mut now, id).ok_or_else(gone)?.open = true;
        }
        self.tell();
        Ok(())
    }
    async fn is_known(&self, id: Id) {
        let mut changes = self.changes();
        loop {
            let knows = {
                let now = self.now();
                let heard = now.heard.as_ref().and_then(|heard| heard.turn.as_ref());
                heard.is_some_and(|turn| turn.id == id && turn.state != TurnState::Asks)
            };
            if knows || changes.changed().await.is_err() {
                return;
            }
        }
    }
    /// Ends what is over by the clock, also after this computer slept.
    pub async fn watch(self: Arc<Self>) {
        loop {
            tokio::time::sleep(Duration::from_millis(200)).await;
            self.on_time(&mut self.now());
        }
    }

    // ---- What an agent does here ----

    /// Serves one line until it or `ended` ends. `false`: `ended` came.
    pub async fn serve(
        self: &Arc<Self>,
        from: From,
        read: impl AsyncRead + Send + Unpin,
        mut write: impl AsyncWrite + Send + Unpin,
        ended: impl Future<Output = ()>,
    ) -> bool {
        let mut read = BufReader::new(read);
        let served = async {
            let Some(first) = line(&mut read).await else {
                return;
            };
            let done = match serde_json::from_slice(&first) {
                Ok(Word::Use { agent, job }) if from.asks => {
                    self.agent(&from, &agent, &job, read, &mut write).await;
                    return;
                }
                Ok(Word::Answer { id, yes }) => self.answer(&from, id, yes).await,
                Ok(Word::Use { .. }) | Err(_) => Err(Error::invalid(
                    "That computer has another version of Zack. Update both.",
                )),
            };
            let said = match done {
                Ok(()) => json!({"done":true}),
                Err(e) => json!({"error":e.to_string()}),
            };
            let _ = say(&mut write, &said).await;
            // It has read the answer when it ends the line.
            let _ = tokio::time::timeout(Duration::from_secs(5), line(&mut read)).await;
        };
        tokio::select! {
            () = served => true,
            () = ended => false,
        }
    }
    async fn agent(
        self: &Arc<Self>,
        from: &From,
        agent: &str,
        job: &str,
        read: impl AsyncRead + Send + Unpin,
        write: &mut (impl AsyncWrite + Send + Unpin),
    ) {
        let (agent, job) = (super::name(agent), plain(job, Turn::LONGEST_JOB));
        if agent.is_empty() || job.is_empty() {
            let why = "Say in job what you want to do there. Your person decides by it.";
            let _ = say(write, &json!({"over":why})).await;
            return;
        }
        // Held until the driver has ended, so that two never move on one desktop.
        let lock = self.store.try_lock_screen();
        let lock = lock.and_then(|lock| lock.ok_or_else(|| Error::invalid(BUSY)));
        let asked = lock.and_then(|lock| Ok((self.ask(from, agent, job)?, lock)));
        let ((id, mut over), lock): (_, Lock) = match asked {
            Ok(asked) => asked,
            Err(e) => {
                let _ = say(write, &json!({"over":e.to_string()})).await;
                return;
            }
        };
        /// Also when the line breaks in the middle of a call.
        struct Leaves<'a>(&'a Desk, Id);
        impl Drop for Leaves<'_> {
            fn drop(&mut self) {
                self.0.end(self.1, Why::Left);
            }
        }
        let _leaves = Leaves(self, id);
        // It ends with the turn, whatever it does at that moment.
        let mut driver = None;
        let calls = self.calls(id, &mut driver, read, write);
        let why = tokio::select! {
            why = over.wait_for(Option::is_some) => why.ok().map(|why| why.unwrap_or(Why::Left)),
            () = calls => None,
        };
        if let Some(driver) = driver {
            driver.end().await;
        }
        drop(lock);
        // Without a line there is nobody to tell.
        let Some(why) = why else { return };
        // It may stand in the middle of a longer answer, which ends here.
        let _ = write.write_all(b"\n").await;
        let last = json!({"over":why.text(),"done":why == Why::Left});
        let _ = say(write, &last).await;
    }
    fn ask(
        self: &Arc<Self>,
        from: &From,
        agent: String,
        job: String,
    ) -> Result<(Id, watch::Receiver<Option<Why>>)> {
        let mut now = self.now();
        if !now.on {
            return Err(Error::invalid(
                "Its person does not let agents use the screen of that computer. They turn it on there, in the app or with zack screen on.",
            ));
        }
        if let Some(held) = &now.held {
            return Err(Error::invalid(match held.turn.state {
                TurnState::Asks => {
                    "Another agent waits for a yes on that computer. Try again later."
                }
                _ => BUSY,
            }));
        }
        if let Some((_, why)) = now.peace.filter(|(at, _)| at.elapsed() < PEACE) {
            return Err(Error::invalid(why.text()));
        }
        let id = Id::new_v4();
        let time = Duration::from_secs(ASK_MINUTES as u64 * 60);
        let (over, end) = watch::channel(None);
        now.held = Some(Held {
            turn: Turn {
                id,
                from: from.name.clone(),
                agent,
                job,
                state: TurnState::Asks,
                until: until(time),
                stopping: false,
                since: None,
                stop_at: None,
            },
            since: Clock::now(),
            time,
            open: false,
            presses: Presses::default(),
            listens: false,
            over,
        });
        if let Some(held) = &now.held {
            log::agent(&self.dir, &from.name, &held.turn.agent, "screen asked");
        }
        drop(now);
        self.tell();
        super::show();
        Ok((id, end))
    }
    async fn calls(
        self: &Arc<Self>,
        id: Id,
        driver: &mut Option<Driver>,
        read: impl AsyncRead + Send + Unpin,
        write: &mut (impl AsyncWrite + Send + Unpin),
    ) {
        // One line after the other, but the end of the line counts at once. An agent sends one and waits, so whoever
        // sends more than fits is none.
        let (to, mut lines) = mpsc::channel(8);
        let reads = async move {
            let mut read = BufReader::new(read);
            while let Some(line) = line(&mut read).await {
                if to.try_send(line).is_err() {
                    return;
                }
            }
        };
        let works = async {
            while let Some(line) = lines.recv().await {
                let Ok(call) = serde_json::from_slice::<Call>(&line) else {
                    let _ = say(
                        write,
                        &json!({"over":"That call cannot be read. Update Zack on both computers."}),
                    )
                    .await;
                    return;
                };
                let number = call.id;
                let reply = match self.call(id, driver, call).await {
                    Ok(Came::Done(result)) => json!({"id":number,"result":result}),
                    Ok(Came::Waits) => json!({"id":number,"waits":true}),
                    Err(e) => json!({"id":number,"error":e.to_string()}),
                };
                if say(write, &reply).await.is_err() {
                    return;
                }
            }
            std::future::pending().await
        };
        tokio::select! {
            () = reads => {}
            () = works => {}
        }
    }
    async fn call(
        self: &Arc<Self>,
        id: Id,
        driver: &mut Option<Driver>,
        call: Call,
    ) -> Result<Came> {
        if call.args.get("stop") == Some(&Value::Bool(true)) {
            self.end(id, Why::Left);
            return std::future::pending().await;
        }
        let Ok(act) = tokio::time::timeout(PATIENT, self.is_open(id)).await else {
            return Ok(Came::Waits);
        };
        fence::check(call.tool, &call.args, act).map_err(Error::invalid)?;
        if driver.is_none() {
            let session = session::find().await.map_err(Error::invalid)?;
            let new = Driver::start(&self.store, &session, act).await?;
            self.listen_for_escape(id, &session);
            *driver = Some(new);
        }
        let Some(running) = driver else {
            return Ok(Came::Waits);
        };
        if self.current(&mut self.now(), id).is_none() {
            // It ended while the driver started. `agent` says why.
            return std::future::pending().await;
        }
        let done = running.call(call.tool, &call.args).await;
        if done.is_err() {
            // The next answer could belong to this call.
            *driver = None;
        }
        done.map(Came::Done)
    }
    /// Waits for the yes. Whether it is one for acting.
    async fn is_open(&self, id: Id) -> bool {
        let mut changes = self.changes();
        loop {
            {
                let mut now = self.now();
                let held = self.current(&mut now, id);
                if let Some(held) = held.filter(|held| held.open) {
                    return held.turn.state == TurnState::Acts;
                }
            }
            if changes.changed().await.is_err() {
                std::future::pending::<()>().await;
            }
        }
    }
    fn presses<T>(&self, id: Id, with: impl FnOnce(&mut Presses) -> T) -> Option<T> {
        let mut now = self.now();
        let held = now.held.as_mut().filter(|held| held.turn.id == id);
        held.map(|held| with(&mut held.presses))
    }
    fn listen_for_escape(self: &Arc<Self>, id: Id, session: &Session) {
        {
            let mut now = self.now();
            let held = now.held.as_mut().filter(|held| held.turn.id == id);
            if held.is_none_or(|held| std::mem::replace(&mut held.listens, true)) {
                return;
            }
        }
        let desk = Arc::downgrade(self);
        let on = move |pressed: bool| {
            let Some(desk) = desk.upgrade() else {
                return false;
            };
            let twice = desk.presses(id, |keys| pressed && keys.press(Instant::now()));
            if twice == Some(true) {
                desk.end(id, Why::Escape);
            }
            twice == Some(false)
        };
        if !escape::watch(session, on) {
            eprintln!("Screen: nobody can read Escape here. Only Stop ends it.");
        }
    }
}
fn until(time: Duration) -> Time {
    let end = crate::now() + chrono::Duration::from_std(time).unwrap_or_default();
    Time::from_timestamp(end.timestamp(), 0).unwrap_or(end)
}
async fn line(read: &mut (impl AsyncBufReadExt + Unpin)) -> Option<Vec<u8>> {
    let mut line = vec![];
    let read = read.take(LINE).read_until(b'\n', &mut line).await;
    (read.is_ok() && line.last() == Some(&b'\n')).then_some(line)
}
async fn say(write: &mut (impl AsyncWrite + Unpin), what: &Value) -> std::io::Result<()> {
    write.write_all(format!("{what}\n").as_bytes()).await?;
    write.flush().await
}

#[cfg(test)]
impl Desk {
    /// An agent has the screen, as after a yes.
    pub(crate) fn acts(self: &Arc<Self>) {
        self.now().on = true;
        if self.now().held.is_none() {
            let from = From {
                name: "here".into(),
                decides: true,
                asks: true,
            };
            self.ask(&from, "Codex".into(), "Mail".into()).unwrap();
        }
        let mut now = self.now();
        let held = now.held.as_mut().unwrap();
        (held.open, held.turn.state) = (true, TurnState::Acts);
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn desk() -> (Arc<Desk>, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!("zack-desk-{}", Id::new_v4()));
        let store = Store::open(&root).unwrap();
        let dir = store.home().private_child("desk").unwrap();
        (Desk::new(store, dir), root)
    }
    fn from(decides: bool) -> From {
        let name = "laptop".into();
        From {
            name,
            decides,
            asks: true,
        }
    }
    fn why<T>(done: Result<T>) -> String {
        done.err().map(|e| e.to_string()).unwrap_or_default()
    }

    #[tokio::test]
    async fn one_agent_asks_at_a_time_and_only_where_it_is_on() {
        let (desk, root) = desk();
        let ask = |job: &str| desk.ask(&from(true), "Codex".into(), job.into());
        assert!(why(ask("Mail")).contains("does not let agents use"));
        desk.now().on = true;
        let (first, over) = ask("Mail").unwrap();
        assert!(why(ask("Bank")).contains("waits for a yes"));
        // A no holds for a while, whatever is asked next.
        desk.answer(&from(false), first, None).await.unwrap();
        assert_eq!(*over.borrow(), Some(Why::No));
        assert!(why(ask("Bank")).contains("said no"));
        desk.now().peace = None;
        let (_, over) = ask("Bank").unwrap();
        desk.switch(false).unwrap();
        assert_eq!(*over.borrow(), Some(Why::Off));
        let _ = std::fs::remove_dir_all(root);
    }
    #[tokio::test]
    async fn a_yes_counts_from_the_right_place_for_this_question_and_a_time() {
        let (desk, root) = desk();
        desk.now().on = true;
        let (id, _over) = desk
            .ask(&from(true), "Codex".into(), "Mail".into())
            .unwrap();
        let yes = |hours| Some(Yes { act: false, hours });
        let elsewhere = desk.answer(&from(false), id, yes(1)).await;
        assert!(why(elsewhere).contains("Say yes on that computer"));
        for hours in [0, 9] {
            assert!(why(desk.answer(&from(true), id, yes(hours)).await).contains("1 to 8"));
        }
        let other = desk.answer(&from(true), Id::new_v4(), yes(1)).await;
        assert!(why(other).contains("is over"));
        assert!(!desk.is_driven());
        // The server knows it already here. Without it nobody may act, which takes ten seconds to tell.
        let heard = desk.clone();
        let hears = async move {
            let mut changes = heard.changes();
            while heard.screen().turn.unwrap().state == TurnState::Asks {
                changes.changed().await.unwrap();
            }
            heard.heard(&heard.screen());
        };
        let here = from(true);
        let act = Some(Yes {
            act: true,
            hours: 8,
        });
        let (done, ()) = tokio::join!(desk.answer(&here, id, act), hears);
        done.unwrap();
        assert!(desk.is_driven());
        let again = desk.answer(&from(true), id, yes(1)).await;
        assert!(why(again).contains("is over"), "one yes for one question");
        assert!(!desk.stop(Id::new_v4()), "a stop for another job");
        assert!(desk.is_driven());
        assert!(desk.stop(id));
        assert!(!desk.is_driven());
        let last = desk.screen().last.unwrap();
        assert_eq!((last.id, last.how), (id, Ended::Stopped));
        let _ = std::fs::remove_dir_all(root);
    }
    #[tokio::test]
    async fn what_is_over_by_the_clock_counts_for_nobody() {
        // Nothing watches the clock here, as in the moment after this computer slept.
        let (desk, root) = desk();
        desk.now().on = true;
        let ask = || {
            desk.ask(&from(true), "Codex".into(), "Mail".into())
                .unwrap()
        };
        let (id, over) = ask();
        desk.now().held.as_mut().unwrap().time = Duration::ZERO;
        let yes = Yes {
            act: false,
            hours: 1,
        };
        let late = desk.answer(&from(true), id, Some(yes)).await;
        assert!(why(late).contains("is over"));
        assert_eq!(*over.borrow(), Some(Why::Silence));
        // One that had its yes sends nothing more.
        let (id, over) = ask();
        {
            let mut now = desk.now();
            let held = now.held.as_mut().unwrap();
            (held.open, held.turn.state) = (true, TurnState::Acts);
        }
        assert!(desk.is_open(id).await);
        desk.now().held.as_mut().unwrap().time = Duration::ZERO;
        let call = Call {
            id: 1,
            tool: ScreenTool::Apps,
            args: Map::new(),
        };
        let mut driver = None;
        let call = desk.call(id, &mut driver, call);
        let sent = tokio::time::timeout(Duration::from_millis(300), call).await;
        assert!(sent.is_err() && driver.is_none(), "nothing starts");
        assert_eq!(*over.borrow(), Some(Why::Time));
        let _ = std::fs::remove_dir_all(root);
    }
    #[tokio::test]
    async fn two_profiles_share_one_desktop() {
        let root = std::env::temp_dir().join(format!("zack-desk-{}", Id::new_v4()));
        let store = Store::open(&root).unwrap();
        let of = |name: &str| {
            let desk = Desk::new(store.clone(), store.home().private_child(name).unwrap());
            desk.now().on = true;
            desk
        };
        let (one, two) = (of("one"), of("two"));
        let comes = |desk: Arc<Desk>| {
            let (here, there) = tokio::io::duplex(4096);
            let task = tokio::spawn(async move {
                let (read, write) = tokio::io::split(there);
                let end = std::future::pending();
                desk.serve(from(true), read, write, end).await;
            });
            (here, task)
        };
        let word = b"{\"do\":\"use\",\"agent\":\"Codex\",\"job\":\"Mail\"}\n";
        let (mut first, served) = comes(one.clone());
        first.write_all(word).await.unwrap();
        while one.screen().turn.is_none() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let (mut second, _) = comes(two.clone());
        second.write_all(word).await.unwrap();
        let said = line(&mut BufReader::new(&mut second)).await.unwrap();
        assert!(String::from_utf8_lossy(&said).contains("uses that computer now"));
        assert!(two.screen().turn.is_none(), "one card and no other");
        drop(first);
        served.await.unwrap();
        let (mut second, _) = comes(two.clone());
        second.write_all(word).await.unwrap();
        while two.screen().turn.is_none() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let _ = std::fs::remove_dir_all(root);
    }
}
