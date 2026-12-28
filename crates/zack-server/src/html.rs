//! The phone companion: plain forms without script, each page far below 50 kB.
//! GET only displays. POST checks origin, CSRF, identity, revision and expiry.
mod assets;
mod decide;
mod form;
mod home;
mod keys;
mod lists;
mod long;
pub(crate) mod push;
mod wiki;
mod write;

use crate::{
    App, AppRef, Problem,
    api::{self, DEADLINE},
    auth::{self, Caller, Secret, Via},
    db, fields,
    keys::{b64, random, sha256},
    oauth::{self, Purpose},
    read, text,
};
use axum::{
    Router,
    body::Bytes,
    extract::{Path, Request, State},
    http::{HeaderValue, StatusCode, header, request::Parts},
    middleware::Next,
    response::{IntoResponse, Response},
    routing,
};
use chrono::{TimeDelta, Utc};
use long::{fit, fits, tidy};
use serde::Deserialize;
use serde_json::Value;
use sqlx::Row;
use std::{
    cell::RefCell,
    collections::HashMap,
    fmt::Write,
    sync::{Arc, LazyLock},
};
use zack_core::access::{Viewer, open_sql, redact, standing_sql};
use zack_core::{Deadline, Output, Tx};
use zack_proto::{
    ErrorCode, Id, Input, IssueGetInput, KeyGrantInput, Minutes, PageGetInput, Proof,
    ProposalResolveInput, Ref, Reply, RequestAnswerInput, Rev, Review, Target, Time, operation,
};

/// Every page stays strictly below this many uncompressed UTF-8 bytes.
pub const PAGE_LIMIT: usize = 50_000;
const ICON: &str = include_str!("../../../docs/brand/app-icon.svg");
/// The way back from every page that has nothing left to do. The front page signs in first.
pub(crate) const BACK: &str = "<p class=\"back\"><a href=\"/\">← Back to inbox</a></p>";
const PRE_COOKIE: &str = "zack_pre";

static POLICY: LazyLock<HeaderValue> = LazyLock::new(|| {
    HeaderValue::from_static(
        "default-src 'none'; style-src 'self'; script-src 'self'; img-src 'self'; form-action 'self'; manifest-src 'self'; frame-ancestors 'none'; base-uri 'none'",
    )
});

/// What every page of one answer needs to know without being told by its caller.
#[derive(Default)]
struct Here {
    /// Who is signed in. The browser keeps unsent text for them only.
    me: Option<Id>,
    /// How many decisions wait, for the bar.
    waiting: i64,
    /// Bytes that came with a form and may come back. They count towards no limit.
    typed: usize,
}
tokio::task_local! { static HERE: RefCell<Here>; }
/// Pages outside of `routes` have nothing to tell.
fn here<T: Default>(with: impl FnOnce(&mut Here) -> T) -> T {
    HERE.try_with(|h| with(&mut h.borrow_mut()))
        .unwrap_or_default()
}
/// The count is a hint, so it is never the reason for an error.
async fn settle(app: &App, caller: &Caller) {
    let waiting = home::waiting(app, caller).await.unwrap_or_default();
    here(|h| h.waiting = waiting);
}

/// Whether a person looks at the answer. Addresses for programs never count.
fn by_person(request: &Request) -> bool {
    let path = request.uri().path();
    let program = ["/api/", "/mcp", "/oauth", "/.well-known/"];
    text(request.headers(), "accept").is_some_and(|a| a.contains("text/html"))
        && !program.iter().any(|start| path.starts_with(start))
}
/// A program that calls a wrong address gets the plain error, a person gets a page.
pub(crate) async fn unknown(request: Request) -> Response {
    if !by_person(&request) {
        return Problem::new(ErrorCode::NotFound, "No such route.").into_response();
    }
    notice(
        404,
        "There is no page here",
        "The address is wrong or the page has moved.",
    )
}
/// Errors that were written for programs, or have no text at all, become a page with a way
/// home when a person gets them.
pub(crate) async fn readable(request: Request, next: Next) -> Response {
    let person = by_person(&request);
    let reply = next.run(request).await;
    let status = reply.status();
    let page = text(reply.headers(), "content-type").is_some_and(|t| t.starts_with("text/html"));
    if !person || page || !(status.is_client_error() || status.is_server_error()) {
        return reply;
    }
    let (title, body) = match status.as_u16() {
        401 => (
            "Sign in first",
            "Open your inbox and sign in, then come back to this address.",
        ),
        403 => ("You may not open this", "Nothing was changed."),
        400 | 404 => (
            "There is no page here",
            "The address is wrong or the page has moved.",
        ),
        405 => (
            "Nothing to see at this address",
            "It only takes what a form sends.",
        ),
        429 => ("Too many attempts", "Wait a few minutes, then try again."),
        _ => ("This did not work", "Go back and try again in a moment."),
    };
    notice(status.as_u16(), title, body)
}

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/", routing::get(home::home).post(home::home_post))
        .route("/login", routing::get(home::home).post(home::home_post))
        .route("/logout", routing::post(home::logout))
        .route(
            "/issues/{id}",
            routing::get(home::issue).post(home::issue_post),
        )
        .route("/comments/{id}", routing::get(home::comment))
        .route("/facts/{id}", routing::get(home::fact))
        .route(
            "/wiki/{*slug}",
            routing::get(home::wiki).post(home::wiki_post),
        )
        // The address of v1.
        .route(
            "/desktop-app",
            routing::get(async || (StatusCode::FOUND, [(header::LOCATION, "/download")])),
        )
        .merge(files())
        .route("/assets/{name}", routing::get(assets::serve))
        .merge(lists::routes())
        .merge(write::routes())
        .merge(wiki::routes())
        .merge(push::routes())
        .route("/connect", routing::get(connect_front))
        .route("/connect/{code}", routing::get(connect).post(connect_post))
        .route("/approve/{id}", routing::get(approve).post(approve_post))
        .route("/approve/{id}/all", routing::get(decide::all))
        .route("/keys", routing::get(keys::get).post(keys::post))
        // Cards from the vault carry this path.
        .route(
            "/requests/{id}",
            routing::get(async |Path(id): Path<String>| match id.parse::<Id>() {
                Ok(id) => redirect(&format!("/approve/{id}")),
                Err(_) => failed(ErrorCode::NotFound),
            }),
        )
        .route("/download", routing::get(download))
        .route("/setup.md", routing::get(setup))
        .route("/install.sh", routing::get(install))
        .layer(axum::middleware::from_fn(
            async |request: Request, next: Next| {
                HERE.scope(RefCell::default(), next.run(request)).await
            },
        ))
        .layer(tower_http::compression::CompressionLayer::new())
}
/// Icons and the manifest. Browsers may keep them for a day.
fn files() -> Router<Arc<App>> {
    const FILES: [(&str, &str, &[u8]); 6] = [
        ("/icon.svg", "image/svg+xml", ICON.as_bytes()),
        (
            "/favicon.ico",
            "image/x-icon",
            include_bytes!("web/favicon.ico"),
        ),
        (
            "/apple-touch-icon.png",
            "image/png",
            include_bytes!("web/apple-touch-icon.png"),
        ),
        (
            "/icon-192.png",
            "image/png",
            include_bytes!("web/icon-192.png"),
        ),
        (
            "/icon-512.png",
            "image/png",
            include_bytes!("web/icon-512.png"),
        ),
        (
            "/manifest.webmanifest",
            "application/manifest+json",
            include_bytes!("web/manifest.webmanifest"),
        ),
    ];
    FILES
        .into_iter()
        .fold(Router::new(), |router, (path, kind, bytes)| {
            let headers = [
                (header::CONTENT_TYPE, kind),
                (header::CACHE_CONTROL, "public, max-age=86400"),
            ];
            router.route(path, routing::get(async move || (headers, bytes)))
        })
}

pub(crate) fn esc(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c if c.is_control() && c != '\n' => out.push(' '),
            // Direction overrides could make a name read as something else.
            '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' => {}
            c => out.push(c),
        }
    }
    out
}
/// Characters that `esc` leaves out or replaces.
fn unprintable(c: char) -> bool {
    c.is_control() && !matches!(c, '\n' | '\r' | '\t')
        || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}
/// Escaped and cut, so no stored text can push a page over its limit.
fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return esc(text);
    }
    esc(&text.chars().take(max).chain(['…']).collect::<String>())
}

pub(crate) fn page(status: u16, title: &str, body: &str) -> Response {
    let card = format!("<article class=\"card\">{body}</article>");
    layout(status, title, "", &card)
}
/// `attributes` go on the body element, `main` holds the cards.
fn layout(status: u16, title: &str, attributes: &str, main: &str) -> Response {
    document(status, title, attributes, "", main)
}
/// `head` adds tags to the head, already escaped. Everything else uses `layout`.
fn document(status: u16, title: &str, attributes: &str, head: &str, main: &str) -> Response {
    frame(status, title, attributes, head, "", main)
}
/// `nav` leads to the other pages of somebody who is signed in.
fn frame(
    status: u16,
    title: &str,
    attributes: &str,
    head: &str,
    nav: &str,
    main: &str,
) -> Response {
    let (me, typed) = here(|h| (h.me, h.typed));
    let me = me.map_or(String::new(), |me| format!(" data-me=\"{me}\""));
    let mut html = format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1,viewport-fit=cover,interactive-widget=resizes-content\"><meta name=\"robots\" content=\"noindex\"><meta name=\"theme-color\" media=\"(prefers-color-scheme:light)\" content=\"#FAFAFB\"><meta name=\"theme-color\" media=\"(prefers-color-scheme:dark)\" content=\"#0B0C0F\"><link rel=\"icon\" href=\"/favicon.ico\" sizes=\"48x48\"><link rel=\"icon\" type=\"image/svg+xml\" href=\"/icon.svg\"><link rel=\"apple-touch-icon\" href=\"/apple-touch-icon.png\"><link rel=\"manifest\" href=\"/manifest.webmanifest\">{head}<title>{} · Zack</title><link rel=\"stylesheet\" href=\"/assets/{}\"><script src=\"/assets/{}\" defer></script></head><body{attributes}{me}><header><a href=\"/\" aria-label=\"Zack\" title=\"Home\"></a></header>{nav}<main>{main}</main></body></html>",
        esc(title),
        assets::style(),
        assets::script()
    );
    if html.len() >= PAGE_LIMIT + typed {
        tracing::error!(bytes = html.len(), "page over its limit");
        html =
            "<!doctype html><title>Zack</title><p>This page is too large. Open it in the Zack app."
                .into();
    }
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::REFERRER_POLICY, "no-referrer")
        .header(header::CONTENT_SECURITY_POLICY, &*POLICY)
        .header(header::X_FRAME_OPTIONS, "DENY")
        .body(html.into())
        .expect("static headers")
}
pub(crate) fn notice(status: u16, title: &str, body: &str) -> Response {
    page(
        status,
        title,
        &format!("<h1>{}</h1><p>{}</p>{BACK}", esc(title), esc(body)),
    )
}
pub(crate) fn redirect(to: &str) -> Response {
    Response::builder()
        .status(303)
        .header(header::LOCATION, to)
        .header(header::CACHE_CONTROL, "no-store")
        .body(axum::body::Body::empty())
        .expect("own paths only")
}
fn failed(code: ErrorCode) -> Response {
    let (title, body) = match code {
        ErrorCode::RateLimited => ("Too many attempts", "Wait a few minutes, then try again."),
        ErrorCode::InvalidInput => (
            "This form is incomplete",
            "Go back, check the fields and send it again.",
        ),
        ErrorCode::Forbidden | ErrorCode::Unauthenticated => (
            "This page is out of date",
            "Reload the page and try again. Nothing was changed.",
        ),
        ErrorCode::NotFound => (
            "Nothing to decide here",
            "The link is wrong, or the request is not addressed to you.",
        ),
        _ => (
            "Zack is not reachable right now",
            "Try again in a moment. Nothing was changed.",
        ),
    };
    notice(code.http_status(), title, body)
}
fn note(message: Option<&str>) -> String {
    message.map_or(String::new(), |m| {
        format!("<div class=\"note\" role=\"alert\">{}</div>", esc(m))
    })
}

// Form protection

/// Bound to the browser: its session once signed in, a random cookie before.
pub(crate) fn csrf(app: &App, holder: &str, resource: &str) -> String {
    let until = (Utc::now() + TimeDelta::hours(1)).timestamp().to_be_bytes();
    let head = [until.as_slice(), &random::<16>()].concat();
    let tag = app
        .keys
        .mac("csrf", &[holder.as_bytes(), resource.as_bytes(), &head]);
    b64(&[head.as_slice(), &tag].concat())
}
pub(crate) fn csrf_valid(app: &App, holder: &str, resource: &str, token: &str) -> bool {
    let Some(bytes) = crate::keys::unb64(token).filter(|b| b.len() == 56) else {
        return false;
    };
    let (head, tag) = bytes.split_at(24);
    let until = i64::from_be_bytes(head[..8].try_into().expect("checked length"));
    until > Utc::now().timestamp()
        && app
            .keys
            .verify("csrf", &[holder.as_bytes(), resource.as_bytes(), head], tag)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Form {
    csrf: String,
    action: String,
    email: String,
    challenge: Option<Id>,
    otp: String,
    magic: String,
    /// Consent: the agent may read its owner's private records.
    private: Option<String>,
    rev: Option<Rev>,
    minutes: Option<u16>,
    answer: String,
    /// Who opened the form.
    by: String,
    /// Proof that a change too long for its card was opened to its end.
    whole: String,
    collection: String,
    name: String,
    value: Option<zack_proto::Secret>,
}

/// The signed-in person. Agents and API tokens have no business on these pages.
async fn person(app: &App, parts: &Parts) -> Result<Option<Caller>, ErrorCode> {
    match auth::authenticate(app, parts, &[]).await {
        Ok(caller) if caller.human && caller.via == Via::Cookie => {
            here(|h| h.me = Some(caller.principal.actor));
            Ok(Some(caller))
        }
        Ok(_) | Err(ErrorCode::Unauthenticated) => Ok(None),
        Err(code) => Err(code),
    }
}
fn holder(caller: &Caller) -> String {
    caller.family.unwrap_or_default().to_string()
}

/// The app icon above a page that introduces Zack. The style sheet draws it.
const LOGO: &str = "<div class=\"logo\"></div>";

struct SignIn<'a> {
    path: &'a str,
    /// What the visitor is about to look at, already escaped.
    intro: &'a str,
    /// The front door also offers another code and the way to get the app.
    front: bool,
    /// The address of a form that waits for the sign-in, and its fields.
    form: Option<(&'a str, &'a str)>,
}
enum Step {
    /// Signed in, with the cookie to keep.
    In(HeaderValue),
    Page(Response),
}
impl SignIn<'_> {
    fn show(&self, app: &App, parts: &Parts, status: u16, message: Option<&str>) -> Response {
        let pre = pre_cookie(parts).map_or_else(|| b64(&random::<16>()), str::to_owned);
        let token = csrf(app, &pre, self.path);
        // Opening a mailed link signs nobody in. The button does.
        let magic = parts
            .uri
            .query()
            .and_then(|q| q.split('&').find_map(|pair| pair.strip_prefix("m=")))
            .filter(|m| {
                m.len() == 43
                    && m.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
            });
        let form = match magic {
            Some(magic) => format!(
                "<input type=\"hidden\" name=\"magic\" value=\"{magic}\"><button class=\"p\" name=\"action\" value=\"verify\">Sign in</button>"
            ),
            None => "<label class=\"f\">Your email<input class=\"t\" type=\"email\" name=\"email\" autocomplete=\"email\" inputmode=\"email\" enterkeyhint=\"send\" required maxlength=\"254\"></label><button class=\"p\" name=\"action\" value=\"email\">Send sign-in code</button>".into(),
        };
        self.wrap(app, status, message, &pre, &token, &form)
    }
    fn code(
        &self,
        app: &App,
        pre: &str,
        status: u16,
        message: Option<&str>,
        challenge: Id,
        email: &str,
    ) -> Response {
        let token = csrf(app, pre, self.path);
        let form = format!(
            "<p>If <b>{0}</b> has access, a code is on its way. It works for 10 minutes.</p><input type=\"hidden\" name=\"challenge\" value=\"{challenge}\"><label class=\"f\">Six-digit code<input class=\"t code\" name=\"otp\" inputmode=\"numeric\" autocomplete=\"one-time-code\" pattern=\"[0-9]{{6}}\" maxlength=\"6\" required autofocus></label><button class=\"p\" name=\"action\" value=\"verify\">Sign in</button><input type=\"hidden\" name=\"email\" value=\"{0}\"><button class=\"q\" name=\"action\" value=\"email\" formnovalidate>Send a new code</button>{1}",
            cut(email.trim(), 254),
            // A link would leave behind what waits here.
            if self.form.is_some() {
                "<button class=\"q\" name=\"action\" value=\"restart\" formnovalidate>Use a different email</button>".into()
            } else {
                format!(
                    "<p class=\"more\"><a href=\"{}\">Use a different email</a></p>",
                    esc(self.path)
                )
            }
        );
        self.wrap(app, status, message, pre, &token, &form)
    }
    fn wrap(
        &self,
        app: &App,
        status: u16,
        message: Option<&str>,
        pre: &str,
        token: &str,
        form: &str,
    ) -> Response {
        let (to, waiting) = self.form.unwrap_or((self.path, ""));
        let mut body = format!(
            "{LOGO}{}{}<form method=\"post\" action=\"{}\"><input type=\"hidden\" name=\"csrf\" value=\"{token}\">{waiting}{form}</form>",
            note(message),
            self.intro,
            esc(to)
        );
        if self.front {
            body.push_str(home::GET_ZACK);
        }
        let head = social(app, "Sign in to Zack");
        let card = format!("<article class=\"card\">{body}</article>");
        let mut reply = document(status, "Sign in", "", &head, &card);
        reply.headers_mut().insert(
            header::SET_COOKIE,
            auth::set_cookie(app, PRE_COOKIE, pre, 3600),
        );
        reply
    }
    /// An error that has nothing to do with what was entered. A form that waits stays on the page.
    fn unable(&self, app: &App, parts: &Parts, code: ErrorCode) -> Response {
        if self.form.is_none() {
            return failed(code);
        }
        self.show(app, parts, code.http_status(), Some(trouble(code)))
    }
    /// Handles the two sign-in steps. Success returns to the same page.
    async fn post(&self, app: &Arc<App>, parts: &Parts, form: &Form) -> Response {
        match self.step(app, parts, form).await {
            Step::In(cookie) => {
                let mut reply = redirect(self.path);
                reply.headers_mut().insert(header::SET_COOKIE, cookie);
                reply
            }
            Step::Page(page) => page,
        }
    }
    async fn step(&self, app: &Arc<App>, parts: &Parts, form: &Form) -> Step {
        let Some(pre) = pre_cookie(parts).filter(|pre| csrf_valid(app, pre, self.path, &form.csrf))
        else {
            return Step::Page(self.show(
                app,
                parts,
                403,
                Some("This page was open too long. Start again."),
            ));
        };
        Step::Page(match form.action.as_str() {
            "email" => {
                // Two taps on one form ask for one code.
                let tap = app.keys.mac(
                    "mail",
                    &[form.csrf.as_bytes(), form.email.trim().as_bytes()],
                );
                let once = Some(uuid::Builder::from_random_bytes(
                    tap[..16].try_into().expect("a 32 byte tag"),
                ));
                let once = once.map(uuid::Builder::into_uuid);
                match auth::start_login(app, parts, &form.email, None, Some(self.path), once).await
                {
                    Ok(challenge) => self.code(app, pre, 200, None, challenge, &form.email),
                    Err(ErrorCode::InvalidInput) => {
                        self.show(app, parts, 400, Some("Enter a complete email address."))
                    }
                    Err(code) => self.unable(app, parts, code),
                }
            }
            "verify" => {
                let done = match form.challenge {
                    Some(challenge) => {
                        auth::finish_code(app, parts, pre, challenge, &form.otp).await
                    }
                    // A mailed link is not typed and not repeated. It works once.
                    None => {
                        let done = auth::finish_login(app, parts, Secret::Link(&form.magic));
                        done.await.map(|(_, cookie)| cookie)
                    }
                };
                match done {
                    Ok(cookie) => return Step::In(cookie),
                    Err(ErrorCode::Unauthenticated) => match form.challenge {
                        Some(challenge) => {
                            let hint = "This code is wrong, used or expired. After five attempts you need a new one.";
                            self.code(app, pre, 401, Some(hint), challenge, &form.email)
                        }
                        None => self.show(
                            app,
                            parts,
                            401,
                            Some("This link was used or has expired. Ask for a new code."),
                        ),
                    },
                    Err(code) => match (self.form, form.challenge) {
                        // The code may still be good, so it can be sent again.
                        (Some(_), Some(challenge)) => {
                            let status = code.http_status();
                            let text = Some(trouble(code));
                            self.code(app, pre, status, text, challenge, &form.email)
                        }
                        _ => self.unable(app, parts, code),
                    },
                }
            }
            _ => self.show(app, parts, 401, Some("Sign in first. Nothing was changed.")),
        })
    }
}
/// Why somebody could not sign in who has a form waiting.
fn trouble(code: ErrorCode) -> &'static str {
    match code {
        ErrorCode::RateLimited => {
            "Too many attempts. Wait a few minutes, then sign in from here. What you typed is still on this page."
        }
        _ => {
            "Zack is not reachable right now. What you typed is still on this page. Try again in a moment."
        }
    }
}
fn pre_cookie(parts: &Parts) -> Option<&str> {
    auth::cookie(&parts.headers, PRE_COOKIE).filter(|v| {
        v.len() == 22
            && v.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    })
}
async fn sign_out(app: &App, caller: &Caller, path: &str) -> Response {
    if oauth::end_session(app, caller).await.is_err() {
        return failed(ErrorCode::Unavailable);
    }
    signed_out(app, path)
}
/// Drops the session cookie and moves on.
fn signed_out(app: &App, path: &str) -> Response {
    let mut reply = redirect(path);
    reply.headers_mut().insert(
        header::SET_COOKIE,
        auth::set_cookie(app, auth::session_cookie(app), "", 0),
    );
    // Unsent text goes with the person. Our own script does the same where this is unknown.
    reply
        .headers_mut()
        .insert("clear-site-data", HeaderValue::from_static("\"storage\""));
    reply
}
fn signed_in_as(caller: &Caller) -> String {
    format!(
        "<p class=\"fine\">Signed in as {}.</p><button class=\"q\" name=\"action\" value=\"signout\">Use another account</button>",
        cut(&caller.name, 80)
    )
}

// Device consent

struct Device {
    workspace: Id,
    id: Id,
    code: String,
    state: String,
    due: bool,
    purpose: Purpose,
    /// The request of the agents on the same computer. One decision answers both.
    agents: Option<(Id, Purpose)>,
}
async fn device(app: &App, code: &str) -> Result<Option<Device>, ErrorCode> {
    let Some(code) = oauth::normal_code(code) else {
        return Ok(None);
    };
    let mut tx = app.at_home().await?;
    let row = sqlx::query(
        "SELECT workspace_id,id,state,purpose,expires_at<=now() AS due FROM auth_challenges
         WHERE kind='device' AND verifier_digest=$1 ORDER BY created_at DESC LIMIT 1",
    )
    .bind(sha256(code.as_bytes()).as_slice())
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?;
    let Some(row) = row else {
        return Ok(None);
    };
    let purpose =
        |text: &str| serde_json::from_str::<Purpose>(text).map_err(|_| ErrorCode::Unavailable);
    let mut found = Device {
        workspace: row.get("workspace_id"),
        id: row.get("id"),
        state: row.get("state"),
        due: row.get("due"),
        purpose: purpose(row.get("purpose"))?,
        agents: None,
        code,
    };
    if let Some(with) = found.purpose.with {
        let row: Option<String> = sqlx::query_scalar(
            "SELECT purpose FROM auth_challenges WHERE workspace_id=$1 AND id=$2
             AND kind='device' AND state='pending' AND expires_at>now()",
        )
        .bind(found.workspace)
        .bind(with)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db)?;
        found.agents = row.map(|text| Ok((with, purpose(&text)?))).transpose()?;
    }
    Ok(Some(found))
}
fn device_intro(device: &Device) -> String {
    let p = &device.purpose;
    if let Some((_, agents)) = &device.agents {
        return format!(
            "<h1>Connect {0}?</h1><p>Only continue if you started this yourself. Zack shows the same code on that computer.</p><dl><dt>Code</dt><dd><code>{1}</code></dd><dt>Zack app</dt><dd>Acts as you. What you decide there counts as your decision</dd><dt>Agents</dt><dd>Act as {2}, your agent. They read and change shared issues and pages, and use only the keys you release</dd></dl>",
            cut(&p.label, 120),
            device.code,
            cut(agents.agent.as_deref().unwrap_or_default(), 120)
        );
    }
    let acts = match &p.agent {
        Some(agent) => format!("{}, your agent", cut(agent, 120)),
        None => "You. It can approve and decide in your name".into(),
    };
    let scopes: Vec<&str> = p
        .scopes
        .iter()
        .map(|scope| match scope.as_str() {
            "read" => "Read issues, pages and requests",
            "write" => "Create and change them",
            "keys" => "Ask for keys and use the ones you release",
            _ => "Read private records",
        })
        .collect();
    format!(
        "<h1>Connect {}?</h1><p>Only continue if you started this yourself and Zack shows the same code on that computer.</p><dl><dt>Code</dt><dd><code>{}</code></dd><dt>Device</dt><dd>{}</dd><dt>Acts as</dt><dd>{acts}</dd><dt>May</dt><dd>{}</dd></dl>",
        cut(&p.label, 120),
        device.code,
        cut(&p.label, 120),
        scopes.join("<br>")
    )
}
fn device_closed(device: &Device) -> Option<Response> {
    Some(match (device.state.as_str(), device.due) {
        ("consumed", _) => notice(
            200,
            "Connected",
            "That computer is connected. Go back to it, Zack goes on by itself.",
        ),
        ("denied", _) => notice(
            200,
            "Connection denied",
            "The device got no access. You can close this page.",
        ),
        (_, true) | ("expired", _) => notice(
            410,
            "This code has expired",
            "Press Sign in again in the Zack app, or run zack connect again. You get a new code.",
        ),
        ("authorized", _) => {
            let mut reply = notice(
                200,
                "Approved",
                "Go back to Zack. It continues on its own within a few seconds.",
            );
            // Until the device has picked it up. The code expires, so this ends.
            reply
                .headers_mut()
                .insert(header::REFRESH, HeaderValue::from_static("2"));
            reply
        }
        _ => return None,
    })
}
/// `wrong` is what the person typed, if anything.
fn code_form(status: u16, wrong: Option<&str>) -> Response {
    let body = format!(
        "{LOGO}{}<h1>Connect a device</h1><p>Zack shows a code while it waits, for example on a server without a browser. Type it here.</p><form method=\"get\" action=\"/connect\"><label class=\"f\">Code<input class=\"t code\" name=\"code\" autocomplete=\"off\" autocapitalize=\"characters\" spellcheck=\"false\" maxlength=\"12\" placeholder=\"BCDF-1234\" value=\"{}\" required autofocus></label><button class=\"p\">Continue</button></form><p class=\"more\"><a href=\"/download\">Get the Zack app</a></p>",
        note(wrong.map(|_| "There is no request with this code. Check it on the other device.")),
        cut(wrong.unwrap_or_default(), 12)
    );
    page(status, "Connect a device", &body)
}
async fn connect_front(request: Request) -> Response {
    let typed = request.uri().query().and_then(|q| {
        q.split('&')
            .find_map(|pair| pair.strip_prefix("code="))
            .filter(|code| !code.is_empty())
    });
    match typed {
        None => code_form(200, None),
        Some(code) => match oauth::normal_code(&code.replace(['+', ' '], "").replace("%20", "")) {
            Some(code) => redirect(&format!("/connect/{code}")),
            None => code_form(404, Some(code)),
        },
    }
}
fn unknown_code() -> Response {
    notice(
        404,
        "This code does not exist",
        "Check the code in Zack, or start the sign-in there again.",
    )
}
async fn consent(
    app: &App,
    caller: &Caller,
    device: &Device,
    status: u16,
    message: Option<&str>,
) -> Response {
    let path = format!("/connect/{}", device.code);
    let token = csrf(app, &holder(caller), &path);
    let workspace = match workspace_name(app, caller).await {
        Ok(name) => name,
        Err(code) => return failed(code),
    };
    let foreign = device.purpose.pinned && device.workspace != caller.principal.workspace;
    let private = if device.agents.is_some() {
        "<label class=\"c\"><input type=\"checkbox\" name=\"private\" value=\"1\"><span>Also let agents read my private issues and pages</span></label>"
    } else if device.purpose.agent.is_some() {
        "<label class=\"c\"><input type=\"checkbox\" name=\"private\" value=\"1\"><span>Also let it read my private issues and pages</span></label>"
    } else {
        ""
    };
    let buttons = if foreign {
        "<p>This request belongs to another workspace. Sign in with an account there.</p>".into()
    } else {
        format!(
            "{private}<button class=\"p\" name=\"action\" value=\"approve\">Approve connection</button><button name=\"action\" value=\"deny\">Deny</button>"
        )
    };
    let body = format!(
        "{LOGO}{}{}<p class=\"fine\">Workspace: {}</p><form method=\"post\" action=\"{path}\"><input type=\"hidden\" name=\"csrf\" value=\"{token}\">{buttons}{}</form>",
        note(message),
        device_intro(device),
        cut(&workspace, 80),
        signed_in_as(caller)
    );
    page(status, "Connect a device", &body)
}
async fn workspace_name(app: &App, caller: &Caller) -> Result<String, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    sqlx::query_scalar("SELECT slug FROM workspaces WHERE id=$1")
        .bind(p.workspace)
        .fetch_one(&mut *tx)
        .await
        .map_err(db)
}

/// Codes have about 30 bits. Guessing is slowed per address.
fn guess(app: &App, parts: &Parts) -> Result<(), ErrorCode> {
    auth::throttle(app, parts, "code", 120)
}
async fn connect(State(app): AppRef, Path(code): Path<String>, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        guess(&app, &parts)?;
        let Some(device) = device(&app, &code).await? else {
            return Ok(unknown_code());
        };
        if let Some(closed) = device_closed(&device) {
            return Ok(closed);
        }
        Ok(match person(&app, &parts).await? {
            Some(caller) => consent(&app, &caller, &device, 200, None).await,
            None => {
                let path = format!("/connect/{}", device.code);
                SignIn {
                    path: &path,
                    intro: &device_intro(&device),
                    front: false,
                    form: None,
                }
                .show(&app, &parts, 200, None)
            }
        })
    };
    run.await.unwrap_or_else(failed)
}
async fn connect_post(State(app): AppRef, Path(code): Path<String>, request: Request) -> Response {
    let run = async {
        let (parts, form) = submitted(&app, request).await?;
        guess(&app, &parts)?;
        let Some(device) = device(&app, &code).await? else {
            return Ok(unknown_code());
        };
        if let Some(closed) = device_closed(&device) {
            return Ok(closed);
        }
        let path = format!("/connect/{}", device.code);
        let Some(caller) = person(&app, &parts).await? else {
            let intro = device_intro(&device);
            return Ok(SignIn {
                path: &path,
                intro: &intro,
                front: false,
                form: None,
            }
            .post(&app, &parts, &form)
            .await);
        };
        if !csrf_valid(&app, &holder(&caller), &path, &form.csrf) {
            let message = "This page was open too long. Decide again.";
            return Ok(consent(&app, &caller, &device, 403, Some(message)).await);
        }
        let state = match form.action.as_str() {
            "approve" => "authorized",
            "deny" => "denied",
            "signout" => return Ok(sign_out(&app, &caller, &path).await),
            _ => return Err(ErrorCode::InvalidInput),
        };
        let p = caller.principal;
        if device.purpose.pinned && device.workspace != p.workspace {
            return Ok(consent(&app, &caller, &device, 403, None).await);
        }
        let mut tx = app.scoped(device.workspace, p.actor).await?;
        let mut changed = 0;
        let own = (device.id, device.purpose.clone());
        for (id, mut purpose) in [Some(own), device.agents.clone()].into_iter().flatten() {
            if form.private.is_some() && purpose.agent.is_some() {
                purpose.scopes.push(auth::PRIVATE.into());
            }
            // The request joins the workspace of the person who answers it.
            changed += sqlx::query(
                "UPDATE auth_challenges SET state=$3,workspace_id=$4,actor_id=$5,purpose=$6
                 WHERE workspace_id=$1 AND id=$2 AND state='pending' AND expires_at>now()",
            )
            .bind(device.workspace)
            .bind(id)
            .bind(state)
            .bind(p.workspace)
            .bind(p.actor)
            .bind(serde_json::to_string(&purpose).map_err(|_| ErrorCode::Unavailable)?)
            .execute(&mut *tx)
            .await
            .map_err(db)?
            .rows_affected();
        }
        tx.commit().await.map_err(db)?;
        tracing::info!(target: "security", workspace = %p.workspace, actor = %p.actor, state, changed, "device decision");
        // The page then shows whichever decision won.
        Ok(redirect(&path))
    };
    run.await.unwrap_or_else(failed)
}
/// The body of a form that one of our own pages sent.
async fn posted(app: &App, request: Request) -> Result<(Parts, Bytes), ErrorCode> {
    let (parts, body): (Parts, Bytes) = read(request).await.map_err(|p: Problem| p.0.code)?;
    if !auth::same_origin(app, &parts.headers) {
        return Err(ErrorCode::Forbidden);
    }
    let form = text(&parts.headers, "content-type")
        .is_some_and(|t| t.starts_with("application/x-www-form-urlencoded"));
    if !form {
        return Err(ErrorCode::InvalidInput);
    }
    Ok((parts, body))
}
async fn submitted(app: &App, request: Request) -> Result<(Parts, Form), ErrorCode> {
    let (parts, body) = posted(app, request).await?;
    let form = fields(&parts.headers, &body).await;
    // It may hold a key value or a sign-in code.
    api::clear(body);
    Ok((parts, form?))
}

// Decisions

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Ask,
    Handoff,
    Takeover,
    Approval,
    Key,
    Proposal,
}
struct Issue {
    id: Id,
    number: i64,
    title: String,
    stand: Option<Value>,
}
struct Decision {
    id: Id,
    kind: Kind,
    /// It belongs to an issue this person may not read. Nothing else is filled in then.
    withheld: bool,
    rev: i64,
    state: String,
    due: bool,
    question: String,
    context: Vec<String>,
    requester: String,
    receiver: Option<String>,
    machine: Option<String>,
    issue: Option<Issue>,
    keys: Vec<String>,
    minutes: Option<u16>,
    target: Option<Target>,
    options: Vec<String>,
    recommended: Option<String>,
    changes: Vec<(String, String, String)>,
    /// A change to something this person cannot read, or that is gone.
    unseen: bool,
    /// The record moved on since the change was suggested. Core would refuse it.
    stale: bool,
    /// What a question was answered with.
    said: Option<String>,
    expires: Option<Time>,
    /// After this one is closed: where the next waits, its question and how many there are.
    next: Option<(String, String, i64)>,
}
/// What the card shows of each value, of the list, and of all values together.
const VALUE: usize = 600;
const FIELDS: usize = 20;
const VALUES: usize = 4_500;
const TOO_LARGE: &str =
    "This is too long for one card. Read all of it, the buttons are at the end.";
const STALE: &str = "This changed after the suggestion was made, so it cannot be approved any more. Reject it and ask for a new one.";
const UNSEEN: &str =
    "The current version is not available to you, so this cannot be approved here.";

impl Decision {
    /// The changes that fit on the card, escaped, and whether that is all of them in
    /// full. Nobody approves a change from a card that shows only a part of it.
    fn shown(&self) -> (Vec<[String; 3]>, bool) {
        let mut left = VALUES;
        let mut whole = !self.unseen;
        let mut rows = vec![];
        for (name, before, after) in &self.changes {
            let row = [cut(name, 40), cut(before, VALUE), cut(after, VALUE)];
            let size: usize = row.iter().map(String::len).sum();
            if rows.len() == FIELDS || size > left {
                whole = false;
                break;
            }
            left -= size;
            whole &= name.chars().count() <= 40
                && [before, after]
                    .iter()
                    .all(|v| v.chars().count() <= VALUE && !v.contains(unprintable));
            rows.push(row);
        }
        (rows, whole)
    }
    /// The keys that fit on the card, as markup, and how many those are.
    fn listed(&self) -> (String, usize) {
        let mut out = String::new();
        for (n, key) in self.keys.iter().enumerate() {
            let (collection, name) = key.split_once('/').unwrap_or(("", key));
            let piece = format!(
                "<code>{}</code><span class=\"fine\">{}, the value stays in the vault</span>",
                fit(name, 200),
                fit(collection, 100)
            );
            if !fits(name, 200) || !fits(collection, 100) || out.len() + piece.len() > 2_400 {
                return (out, n);
            }
            out.push_str(&piece);
        }
        (out, self.keys.len())
    }
    /// Whether the card has all of it: question, reasons, keys, answers and changes. This is
    /// the one place that says so, for the page and for what it sends.
    fn whole(&self) -> bool {
        fits(&self.question, QUESTION)
            && self.context.iter().all(|text| fits(text, REASON))
            && self.listed().1 == self.keys.len()
            && answers(self, false).whole
            && (self.unseen || self.shown().1)
    }
    /// Why nothing may happen from here. `read` says that all of this version was opened.
    fn blocked(&self, read: bool) -> Option<&'static str> {
        if self.unseen {
            Some(UNSEEN)
        } else if self.stale {
            Some(STALE)
        } else {
            (!read && !self.whole()).then_some(TOO_LARGE)
        }
    }
    fn open(&self) -> bool {
        let live = match self.kind {
            Kind::Handoff => self.state == "pending_release",
            Kind::Ask => matches!(self.state.as_str(), "pending" | "fallback"),
            _ => self.state == "pending",
        };
        // An answer after the fallback is still welcome.
        live && (!self.due || self.state == "fallback")
    }
    /// Whether it ended the way that was asked for.
    fn agreed(&self) -> bool {
        matches!(
            self.state.as_str(),
            "released" | "answered" | "delivered" | "approved" | "accepted"
        )
    }
    fn outcome(&self) -> &'static str {
        match self.state.as_str() {
            _ if self.due && matches!(self.state.as_str(), "pending" | "pending_release") => {
                "The deadline has passed."
            }
            "released" => "You released this work.",
            "answered" => "This is answered.",
            "delivered" => "This work was delivered.",
            "approved" | "accepted" => "This was approved.",
            "rejected" => "This was rejected.",
            "expired" => "The deadline has passed.",
            "withdrawn" => "The request was withdrawn.",
            "revoked" => "The access was revoked.",
            "open" => "Nobody has picked this up yet.",
            _ => "There is nothing left to decide.",
        }
    }
}
fn line(value: &Value) -> String {
    match value {
        Value::Null => "empty".into(),
        Value::String(s) if s.is_empty() => "empty".into(),
        Value::Array(items) if items.is_empty() => "empty".into(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}
// The inbox lists a decision under the question its card asks.
const APPROVAL_QUESTION: &str = "Approve this change?";
fn release_question(receiver: &str) -> String {
    format!("Release the work to {receiver}?")
}
fn key_question(receiver: &str, keys: usize) -> String {
    let noun = if keys == 1 { "key" } else { "keys" };
    format!("Give {receiver} {keys} {noun}?")
}
fn proposal_question(op: &str, title: &str) -> String {
    match op {
        "issue.create" => format!("Create the issue “{title}”?"),
        "issue.update" if title.is_empty() => "Change this issue?".into(),
        "issue.update" => format!("Change “{title}”?"),
        _ => format!("Publish the page “{title}”?"),
    }
}
async fn actor_name(tx: &mut Tx<'_>, workspace: Id, id: Id) -> Result<String, ErrorCode> {
    sqlx::query_scalar("SELECT name FROM actors WHERE workspace_id=$1 AND id=$2")
        .bind(workspace)
        .bind(id)
        .fetch_one(&mut **tx)
        .await
        .map_err(db)
}

/// The handoff that decides about a key request, while one is waiting.
async fn deciding_handoff(app: &App, caller: &Caller, key: Id) -> Result<Option<Id>, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    sqlx::query_scalar(
        "SELECT id FROM requests WHERE workspace_id=$1 AND key_batch_id=$2 AND id<>$2
         AND kind='handoff' AND state IN ('open','pending_release') LIMIT 1",
    )
    .bind(p.workspace)
    .bind(key)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)
}

/// Loads what this person may decide. Everything else is `None`, whether it is
/// missing, foreign or addressed to somebody else. Core checks again on POST.
///
/// The text of a request is as private as its issue, by the rule Core projects requests
/// with. The same statement decides that and reads the text, so hidden text never leaves
/// the database. Whoever approves keys sees those in any case, only without the issue.
async fn decision(app: &App, caller: &Caller, id: Id) -> Result<Option<Decision>, ErrorCode> {
    let (workspace, me) = (caller.principal.workspace, caller.principal.actor);
    let mut tx = app.scoped(workspace, me).await?;
    let viewer = Viewer::load(&mut tx, caller.principal).await?;
    let row = sqlx::query(&format!(
        "SELECT r.id,r.kind,r.rev,r.state,r.deadline,r.requester_id,r.issue_id,r.claimed_by,
                r.target_id,coalesce(r.key_batch_id,b.id) AS batch,coalesce(r.deadline<=now(),false) AS due,
                hidden.issue AND r.kind<>'key' AS withheld,
                CASE WHEN hidden.issue THEN '{{}}'::jsonb ELSE r.body END AS body,
                CASE WHEN NOT hidden.issue AND r.kind='ask' THEN r.outcome->>'text' END AS said
         FROM requests r
         CROSS JOIN LATERAL (SELECT r.issue_id IS NOT NULL AND {standing}=2 AS issue) hidden
         LEFT JOIN key_batches b ON b.workspace_id=r.workspace_id AND b.id=r.id
         LEFT JOIN actors receiver ON receiver.workspace_id=r.workspace_id
           AND receiver.id=coalesce(r.claimed_by,r.target_id)
         WHERE r.workspace_id=$1 AND r.id=$5 AND r.archived_at IS NULL
           AND (r.target_id=$2 OR (r.kind='handoff' AND $2 IN (receiver.id,receiver.owner_id)))",
        standing = standing_sql("'issue'", "r.issue_id")
    ))
    .bind(workspace)
    .bind(me)
    .bind(viewer.owner)
    .bind(viewer.delegated)
    .bind(id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?;
    let Some(row) = row else {
        let Some((mut found, draft)) = proposal(&mut tx, &viewer, id).await? else {
            return Ok(None);
        };
        drop(tx);
        compare(app, caller, &mut found, draft).await?;
        return Ok(Some(found));
    };
    let body: Value = row.get("body");
    let field = |name: &str| body[name].as_str().map(str::to_owned);
    let kind = match row.get("kind") {
        "ask" => Kind::Ask,
        "handoff" => Kind::Handoff,
        "takeover" => Kind::Takeover,
        "approval" => Kind::Approval,
        "key" => Kind::Key,
        _ => return Ok(None),
    };
    let requester = actor_name(&mut tx, workspace, row.get("requester_id")).await?;
    let worker: Option<Id> = row
        .get::<Option<Id>, _>("claimed_by")
        .or(row.get("target_id"));
    let mut found = Decision {
        id,
        kind,
        withheld: row.get("withheld"),
        rev: row.get("rev"),
        state: row.get("state"),
        due: row.get("due"),
        question: String::new(),
        context: vec![],
        requester,
        receiver: None,
        machine: None,
        issue: None,
        keys: vec![],
        minutes: None,
        target: None,
        options: vec![],
        recommended: field("recommended"),
        changes: vec![],
        unseen: false,
        stale: false,
        said: row.get("said"),
        expires: row.get("deadline"),
        next: None,
    };
    if found.withheld {
        return Ok(Some(found));
    }
    // Past its deadline an ask with a fallback stays answerable, even before the sweep.
    if kind == Kind::Ask && found.due && found.state == "pending" && field("fallback").is_some() {
        found.state = "fallback".into();
    }
    if let (Kind::Handoff, Some(worker)) = (kind, worker) {
        found.receiver = Some(actor_name(&mut tx, workspace, worker).await?);
    }
    if let Some(batch) = row.get::<Option<Id>, _>("batch") {
        let batch = sqlx::query(&format!(
            "SELECT b.rev,b.refs,b.minutes,b.issue_id,CASE WHEN b.issue_id IS NOT NULL AND {standing}=2 THEN 'For a private issue' ELSE b.reason END AS reason,
                    b.target_actor_id,b.target_connection_id,
                    a.name,c.device_label
             FROM key_batches b JOIN actors a ON a.workspace_id=b.workspace_id AND a.id=b.target_actor_id
             JOIN connections c ON c.workspace_id=b.workspace_id AND c.id=b.target_connection_id
             WHERE b.workspace_id=$1 AND b.id=$5",
        standing = standing_sql("'issue'", "b.issue_id")
        ))
        .bind(workspace)
        .bind(me)
        .bind(viewer.owner)
        .bind(viewer.delegated)
        .bind(batch)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db)?;
        if let Some(batch) = batch {
            // References only. No value is ever loaded for this page.
            found.keys = batch
                .get::<Value, _>("refs")
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|r| r["ref"].as_str().map(str::to_owned))
                .collect();
            found.minutes = u16::try_from(batch.get::<i32, _>("minutes")).ok();
            found.target = Some(Target {
                actor: batch.get("target_actor_id"),
                connection: batch.get("target_connection_id"),
            });
            found.machine = Some(batch.get("device_label"));
            if kind == Kind::Key {
                // key.grant compares against the batch, not its request row.
                found.rev = batch.get("rev");
                found.receiver = Some(batch.get("name"));
                found.context.push(batch.get("reason"));
            }
        }
    }
    let receiver = found.receiver.clone().unwrap_or_default();
    match kind {
        Kind::Ask => {
            found.question = field("question").unwrap_or_default();
            found.options = body["options"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|o| o.as_str().map(str::to_owned))
                .collect();
            if let Some(fallback) = field("fallback") {
                found.context.push(format!("Without an answer: {fallback}"));
            }
        }
        Kind::Handoff => {
            found.question = release_question(&receiver);
            found
                .context
                .extend(["need", "reason"].iter().filter_map(|n| field(n)));
            if let Some(success) = field("success") {
                found.context.push(format!("Finished when: {success}"));
            }
            if found.keys.is_empty() && body["_key_batch"].is_object() {
                let lost =
                    "The requested keys changed since. You can release the work without them.";
                found.context.push(lost.into());
            }
        }
        Kind::Takeover => {
            found.question = field("instruction").unwrap_or_default();
            found
                .context
                .extend(field("where").map(|w| format!("Where: {w}")));
        }
        Kind::Approval => {
            found.question = APPROVAL_QUESTION.into();
            for change in body["changes"].as_array().into_iter().flatten() {
                found.changes.push((
                    decide::label(&line(&change["field"])),
                    line(&change["before"]),
                    line(&change["after"]),
                ));
            }
        }
        Kind::Key => {
            found.question = key_question(&receiver, found.keys.len());
        }
        Kind::Proposal => {}
    }
    if let Some(issue) = row.get("issue_id") {
        found.issue = visible_issue(&mut tx, &viewer, issue).await?;
    }
    Ok(Some(found))
}
/// A private issue stays off the card unless this person may read it.
async fn visible_issue(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    id: Id,
) -> Result<Option<Issue>, ErrorCode> {
    let row = sqlx::query(&format!(
        "SELECT i.number,i.title,i.stand FROM issues i
         WHERE i.workspace_id=$1 AND i.id=$5 AND i.archived_at IS NULL AND {open}",
        open = open_sql("'issue'", "i.id")
    ))
    .bind(viewer.workspace)
    .bind(viewer.actor)
    .bind(viewer.owner)
    .bind(viewer.delegated)
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    Ok(row.map(|r| Issue {
        id,
        number: r.get("number"),
        title: r.get("title"),
        stand: r.get("stand"),
    }))
}
/// A read through Core, which decides what this person may see.
async fn fetch(app: &App, caller: &Caller, input: Input) -> Result<Value, ErrorCode> {
    let op = operation(input.name()).ok_or(ErrorCode::Unavailable)?;
    let deadline = Deadline::now() + DEADLINE;
    match api::run(
        app,
        caller,
        op,
        input,
        None,
        deadline,
        api::Source::Rest(None),
    )
    .await?
    {
        api::Reply {
            data: Output::Public(value),
            ..
        } => Ok(value),
        _ => Err(ErrorCode::Unavailable),
    }
}
/// What a proposal would write, and the record it would change.
struct Draft {
    fields: Value,
    target: Option<Input>,
    /// The revision it was written against.
    base: i64,
    /// A page is saved whole, so a project it leaves out is cleared.
    replaces: bool,
}
/// Puts the current values next to the proposed ones. The reads check access. Core
/// rejects an approval once the record moved past the revision of the proposal.
async fn compare(
    app: &App,
    caller: &Caller,
    found: &mut Decision,
    draft: Draft,
) -> Result<(), ErrorCode> {
    let mut current = Value::Null;
    let update = draft.target.is_some() && found.open();
    if let Some(input) = draft.target.filter(|_| update) {
        match fetch(app, caller, input).await {
            Ok(value) => {
                found.stale = value["rev"].as_str() != Some(&draft.base.to_string());
                current = value;
            }
            Err(ErrorCode::NotFound) => found.unseen = true,
            Err(code) => return Err(code),
        }
    }
    let update = update && !found.unseen;
    let mut after = draft.fields;
    if update && draft.replaces && after.get("project").is_none() {
        after["project"] = Value::Null;
    }
    for (name, after) in after.as_object().into_iter().flatten() {
        if matches!(name.as_str(), "id" | "expected" | "evidence") {
            continue;
        }
        let (before, after) = (line(&current[name]), line(after));
        // `renew_backlog` is an instruction and has no current value.
        if !update || name == "renew_backlog" {
            found
                .changes
                .push((decide::label(name), String::new(), after));
        } else if before != after {
            found.changes.push((decide::label(name), before, after));
        }
    }
    Ok(())
}
async fn proposal(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    id: Id,
) -> Result<Option<(Decision, Draft)>, ErrorCode> {
    let row = sqlx::query(
        "SELECT p.*,p.expires_at<=now() AS due,a.name AS author FROM proposals p
         JOIN actors a ON a.workspace_id=p.workspace_id AND a.id=p.author_id
         WHERE p.workspace_id=$1 AND p.id=$2 AND p.reviewer_id=$3 AND p.archived_at IS NULL",
    )
    .bind(viewer.workspace)
    .bind(id)
    .bind(viewer.actor)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let Some(row) = row else { return Ok(None) };
    let input: Value = row.get("frozen_input");
    let op: &str = row.get("op");
    let fields = match op {
        "issue.create" => &input["fields"],
        "issue.update" => &input["patch"],
        _ => &input,
    };
    let title = fields["title"].as_str().unwrap_or_default().to_owned();
    let mut context = vec![];
    // Core decides about the reason as it does for every other reader of the proposal.
    let evidence: Option<Value> = row.get("evidence");
    let mut evidence: Option<Proof> = evidence
        .map(serde_json::from_value)
        .transpose()
        .map_err(|_| ErrorCode::Unavailable)?;
    redact(tx, viewer, &mut evidence).await?;
    if let Some(proof) = evidence {
        context.push(format!("Reason given: {}", proof.note));
    }
    let issue = if op == "issue.update" {
        visible_issue(tx, viewer, row.get("target_id")).await?
    } else {
        None
    };
    // An update is named after the issue as it is, not after a title it suggests.
    let title = match &issue {
        Some(issue) => issue.title.clone(),
        None if op == "issue.update" => String::new(),
        None => title,
    };
    let object = |kind: &str| Ref::Object {
        kind: kind.into(),
        id: row.get("target_id"),
    };
    let target = match op {
        "issue.create" => None,
        "issue.update" => Some(Input::IssueGet(Box::new(IssueGetInput {
            r#ref: object("issue"),
            limit: Some(1),
            cursor: None,
        }))),
        _ if row.get::<i64, _>("base_rev") == 0 => None,
        _ => Some(Input::PageGet(Box::new(PageGetInput {
            r#ref: object("page"),
            version: None,
        }))),
    };
    let draft = Draft {
        fields: fields.clone(),
        target,
        base: row.get("base_rev"),
        replaces: op == "page.save",
    };
    let found = Decision {
        id,
        kind: Kind::Proposal,
        withheld: false,
        rev: row.get("rev"),
        state: row.get("state"),
        due: row.get("due"),
        question: proposal_question(op, &title),
        context,
        requester: row.get("author"),
        receiver: None,
        machine: None,
        issue,
        keys: vec![],
        minutes: None,
        target: None,
        options: vec![],
        recommended: None,
        changes: vec![],
        unseen: false,
        stale: false,
        said: None,
        expires: row.get("expires_at"),
        next: None,
    };
    Ok(Some((found, draft)))
}

const LEASES: [(u16, &str); 5] = [
    (15, "15m"),
    (30, "30m"),
    (60, "1h"),
    (480, "8h"),
    (1440, "24h"),
];

/// Everything this person may know about a request on an issue that is hidden from them.
/// `typed` is an answer that was on its way.
fn withheld(status: u16, typed: &str) -> Response {
    let title = "This belongs to a private issue";
    let body = format!(
        "<h1>{title}</h1><p>You cannot read that issue, so this request is not shown and cannot be decided here. Nothing was changed.</p>{}{BACK}",
        unsent(typed)
    );
    page(status, title, &body)
}
/// Bytes of markup for the question, one line of context and one answer to pick.
const QUESTION: usize = 1_600;
const REASON: usize = 800;
const ANSWER: usize = 700;
const ANSWERS: usize = 3_000;

/// What somebody typed for a card that cannot take it, to copy.
fn unsent(typed: &str) -> String {
    if typed.trim().is_empty() {
        return String::new();
    }
    format!(
        "<label class=\"f\">Your answer was not sent. You can copy it.<textarea class=\"t\" rows=\"4\" readonly>\n{}</textarea></label>",
        long::typed(typed)
    )
}
/// The question first, then what helps to decide, then the buttons where a thumb rests.
/// `typed` is an answer that did not arrive.
fn card(
    app: &App,
    caller: &Caller,
    d: &Decision,
    status: u16,
    message: Option<&str>,
    typed: &str,
) -> Response {
    if d.withheld {
        return withheld(status, typed);
    }
    let mut out = note(message);
    let why = match d.kind {
        Kind::Handoff => "hands over",
        Kind::Key => "asks for keys",
        Kind::Proposal => "suggests",
        _ => "asks",
    };
    let _ = write!(
        out,
        "<div class=\"top\"><b>{}</b><span>{why}</span>",
        fit(&d.requester, 160)
    );
    if let Some(issue) = &d.issue {
        let _ = write!(
            out,
            "<a class=\"chip\" href=\"/issues/{}\">Z-{} {}</a>",
            issue.id,
            issue.number,
            fit(&issue.title, 120)
        );
    }
    // A heading of many lines is hard to read. The first sentence asks, the rest explains.
    let (asked, more) = decide::sentence(&d.question);
    let asked = fit(asked, QUESTION);
    let _ = write!(out, "</div><h1>{asked}</h1>");
    if !more.is_empty() {
        let more = fit(more, QUESTION.saturating_sub(asked.len()));
        let _ = write!(out, "<p class=\"wrap\">{more}</p>");
    }
    for text in &d.context {
        let _ = write!(out, "<p>{}</p>", fit(text, REASON));
    }
    if let Some(receiver) = d.receiver.as_ref().filter(|r| **r != d.requester) {
        let _ = write!(
            out,
            "<div class=\"route\"><b>{}</b><span>to</span><b>{}</b>",
            fit(&d.requester, 160),
            fit(receiver, 160)
        );
        // Many agents are named after their machine. Once is enough then.
        if let Some(machine) = d.machine.as_ref().filter(|m| *m != receiver) {
            let _ = write!(out, "<span>on {}</span>", fit(machine, 160));
        }
        out.push_str("</div>");
    } else if let Some(machine) = &d.machine {
        let _ = write!(out, "<p>For use on {}</p>", fit(machine, 160));
    }
    let mut rows = String::new();
    if !d.keys.is_empty() {
        let (keys, shown) = d.listed();
        let _ = write!(rows, "<dt>Keys</dt><dd>{keys}");
        if d.keys.len() > shown {
            let _ = write!(rows, "<p>and {} more</p>", d.keys.len() - shown);
        }
        rows.push_str("</dd>");
    }
    let stand = d.issue.as_ref().and_then(|i| i.stand.as_ref());
    for (label, name) in [("Done", "done"), ("Next", "next")] {
        if let Some(text) = stand
            .and_then(|s| s[name].as_str())
            .filter(|s| !s.is_empty())
        {
            let _ = write!(rows, "<dt>{label}</dt><dd>{}</dd>", fit(text, 500));
        }
    }
    let (shown, all) = d.shown();
    // Both versions of a long text help nobody. The lines that change do.
    let large = !all && d.blocked(true).is_none();
    for [name, before, after] in shown.iter().filter(|_| !large) {
        let _ = write!(rows, "<dt>{name}</dt><dd>");
        if !before.is_empty() {
            let _ = write!(rows, "<span class=\"fine\">{before} becomes</span> ");
        }
        let _ = write!(rows, "{after}</dd>");
    }
    if !large && d.changes.len() > shown.len() {
        let _ = write!(
            rows,
            "<dt>More</dt><dd>{} further fields</dd>",
            d.changes.len() - shown.len()
        );
    }
    if let (true, Some(expires)) = (d.open(), d.expires) {
        let _ = write!(
            rows,
            "<dt>Until</dt><dd>{}</dd>",
            expires.format("%b %-d, %H:%M UTC")
        );
    }
    if !rows.is_empty() {
        let _ = write!(out, "<dl>{rows}</dl>");
    }
    if large {
        out.push_str(&decide::excerpt(d));
    }
    let path = format!("/approve/{}", d.id);
    let gate = d.open() && d.blocked(false) == Some(TOO_LARGE);
    if !gate && !d.whole() {
        let _ = write!(
            out,
            "<p class=\"next\"><a href=\"{path}/all\">Read all of it</a></p>"
        );
    }
    if !d.open() {
        if let Some(said) = &d.said {
            let _ = write!(out, "<blockquote>{}</blockquote>", fit(said, 6_000));
        }
        let class = if d.agreed() { "ok" } else { "no" };
        let _ = write!(
            out,
            "<p class=\"{class}\" role=\"status\">{}</p>",
            d.outcome()
        );
        out.push_str(&unsent(typed));
        if let Some((href, question, total)) = &d.next {
            let _ = write!(
                out,
                "<div class=\"after\"><p>{} still {} for you: {question}</p><a class=\"p\" href=\"{href}\">Next decision</a></div>",
                if *total == 1 {
                    "One".into()
                } else {
                    total.to_string()
                },
                if *total == 1 { "waits" } else { "wait" },
            );
        }
        out.push_str(BACK);
        let main = format!("<article class=\"card\">{out}</article>");
        return lists::shell(status, "Decision", lists::Tab::Inbox, &main);
    }
    if gate {
        out.push_str(&unsent(typed));
    }
    out.push_str(&actions(app, caller, d, false, typed));
    let main = format!("{BACK}<article class=\"card\">{out}</article>");
    document(status, "Decision", " class=\"decide\"", "", &main)
}
/// The buttons of an open decision. `read` is for the last part of all of it: only there, or
/// on a card that shows everything, can anything be let through.
fn actions(app: &App, caller: &Caller, d: &Decision, read: bool, typed: &str) -> String {
    let path = format!("/approve/{}", d.id);
    let form = |keep: &str| {
        format!(
            "<form method=\"post\" action=\"{path}\" autocomplete=\"off\"{keep}>{}{}{}",
            form::hidden("csrf", &csrf(app, &holder(caller), &path)),
            form::hidden("by", &caller.principal.actor.to_string())
                + &form::hidden("rev", &d.rev.to_string()),
            if read {
                form::hidden(
                    "whole",
                    &csrf(app, &holder(caller), &decide::read_to_the_end(d)),
                )
            } else {
                String::new()
            }
        )
    };
    let mut out = format!("<div class=\"act\">{}", form(""));
    let blocked = d.blocked(read);
    // Only what can be let through has a time.
    if !d.keys.is_empty() && blocked.is_none() {
        // The vault accepts only the requested time for a key card. A release
        // of work may choose another one.
        let fixed = d.kind == Kind::Key;
        out.push_str("<fieldset><legend>Access ends by itself after</legend><div class=\"seg\">");
        for (minutes, label) in LEASES {
            let on = d.minutes == Some(minutes);
            let _ = write!(
                out,
                "<label><input type=\"radio\" name=\"minutes\" value=\"{minutes}\"{}{}><span>{label}</span></label>",
                if on { " checked" } else { "" },
                if fixed && !on { " disabled" } else { "" }
            );
        }
        out.push_str("</div>");
        if fixed {
            out.push_str("<p class=\"fine\">This is the time that was asked for. Another one needs a new request.</p>");
        }
        out.push_str("</fieldset>");
    }
    if let Some(reason) = blocked {
        let _ = write!(out, "<p role=\"status\">{reason}</p>");
        if reason == TOO_LARGE {
            let _ = write!(out, "<a class=\"p\" href=\"{path}/all\">Read all of it</a>");
        }
    }
    match d.kind {
        Kind::Ask if blocked.is_none() => {
            let answers = answers(d, read);
            out.push_str(&answers.html);
            // Its own form: Enter in the field must not press the first option.
            let _ = write!(
                out,
                "</form>{}<label class=\"f\">{}<small>Up to 4,000 characters</small><textarea class=\"t\" name=\"answer\" rows=\"2\">\n{}</textarea></label>",
                form(if typed.is_empty() {
                    " data-keep=\"answer\""
                } else {
                    " data-keep=\"answer\" data-sent"
                }),
                if d.options.is_empty() {
                    "Your answer"
                } else {
                    "Or answer in your own words"
                },
                long::typed(typed)
            );
            let class = if d.options.is_empty() { "p" } else { "" };
            out.push_str(&button(class, "answer", "Send answer"));
        }
        Kind::Ask => {}
        Kind::Handoff => {
            match (blocked, d.keys.len()) {
                (Some(_), _) => {}
                (None, 0) => out.push_str(&button("p", "without_key", "Release")),
                (None, keys) => {
                    let label = if keys == 1 {
                        "Release with key"
                    } else {
                        "Release with keys"
                    };
                    out.push_str(&button("p", "with_key", label));
                    out.push_str(&button("", "without_key", "Release without key"));
                }
            }
            out.push_str(&button("", "reject", "Reject"));
        }
        _ => {
            if blocked.is_none() {
                out.push_str(&button("p", "approve", "Approve"));
            }
            out.push_str(&button("", "reject", "Reject"));
        }
    }
    let _ = write!(
        out,
        "<div class=\"who\"><span>Signed in as {}</span><button class=\"q\" name=\"action\" value=\"signout\" formnovalidate>Use another account</button></div></form></div>",
        fit(&caller.name, 160)
    );
    out
}
fn button(class: &str, action: &str, label: &str) -> String {
    format!("<button class=\"{class}\" name=\"action\" value=\"{action}\">{label}</button>")
}
struct Answers {
    html: String,
    /// Every answer is there in full.
    whole: bool,
}
/// One button per offered answer. The recommended one comes first and says so. Below all of
/// the texts a few words name each answer, so that every one of them has its button.
fn answers(d: &Decision, read: bool) -> Answers {
    let (one, all) = if read {
        (160, usize::MAX)
    } else {
        (ANSWER, ANSWERS)
    };
    let mut found = Answers {
        html: String::new(),
        whole: true,
    };
    let best = |option: &String| d.recommended.as_ref() == Some(option);
    let mut order: Vec<_> = d.options.iter().enumerate().collect();
    order.sort_by_key(|(_, option)| !best(option));
    for (n, option) in order {
        let label = format!(
            "{}{}",
            fit(option, one),
            if best(option) {
                "<small>Recommended</small>"
            } else {
                ""
            }
        );
        let piece = button(
            if best(option) { "p" } else { "" },
            &format!("option:{n}"),
            &label,
        );
        found.whole &= fits(option, one);
        if !found.html.is_empty() && found.html.len() + piece.len() > all {
            found.whole = false;
            break;
        }
        found.html.push_str(&piece);
    }
    found
}

const APPROVE_INTRO: &str = "<h1>Sign in to decide</h1><p>Somebody is waiting for your decision. Details appear after you sign in.</p>";

async fn approve(State(app): AppRef, Path(id): Path<String>, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        let id: Id = id.parse().map_err(|_| ErrorCode::NotFound)?;
        let path = format!("/approve/{id}");
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(SignIn {
                path: &path,
                intro: APPROVE_INTRO,
                front: false,
                form: None,
            }
            .show(&app, &parts, 200, None));
        };
        if let Some(handoff) = deciding_handoff(&app, &caller, id).await? {
            return Ok(redirect(&format!("/approve/{handoff}")));
        }
        let mut found = decision(&app, &caller, id)
            .await?
            .ok_or(ErrorCode::NotFound)?;
        if !found.open() {
            found.next = home::next(&app, &caller).await?;
            here(|h| h.waiting = found.next.as_ref().map_or(0, |next| next.2));
        }
        Ok(card(&app, &caller, &found, 200, None, ""))
    };
    run.await.unwrap_or_else(failed)
}

/// The typed operation behind a button, or `None` for a button this card lacks.
fn command(d: &Decision, form: &Form) -> Result<Option<Input>, ErrorCode> {
    let expected = Rev::new(d.rev)?;
    let minutes = match form.minutes {
        Some(n) => Some(Minutes::try_from(n)?),
        None => d.minutes.map(Minutes::try_from).transpose()?,
    };
    let action = form.action.as_str();
    let answer = |reply: Reply| {
        Input::RequestAnswer(Box::new(RequestAnswerInput {
            id: d.id,
            expected,
            reply,
        }))
    };
    let review = match action {
        "approve" => Some(Review::Approve),
        "reject" => Some(Review::Reject),
        _ => None,
    };
    Ok(match (d.kind, action) {
        (Kind::Handoff, "with_key") if !d.keys.is_empty() => {
            Some(answer(Reply::ReleaseWithKey { minutes }))
        }
        (Kind::Handoff, "without_key") => Some(answer(Reply::ReleaseWithoutKey)),
        (Kind::Handoff | Kind::Takeover | Kind::Approval, "reject") => {
            Some(answer(Reply::Reject {}))
        }
        (Kind::Takeover | Kind::Approval, "approve") => Some(answer(Reply::Approve {})),
        (Kind::Ask, "answer") => {
            let text = form.answer.trim();
            if text.is_empty() || text.chars().count() > 4000 {
                return Err(ErrorCode::InvalidInput);
            }
            Some(answer(Reply::Answer { text: text.into() }))
        }
        (Kind::Ask, _) => action
            .strip_prefix("option:")
            .and_then(|n| d.options.get(n.parse::<usize>().ok()?))
            .map(|text| answer(Reply::Answer { text: text.clone() })),
        (Kind::Key, _) => match (review, d.target, minutes) {
            (Some(decision), Some(target), Some(minutes)) => {
                Some(Input::KeyGrant(Box::new(KeyGrantInput {
                    id: d.id,
                    expected,
                    decision,
                    target,
                    minutes,
                })))
            }
            _ => None,
        },
        (Kind::Proposal, _) => review.map(|decision| {
            Input::ProposalResolve(Box::new(ProposalResolveInput {
                id: d.id,
                expected,
                decision,
            }))
        }),
        _ => None,
    })
}

/// The first tap of this form is deciding, or has decided. Waits for what came of it, so the
/// page that follows tells the truth.
async fn first_tap(app: &App, caller: &Caller, id: Id, rev: Option<Rev>) -> Result<(), ErrorCode> {
    for _ in 0..20 {
        let now = decision(app, caller, id).await?;
        if now.is_none_or(|d| !d.open() || rev.map(Rev::get) != Some(d.rev)) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    Ok(())
}
async fn approve_post(State(app): AppRef, Path(id): Path<String>, request: Request) -> Response {
    let path = match id.parse::<Id>() {
        Ok(id) => format!("/approve/{id}"),
        Err(_) => return failed(ErrorCode::NotFound),
    };
    let (parts, form) = match submitted(&app, request).await {
        Ok(sent) => sent,
        Err(code) => return failed(code),
    };
    // What was typed comes back with every answer that did not take it.
    let entry = form::Entry {
        answer: form.answer.clone(),
        by: form.by.clone(),
        rev: form.rev.map_or(String::new(), |rev| rev.get().to_string()),
        ..form::Entry::default()
    };
    here(|h| h.typed = entry.weight());
    let (mut known, mut cookie) = (None, None);
    let done = async {
        let caller = match person(&app, &parts).await? {
            Some(caller) => caller,
            None => {
                let carried = entry.carried();
                let door = SignIn {
                    path: &path,
                    intro: APPROVE_INTRO,
                    front: false,
                    form: Some((&path, &carried)),
                };
                if entry.silent() {
                    let door = SignIn { form: None, ..door };
                    return Ok(door.post(&app, &parts, &form).await);
                }
                match form::sign_in(&app, &parts, &form, door).await? {
                    form::Entered::Page(page) => return Ok(page),
                    form::Entered::Now(caller, new) => {
                        cookie = Some(new);
                        if entry.by != caller.principal.actor.to_string() {
                            return Ok(redirect(&path));
                        }
                        caller
                    }
                }
            }
        };
        let caller = known.insert(caller);
        decide_now(&app, caller, &path, &form).await
    }
    .await;
    let mut reply = done.unwrap_or_else(|code| match code {
        code if entry.silent() => failed(code),
        code => form::spare(&app, known.as_ref(), &path, &entry, code),
    });
    if let Some(cookie) = cookie {
        reply.headers_mut().insert(header::SET_COOKIE, cookie);
    }
    reply
}
async fn decide_now(
    app: &App,
    caller: &Caller,
    path: &str,
    form: &Form,
) -> Result<Response, ErrorCode> {
    let id: Id = path
        .rsplit('/')
        .next()
        .and_then(|id| id.parse().ok())
        .ok_or(ErrorCode::NotFound)?;
    let valid = csrf_valid(app, &holder(caller), path, &form.csrf);
    if valid && form.action == "signout" {
        return Ok(sign_out(app, caller, path).await);
    }
    // One form decides once. A second tap shows what the first one did.
    let workspace = caller.principal.workspace;
    let spent = app
        .keys
        .macs("nonce", &[workspace.as_bytes(), form.csrf.as_bytes()]);
    let used = valid && auth::burned(app, workspace, &spent).await?;
    if used {
        first_tap(app, caller, id, form.rev).await?;
    } else if let Some(handoff) = deciding_handoff(app, caller, id).await? {
        return Ok(redirect(&format!("/approve/{handoff}")));
    }
    let current = decision(app, caller, id)
        .await?
        .ok_or(ErrorCode::NotFound)?;
    // Nobody decides about something that is hidden from them.
    if current.withheld {
        return Ok(withheld(403, &tidy(&form.answer)));
    }
    let typed = tidy(&form.answer);
    let again = |status, message| {
        let card = card(app, caller, &current, status, Some(message), &typed);
        Ok(card)
    };
    if used {
        // The first tap took these words, or it had none.
        let taken = typed.trim().is_empty()
            || !current.open() && current.said.as_deref() == Some(typed.trim());
        return if taken {
            Ok(redirect(path))
        } else if current.open() {
            again(
                409,
                "Your first tap did not arrive. Check the card and send it again.",
            )
        } else {
            again(
                409,
                "You already sent an answer. What you typed now was not sent.",
            )
        };
    }
    if !current.open() {
        // A reply that got lost on the way. The answer is there.
        if !typed.trim().is_empty() && current.said.as_deref() == Some(typed.trim()) {
            return Ok(redirect(path));
        }
        return again(410, "This is already closed. Your tap changed nothing.");
    }
    if form.action == "verify" {
        return again(
            200,
            "You are signed in again. Nothing was sent yet, your answer is still here.",
        );
    }
    if form.rev.map(Rev::get) != Some(current.rev) {
        return again(
            409,
            "This changed while the page was open. Here is the current version, nothing was decided.",
        );
    }
    if !valid {
        return again(
            403,
            "This page was open too long. Check the card and decide again.",
        );
    }
    let end = decide::read_to_the_end(&current);
    let read = csrf_valid(app, &holder(caller), &end, &form.whole);
    if let Some(reason) = current.blocked(read).filter(|_| form.action != "reject") {
        return again(413, reason);
    }
    if form.action == "answer" && typed.trim().chars().count() > 4_000 {
        return again(
            400,
            "Your answer is too long. It can have 4,000 characters.",
        );
    }
    let Ok(Some(input)) = command(&current, form) else {
        return again(400, "Pick an option or write an answer first.");
    };
    if !auth::burn(app, workspace, "csrf", &spent, TimeDelta::minutes(61)).await? {
        first_tap(app, caller, id, form.rev).await?;
        return Ok(redirect(path));
    }
    let key = format!("page:{}", hex::encode(sha256(form.csrf.as_bytes())));
    let Err(code) = form::send(app, caller, input, key).await else {
        return Ok(redirect(path));
    };
    let latest = decision(app, caller, id)
        .await?
        .ok_or(ErrorCode::NotFound)?;
    let message = match code {
        ErrorCode::StaleRevision => {
            "This changed while you decided. Here is the current version, nothing was decided."
        }
        ErrorCode::KeyChanged => {
            "A key was replaced since this request. Reject it and ask for a new one."
        }
        ErrorCode::TargetMismatch => {
            "The device that asked is no longer connected. Nothing was released."
        }
        ErrorCode::Forbidden | ErrorCode::NotFound => {
            "You may not decide this. Nothing was changed."
        }
        ErrorCode::Expired | ErrorCode::InvalidTransition | ErrorCode::Consumed => {
            "This is already closed. Your tap changed nothing."
        }
        ErrorCode::InvalidInput => "Zack did not accept this choice. Nothing was changed.",
        _ => "Zack could not save the decision. Try again.",
    };
    let status = code.http_status();
    Ok(card(app, caller, &latest, status, Some(message), &typed))
}

// Download and setup

/// The computer a page is read on. A guess, so every page links the others.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Machine {
    Mac,
    Linux,
    Windows,
    Phone,
    Unknown,
}
impl Machine {
    /// `?for=` wins over what the browser says about itself.
    fn of(parts: &Parts) -> Self {
        let asked = parts
            .uri
            .query()
            .and_then(|q| q.split('&').find_map(|pair| pair.strip_prefix("for=")));
        match asked {
            Some("mac") => return Self::Mac,
            Some("linux") => return Self::Linux,
            Some("windows") => return Self::Windows,
            _ => {}
        }
        let agent = text(&parts.headers, "user-agent").unwrap_or_default();
        let has = |word: &str| agent.contains(word);
        if has("iPhone") || has("iPad") || has("Android") || has("Mobile") {
            Self::Phone
        } else if has("Macintosh") {
            Self::Mac
        } else if has("Windows") {
            Self::Windows
        } else if has("Linux") {
            Self::Linux
        } else {
            Self::Unknown
        }
    }
}
/// The files of a release that a person may want to fetch by hand. The names are fixed and
/// carry no version. `install.sh` picks its own.
const FILES: [(&str, &str); 7] = [
    ("Mac app, disk image", "Zack.dmg"),
    ("Mac app, archive", "Zack-macos.zip"),
    ("Linux app, AppImage", "Zack-linux-x64.AppImage"),
    ("Linux app, archive", "Zack-linux-x64.tar.gz"),
    ("Command, Mac with Apple chip", "zack-aarch64-apple-darwin"),
    ("Command, Mac with Intel chip", "zack-x86_64-apple-darwin"),
    ("Command, Linux", "zack-x86_64-unknown-linux-gnu"),
];
/// Both settings together. A download without a pinned key is not offered.
fn release(app: &App) -> Option<(String, String)> {
    let base = app
        .config
        .release_base_url
        .as_deref()?
        .trim_end_matches('/');
    let key = app
        .config
        .release_public_key
        .as_deref()?
        .trim()
        .replace("\\n", "\n");
    let plain = |s: &str| {
        s.bytes()
            .all(|b| b.is_ascii_graphic() && !b"'\"\\$`<>".contains(&b))
    };
    let pem = key.starts_with("-----BEGIN PUBLIC KEY-----")
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+/=- \n".contains(&b));
    (base.starts_with("https://") && plain(base) && pem).then(|| (base.to_owned(), key))
}
/// What a link preview shows. Only for pages that anybody may open.
fn social(app: &App, title: &str) -> String {
    format!(
        "<meta property=\"og:title\" content=\"{}\"><meta property=\"og:description\" content=\"Where your team and your agents wait for each other less.\"><meta property=\"og:image\" content=\"{}/icon-512.png\">",
        esc(title),
        esc(&app.core.public_origin)
    )
}
async fn download(State(app): AppRef, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let machine = Machine::of(&parts);
    let origin = esc(&app.core.public_origin);
    let line = format!("<pre class=\"line\">curl -fsSL {origin}/install.sh | sh</pre>");
    let signs = "<p>Then your browser opens. Approve once, and the app, the <code>zack</code> command and the agents on this computer are connected.</p>";
    let release = release(&app);
    let base = release.as_ref().map(|(base, _)| esc(base));
    let button = |file: &str, label: &str| {
        let base = base.as_deref().unwrap_or_default();
        format!("<a class=\"p\" href=\"{base}/{file}\">{label}</a>")
    };
    // These files know no server. `install.sh` writes down the one it came from.
    let address = format!(
        "<p>Zack asks for the address of your server. Enter this one and press Sign in.</p><pre class=\"line\">{origin}</pre>"
    );
    let windows = "<p>Zack for Windows comes with the next version. Until then you can <a href=\"/\">read and decide in the browser</a>.</p>";
    let main = match (machine, &base) {
        (Machine::Windows, _) => format!("<h1>Get Zack for Windows</h1>{windows}"),
        (Machine::Phone, _) => format!(
            "<h1>Zack runs on your computer</h1><p>Open <b>{origin}/download</b> there. On this phone you can already decide what waits for you.</p><a class=\"p\" href=\"/\">Open your inbox</a>"
        ),
        (_, None) => format!(
            "<h1>Get Zack</h1><p>This server has no signed release yet. Build the command from the source checkout, then connect it.</p><pre>cargo install --locked --path crates/zack-cli</pre><pre class=\"line\">zack connect --url {origin}</pre>"
        ),
        (Machine::Mac, _) if app.config.release_notarized => format!(
            "<h1>Get Zack for Mac</h1><p>Drag Zack to Applications and open it.</p>{}{address}<details><summary>Install with one command</summary>{line}{signs}</details>",
            button("Zack.dmg", "Download for Mac")
        ),
        (Machine::Mac, _) => format!(
            "<h1>Get Zack for Mac</h1><p>Open Terminal, paste this line and press Return. Zack installs itself and opens.</p>{line}{signs}"
        ),
        (Machine::Linux, _) => format!(
            "<h1>Get Zack for Linux</h1><p>Paste this line into a terminal. Zack installs itself for your user and opens. On a server it installs the command only.</p>{line}{signs}"
        ),
        (Machine::Unknown, _) => format!(
            "<h1>Get Zack</h1><p>On Mac or Linux, paste this line into a terminal.</p>{line}{signs}{windows}"
        ),
    };
    let mut body = format!("{LOGO}{main}");
    if let Some(base) = &base {
        let others = [
            (Machine::Mac, "mac", "Mac"),
            (Machine::Linux, "linux", "Linux"),
            (Machine::Windows, "windows", "Windows"),
        ];
        body.push_str("<p class=\"more\"><span>Other computers</span>");
        for (other, name, label) in others {
            if other != machine {
                let _ = write!(body, "<a href=\"/download?for={name}\">{label}</a>");
            }
        }
        body.push_str("</p><details><summary>All files</summary><ul class=\"files\">");
        for (label, file) in FILES {
            let _ = write!(body, "<li><a href=\"{base}/{file}\">{label}</a></li>");
        }
        let _ = write!(
            body,
            "<li><a href=\"{base}/SHA256SUMS\">Checksums</a></li><li><a href=\"{base}/SHA256SUMS.sig\">Signature of the checksums</a></li></ul><p class=\"fine\">The command above checks the signature before it installs anything. To remove Zack again:</p><pre class=\"line\">curl -fsSL {origin}/install.sh | sh -s -- --uninstall</pre></details>"
        );
    }
    body.push_str(BACK);
    let card = format!("<article class=\"card\">{body}</article>");
    document(200, "Download", "", &social(&app, "Get Zack"), &card)
}
fn plain(kind: &'static str, body: String) -> Response {
    (
        [
            (header::CONTENT_TYPE, kind),
            (header::CACHE_CONTROL, "no-store"),
        ],
        body,
    )
        .into_response()
}
async fn setup(State(app): AppRef) -> Response {
    let origin = &app.core.public_origin;
    let install = if release(&app).is_some() {
        format!("curl -fsSL {origin}/install.sh | sh")
    } else {
        format!(
            "cargo install --locked --path crates/zack-cli   # in the source checkout\nzack connect --url {origin}"
        )
    };
    plain(
        "text/markdown; charset=utf-8",
        format!(
            "# Set up Zack\n\nRun this once per computer. It installs Zack, prints a link and waits.\n\n```sh\n{install}\n```\n\nA person opens the link on any device, compares the code and approves. Then the\ncommand connects the coding agents it finds and ends. There is nothing to paste\nback.\n\nThe `zack` command is already there, or an agent lost its connection:\n\n```sh\nzack connect --url {origin}\n```\n\nIt is safe to run again. It repairs what is missing, replaces entries of Zack v1\nand leaves everything else as it is. `zack doctor` checks and repairs without a\nnew sign-in.\n\nAn agent that cannot open a browser shows the link and the code to its person\nand keeps waiting. Never paste a token or key value into a chat, an issue or a\nconfig file. A person adds a key at {origin}/keys. An agent that may\nwrite to a collection runs `zack keys set collection/NAME`, which reads it\nwithout echo.\n"
        ),
    )
}
/// The release key in the form `ssh-keygen` reads. A Mac has that, but no OpenSSL that knows Ed25519.
fn ssh_key(pem: &str) -> Option<String> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let body: String = pem.lines().filter(|l| !l.starts_with("-----")).collect();
    let der = STANDARD.decode(body.trim()).ok()?;
    // SubjectPublicKeyInfo of Ed25519: a fixed head, then the key.
    let key = der.strip_prefix(b"\x30\x2a\x30\x05\x06\x03\x2b\x65\x70\x03\x21\x00")?;
    let mut blob = b"\0\0\0\x0bssh-ed25519\0\0\0\x20".to_vec();
    blob.extend(key);
    (key.len() == 32).then(|| format!("ssh-ed25519 {}", STANDARD.encode(blob)))
}
async fn install(State(app): AppRef) -> Response {
    let (base, key) = release(&app).unwrap_or_default();
    let script = include_str!("install.sh")
        .replace("@BASE@", &base)
        .replace("@KEY@", &key)
        .replace("@SSH_KEY@", &ssh_key(&key).unwrap_or_default())
        .replace("@ORIGIN@", &app.core.public_origin);
    plain("text/x-shellscript; charset=utf-8", script)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_escaped_and_cut() {
        assert_eq!(
            esc("<b a='1'>&\u{202E}\u{7}"),
            "&lt;b a=&#39;1&#39;&gt;&amp; "
        );
        assert_eq!(cut("ééé", 2), "éé…");
        assert_eq!(cut("<<", 2), "&lt;&lt;");
    }
    #[test]
    fn buttons_map_to_typed_input() {
        let mut d = Decision {
            id: Id::new_v4(),
            kind: Kind::Handoff,
            withheld: false,
            rev: 3,
            state: "pending_release".into(),
            due: false,
            question: String::new(),
            context: vec![],
            requester: String::new(),
            receiver: None,
            machine: None,
            issue: None,
            keys: vec!["pay/KEY".into()],
            minutes: Some(60),
            target: None,
            options: vec!["Yes".into()],
            recommended: None,
            changes: vec![],
            unseen: false,
            stale: false,
            said: None,
            expires: None,
            next: None,
        };
        let press = |d: &Decision, action: &str, minutes| {
            command(
                d,
                &Form {
                    action: action.into(),
                    minutes,
                    ..Form::default()
                },
            )
        };
        assert!(
            matches!(press(&d, "with_key", Some(480)), Ok(Some(Input::RequestAnswer(v)))
            if v.reply == Reply::ReleaseWithKey { minutes: Some(Minutes::EightHours) } && v.expected.get() == 3)
        );
        assert!(press(&d, "with_key", Some(7)).is_err());
        assert!(matches!(press(&d, "approve", None), Ok(None)));
        d.keys.clear();
        assert!(matches!(press(&d, "with_key", None), Ok(None)));
        d.kind = Kind::Ask;
        assert!(matches!(press(&d, "option:0", None), Ok(Some(_))));
        assert!(matches!(press(&d, "option:1", None), Ok(None)));
        assert!(press(&d, "answer", None).is_err());
        d.kind = Kind::Key;
        // Without a target there is nothing to grant.
        assert!(matches!(press(&d, "approve", None), Ok(None)));

        // Only a change that is shown in full can be approved.
        d.kind = Kind::Proposal;
        let change = |n: usize, after: &str| vec![("body".into(), "a".into(), after.into()); n];
        for (n, after, open) in [
            (1, "x".repeat(VALUE), true),
            (1, "x".repeat(VALUE + 1), false),
            (1, "safe \u{202E}lave".into(), false),
            (FIELDS, "x".into(), true),
            (FIELDS + 1, "x".into(), false),
            (FIELDS, "<".repeat(VALUE), false),
        ] {
            d.changes = change(n, &after);
            assert_eq!(d.blocked(false).is_none(), open, "{n} of {}", after.len());
        }
        d.changes = change(1, "x");
        d.unseen = true;
        assert_eq!(d.blocked(false), Some(UNSEEN));
    }
    #[test]
    fn the_browser_tells_the_computer() {
        let of = |target: &str, agent: &str| {
            let request = Request::get(target).header("user-agent", agent);
            let request: Request = request.body(axum::body::Body::empty()).unwrap();
            Machine::of(&request.into_parts().0)
        };
        for (agent, machine) in [
            (
                "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) Safari",
                Machine::Mac,
            ),
            ("Mozilla/5.0 (X11; Linux x86_64) Firefox", Machine::Linux),
            (
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Edg",
                Machine::Windows,
            ),
            (
                "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) Mobile",
                Machine::Phone,
            ),
            (
                "Mozilla/5.0 (Linux; Android 16) Chrome Mobile",
                Machine::Phone,
            ),
            ("curl/8.5.0", Machine::Unknown),
        ] {
            assert_eq!(of("/download", agent), machine, "{agent}");
            assert_eq!(of("/download?for=windows", agent), Machine::Windows);
        }
    }
}
