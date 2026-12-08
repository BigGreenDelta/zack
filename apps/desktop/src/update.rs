mod feed;
mod install;

use crate::{State, desktop, state::Screen};
use feed::{Error, Feed};
use rune::{Tx, WakeKey};
use serde::{Deserialize, Serialize};
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::ChildStdin,
    sync::{
        OnceLock,
        mpsc::{self, Receiver},
    },
};

pub const VERSION: &str = match option_env!("ZACK_DESKTOP_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

const FEED_URL: Option<&str> = match option_env!("ZACK_DOWNLOADS_URL") {
    Some(value) if !value.is_empty() => Some(value),
    _ => None,
};
const FEED_KEY: Option<&str> = match option_env!("ZACK_UPDATE_PUBLIC_KEY") {
    Some(value) if !value.is_empty() => Some(value),
    _ => None,
};
const CHECK_INTERVAL: f64 = 4.0 * 60.0 * 60.0;
const FOCUS_INTERVAL: f64 = 5.0 * 60.0;
const CHECK_WAKE: WakeKey = WakeKey::new(72);
const RESTART_WAKE: WakeKey = WakeKey::new(73);
static PIPE: OnceLock<ChildStdin> = OnceLock::new();
static RESUMING: OnceLock<Option<PathBuf>> = OnceLock::new();

pub fn command() -> Option<bool> {
    let mut args = std::env::args_os().skip(1);
    match args.next()?.to_str()? {
        "--version" => {
            println!("{VERSION}");
            Some(true)
        }
        "--finish-update" => {
            let success = args.next().zip(args.next()).is_some_and(|(exe, target)| {
                install::finish(Path::new(&exe), Path::new(&target)).is_ok()
            });
            Some(success)
        }
        _ => None,
    }
}

fn resume_dir() -> Option<&'static Path> {
    RESUMING.get_or_init(install::resume_dir).as_deref()
}

pub fn mark_ready() {
    if let Some(path) = resume_dir() {
        install::ready(path.into());
    }
}

#[derive(Default, Deserialize, Serialize)]
pub struct Resume {
    view: String,
    panel: Option<u32>,
    settings: bool,
    board: bool,
    table: bool,
    archive: bool,
}

impl Resume {
    fn from_state(state: &State) -> Self {
        use crate::views::projects::Tab;
        let view = match state.model.screen {
            Screen::Project => {
                let slug = state.model.project.as_deref().unwrap_or_default();
                let suffix = match state.projects.tab {
                    Tab::Tasks => "",
                    Tab::Timeline => "/timeline",
                    Tab::Graph => "/graph",
                };
                format!("projekt/{slug}{suffix}")
            }
            Screen::Wiki => match &state.doc {
                Some(Ok(doc)) => format!("wiki/{}", doc.slug),
                _ => "wiki".into(),
            },
            Screen::Alle if state.model.graph => "alle/graph".into(),
            screen => screen.key().into(),
        };
        Self {
            view,
            panel: state.panel.as_ref().map(|panel| panel.task.num),
            settings: state.settings.is_some(),
            board: state.model.board,
            table: state.model.table,
            archive: state.project_archive_open(),
        }
    }

    pub fn load() -> Option<Self> {
        install::load_resume(resume_dir()?)
    }

    pub fn apply(self, state: &mut State, tx: &mut Tx) {
        if let Some(target) = desktop::parse_link(&format!("zack://{}", self.view)) {
            state.go_to(target, tx);
        }
        state.model.board = self.board;
        state.model.table = self.table;
        if self.archive {
            state.open_project_archive();
        }
        if let Some(num) = self.panel {
            state.open_task(num, tx);
        }
        if self.settings {
            state.open_settings(tx);
        }
    }
}

enum Reply {
    Available(String),
    Ready(Option<install::Staged>),
    Current,
    Failed(Error),
}

#[derive(Default)]
pub struct Updater {
    pub version: Option<String>,
    pub error: Option<&'static str>,
    pub status: Status,
    job: Option<Receiver<Reply>>,
    staged: Option<install::Staged>,
    last_check: Option<f64>,
    restart: Option<f64>,
    check_on_focus: bool,
}

#[derive(Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Idle,
    Preparing,
    Ready,
    Manual,
    Restarting,
}

impl Updater {
    pub fn new() -> Self {
        let mut state = Self::default();
        if resume_dir().is_some_and(install::failed) {
            state.error = Some(
                "Die neue Version konnte nicht starten. Zack läuft wieder mit der bisherigen Version.",
            );
            state.last_check = Some(0.0);
        }
        state
    }

    fn check(&mut self, clock: f64, waker: rune::Waker) {
        if self.job.is_some() || self.status == Status::Restarting {
            return;
        }
        let (Some(base), Some(key), Some(platform)) = (FEED_URL, FEED_KEY, feed::platform()) else {
            return;
        };
        let staged_version = matches!(self.status, Status::Ready | Status::Manual)
            .then(|| self.version.clone())
            .flatten();
        let (sender, receiver) = mpsc::channel();
        self.job = Some(receiver);
        self.last_check = Some(clock);
        std::thread::spawn(move || {
            let reply = |value| {
                let _ = sender.send(value);
                waker();
            };
            let result = (|| {
                let feed = Feed::new(base, key)?;
                let Some(release) = feed.check(VERSION, platform)? else {
                    return Ok(Reply::Current);
                };
                if staged_version.as_deref() == Some(&release.version) {
                    return Ok(Reply::Current);
                }
                reply(Reply::Available(release.version.clone()));
                Ok(Reply::Ready(install::stage(&feed, &release)?))
            })();
            reply(result.unwrap_or_else(Reply::Failed));
        });
    }

    pub fn window_closed(&mut self) {
        self.check_on_focus = true;
    }

    pub fn resumed(&mut self, clock: f64, waker: Option<&rune::Waker>) {
        let reopening = std::mem::take(&mut self.check_on_focus);
        if let Some(waker) = waker
            && (reopening
                || self
                    .last_check
                    .is_none_or(|last| clock - last >= FOCUS_INTERVAL))
        {
            self.check(clock, waker.clone());
        }
    }

    pub fn poll(&mut self, clock: f64, waker: Option<&rune::Waker>, tx: &mut Tx) -> bool {
        if FEED_KEY.is_none() || FEED_URL.is_none() {
            return false;
        }
        if let Some(waker) = waker
            && self
                .last_check
                .is_none_or(|last| clock >= last + CHECK_INTERVAL)
        {
            self.check(clock, waker.clone());
        }
        if let Some(last) = self.last_check {
            tx.wake_at_key(CHECK_WAKE, last + CHECK_INTERVAL);
        }
        let mut changed = false;
        while let Some(Ok(reply)) = self.job.as_ref().map(Receiver::try_recv) {
            match reply {
                Reply::Available(version) => {
                    self.version = Some(version);
                    self.error = None;
                    self.staged = None;
                    self.status = Status::Preparing;
                    changed = true;
                }
                Reply::Ready(staged) => {
                    self.status = if staged.is_some() {
                        Status::Ready
                    } else {
                        Status::Manual
                    };
                    self.staged = staged;
                    self.job = None;
                    changed = true;
                }
                Reply::Current => self.job = None,
                Reply::Failed(error) => {
                    self.job = None;
                    if matches!(error, Error::Offline) && self.status != Status::Preparing {
                        continue;
                    }
                    self.error = Some(error.message());
                    if self.status == Status::Preparing {
                        self.status = Status::Idle;
                    }
                    changed = true;
                }
            }
        }
        changed
    }
}

impl State {
    pub fn download_page(&mut self, tx: &mut Tx) {
        if let Some(origin) = self.origin() {
            self.open_url(&format!("{origin}/desktop-app"), tx);
        }
    }

    pub fn restart_for_update(&mut self, tx: &mut Tx) {
        match self.update.status {
            Status::Manual => self.download_page(tx),
            Status::Ready => {
                if self.has_unsaved_work() {
                    self.update.error =
                        Some("Speichere zuerst deine Änderungen, dann kannst du Zack neu starten.");
                    return;
                }
                self.update.error = None;
                self.update.status = Status::Restarting;
                let at = self.shell.clock + 0.18;
                self.update.restart = Some(at);
                tx.wake_at_key(RESTART_WAKE, at);
            }
            _ => {}
        }
    }

    pub fn poll_update(&mut self, clock: f64, tx: &mut Tx) -> bool {
        if self.mock.is_some() {
            return false;
        }
        let mut changed = self.update.poll(clock, self.waker.as_ref(), tx);
        if self.update.restart.take_if(|at| clock >= *at).is_some() {
            if self.has_unsaved_work() {
                self.update.status = Status::Ready;
                self.update.error =
                    Some("Speichere zuerst deine Änderungen, dann kannst du Zack neu starten.");
                return true;
            }
            let resumed = Resume::from_state(self);
            let result = self
                .update
                .staged
                .take()
                .zip(self.update.version.as_deref())
                .and_then(|(staged, version)| {
                    let mut pipe = install::handoff(staged, version, &resumed).ok()?;
                    pipe.write_all(&[1]).ok()?;
                    PIPE.set(pipe).ok()?;
                    Some(())
                });
            if result.is_some() {
                tx.quit();
            } else {
                self.update.status = Status::Idle;
                self.update.error = Some(Error::Install.message());
            }
            changed = true;
        }
        changed
    }
}
