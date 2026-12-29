//! `web.browse`: a browser at the Sonde beside this server, for one person or agent. It is in the
//! memory of this process only. Sonde's own name for it, and with it the way to drive it past
//! Zack, never leaves this file.
use super::{LARGEST_TEXT, Refused, Web, on_the_web, one_line, page};
use crate::{ServerConfig, calls::refuse, lock, oauth};
use base64::{Engine, engine::general_purpose::STANDARD};
use reqwest::{Method, Url};
use serde::{Deserialize, de::IgnoredAny};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fmt::Write,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{sync::watch, time::Instant};
use zack_core::{Core, Principal};
use zack_proto::{ApiError, ErrorCode, Id, UNTRUSTED, WebAct, WebBrowseInput, WebBrowseOutput};

/// Browsers at the same time: of one person or agent, of their workspace, and of everybody.
const MOST: [usize; 3] = [2, 4, 4];
const IDLE: Duration = Duration::from_secs(15 * 60);
const LONGEST: Duration = Duration::from_secs(60 * 60);
/// So long somebody who lost their rights could go on where nothing else ended it.
const CHECK: Duration = Duration::from_secs(15);
/// A page with its picture.
const LARGEST: usize = 16 * 1024 * 1024;
/// A picture that is shown to a person.
const LARGEST_PICTURE: usize = 4 * 1024 * 1024;

pub(crate) struct Browsers {
    running: Mutex<Vec<Arc<Browser>>>,
    idle: Duration,
    longest: Duration,
    check: Duration,
    stopping: Option<watch::Receiver<bool>>,
    /// How many are not closed yet. The process waits for them when it stops.
    left: watch::Sender<usize>,
}
/// Whose browser it is.
#[derive(Clone)]
pub(super) struct Who {
    pub p: Principal,
    /// What this Zack is called at Sonde, so that it finds its own after a crash.
    pub home: Id,
    pub core: Arc<Core>,
}
/// Counts one browser until the last that works on it is done, also with its end at Sonde.
struct Counted(watch::Sender<usize>);
impl Counted {
    fn new(left: &watch::Sender<usize>) -> Self {
        left.send_modify(|n| *n += 1);
        Self(left.clone())
    }
}
impl Drop for Counted {
    fn drop(&mut self) {
        self.0.send_modify(|n| *n -= 1);
    }
}
struct Browser {
    id: Id,
    who: Who,
    /// The key of the call that opened it. The same call again gets this one.
    key: String,
    opened: Instant,
    seen: Mutex<Seen>,
    /// Sonde's name for it. `ended` changes only under this lock, so a browser that opens while it
    /// ends is closed by one of both.
    sonde: Mutex<Option<String>>,
    ended: watch::Sender<bool>,
    _counted: Counted,
    /// One act after the other.
    turn: tokio::sync::Mutex<Turn>,
}
/// What its person sees.
struct Seen {
    used: Instant,
    host: String,
    picture: Option<Arc<[u8]>>,
}
#[derive(Default)]
struct Turn {
    keys: HashSet<String>,
    last: Option<(String, WebBrowseInput, Result<WebBrowseOutput, ApiError>)>,
}
/// One line of the page for a person.
pub(crate) struct Shown {
    pub id: Id,
    pub actor: Id,
    pub host: String,
    pub picture: bool,
}

impl Browsers {
    pub fn new(config: &ServerConfig) -> Self {
        Self {
            running: Mutex::default(),
            idle: IDLE,
            longest: LONGEST,
            check: config.browser_check.unwrap_or(CHECK),
            stopping: config.stopping.clone(),
            left: config.browsers_left.clone(),
        }
    }
    fn find(&self, workspace: Id, actor: Id, id: Id) -> Option<Arc<Browser>> {
        let running = lock(&self.running);
        let mut mine = running
            .iter()
            .filter(|b| (b.who.p.workspace, b.who.p.actor) == (workspace, actor));
        mine.find(|b| b.id == id).cloned()
    }
    /// The browser that this call opened before, or a new one with `true`.
    fn take(&self, who: Who, key: &str, host: &str) -> Result<(Arc<Browser>, bool), ApiError> {
        // Before the look at `stopping`: a process that stops then waits for this one too.
        let counted = Counted::new(&self.left);
        if self.stopping.as_ref().is_some_and(|stop| *stop.borrow()) {
            return Err(refuse(
                ErrorCode::Unavailable,
                "The server restarts.",
                "Try again in a minute.",
            ));
        }
        let mut running = lock(&self.running);
        let p = who.p;
        let theirs = running.iter().filter(|b| b.who.p.workspace == p.workspace);
        let mine: Vec<_> = theirs
            .clone()
            .filter(|b| b.who.p.actor == p.actor)
            .collect();
        if let Some(same) = mine.iter().find(|b| b.key == key) {
            return Ok((Arc::clone(same), false));
        }
        if mine.len() >= MOST[0] {
            let mine: Vec<_> = mine.iter().map(|b| b.id.to_string()).collect();
            return Err(refuse(
                ErrorCode::RateLimited,
                format!("You have {} browsers open.", mine.len()),
                format!("Go on in one or close one: {}.", mine.join(", ")),
            ));
        }
        if theirs.count() >= MOST[1] || running.len() >= MOST[2] {
            return Err(refuse(
                ErrorCode::RateLimited,
                "Every browser of this server is in use.",
                "Try again in some minutes, or use web.read.",
            ));
        }
        let now = Instant::now();
        let browser = Arc::new(Browser {
            id: Id::new_v4(),
            who,
            key: key.into(),
            opened: now,
            seen: Mutex::new(Seen {
                used: now,
                host: host.into(),
                picture: None,
            }),
            sonde: Mutex::default(),
            ended: watch::Sender::new(false),
            _counted: counted,
            turn: tokio::sync::Mutex::default(),
        });
        running.push(browser.clone());
        Ok((browser, true))
    }
    pub fn shown(&self, workspace: Id) -> Vec<Shown> {
        let running = lock(&self.running);
        let theirs = running.iter().filter(|b| b.who.p.workspace == workspace);
        let shown = theirs.map(|b| {
            let seen = lock(&b.seen);
            Shown {
                id: b.id,
                actor: b.who.p.actor,
                host: seen.host.clone(),
                picture: seen.picture.is_some(),
            }
        });
        shown.collect()
    }
    /// The last picture, as PNG.
    pub fn picture(&self, workspace: Id, id: Id) -> Option<Arc<[u8]>> {
        let browser = self.named(workspace, id)?;
        lock(&browser.seen).picture.clone()
    }
    fn named(&self, workspace: Id, id: Id) -> Option<Arc<Browser>> {
        let running = lock(&self.running);
        let mut theirs = running.iter().filter(|b| b.who.p.workspace == workspace);
        theirs.find(|b| b.id == id).cloned()
    }
}

/// A line in the history of everybody here: who opened a browser or ended it, and never where it was.
/// Nobody waits for it but the process that stops.
fn noted(browser: &Arc<Browser>, by: Principal, op: &'static str) {
    let browser = browser.clone();
    tokio::spawn(async move {
        let (core, whose) = (&browser.who.core, browser.who.p.actor);
        let write = async {
            let mut tx = core.pool.begin().await.map_err(crate::db)?;
            crate::set_scope(&mut tx, by.workspace, by.actor).await?;
            let (at, on) = (Some(by.connection), [("actor", whose)]);
            let hint = oauth::record(&mut tx, by.workspace, by.actor, at, op, &on).await?;
            tx.commit().await.map_err(crate::db)?;
            core.publish_hint(hint);
            Ok::<_, ErrorCode>(())
        };
        let done = tokio::time::timeout(Duration::from_secs(5), write).await;
        if !matches!(done, Ok(Ok(()))) {
            tracing::error!(op, "a browser is missing in the history");
        }
    });
}

impl Browser {
    fn over(&self, all: &Browsers) -> Instant {
        (lock(&self.seen).used + all.idle).min(self.opened + all.longest)
    }
    async fn gone(&self) {
        let _ = self.ended.subscribe().wait_for(|ended| *ended).await;
    }
}
fn gone() -> ApiError {
    refuse(
        ErrorCode::NotFound,
        "No browser of yours is open with this session. Its time was up, or a person stopped it.",
        "If a person may have stopped it, ask before you open another one.",
    )
}

#[derive(Deserialize)]
struct Made {
    id: String,
}
/// One that is open at Sonde, with what `made` wrote on it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Left {
    id: String,
    status: String,
    user_metadata: Mark,
}
#[derive(Deserialize)]
struct Mark {
    zack: Id,
    browser: Id,
}
#[derive(Deserialize)]
struct Snapshot {
    #[serde(default)]
    url: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    screenshot_png_base64: Option<String>,
    #[serde(default)]
    changes: Option<String>,
    #[serde(default)]
    dialogs: Vec<Dialog>,
}
#[derive(Deserialize)]
struct Dialog {
    #[serde(default)]
    kind: String,
    #[serde(default)]
    message: String,
}
impl Snapshot {
    /// The page, or after an act only what is new on it.
    fn told(&self, act: WebAct) -> String {
        let mut text = format!("{UNTRUSTED}\nAddress: {}\n", one_line(&self.url, 8_192));
        if !self.title.is_empty() {
            let _ = writeln!(text, "Title: {}", one_line(&self.title, 300));
        }
        for dialog in self.dialogs.iter().take(5) {
            let (kind, said) = (one_line(&dialog.kind, 20), one_line(&dialog.message, 500));
            let _ = writeln!(
                text,
                "The page opened a window ({kind}), now closed: {said}"
            );
        }
        let whole = matches!(act, WebAct::Open | WebAct::Look);
        let body = match self.changes.as_deref().filter(|_| !whole).map(str::trim) {
            Some("") => return text + "\nNothing on the page changed.",
            Some(changes) => {
                text += "\nWhat changed on the page:\n";
                changes
            }
            None => {
                text.push('\n');
                self.text.trim()
            }
        };
        if body.is_empty() {
            return text + "The page has no text.";
        }
        text + &super::cut(body, LARGEST_TEXT)
    }
    /// Why the page is none. Sonde's way out answers by itself where it lets nothing through, and a
    /// click or a redirect can lead there. A page that writes such a line only refuses itself.
    fn refused(&self) -> Option<Refused> {
        if let Some(why) = self.text.trim().strip_prefix("sonde egress: ") {
            return Some(Refused::new(why.split(':').next().unwrap_or_default()));
        }
        if self.url.starts_with("chrome-error:") {
            return Some(Refused::new("connect_failed"));
        }
        let fine = self.url == "about:blank" || page(&self.url).is_some_and(|url| on_the_web(&url));
        (!fine).then(|| Refused::new("egress_blocked"))
    }
}

/// What Sonde is asked to do. Nothing of a caller goes through under another name.
fn step(input: &WebBrowseInput, url: Option<&Url>) -> Value {
    let (element, text) = (&input.element, input.text.as_deref());
    let mut step = match input.act {
        WebAct::Open => json!({ "action": "navigate", "url": url.map(Url::as_str) }),
        WebAct::Click => json!({ "action": "click", "ref": element }),
        WebAct::Type => json!({ "action": "fill", "ref": element, "text": text }),
        WebAct::Choose => json!({ "action": "select", "ref": element, "value": text }),
        WebAct::Press => json!({ "action": "press", "key": text }),
        WebAct::Scroll => {
            let down = if text == Some("up") { -600.0 } else { 600.0 };
            json!({ "action": "scroll", "delta_x": 0.0, "delta_y": down })
        }
        WebAct::Back => json!({ "action": "back" }),
        WebAct::Look | WebAct::Close => json!({ "action": "snapshot" }),
    };
    step["screenshot"] = true.into();
    step
}
fn on_an_element(act: WebAct) -> bool {
    matches!(act, WebAct::Click | WebAct::Type | WebAct::Choose)
}
/// The same words as for a page that is read, but for what only a browser can get wrong.
fn told(why: &Refused, act: WebAct) -> ApiError {
    match why.code.as_str() {
        "not_found" if on_an_element(act) => refuse(
            ErrorCode::NotFound,
            "This element is not on the page any more.",
            "Use look, then an element from its answer.",
        ),
        "invalid_request" if act != WebAct::Open => refuse(
            ErrorCode::InvalidInput,
            "The browser cannot do this here.",
            "press takes a key such as Enter, ArrowDown or Control+A. choose takes the text of an option.",
        ),
        "egress_blocked" => refuse(
            ErrorCode::Forbidden,
            "This address is not on the public web. The browser shows nothing of it.",
            "Open another page.",
        ),
        "not_found" | "conflict" => gone(),
        _ => why.told(),
    }
}

impl Web {
    /// One act of `web.browse`, and the host for the log. It goes on when the caller hangs up, so
    /// that no browser stays behind that nobody knows.
    pub(super) async fn browse(
        self: &Arc<Self>,
        who: Who,
        input: WebBrowseInput,
        key: &str,
    ) -> (Option<String>, Result<WebBrowseOutput, (String, ApiError)>) {
        let (web, key) = (self.clone(), key.to_owned());
        let run = tokio::spawn(async move {
            let url = input.url.as_deref().and_then(page);
            let mut host = url.as_ref().and_then(|u| u.host_str()).map(str::to_owned);
            let done = web.act(who, &input, url.as_ref(), &key, &mut host).await;
            (host, done)
        });
        run.await.unwrap_or_else(|_| {
            let why = Refused::new("panicked");
            (None, Err((why.code.clone(), why.told())))
        })
    }

    async fn act(
        self: &Arc<Self>,
        who: Who,
        input: &WebBrowseInput,
        url: Option<&Url>,
        key: &str,
        host: &mut Option<String>,
    ) -> Result<WebBrowseOutput, (String, ApiError)> {
        let refused = |code: &str, error: ApiError| (code.to_owned(), error);
        let Some(all) = &self.browsers else {
            let error = refuse(
                ErrorCode::InvalidInput,
                "This server has no browser.",
                "Use web.read. Whoever runs the server can turn it on with ZACK_WEB_BROWSER.",
            );
            return Err(refused("no_browser", error));
        };
        if input.act == WebAct::Open {
            let Some(url) = url else {
                return Err(refused("invalid_request", super::no_page()));
            };
            if !on_the_web(url) {
                let why = Refused::new("egress_blocked");
                return Err(refused(&why.code, told(&why, input.act)));
            }
        }
        let known = input
            .session
            .map(|id| all.find(who.p.workspace, who.p.actor, id));
        let (browser, new) = match known {
            Some(Some(browser)) => (browser, false),
            Some(None) => return Err(refused("gone", gone())),
            None => all
                .take(who, key, host.as_deref().unwrap_or_default())
                .map_err(|error| refused("too_many", error))?,
        };
        if new {
            tokio::spawn(self.clone().watch(browser.clone()));
        }
        if input.act == WebAct::Close {
            *host = Some(lock(&browser.seen).host.clone());
            self.end(&browser, Some(browser.who.p)).await;
            return Ok(WebBrowseOutput {
                session: browser.id,
                text: "The browser is closed.".into(),
            });
        }
        let mut turn = browser.turn.lock().await;
        match &turn.last {
            Some((last, same, answer)) if last == key => {
                return if same == input {
                    answer.clone().map_err(|error| refused("again", error))
                } else {
                    let code = ErrorCode::IdempotencyConflict;
                    Err(refused("again", crate::problem(code, None)))
                };
            }
            _ if turn.keys.contains(key) => {
                let error = refuse(
                    ErrorCode::IdempotencyConflict,
                    "The browser did this already, and more after it.",
                    "Use look to see the page.",
                );
                return Err(refused("again", error));
            }
            _ => {}
        }
        turn.keys.insert(key.into());
        let step = step(input, url);
        let done = tokio::select! {
            biased;
            () = browser.gone() => return Err(refused("gone", gone())),
            done = self.step(&browser, &step) => done,
        };
        let done = done.and_then(|snapshot| {
            let mut seen = lock(&browser.seen);
            seen.used = Instant::now();
            if let Some(why) = snapshot.refused() {
                // Its last picture would be of another page.
                seen.picture = None;
                return Err(why);
            }
            if let Some(name) = page(&snapshot.url).and_then(|u| u.host_str().map(str::to_owned)) {
                seen.host.clone_from(&name);
                *host = Some(name);
            }
            let picture = snapshot.screenshot_png_base64.as_deref();
            let picture = picture.and_then(|p| STANDARD.decode(p).ok());
            seen.picture = picture
                .filter(|p| p.len() <= LARGEST_PICTURE && p.starts_with(b"\x89PNG\r\n\x1a\n"))
                .map(Into::into);
            Ok(WebBrowseOutput {
                session: browser.id,
                text: snapshot.told(input.act),
            })
        });
        let (code, answer) = match done {
            Ok(answer) => (None, Ok(answer)),
            Err(why) => {
                let left = match why.code.as_str() {
                    "egress_blocked" | "conflict" => true,
                    "not_found" => !on_an_element(input.act),
                    _ => false,
                };
                // Nobody has the session of a browser that did not open. And from an address that
                // is not public it does not go on.
                if new || left {
                    self.end(&browser, None).await;
                }
                let mut error = told(&why, input.act);
                if left && !new {
                    error.next_step = "The browser is closed. Open another page.".into();
                }
                (Some(why.code), Err(error))
            }
        };
        turn.last = Some((key.into(), input.clone(), answer.clone()));
        answer.map_err(|error| (code.unwrap_or_default(), error))
    }

    async fn step(
        self: &Arc<Self>,
        browser: &Arc<Browser>,
        step: &Value,
    ) -> Result<Snapshot, Refused> {
        let known = lock(&browser.sonde).clone();
        let id = match known {
            Some(id) => id,
            None => {
                // Whoever waits for it may stop to wait. It is still here to be closed then.
                let made = tokio::spawn(self.clone().made(browser.clone()));
                made.await.map_err(|_| Refused::new("panicked"))??
            }
        };
        let url = self.at(&[&id, "act"]);
        self.send(Method::POST, url, Some(step), LARGEST).await
    }
    /// Opens it at Sonde, and closes it again if it ended meanwhile.
    async fn made(self: Arc<Self>, browser: Arc<Browser>) -> Result<String, Refused> {
        let ask = json!({
            "timeout": LONGEST.as_secs(),
            "keepAlive": true,
            "userMetadata": { "zack": browser.who.home, "browser": browser.id },
        });
        let made: Made = self
            .send(Method::POST, self.marked.clone(), Some(&ask), 65_536)
            .await?;
        let ended = {
            let mut sonde = lock(&browser.sonde);
            *sonde = Some(made.id.clone());
            *browser.ended.borrow()
        };
        if ended {
            self.close(&made.id).await;
        } else {
            noted(&browser, browser.who.p, "browser.open");
        }
        Ok(made.id)
    }
    /// The address of Sonde's sessions, and what is below it.
    fn at(&self, below: &[&str]) -> Url {
        let mut url = self.sessions.clone();
        if let Ok(mut path) = url.path_segments_mut() {
            path.extend(below);
        }
        url
    }

    /// Ends a browser when its time is up, the server stops, or whoever opened it may not act any
    /// more. What takes a right away ends it itself. This is for the way that somebody forgot.
    async fn watch(self: Arc<Self>, browser: Arc<Browser>) {
        let Some(all) = &self.browsers else { return };
        let mut stopping = all.stopping.clone();
        let stopped = async {
            match &mut stopping {
                Some(stop) => {
                    let _ = stop.wait_for(|stop| *stop).await;
                }
                None => std::future::pending().await,
            }
        };
        tokio::pin!(stopped);
        let mut check = Instant::now() + all.check;
        while Instant::now() < browser.over(all) {
            tokio::select! {
                () = tokio::time::sleep_until(browser.over(all).min(check)) => {}
                () = &mut stopped => break,
                () = browser.gone() => return,
            }
            if Instant::now() < check {
                continue;
            }
            let may = tokio::select! {
                may = super::may_browse(&browser.who.core.pool, browser.who.p) => may,
                () = &mut stopped => break,
                () = browser.gone() => return,
            };
            match may {
                Ok(true) => {}
                Ok(false) => {
                    let actor = browser.who.p.actor;
                    tracing::info!(target: "security", %actor, "a browser ends with the right to it");
                    break;
                }
                // A database that is away for a moment takes no right away.
                Err(error) => tracing::warn!(?error, "nobody knows whether a browser may go on"),
            }
            check = Instant::now() + all.check;
        }
        self.end(&browser, None).await;
    }

    /// From here on nobody can use it, whatever Sonde says. Sonde ends it after an hour by itself.
    /// `by` is whoever wanted that, and nobody when its time or the right to it was over.
    async fn end(&self, browser: &Arc<Browser>, by: Option<Principal>) {
        if let Some(all) = &self.browsers {
            lock(&all.running).retain(|b| b.id != browser.id);
        }
        let id = {
            let sonde = lock(&browser.sonde);
            if browser.ended.send_replace(true) {
                return;
            }
            sonde.clone()
        };
        if let Some(id) = id {
            match by {
                Some(by) => noted(browser, by, "browser.stop"),
                None => noted(browser, browser.who.p, "browser.end"),
            }
            self.close(&id).await;
        }
    }
    async fn close(&self, id: &str) {
        for wait in [1, 2, 0] {
            let url = self.at(&[id]);
            let done = self
                .send::<IgnoredAny>(Method::DELETE, url, None, 65_536)
                .await;
            let Err(why) = done else { return };
            if why.code == "not_found" || why.code == "conflict" {
                return;
            }
            tracing::warn!(code = why.code, "a browser did not close");
            tokio::time::sleep(Duration::from_secs(wait)).await;
        }
    }
    /// A person stops it. `false` if there is none.
    pub async fn stop(self: &Arc<Self>, by: Principal, id: Id) -> bool {
        let Some(all) = &self.browsers else {
            return false;
        };
        let Some(browser) = all.named(by.workspace, id) else {
            return false;
        };
        let web = self.clone();
        let _ = tokio::spawn(async move { web.end(&browser, Some(by)).await }).await;
        true
    }
    /// Ends every browser of a connection or an actor that lost its right, without waiting for
    /// Sonde. When this returns nobody can use them.
    pub fn end_of(self: &Arc<Self>, who: Id) {
        let Some(all) = &self.browsers else { return };
        let theirs: Vec<_> = lock(&all.running)
            .extract_if(.., |b| who == b.who.p.connection || who == b.who.p.actor)
            .collect();
        for browser in theirs {
            let web = self.clone();
            tokio::spawn(async move { web.end(&browser, None).await });
        }
    }

    /// Closes what an earlier run of this Zack left open at Sonde, which may start later than Zack.
    /// Then once more, for one that was just opening when that run ended.
    pub async fn clear(self: Arc<Self>, home: Id) {
        for again in [Duration::from_secs(60), Duration::ZERO] {
            let mut wait = Duration::from_secs(1);
            while let Err(why) = self.clear_once(home).await {
                tracing::warn!(code = why.code, "nobody knows which browsers are left open");
                tokio::time::sleep(wait).await;
                wait = (wait * 2).min(Duration::from_secs(60));
            }
            tokio::time::sleep(again).await;
        }
    }
    async fn clear_once(&self, home: Id) -> Result<(), Refused> {
        let Some(all) = &self.browsers else {
            return Ok(());
        };
        let mut url = self.marked.clone();
        let mine = format!("user_metadata['zack']:'{home}'");
        url.query_pairs_mut().append_pair("q", &mine);
        let open: Vec<Left> = self.send(Method::GET, url, None, super::LARGEST).await?;
        for left in open {
            // Looked up after the list, so one that this run opened is known by now.
            let known = |b: &Arc<Browser>| b.id == left.user_metadata.browser;
            let over = matches!(left.status.as_str(), "COMPLETED" | "ERROR" | "TIMED_OUT");
            if over || left.user_metadata.zack != home || lock(&all.running).iter().any(known) {
                continue;
            }
            tracing::info!("a browser of an earlier run is closed");
            self.close(&left.id).await;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: Id = Id::from_u128(1);
    fn me() -> Who {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .acquire_timeout(Duration::from_millis(10))
            .connect_lazy("postgres://127.0.0.1:1/none");
        Who {
            p: Principal {
                workspace: HERE,
                actor: Id::from_u128(2),
                connection: Id::from_u128(3),
                private: false,
            },
            home: HERE,
            core: Arc::new(Core::new(pool.unwrap(), None)),
        }
    }

    fn web(idle: Duration, longest: Duration, stopping: Option<watch::Receiver<bool>>) -> Arc<Web> {
        let mut web = Web::new(&ServerConfig {
            web_url: Some("http://127.0.0.1:1".into()),
            web_token: Some("abc".into()),
            web_browser: true,
            stopping,
            ..ServerConfig::default()
        })
        .unwrap();
        let all = web.browsers.as_mut().unwrap();
        all.idle = idle;
        all.longest = longest;
        Arc::new(web)
    }
    fn open(web: &Arc<Web>) -> Arc<Browser> {
        let all = web.browsers.as_ref().unwrap();
        let (browser, new) = all.take(me(), "a", "a.test").unwrap();
        assert!(new);
        tokio::spawn(web.clone().watch(browser.clone()));
        browser
    }
    fn there(web: &Web) -> bool {
        !web.browsers.as_ref().unwrap().shown(HERE).is_empty()
    }

    #[tokio::test]
    async fn a_browser_ends_without_use_and_at_the_latest() {
        let (idle, longest) = (Duration::from_millis(60), Duration::from_millis(400));
        let web = web(idle, longest, None);
        let browser = open(&web);
        browser.gone().await;
        assert!(browser.opened.elapsed() >= idle && !there(&web));
        // One that is used goes on, but not for ever.
        let browser = open(&web);
        let all = web.browsers.as_ref().unwrap();
        lock(&browser.seen).used = browser.opened + 3 * idle;
        assert_eq!(browser.over(all), browser.opened + 4 * idle);
        lock(&browser.seen).used = browser.opened + 9 * longest;
        browser.gone().await;
        assert!(browser.opened.elapsed() >= longest && !there(&web));
        assert_eq!((IDLE.as_secs(), LONGEST.as_secs()), (15 * 60, 60 * 60));
    }

    #[tokio::test]
    async fn a_browser_ends_with_the_server() {
        let (stop, stopping) = watch::channel(false);
        let web = web(IDLE, LONGEST, Some(stopping));
        let browser = open(&web);
        stop.send(true).unwrap();
        browser.gone().await;
        assert!(!there(&web));
    }

    #[test]
    fn the_limits_of_sonde_are_those_of_the_server() {
        let stack = include_str!("../../../../deploy/compose.yml");
        let most = format!("SONDE_MAX_SESSIONS: {}", MOST[2] + 1);
        assert!(stack.contains(&most), "and one that waits to be used");
    }

    #[test]
    fn a_page_cannot_speak_for_zack() {
        let page = |text: &str, changes: Option<&str>| {
            let page: Snapshot = serde_json::from_value(json!({
                "url": "https://a.test/", "title": "A\nB", "text": text, "changes": changes,
            }))
            .unwrap();
            page.told(WebAct::Click)
        };
        let head = format!("{UNTRUSTED}\nAddress: https://a.test/\nTitle: A B\n");
        assert_eq!(page("x", None), format!("{head}\nx"));
        let changed = format!("{head}\nWhat changed on the page:\n+y");
        assert_eq!(page("x", Some("+y")), changed);
        assert!(page("x", Some("")).ends_with("Nothing on the page changed."));
    }
}
