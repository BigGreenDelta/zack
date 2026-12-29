//! `key.call`: Zack makes a request with a key. The key is added here and taken out of
//! the answer here, so it never reaches the caller.
use crate::{
    App, AppRef, Problem,
    auth::{self, Caller},
    is_json,
    keys::b64,
    mcp, not_json,
    outside::{self, AT_ONCE, NotPublic, Outside, Seat, Seats},
    problem, read, text,
};
use axum::{
    Router,
    body::{Body, Bytes},
    extract::{Request, State},
    http::{HeaderMap, HeaderName, HeaderValue, header},
    response::Response,
    routing,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use reqwest::{Method, Url};
use std::{sync::Arc, time::Duration};
use tokio::{
    sync::mpsc,
    time::{Instant, sleep_until, timeout_at},
};
use zack_proto::{
    ApiError, ErrorCode, KEY_CALL, KeyCallInput, KeyCallOutput, KeyName, caller_may_set, operation,
    scrub::Scrubber,
};
use zack_vault::calls::{Refusal, Started, Wanted, answered, begin};

/// No call takes longer, whatever is left of the release.
const LONGEST: Duration = Duration::from_secs(5 * 60);
/// Agents on MCP wait for the whole answer.
const LONGEST_WHOLE: Duration = Duration::from_secs(60);
const SILENCE: Duration = Duration::from_secs(60);
const LARGEST: usize = 32 * 1024 * 1024;
/// As JSON, which is 4 KiB on the way. Every proxy there has to take it in one piece.
const LARGEST_HEADERS: usize = 3 * 1024;

pub fn routes() -> Router<Arc<App>> {
    Router::new().route("/api/v1/key/call", routing::post(call))
}

/// The way out for requests with a key.
pub(crate) struct Desk {
    http: reqwest::Client,
    seats: Seats,
}
impl Desk {
    pub fn new(outside: Option<&Outside>) -> Self {
        let http = outside::builder(outside)
            .pool_max_idle_per_host(0)
            .read_timeout(SILENCE)
            .build()
            .expect("HTTP client");
        Self {
            http,
            seats: Seats::new(AT_ONCE),
        }
    }
}

pub(crate) fn refuse(
    code: ErrorCode,
    message: impl Into<String>,
    next: impl Into<String>,
) -> ApiError {
    let mut error = problem(code, Some(message.into()));
    error.next_step = next.into();
    // Trying again is never automatic here.
    error.retry_after_ms = None;
    error
}
fn invalid(message: impl Into<String>) -> ApiError {
    refuse(
        ErrorCode::InvalidInput,
        message,
        format!("Read ops with name {KEY_CALL} for its fields."),
    )
}

/// A checked request that does not know its host yet.
struct Draft {
    key: KeyName,
    method: Method,
    url: Url,
    /// The host of a full address.
    host: Option<String>,
    headers: HeaderMap,
    body: Vec<u8>,
}
fn draft(input: KeyCallInput) -> Result<Draft, ApiError> {
    let method = match input.method.as_str() {
        "GET" => Method::GET,
        "HEAD" => Method::HEAD,
        "POST" => Method::POST,
        "PUT" => Method::PUT,
        "PATCH" => Method::PATCH,
        "DELETE" => Method::DELETE,
        "OPTIONS" => Method::OPTIONS,
        _ => {
            return Err(invalid(
                "Use GET, HEAD, POST, PUT, PATCH, DELETE or OPTIONS.",
            ));
        }
    };
    let wrong = || invalid("Use a path such as /v1/refunds, or an https address.");
    if input.url.len() > 8192 {
        return Err(wrong());
    }
    let relative = input.url.starts_with('/');
    let url = if relative {
        Url::parse(&format!("https://host.invalid{}", input.url))
    } else {
        Url::parse(&input.url)
    };
    let mut url = url.map_err(|_| wrong())?;
    let host = url.host_str().unwrap_or_default().to_owned();
    if url.scheme() != "https" || relative && host != "host.invalid" {
        return Err(wrong());
    }
    if url.port().is_some() {
        return Err(invalid("A key is only sent to port 443."));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(invalid(
            "Leave the user and password out. Zack adds the key.",
        ));
    }
    url.set_fragment(None);
    let mut headers = HeaderMap::new();
    if input.headers.len() > 64 {
        return Err(invalid("Send up to 64 headers."));
    }
    for (name, value) in &input.headers {
        if !caller_may_set(name) {
            return Err(invalid(if name.eq_ignore_ascii_case("authorization") {
                "Leave Authorization out. Zack adds the key.".to_owned()
            } else {
                let plain = name.len() <= 40
                    && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
                let name = if plain { name.as_str() } else { "One of these" };
                format!("{name} cannot be set here.")
            }));
        }
        let name: HeaderName = name.parse().map_err(|_| invalid("Check the headers."))?;
        let value = HeaderValue::from_str(value).map_err(|_| invalid("Check the headers."))?;
        if headers.insert(name, value).is_some() {
            return Err(invalid("A header is there twice."));
        }
    }
    let body = match (input.body, input.body_base64) {
        (Some(_), Some(_)) => return Err(invalid("Send body or body_base64.")),
        (Some(text), None) => text.into_bytes(),
        (None, Some(text)) => STANDARD
            .decode(text)
            .map_err(|_| invalid("body_base64 is not Base64."))?,
        (None, None) => vec![],
    };
    Ok(Draft {
        key: input.r#ref,
        method,
        url,
        host: (!relative).then_some(host),
        headers,
        body,
    })
}

fn refusal(app: &App, key: &KeyName, refusal: Refusal) -> ApiError {
    match refusal {
        Refusal::Code(code) => problem(code, None),
        Refusal::NoHost => refuse(
            ErrorCode::InvalidInput,
            format!("{key} has no host, so Zack cannot send it."),
            format!(
                "Use zack keys run, or ask a person to store it again at {}/keys, under \
                 \"Where may it be used\".",
                app.core.public_origin
            ),
        ),
        Refusal::NotReleased => refuse(
            ErrorCode::Forbidden,
            format!("Nobody released the current version of {key} to this connection."),
            format!("Ask for it: zack keys request {key} --reason \"...\""),
        ),
        Refusal::OtherHost(host) => refuse(
            ErrorCode::Forbidden,
            format!("{key} is only sent to {host}."),
            "Use an address there.",
        ),
        Refusal::OwnHeader(name) => {
            invalid(format!("Leave the header {name} out. Zack adds the key."))
        }
        Refusal::Repeated(status) => {
            let first = match status {
                Some(status) => format!("The service answered {status}."),
                None => "Its answer is not known.".into(),
            };
            refuse(
                ErrorCode::Consumed,
                format!("This call was already made once. {first}"),
                "Look at the service first. To send it again, use a new idempotency key.",
            )
        }
    }
}

/// What the service said, with its body still on the way. Only `cleaned` makes one, so nothing
/// a service wrote goes back unsearched. Its own words for the status and its trailers do not
/// go back at all.
pub(crate) struct Answer {
    status: u16,
    headers: Vec<(String, String)>,
    pieces: mpsc::Receiver<Piece>,
}
/// A part of the body, or `None` at its end.
type Piece = Result<Option<Bytes>, Cut>;
#[derive(Debug)]
struct Cut(&'static str);
impl std::fmt::Display for Cut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for Cut {}
impl Answer {
    /// The next piece without the key. An error ends the connection to the caller, so a
    /// cut answer never looks like a whole one.
    async fn next(&mut self) -> Piece {
        let over = Err(Cut("the time for this call is over"));
        self.pieces.recv().await.unwrap_or(over)
    }
}
/// Takes the key out of everything an answer has. The body goes on in a task that ends in time,
/// also when nobody reads, and then lets go of the service and the seat.
fn cleaned(
    mut response: reqwest::Response,
    forms: Vec<zeroize::Zeroizing<Vec<u8>>>,
    until: Instant,
    seat: Seat,
) -> Answer {
    let mut scrubber = Scrubber::any_case(forms);
    let status = response.status().as_u16();
    let headers = passed(response.headers(), &mut scrubber);
    let (out, pieces) = mpsc::channel::<Piece>(4);
    tokio::spawn(async move {
        let _seat = seat;
        let body = async {
            let mut left = LARGEST;
            loop {
                let chunk = response.chunk().await;
                let chunk = chunk.map_err(|_| Cut("the service ended its answer early"))?;
                let end = chunk.is_none();
                let clean = match chunk {
                    Some(chunk) => {
                        left = left
                            .checked_sub(chunk.len())
                            .ok_or(Cut("the answer is too large"))?;
                        scrubber.push(&chunk)
                    }
                    None => scrubber.finish(),
                };
                if !clean.is_empty() && out.send(Ok(Some(clean.into()))).await.is_err() || end {
                    return Ok(());
                }
            }
        };
        let work = async {
            let last = body.await.map(|()| None);
            let _ = out.send(last).await;
        };
        tokio::select! {
            () = work => {}
            () = out.closed() => {}
            () = sleep_until(until) => {}
        }
    });
    Answer {
        status,
        headers,
        pieces,
    }
}

/// Checks, records and sends one request. Everything in `input` is the caller's word.
async fn send(
    app: &Arc<App>,
    caller: &Caller,
    input: KeyCallInput,
    idempotency_key: &str,
    longest: Duration,
) -> Result<Answer, ApiError> {
    // A person who calls needs no yes first, so the call itself is one.
    let asked = crate::gate::person(app, caller).await;
    asked.map_err(|code| crate::problem(code, None))?;
    // Whoever may not receive a key may not use one either.
    let receiving = operation("key.redeem").expect("registered operation");
    if !caller.permits(receiving) {
        return Err(refuse(
            ErrorCode::Forbidden,
            format!("{KEY_CALL} needs an installation proof."),
            "Run it from the connected zack CLI on this device.",
        ));
    }
    let draft = draft(input)?;
    let p = caller.principal;
    let seat = app.calls.seats.seat(p.workspace, p.actor)?;
    let names: Vec<String> = draft.headers.keys().map(|n| n.as_str().into()).collect();
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let root = app.core.root.as_ref().ok_or(ErrorCode::Unavailable)?;
    let wanted = Wanted {
        key: &draft.key,
        host: draft.host.as_deref(),
        method: draft.method.as_str(),
        headers: &names,
        idempotency_key,
    };
    let auth = zack_proto::AuthContext {
        workspace: p.workspace,
        actor: p.actor,
        connection: p.connection,
        private: p.private,
    };
    let started = begin(&mut tx, root, auth, wanted)
        .await
        .map_err(|r| refusal(app, &draft.key, r))?;
    let own = Url::parse(&app.core.public_origin).map_err(|_| ErrorCode::Unavailable)?;
    if own.host_str() == Some(started.used.host.as_str()) {
        return Err(refuse(
            ErrorCode::Forbidden,
            "This key is for the address of Zack itself. Nothing was sent.",
            "Use the zack command for what Zack does.",
        ));
    }
    // From here on this idempotency key is used up, whatever happens.
    tx.commit().await.map_err(crate::db)?;
    let until = Instant::now() + longest.min(started.left);
    // In a task of its own: when the caller goes away, the status is still recorded.
    let app = app.clone();
    tokio::spawn(async move { forward(&app, p, draft, started, until, seat).await })
        .await
        .map_err(|_| problem(ErrorCode::Unavailable, None))?
}

async fn forward(
    app: &App,
    p: zack_core::Principal,
    draft: Draft,
    started: Started,
    until: Instant,
    seat: Seat,
) -> Result<Answer, ApiError> {
    let Started {
        id, value, used, ..
    } = started;
    let host = used.host.as_str();
    let mut url = draft.url;
    url.set_host(Some(host))
        .map_err(|_| problem(ErrorCode::Unavailable, None))?;
    let mut headers = draft.headers;
    headers
        .entry(header::USER_AGENT)
        .or_insert(HeaderValue::from_static("zack"));
    headers.insert(
        header::ACCEPT_ENCODING,
        HeaderValue::from_static("identity"),
    );
    let (name, sent) = used.header(value.expose());
    let mut sent = HeaderValue::from_str(&sent).map_err(|_| problem(ErrorCode::Forbidden, None))?;
    sent.set_sensitive(true);
    let name: HeaderName = name
        .parse()
        .map_err(|_| problem(ErrorCode::Forbidden, None))?;
    headers.insert(name, sent);
    let head = draft.method == Method::HEAD;
    let mut request = app.calls.http.request(draft.method, url).headers(headers);
    if !draft.body.is_empty() {
        request = request.body(draft.body);
    }
    let response = match timeout_at(until, request.send()).await {
        Ok(Ok(response)) => response,
        Ok(Err(error)) => return Err(unsent(host, &error)),
        Err(_) => return Err(unknown(host)),
    };
    let status = response.status().as_u16();
    let saved = async {
        let mut tx = app.scoped(p.workspace, p.actor).await?;
        answered(&mut tx, p.workspace, id, status).await?;
        tx.commit().await.map_err(crate::db)
    };
    if saved.await.is_err() {
        tracing::error!(%id, status, "the status of a key call was not recorded");
    }
    let plain = |name, allowed: &str| {
        response.headers().get_all(name).iter().all(|v| {
            v.to_str()
                .is_ok_and(|v| v.trim().eq_ignore_ascii_case(allowed))
        })
    };
    // Without a body there is nothing to search.
    let empty = head || matches!(status, 204 | 304);
    let searched =
        plain(header::CONTENT_ENCODING, "identity") && plain(header::TRANSFER_ENCODING, "chunked");
    if status < 200 || !empty && !searched {
        return Err(refuse(
            ErrorCode::Unavailable,
            format!(
                "{host} answered {status} in a form Zack cannot search for the key, \
                 so the answer was dropped."
            ),
            "The request was sent. Look at the service before sending it again.",
        ));
    }
    Ok(cleaned(response, used.forms(value.expose()), until, seat))
}
fn unknown(host: &str) -> ApiError {
    refuse(
        ErrorCode::Unavailable,
        format!("{host} did not answer. It may have acted on the request all the same."),
        "Look at the service first. To send it again, use a new idempotency key.",
    )
}
fn unsent(host: &str, error: &reqwest::Error) -> ApiError {
    let mut cause: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(error) = cause {
        if error.is::<NotPublic>() {
            return refuse(
                ErrorCode::Forbidden,
                format!("{host} leads to an address that is not public. Nothing was sent."),
                "Have the host of the key checked.",
            );
        }
        cause = error.source();
    }
    if error.is_connect() {
        return refuse(
            ErrorCode::Unavailable,
            format!("Zack could not connect to {host}. Nothing was sent."),
            "Try again later with a new idempotency key.",
        );
    }
    unknown(host)
}

/// Headers of the answer that mean something to the caller, without the key.
fn passed(headers: &HeaderMap, scrubber: &mut Scrubber) -> Vec<(String, String)> {
    // Cookies are credentials, the others speak about a connection or a page.
    const DROPPED: &[&str] = &[
        "alt-svc",
        "connection",
        "content-length",
        "content-security-policy",
        "content-security-policy-report-only",
        "keep-alive",
        "nel",
        "permissions-policy",
        "proxy-authenticate",
        "report-to",
        "reporting-endpoints",
        "set-cookie",
        "set-cookie2",
        "strict-transport-security",
        "trailer",
        "transfer-encoding",
        "upgrade",
    ];
    let mut size = 0;
    headers
        .iter()
        .filter(|(name, _)| !DROPPED.contains(&name.as_str()))
        .map(|(name, value)| {
            let name = scrubber.text(name.as_str().as_bytes());
            (name, scrubber.text(value.as_bytes()))
        })
        .filter(|header| {
            let more = serde_json::to_vec(header).map_or(LARGEST_HEADERS, |json| json.len() + 1);
            let fits = size + more <= LARGEST_HEADERS;
            size += if fits { more } else { 0 };
            fits
        })
        .collect()
}

async fn call(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    if !is_json(request.headers()) {
        return Ok(not_json());
    }
    let (parts, body) = read(request).await?;
    let caller = auth::authenticate(&app, &parts, &body).await?;
    let key = text(&parts.headers, "idempotency-key").unwrap_or_default();
    mcp::check_key(Some(key)).map_err(Problem)?;
    let input = parse(&body).map_err(Problem)?;
    let connection = caller.principal.connection;
    let over = Box::pin(app.end_of(connection));
    let sending = send(&app, &caller, input, key, LONGEST);
    let answer = app.while_signed_in(connection, sending).await?;
    let answer = answer.map_err(Problem)?;
    let headers = serde_json::to_vec(&answer.headers).map_err(|_| ErrorCode::Unavailable)?;
    let status = answer.status;
    let stream =
        futures_util::stream::try_unfold((answer, over), |(mut answer, mut over)| async move {
            let piece = tokio::select! {
                biased;
                () = &mut over => return Err(Cut("this connection ended")),
                piece = answer.next() => piece?,
            };
            Ok(piece.map(|piece| (piece, (answer, over))))
        });
    // The answer of a stranger must never act as a page of this server.
    Response::builder()
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(header::CONTENT_DISPOSITION, "attachment")
        .header("x-zack-status", status)
        .header("x-zack-headers", b64(&headers))
        .body(Body::from_stream(stream))
        .map_err(|_| ErrorCode::Unavailable.into())
}
fn parse(body: &[u8]) -> Result<KeyCallInput, ApiError> {
    serde_json::from_slice(body)
        .map_err(|_| invalid("Send ref, method and url, with headers and body where needed."))
}

/// The same call for MCP, where an answer is one value.
pub(crate) async fn whole(
    app: &Arc<App>,
    caller: &Caller,
    input: &str,
    idempotency_key: &str,
) -> Result<KeyCallOutput, ApiError> {
    let input = parse(input.as_bytes())?;
    let mut answer = send(app, caller, input, idempotency_key, LONGEST_WHOLE).await?;
    let (status, headers) = (answer.status, std::mem::take(&mut answer.headers));
    let cut = |Cut(why)| {
        refuse(
            ErrorCode::Unavailable,
            format!("The service answered {status}, but {why}. The request was sent."),
            "Use zack keys call for answers over 1 MiB or 60 seconds.",
        )
    };
    let mut body = vec![];
    while let Some(piece) = answer.next().await.map_err(cut)? {
        body.extend_from_slice(&piece);
        if body.len() > KeyCallOutput::LARGEST {
            return Err(cut(Cut("the answer is too large")));
        }
    }
    Ok(KeyCallOutput::new(status, headers, body))
}
