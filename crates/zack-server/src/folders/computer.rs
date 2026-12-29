//! A folder on a computer. The listener there asks for work and answers it, so nothing on that
//! computer is open to the network, and it hands out only what stands on its own list.
use super::{Item, Trouble, drive::FOLDER, text};
use crate::{
    App, AppRef, Problem, auth, json, read,
    runner::{acting, installation, working},
};
use axum::{
    Router,
    extract::{Query, Request, State},
    response::Response,
    routing,
};
use serde::Deserialize;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    sync::{Notify, oneshot},
    time::{Instant, timeout, timeout_at},
};
use zack_core::{Principal, shelves};
use zack_proto::{
    ErrorCode, Id,
    shared::{Asked, HELD, Job, Listing, Outcome, Want},
};

pub(crate) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/api/v1/folders/asked", routing::get(asked))
        .route("/api/v1/folders/shared", routing::get(shared))
        .route("/api/v1/folders/answer", routing::post(answer))
}

/// A listener that did not ask for work for this long is off.
const OFF: Duration = Duration::from_secs(HELD + 15);
const LONGEST: Duration = Duration::from_secs(20);

type Answer = Result<Vec<u8>, Outcome>;
struct Waiting {
    connection: Id,
    job: Job,
    /// The listener has it.
    taken: bool,
    reply: oneshot::Sender<Answer>,
}
/// What waits for computers. It lives as long as the question of an agent, so it is not stored.
#[derive(Default)]
pub(crate) struct Desk {
    seen: Mutex<HashMap<Id, Instant>>,
    waiting: Mutex<Vec<Waiting>>,
    new: Notify,
}
impl Desk {
    pub fn on(&self, connection: Id) -> bool {
        let seen = crate::lock(&self.seen);
        seen.get(&connection).is_some_and(|at| at.elapsed() < OFF)
    }
    fn next(&self, connection: Id) -> Option<Job> {
        let mut all = crate::lock(&self.waiting);
        all.retain(|one| !one.reply.is_closed());
        let mut mine = all.iter_mut();
        let one = mine.find(|one| one.connection == connection && !one.taken)?;
        one.taken = true;
        Some(one.job.clone())
    }
    /// This computer is not signed in any more. Whoever waits for a file of it hears that at once.
    pub fn leave(&self, connection: Id) {
        crate::lock(&self.seen).remove(&connection);
        crate::lock(&self.waiting).retain(|one| one.connection != connection);
    }
    async fn ask(
        &self,
        connection: Id,
        root: &str,
        elsewhere: bool,
        want: Want,
    ) -> Result<Vec<u8>, Trouble> {
        if !self.on(connection) {
            return Err(Trouble::Off);
        }
        let (reply, answer) = oneshot::channel();
        crate::lock(&self.waiting).push(Waiting {
            connection,
            job: Job {
                id: Id::new_v4(),
                root: root.into(),
                elsewhere,
                want,
            },
            taken: false,
            reply,
        });
        self.new.notify_waiters();
        match timeout(LONGEST, answer).await {
            Ok(Ok(Ok(body))) => Ok(body),
            Ok(Ok(Err(Outcome::TooLarge))) => Err(Trouble::TooLarge),
            Ok(Ok(Err(Outcome::NoAgents))) => Err(Trouble::NoAgents),
            Ok(Ok(Err(Outcome::Unshared))) => Err(Trouble::Unshared),
            Ok(Ok(Err(Outcome::Folder))) => Err(Trouble::Folder),
            Ok(Ok(Err(_))) => Err(Trouble::Gone),
            Ok(Err(_)) => Err(Trouble::Away),
            Err(_) => Err(Trouble::Off),
        }
    }
}

async fn asked(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (parts, body) = read(request).await?;
    let mut caller = working(&app, &parts, &body).await?;
    let who = caller.principal;
    let mut over = std::pin::pin!(app.end_of(who.connection));
    let desk = &app.folders;
    let until = Instant::now() + Duration::from_secs(HELD);
    let stopping = app.config.stopping.clone();
    let stopped = async {
        match stopping {
            Some(mut stop) => drop(stop.wait_for(|stop| *stop).await),
            None => std::future::pending().await,
        }
    };
    let mut stopped = std::pin::pin!(stopped);
    let job = loop {
        crate::lock(&desk.seen).insert(who.connection, Instant::now());
        let mut new = std::pin::pin!(desk.new.notified());
        // From here on nothing arrives unnoticed.
        new.as_mut().enable();
        if let Some(job) = desk.next(who.connection) {
            break Some(job);
        }
        tokio::select! {
            () = &mut over => return Err(ErrorCode::Unauthenticated.into()),
            _ = &mut stopped => break None,
            new = timeout_at(until, new) => if new.is_err() { break None },
        }
    };
    // It waited, and another process of this server may have ended it. That its token ran out in the
    // meantime is no reason to lose the job.
    caller.expires_at = None;
    auth::recheck(&app, &caller).await?;
    let shared = in_zack(&app, who).await?;
    let asked = Asked { job, shared };
    let body = serde_json::to_vec(&asked).map_err(|_| ErrorCode::Unavailable)?;
    Ok(json(200, body))
}
/// `zack share` waits for the yes in the browser with this.
async fn shared(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (parts, body) = read(request).await?;
    let who = installation(&app, &parts, &body).await?;
    let shared = in_zack(&app, who).await?;
    let body = serde_json::to_vec(&shared).map_err(|_| ErrorCode::Unavailable)?;
    Ok(json(200, body))
}
/// The folders of this computer that its person shares and did not stop.
async fn in_zack(app: &App, who: Principal) -> Result<Vec<String>, ErrorCode> {
    let mut tx = app.scoped(who.workspace, who.actor).await?;
    shelves::on_computer(&mut tx, who.workspace, who.connection).await
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Answered {
    job: Id,
    outcome: Outcome,
}
async fn answer(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (parts, body) = read(request).await?;
    let who = acting(&app, &parts, &body).await?;
    let Query(answered) = Query::<Answered>::try_from_uri(&parts.uri)
        .map_err(|_| Problem::new(ErrorCode::InvalidInput, "Use job and outcome."))?;
    let one = {
        let mut all = crate::lock(&app.folders.waiting);
        let fits = |one: &Waiting| {
            one.job.id == answered.job && one.connection == who.connection && one.taken
        };
        let at = all.iter().position(fits);
        at.map(|at| all.swap_remove(at))
    };
    // Whoever asked may be gone. The listener has nothing to do about it.
    if let Some(one) = one {
        let _ = one.reply.send(match answered.outcome {
            Outcome::Done => Ok(body.to_vec()),
            other => Err(other),
        });
    }
    Ok(json(200, "{}"))
}

/// The path and every folder above it, or nothing if it is not one that a listener names.
pub(super) fn way(path: &str) -> Option<Vec<String>> {
    let fine = |part: &str| !part.is_empty() && !part.starts_with('.') && !part.contains('\\');
    // A pass names a part of a folder with as much.
    if path.len() > 500 || path.chars().any(char::is_control) || !path.split('/').all(fine) {
        return None;
    }
    let ends = path.match_indices('/').map(|(at, _)| path[..at].to_owned());
    let mut way: Vec<_> = ends.collect();
    way.push(path.to_owned());
    way.reverse();
    Some(way)
}
fn listing(body: &[u8]) -> Result<(Vec<Item>, bool), Trouble> {
    let listing: Listing = serde_json::from_slice(body).map_err(|_| Trouble::Away)?;
    let item = |entry: zack_proto::shared::Entry| {
        let above = way(&entry.path)?;
        let name = entry.path.rsplit('/').next()?.to_owned();
        Some(Item {
            mime: match entry.folder {
                true => FOLDER.into(),
                false => text::mime(&name).into(),
            },
            name,
            parent: above.get(1).cloned(),
            changed: entry.changed,
            link: None,
            owner: None,
            id: entry.path,
        })
    };
    let items = listing.entries.into_iter().filter_map(item).collect();
    Ok((items, listing.more))
}
/// One folder on one computer.
pub(super) struct There<'a> {
    pub app: &'a App,
    pub connection: Id,
    pub root: &'a str,
    /// Whoever asks is an agent on another computer.
    pub elsewhere: bool,
}
impl There<'_> {
    async fn ask(&self, want: Want) -> Result<Vec<u8>, Trouble> {
        let desk = &self.app.folders;
        desk.ask(self.connection, self.root, self.elsewhere, want)
            .await
    }
    /// What this path is, if it is there.
    pub async fn about(&self, path: &str) -> Result<Item, Trouble> {
        let paths = vec![path.to_owned()];
        let (mut items, _) = listing(&self.ask(Want::About { paths }).await?)?;
        items
            .pop()
            .filter(|item| item.id == path)
            .ok_or(Trouble::Gone)
    }
    pub async fn list(
        &self,
        inside: Option<&str>,
        most: usize,
    ) -> Result<(Vec<Item>, bool), Trouble> {
        let path = inside.unwrap_or_default().to_owned();
        listing(&self.ask(Want::List { path, most }).await?)
    }
    pub async fn find(
        &self,
        inside: &[String],
        words: &[String],
        most: usize,
    ) -> Result<(Vec<Item>, bool), Trouble> {
        let want = Want::Find {
            paths: inside.to_vec(),
            words: words.to_vec(),
            most,
        };
        listing(&self.ask(want).await?)
    }
    pub async fn bytes(&self, path: &str) -> Result<Vec<u8>, Trouble> {
        self.ask(Want::Read { path: path.into() }).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_only_leads_down() {
        assert_eq!(way("a/b c/d.txt").unwrap(), ["a/b c/d.txt", "a/b c", "a"]);
        assert_eq!(way("d.txt").unwrap(), ["d.txt"]);
        for bad in [
            "",
            "/etc/passwd",
            "../x",
            "a/../b",
            "a//b",
            "a/",
            ".ssh/id",
            "a\\b",
            "a\nb",
        ] {
            assert!(way(bad).is_none(), "{bad:?}");
        }
    }
}
