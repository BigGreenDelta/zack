use crate::{
    State,
    api::client_builder,
    config::{Config, server_url},
    state::Model,
};
use reqwest::blocking::{Client, Response};
use rune::{TextEdit, Tx};
use serde::Deserialize;
use serde_json::json;
use std::{
    sync::mpsc::{self, Receiver},
    time::Duration,
};

const OFFLINE: &str = "Zack ist gerade nicht erreichbar.";

#[derive(Default)]
pub struct SignIn {
    pub email: TextEdit,
    pub code: TextEdit,
    pub sent_to: Option<String>,
    pub local_sign_out_available: bool,
    job: Option<Receiver<Result<Outcome, String>>>,
}

enum Outcome {
    Loaded(Option<Config>),
    CodeSent(String),
    SignedIn(Config),
    RevocationUnconfirmed,
    SignedOut { local_only: bool, cleanup_error: Option<String> },
}

fn client() -> Result<Client, String> {
    client_builder()
        .timeout(Duration::from_secs(8))
        .cookie_store(true)
        .build()
        .map_err(|_| OFFLINE.into())
}

fn auth_ok(response: reqwest::Result<Response>, message: &str) -> Result<(), String> {
    let status = response.map_err(|_| OFFLINE)?.status();
    if status.is_success() {
        Ok(())
    } else {
        Err(match status.as_u16() {
            403 => "Diese E-Mail-Adresse ist nicht zugelassen.",
            429 => "Zu viele Versuche. Warte kurz und versuche es erneut.",
            _ => message,
        }
        .into())
    }
}

fn send_code(url: &str, email: &str) -> Result<(), String> {
    auth_ok(
        client()?
            .post(format!("{url}/api/auth/email-otp/send-verification-otp"))
            .json(&json!({"email": email, "type": "sign-in"}))
            .send(),
        "Code konnte nicht gesendet werden.",
    )
}

fn device_name() -> String {
    let name = std::env::var("COMPUTERNAME").ok().or_else(|| {
        std::process::Command::new("hostname")
            .output()
            .ok()
            .filter(|output| output.status.success())
            .and_then(|output| String::from_utf8(output.stdout).ok())
    });
    // The server names the token "Desktop-App · <device>".
    let device: String = name.as_deref().unwrap_or("").trim().chars().take(40).collect();
    if device.is_empty() {
        std::env::consts::OS.into()
    } else {
        device
    }
}

fn sign_in(url: String, email: String, otp: String) -> Result<Config, String> {
    let client = client()?;
    auth_ok(
        client
            .post(format!("{url}/api/auth/sign-in/email-otp"))
            .json(&json!({"email": email, "otp": otp}))
            .send(),
        "Der Code stimmt nicht oder ist abgelaufen.",
    )?;
    #[derive(Deserialize)]
    struct Minted {
        id: String,
        token: String,
    }
    #[derive(Deserialize)]
    struct Reply {
        data: Minted,
    }
    // The cookie jar exists only for this exchange with the OTP-authenticated session: it
    // mints the app's own session, which may pair and approve agents like the web app.
    let minted = client
        .post(format!("{url}/api/v1/op/token.app-session"))
        .header(reqwest::header::ORIGIN, &url)
        .json(&json!({"device": device_name()}))
        .send()
        .and_then(Response::error_for_status)
        .and_then(Response::json::<Reply>);
    let _ = client
        .post(format!("{url}/api/auth/sign-out"))
        .header(reqwest::header::ORIGIN, &url)
        .json(&json!({}))
        .send();
    let Reply {
        data: Minted { id, token },
    } = minted
        .map_err(|_| "Die Geräteanmeldung ist fehlgeschlagen. Fordere einen neuen Code an.")?;
    let config = Config { id, token, url, app: true };
    if let Err(message) = config.save() {
        let _ = revoke(&config);
        return Err(message);
    }
    Ok(config)
}

fn revoke(config: &Config) -> Result<(), String> {
    let status = client()?
        .post(format!("{}/api/v1/op/token.revoke", config.url))
        .bearer_auth(&config.token)
        .json(&json!({"id": config.id}))
        .send()
        .map_err(|_| OFFLINE)?
        .status();
    if status.is_success() || status.as_u16() == 401 {
        Ok(())
    } else {
        Err("Die Geräteanmeldung konnte nicht widerrufen werden.".into())
    }
}

impl State {
    pub fn auth_busy(&self) -> bool {
        self.sign_in.job.is_some()
    }

    fn auth_job(&mut self, work: impl FnOnce() -> Result<Outcome, String> + Send + 'static) {
        if self.auth_busy() {
            return;
        }
        let Some(waker) = self.waker.clone() else {
            return;
        };
        let (sender, receiver) = mpsc::channel();
        self.sign_in.job = Some(receiver);
        self.error = None;
        std::thread::spawn(move || {
            let _ = sender.send(work());
            waker();
        });
    }

    pub fn load_login(&mut self) {
        if self.onboarding() {
            self.auth_job(|| Config::load().map(Outcome::Loaded));
        }
    }

    pub fn send_login_code(&mut self, _: &mut Tx) {
        if self.auth_busy() {
            return;
        }
        let url = match server_url(&self.url.text) {
            Ok(url) => url,
            Err(error) => {
                self.error = Some(error);
                return;
            }
        };
        let email = self.sign_in.email.text.trim().to_owned();
        if !email.contains('@') {
            self.error = Some("Gib deine E-Mail-Adresse ein.".into());
            return;
        }
        self.auth_job(move || {
            send_code(&url, &email)?;
            Ok(Outcome::CodeSent(email))
        });
    }

    pub fn verify_login_code(&mut self, _: &mut Tx) {
        if self.auth_busy() {
            return;
        }
        let Some(email) = self.sign_in.sent_to.clone() else {
            return;
        };
        let code = self.sign_in.code.text.trim().to_owned();
        if code.len() != 6 || !code.bytes().all(|byte| byte.is_ascii_digit()) {
            self.error = Some("Gib den sechsstelligen Code ein.".into());
            return;
        }
        let Ok(url) = server_url(&self.url.text) else {
            return;
        };
        self.auth_job(move || sign_in(url, email, code).map(Outcome::SignedIn));
    }

    pub fn reset_login_code(&mut self, tx: &mut Tx) {
        if !self.auth_busy() {
            self.sign_in.sent_to = None;
            self.sign_in.code = TextEdit::default();
            self.error = None;
            tx.focus("login-email", true);
        }
    }

    pub fn sign_out(&mut self, _: &mut Tx) {
        if self.wiki.revoked {
            self.end_revoked_session(true);
            return;
        }
        // Wiki text still on its way is saved (or kept on disk) while the token still works;
        // the wiki takes no new edits until the session ends or stays.
        if !self.wiki_sign_out() {
            return;
        }
        if let Some(config) = self.config.clone() {
            self.auth_job(move || {
                if revoke(&config).is_err() {
                    return Ok(Outcome::RevocationUnconfirmed);
                }
                Ok(Outcome::SignedOut { local_only: false, cleanup_error: config.remove().err() })
            });
        }
        if self.sign_in.job.is_none() {
            self.wiki_unlock();
        }
    }

    pub fn finish_device_revocation(&mut self) {
        self.end_revoked_session(false);
    }

    /// The token is gone: wiki text the server can no longer take is kept on disk first.
    /// Text that can be kept nowhere holds the session until the user signs out again.
    fn end_revoked_session(&mut self, confirmed: bool) {
        if !self.wiki_revoked(confirmed) {
            return;
        }
        if let Some(config) = self.config.clone() {
            self.auth_job(move || {
                Ok(Outcome::SignedOut { local_only: false, cleanup_error: config.remove().err() })
            });
        }
        if self.sign_in.job.is_none() {
            self.wiki_unlock();
        }
    }

    pub fn sign_out_locally(&mut self, _: &mut Tx) {
        if self.wiki.revoked {
            self.end_revoked_session(true);
            return;
        }
        if let Some(config) = self
            .config
            .clone()
            .filter(|_| self.sign_in.local_sign_out_available)
        {
            if !self.wiki_sign_out() {
                return;
            }
            self.auth_job(move || {
                config.remove()?;
                Ok(Outcome::SignedOut { local_only: true, cleanup_error: None })
            });
            if self.sign_in.job.is_none() {
                self.wiki_unlock();
            }
        }
    }

    pub fn poll_auth(&mut self, tx: &mut Tx) -> bool {
        let Some(job) = &self.sign_in.job else {
            return false;
        };
        let result = match job.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err("Die Anmeldung wurde unterbrochen.".into())
            }
        };
        self.sign_in.job = None;
        match result {
            Ok(Outcome::Loaded(Some(config)) | Outcome::SignedIn(config)) => {
                self.sign_in = SignIn::default();
                self.config = Some(config);
                self.connect();
                tx.blur();
            }
            Ok(Outcome::CodeSent(email)) => {
                self.sign_in.sent_to = Some(email);
                tx.focus("login-code", true);
            }
            Ok(Outcome::RevocationUnconfirmed) => {
                self.wiki_unlock();
                self.sign_in.local_sign_out_available = true;
                self.error = Some("Zum Abmelden braucht Zack eine Verbindung zum Server.".into());
            }
            Ok(Outcome::SignedOut { local_only, cleanup_error }) => {
                self.sign_in = SignIn::default();
                self.config = None;
                self.worker = None;
                self.capture = crate::transcripts::Capture::default();
                self.voice = crate::voice::Voice::default();
                self.compose = crate::composer::Form::default();
                self.model = Model::default();
                self.panel = None;
                self.composer = false;
                self.title = TextEdit::default();
                self.pending = None;
                self.undo = None;
                self.activity = crate::activity::Activity::default();
                self.lists = crate::list_tools::Lists::default();
                self.active_runs = None;
                self.run_target = None;
                self.flight = None;
                self.palette = None;
                self.picker = None;
                self.history = crate::views::history::History::default();
                tx.clear_secret_clipboard();
                self.agents = crate::views::agents::Agents::default();
                self.settings = None;
                self.projects = crate::views::projects::Projects::default();
                self.timeline = crate::views::timeline::Timeline::default();
                self.graph = crate::views::graph::Graph::default();
                self.wiki = crate::wiki::Wiki::default();
                self.time = crate::time::TimeState::default();
                tx.set_title("Zack");
                self.finishing.clear();
                self.sync_error = None;
                crate::desktop::badge(0);
                self.error = cleanup_error.map(|error| format!("Abgemeldet. {error}"))
                    .or_else(|| local_only.then(|| "Widerrufe den Geräte-Token unter Agents.".into()));
                self.focus_login(tx);
            }
            Ok(Outcome::Loaded(None)) => self.focus_login(tx),
            Err(error) => {
                self.wiki_unlock();
                self.error = Some(error);
                if self.onboarding() && self.sign_in.sent_to.is_none() {
                    self.focus_login(tx);
                }
            }
        }
        true
    }

    fn focus_login(&self, tx: &mut Tx) {
        tx.focus(
            if self.url_fixed {
                "login-email"
            } else {
                "server-url"
            },
            true,
        );
    }
}
