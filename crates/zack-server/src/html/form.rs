//! What every form that writes has in common.
//!
//! A form carries the id of its write and the state the person had in front of them, from its
//! first drawing on. Both go along through every refusal, through Back and through signing in
//! again. The id is all that names the write, so nothing is written twice. The state only
//! moves on after a difference was shown, so nothing older wins without a question.
use super::{home::*, long::*, *};

#[derive(Deserialize, Default)]
#[serde(default)]
pub(super) struct Entry {
    pub csrf: String,
    pub action: String,
    /// The id of this write.
    pub once: String,
    /// Who opened the form.
    pub by: String,
    pub title: String,
    pub text: String,
    pub answer: String,
    pub project: String,
    pub assignee: String,
    pub priority: String,
    pub private: String,
    pub status: String,
    /// Digests of the fields as the page showed them.
    pub seen: String,
    /// The revision the page showed.
    pub rev: String,
    /// The part of a wiki page this form replaces.
    pub part: String,
}
impl Entry {
    /// What somebody typed, under the name it has on the page.
    fn typed(&self) -> [(&'static str, &'static str, &str); 3] {
        [
            ("Title", "title", &self.title),
            ("Text", "text", &self.text),
            ("Your answer", "answer", &self.answer),
        ]
    }
    fn chosen(&self) -> [(&'static str, &str); 10] {
        [
            ("once", &self.once),
            ("by", &self.by),
            ("project", &self.project),
            ("assignee", &self.assignee),
            ("priority", &self.priority),
            ("private", &self.private),
            ("status", &self.status),
            ("seen", &self.seen),
            ("rev", &self.rev),
            ("part", &self.part),
        ]
    }
    fn unseen(&self) -> String {
        let fields = self.chosen().into_iter().filter(|(_, v)| !v.is_empty());
        fields.map(|(name, value)| hidden(name, value)).collect()
    }
    /// Everything, for a page that asks for something else first.
    pub fn carried(&self) -> String {
        let typed = self.typed().into_iter().filter(|(_, _, v)| !v.is_empty());
        let typed: String = typed.map(|(_, name, value)| hidden(name, value)).collect();
        self.unseen() + &typed
    }
    pub fn silent(&self) -> bool {
        self.typed().iter().all(|(_, _, v)| v.trim().is_empty())
    }
    /// Bytes that may come back in the answer, escaped, next to what is stored now.
    pub fn weight(&self) -> usize {
        self.typed().iter().map(|(_, _, v)| 6 * v.len()).sum()
    }
    /// An id belongs to one person and one form, so nobody can ask for the writes of others.
    fn digest(&self, caller: &Caller, to: &str, what: &str) -> [u8; 32] {
        let actor = caller.principal.actor;
        sha256(format!("{what}\n{actor}\n{to}\n{}", self.once).as_bytes())
    }
    /// The key of this write.
    pub fn key(&self, caller: &Caller, to: &str) -> String {
        format!("page:{}", hex::encode(self.digest(caller, to, "write")))
    }
    /// The id of the record this form creates. Signing in again does not change it.
    pub fn born(&self, caller: &Caller, to: &str) -> Id {
        let digest = self.digest(caller, to, "record");
        uuid::Builder::from_random_bytes(digest[..16].try_into().expect("32 bytes")).into_uuid()
    }
}
pub(super) fn hidden(name: &str, value: &str) -> String {
    format!(
        "<input type=\"hidden\" name=\"{name}\" value=\"{}\">",
        exact(value)
    )
}
/// The first fields of every form that writes. `None` starts a new write.
pub(super) fn opening(app: &App, caller: &Caller, to: &str, once: Option<&str>) -> String {
    let new = || Id::new_v4().to_string();
    [
        hidden("csrf", &csrf(app, &holder(caller), to)),
        hidden("once", &once.map_or_else(new, str::to_owned)),
        hidden("by", &caller.principal.actor.to_string()),
    ]
    .concat()
}

/// Why a form is drawn again.
pub(super) struct Why {
    pub status: u16,
    text: String,
    link: Option<(String, &'static str)>,
    /// The write was already there, so the form starts another one.
    pub sent: bool,
}
impl Why {
    pub fn new(status: u16, text: impl Into<String>) -> Self {
        Self {
            status,
            text: text.into(),
            link: None,
            sent: false,
        }
    }
    pub fn sent(href: String, label: &'static str) -> Self {
        Self {
            link: Some((href, label)),
            sent: true,
            ..Self::new(
                409,
                "You already sent this. What you typed now was not saved, it is still here.",
            )
        }
    }
    pub fn note(&self) -> String {
        let link = self.link.as_ref().map_or(String::new(), |(href, label)| {
            format!(" <a href=\"{}\">{label}</a>", esc(href))
        });
        format!(
            "<div class=\"note\" role=\"alert\">{}{link}</div>",
            esc(&self.text)
        )
    }
    /// The id for the form that is drawn again. Only a write that is there already gets a new one.
    pub fn once<'a>(&self, entry: &'a Entry) -> Option<&'a str> {
        (!self.sent).then_some(entry.once.as_str())
    }
}
pub(super) const LOST: &str = "Zack could not save this. Your text is still here, send it again.";
/// A form without a valid token is drawn again as it was sent.
pub(super) fn late(app: &App, caller: &Caller, to: &str, entry: &Entry) -> Option<Why> {
    if entry.action == "verify" {
        return Some(Why::new(
            200,
            "You are signed in again. Nothing was sent yet, your text is still here.",
        ));
    }
    (!csrf_valid(app, &holder(caller), to, &entry.csrf)).then(|| {
        Why::new(
            403,
            "This page was open too long. Your text is still here, send it again.",
        )
    })
}

/// The first result of a write.
#[derive(Clone, Copy)]
pub(super) struct Before {
    /// It came from this sign-in, where Core gives the same answer to the same words.
    pub here: bool,
    /// Somebody else decides about it.
    pub staged: bool,
}
/// Looks through all sign-ins of this person. Core knows a key only within one of them.
/// Read the record first: whatever is written after that has a newer revision.
pub(super) async fn before(
    app: &App,
    caller: &Caller,
    key: &str,
) -> Result<Option<Before>, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let row = sqlx::query(
        "SELECT c.id=$4 AS here,coalesce(r.safe_result_ref->'result'->>'type'='proposal',false) AS staged
         FROM connections c JOIN operation_receipts r ON r.workspace_id=c.workspace_id AND r.caller_connection_id=c.id
         WHERE c.workspace_id=$1 AND c.actor_id=$2 AND r.idempotency_key=$3 ORDER BY here DESC LIMIT 1",
    )
    .bind(p.workspace)
    .bind(p.actor)
    .bind(key)
    .bind(p.connection)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?;
    Ok(row.map(|row| Before {
        here: row.get("here"),
        staged: row.get("staged"),
    }))
}
pub(super) async fn send(
    app: &App,
    caller: &Caller,
    input: Input,
    key: String,
) -> Result<api::Reply, ErrorCode> {
    let op = operation(input.name()).ok_or(ErrorCode::Unavailable)?;
    let deadline = Deadline::now() + DEADLINE;
    api::run(
        app,
        caller,
        op,
        input,
        Some(key),
        deadline,
        api::Source::Rest(None),
    )
    .await
}

/// Who sent a form after the sign-in had ended.
pub(super) enum Entered {
    /// Signed in just now, with the cookie to keep.
    Now(Caller, HeaderValue),
    Page(Response),
}
/// The two sign-in steps with a form on its way. `page` is where a mailed link leads.
pub(super) async fn sign_in(
    app: &Arc<App>,
    parts: &Parts,
    form: &Form,
    door: SignIn<'_>,
) -> Result<Entered, ErrorCode> {
    Ok(match form.action.as_str() {
        "email" | "verify" => match door.step(app, parts, form).await {
            Step::In(cookie) => {
                let mut parts = parts.clone();
                let pair = cookie.to_str().ok().and_then(|c| c.split(';').next());
                let pair = pair.and_then(|pair| pair.parse().ok());
                parts
                    .headers
                    .insert(header::COOKIE, pair.ok_or(ErrorCode::Unavailable)?);
                let caller = person(app, &parts).await?;
                Entered::Now(caller.ok_or(ErrorCode::Unauthenticated)?, cookie)
            }
            Step::Page(page) => Entered::Page(page),
        },
        "restart" => Entered::Page(door.show(app, parts, 200, None)),
        _ => Entered::Page(door.show(
            app,
            parts,
            401,
            Some("You were signed out and nothing was saved. What you typed comes back after you sign in."),
        )),
    })
}
const INTRO: &str = "<h1>Sign in to go on</h1><p>We mail you a code. There is no password.</p>";

/// Runs what a form asks for. `to` is its address, `page` the one it is on. Whatever goes
/// wrong, the answer has everything that was typed.
pub(super) async fn taken(
    app: &Arc<App>,
    request: Request,
    page: &str,
    to: &str,
    run: impl AsyncFnOnce(&Caller, &Entry) -> Result<Response, ErrorCode>,
) -> Response {
    let read = async {
        let (parts, body) = posted(app, request).await?;
        let entry: Entry = fields(&parts.headers, &body).await?;
        Ok((parts, body, entry))
    };
    let (parts, body, mut entry) = match read.await {
        Ok(read) => read,
        Err(code) => return unread(code),
    };
    here(|h| h.typed = entry.weight());
    // One spelling, so a changed one is no other write.
    entry.once = match entry.once.parse::<Id>() {
        Ok(id) => id.to_string(),
        Err(_) => {
            // From before this page knew ids. It is drawn again with one.
            entry.csrf.clear();
            Id::new_v4().to_string()
        }
    };
    let (mut known, mut cookie) = (None, None);
    let done = async {
        let caller = match person(app, &parts).await? {
            Some(caller) => caller,
            None => {
                let carried = entry.carried();
                let door = SignIn {
                    path: page,
                    intro: INTRO,
                    front: false,
                    form: Some((to, &carried)),
                };
                let form = fields(&parts.headers, &body).await?;
                match sign_in(app, &parts, &form, door).await? {
                    Entered::Page(page) => return Ok(page),
                    Entered::Now(caller, new) => {
                        cookie = Some(new);
                        // What somebody typed is for them, not for whoever signs in next.
                        if entry.by != caller.principal.actor.to_string() {
                            return Ok(redirect(page));
                        }
                        caller
                    }
                }
            }
        };
        settle(app, &caller).await;
        let caller = known.insert(caller);
        run(caller, &entry).await
    }
    .await;
    let mut reply = done.unwrap_or_else(|code| spare(app, known.as_ref(), to, &entry, code));
    if let Some(cookie) = cookie {
        reply.headers_mut().insert(header::SET_COOKIE, cookie);
    }
    reply
}

/// The plainest drawing of a form, for when nothing can be read or the record is gone. It
/// sends the same write again.
pub(super) fn spare(
    app: &App,
    caller: Option<&Caller>,
    to: &str,
    entry: &Entry,
    code: ErrorCode,
) -> Response {
    if entry.silent() {
        return unread(code);
    }
    // The same words for a record that is hidden, archived or was never there.
    let gone = code == ErrorCode::NotFound;
    let mut fields = String::new();
    for (label, name, value) in entry.typed() {
        if value.is_empty() {
            continue;
        }
        let _ = write!(
            fields,
            "<label class=\"f\">{label}<textarea class=\"t\" name=\"{name}\" rows=\"{}\"{}>\n{}</textarea></label>",
            if name == "title" { 1 } else { 6 },
            if gone { " readonly" } else { "" },
            typed(&tidy(value))
        );
    }
    let body = if gone {
        format!(
            "<h1>Nothing to see here</h1><p>The link is wrong, or you have no access to what it names. Nothing was saved. You can copy what you typed.</p>{fields}{BACK}"
        )
    } else {
        // Without knowing who asks, the token of the page is as good as it was.
        let token = caller.map_or_else(
            || entry.csrf.clone(),
            |caller| csrf(app, &holder(caller), to),
        );
        format!(
            "{}<h1>Not saved yet</h1><form method=\"post\" action=\"{}\" autocomplete=\"off\">{}{}{fields}<button class=\"p\"{}>Send it again</button></form>{BACK}",
            Why::new(0, LOST).note(),
            esc(to),
            hidden("csrf", &token),
            entry.unseen(),
            if entry.answer.is_empty() {
                ""
            } else {
                " name=\"action\" value=\"answer\""
            }
        )
    };
    page(code.http_status(), "Not saved", &body)
}
