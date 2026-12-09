//! What agents ask of a person (`request.*`, see `docs/requests.md`), and the one rule that
//! sorts the Inbox into blockers (the pile) and records ("Notiert").
//!
//! The rows of `inbox.list` only point at a request (`requestId`); the request itself comes
//! from `request.list`. Every value the server may grow is tolerated: unknown states, kinds
//! and fields decode, and a request this version cannot read leaves a card that can still be
//! cleared. The German text matches the web's `apps/web/src/inbox/cards/request.card.tsx`.

use crate::api::{InboxItem, InboxKind, Snapshot};
use serde::Deserialize;
use serde_json::Value;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RequestState {
    #[default]
    Pending,
    Answered,
    Fallback,
    /// The asker took it back: a notice, nothing to answer.
    Withdrawn,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Question {
    pub activity: String,
    pub blocker: String,
    pub question: String,
    pub options: Vec<String>,
    pub recommended: String,
    pub reason: String,
    pub fallback: String,
    /// Several of the options may be chosen; the server then takes only `selections`.
    pub multiple: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Fact {
    pub name: String,
    pub value: Value,
}

impl Fact {
    /// As the server binds it: a name, and a text, a number or a yes/no. A parameter missing
    /// either was not read, and an approval with one cannot be granted.
    pub fn complete(&self) -> bool {
        !self.name.trim().is_empty() && matches!(self.value, Value::String(_) | Value::Number(_) | Value::Bool(_))
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ApprovalPayload {
    pub kind: String,
    pub target: String,
    pub values: Vec<Fact>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Approval {
    pub payload: Option<ApprovalPayload>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Takeover {
    #[serde(rename = "where")]
    pub location: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Clarify {
    pub question: String,
    pub options: Vec<String>,
    pub recommended: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Handoff {
    pub capability: Option<String>,
    pub evidence_needed: String,
    pub form: String,
    pub slot: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Prompt {
    pub harness: String,
    pub machine: String,
    pub cwd: String,
    pub session: String,
    pub interactive: bool,
}

/// One request as `request.list` presents it.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Request {
    pub id: String,
    pub created_at: String,
    pub deadline: String,
    pub owner_id: String,
    pub reviewer_id: Option<String>,
    pub requester_id: String,
    pub state: RequestState,
    pub question: Question,
    pub approval: Option<Approval>,
    pub action: Option<Takeover>,
    pub clarify: Option<Vec<Clarify>>,
    pub handoff: Option<Handoff>,
    pub prompt: Option<Prompt>,
    pub decision: Option<String>,
    pub answer: Option<String>,
    /// The asking agent's handle.
    pub from: Option<String>,
    /// The agent a handoff goes to.
    pub to: Option<String>,
    /// The linked task's number.
    pub task: Option<u32>,
    pub closed_at: Option<String>,
    pub stopped_at: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct RequestPage {
    pub requests: Vec<Value>,
    /// The cursor for the next (older) page, if there is one.
    pub before: Option<String>,
}

impl RequestPage {
    /// The readable requests; one the desktop cannot read costs that one request.
    pub fn readable(&self) -> Vec<Request> {
        self.requests
            .iter()
            .filter_map(|row| serde_json::from_value(row.clone()).ok())
            .collect()
    }
}

/// What kind of card a request is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Ask,
    Approval,
    Action,
    Clarify,
    Handoff,
    Prompt,
}

impl Request {
    pub fn form(&self) -> Form {
        if self.approval.is_some() {
            Form::Approval
        } else if self.action.is_some() {
            Form::Action
        } else if self.clarify.as_ref().is_some_and(|c| !c.is_empty()) {
            Form::Clarify
        } else if self.handoff.is_some() && self.to.is_some() {
            Form::Handoff
        } else if self.prompt.is_some() {
            Form::Prompt
        } else {
            Form::Ask
        }
    }

    /// A handoff no agent took, delivered by the person: `Some(slot)` for a credential (the
    /// slot is the registered destination, if any), `None` when it is not such a delivery.
    pub fn credential_delivery(&self) -> Option<Option<&str>> {
        let handoff = self.handoff.as_ref().filter(|_| self.to.is_none())?;
        (handoff.form == "credential").then(|| handoff.slot.as_deref().filter(|s| !s.is_empty()))
    }

    /// The bound action of an approval, only when every part of it was read: a yes is never
    /// offered for a payload that decoded with a default kind, target or values.
    pub fn complete_payload(&self) -> Option<&ApprovalPayload> {
        self.approval
            .as_ref()
            .and_then(|a| a.payload.as_ref())
            .filter(|p| !p.kind.trim().is_empty() && !p.target.trim().is_empty() && !p.values.is_empty())
            .filter(|p| p.values.iter().all(Fact::complete))
    }

    pub fn expired(&self) -> bool {
        self.state == RequestState::Fallback
    }

    pub fn who(&self) -> &str {
        self.from.as_deref().unwrap_or("Ein Agent")
    }

    /// A harness prompt that can only be answered in its terminal.
    fn terminal_only(&self) -> bool {
        self.prompt.as_ref().is_some_and(|p| !p.interactive || self.expired())
    }
}

/// The small label top right of the card.
pub fn eyebrow(request: Option<&Request>) -> &'static str {
    match request.map(Request::form) {
        None => "Anfrage",
        Some(Form::Ask) => "Frage an dich",
        Some(Form::Approval) => "Freigabe",
        Some(Form::Action) => "Kurz übernehmen",
        Some(Form::Clarify) => "Auftrag klären",
        Some(Form::Handoff) => "Übergabe prüfen",
        Some(Form::Prompt) => "Sitzung wartet",
    }
}

/// Line one of three: why you see this card.
pub fn why(request: &Request) -> String {
    let who = request.who();
    match request.form() {
        Form::Ask => {
            let meanwhile = request.question.activity.trim();
            if meanwhile.is_empty() {
                format!("{who} wartet auf deine Antwort.")
            } else {
                format!("{who} wartet auf deine Antwort. Währenddessen: {meanwhile}")
            }
        }
        Form::Approval => format!(
            "{who} will einen Schritt tun, der sich nicht zurücknehmen lässt, und wartet auf dich."
        ),
        Form::Action => format!("{who} braucht kurz deine Hände."),
        Form::Clarify => format!("{who} braucht eine Entscheidung, bevor es weitergeht."),
        Form::Handoff => format!("{who} übergibt dir diese Aufgabe zur Prüfung."),
        Form::Prompt => format!("{who}: eine Sitzung läuft. Nichts wartet auf dich."),
    }
}

const KINDS: [(&str, &str); 5] = [
    ("move-money", "Geld bewegen"),
    ("send-external", "Extern senden"),
    ("delete", "Löschen"),
    ("other", "Sonstige Aktion"),
    ("run-task", "Aufgabe per Runner starten"),
];

/// Exactly what an approval is bound to: shown in full, never cut.
pub fn facts(request: &Request) -> Vec<(String, String)> {
    let Some(payload) = request.approval.as_ref().and_then(|a| a.payload.as_ref()) else {
        return Vec::new();
    };
    let kind = KINDS
        .iter()
        .find(|(key, _)| *key == payload.kind)
        .map_or(payload.kind.as_str(), |(_, label)| label);
    std::iter::once(("Art der Aktion".to_string(), kind.to_string()))
        .chain(payload.values.iter().map(|fact| {
            let value = match &fact.value {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            };
            (fact.name.clone(), value)
        }))
        .collect()
}

/// "Ohne Antwort bis 9.12., 18:00 · …": line two of three, what happens if nobody answers.
pub fn until(request: &Request) -> Option<String> {
    let fallback = request.question.fallback.trim();
    match request.form() {
        Form::Approval if request.expired() => {
            Some("Freigabe abgelaufen. Der Schritt bleibt angehalten.".into())
        }
        Form::Handoff | Form::Clarify | Form::Action | Form::Approval if fallback.is_empty() => None,
        _ if request.terminal_only() => None,
        _ if request.expired() => Some(format!(
            "Ersatz angewendet · {fallback} Du kannst noch antworten."
        )),
        _ => {
            let at = deadline_label(&request.deadline)?;
            Some(if fallback.is_empty() {
                format!("Antwort bis {at}")
            } else {
                format!("Ohne Antwort bis {at} · {fallback}")
            })
        }
    }
}

pub fn deadline_label(at: &str) -> Option<String> {
    let at = crate::api::parse_time(at)?.with_timezone(&chrono::Local);
    Some(at.format("%-d.%-m., %H:%M").to_string())
}

/// A credential typed into the card. It is moved, never copied, out of the field, never shown
/// again, never logged (`Debug` is redacted) and its bytes are overwritten when it is dropped.
pub struct Secret(String);

impl Secret {
    pub fn new(value: String) -> Self {
        Self(value)
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl Clone for Secret {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret([redacted])")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        wipe(std::mem::take(&mut self.0).into_bytes());
    }
}

/// Overwrite a buffer that held a credential before it is freed.
pub fn wipe(mut bytes: Vec<u8>) {
    for byte in bytes.iter_mut() {
        // Volatile so the overwrite of memory about to be freed is not optimised away.
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
}

/// What a choice sends.
#[derive(Clone, Debug)]
pub enum Reply {
    /// One option or a short free text (`request.answer reply`).
    Text(String),
    /// A Freigabe: yes, no, or change with a note.
    Verdict(&'static str, Option<String>),
    /// One option per clarification, in order.
    Selections(Vec<String>),
    /// A credential, privately (`request.answer credential`).
    Credential(Secret),
    /// A handoff review (`request.decide`): `once` or `deny`.
    Decide(&'static str),
    /// Nothing to answer any more: the card is only taken note of (`inbox.clear`).
    Seen,
}

impl Reply {
    /// Whether the server can take it back (`history.revert`).
    pub fn undoable(&self) -> bool {
        !matches!(self, Reply::Credential(_) | Reply::Decide(_))
    }
}

/// The write behind a request card.
#[derive(Clone, Debug)]
pub struct RequestEdit {
    pub item: InboxItem,
    pub reply: Reply,
}

impl RequestEdit {
    pub fn request_id(&self) -> Option<&str> {
        self.item.request.as_ref().map(|r| r.id.as_str())
    }

    /// The toast after it went through: what happened and where it went.
    pub fn caption(&self) -> String {
        let who = self.item.request.as_ref().map_or("Der Agent", |r| r.who());
        let what = match &self.reply {
            Reply::Text(text) if text == "Erledigt" => "Erledigt".to_string(),
            Reply::Text(text) if text == "Gesehen" => "Gesehen".to_string(),
            Reply::Text(text) => format!("„{text}“"),
            Reply::Verdict("yes", _) => "Freigegeben".into(),
            Reply::Verdict("no", _) => "Abgelehnt".into(),
            Reply::Verdict(..) => "Änderung erbeten".into(),
            Reply::Selections(picked) => picked.iter().map(|p| format!("„{p}“")).collect::<Vec<_>>().join(", "),
            Reply::Credential(_) => match self.item.request.as_ref().and_then(|r| r.credential_delivery()) {
                Some(Some(slot)) => format!("Zugangsdaten an „{slot}“ übergeben"),
                _ => "Zugangsdaten übergeben".into(),
            },
            Reply::Decide("once") => "Erlaubt".into(),
            Reply::Decide(_) => "Abgelehnt".into(),
            Reply::Seen => return "Gesehen".into(),
        };
        format!("{what} · {who} arbeitet weiter")
    }
}

/// The line after answering a task's question: "„Breit“ · claude-robin arbeitet weiter", or
/// for a person "„Breit“ · Antwort ist bei mara".
pub fn answered_task(task: &crate::api::Task, answer: &str) -> String {
    match task.creator.as_deref().filter(|c| !c.is_empty()) {
        Some(who) if task.creator_kind.as_deref() == Some("agent") => format!("„{answer}“ · {who} arbeitet weiter"),
        Some(who) => format!("„{answer}“ · Antwort ist bei {who}"),
        None => format!("„{answer}“ · Beantwortet"),
    }
}

/// Where a choice sits among the four round actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// → : yes, confirm, the recommended option.
    Right,
    /// ↓ : no.
    Down,
}

/// One answer a card offers: a row on the card (keys 1 to 4) and, for its side, a round action.
#[derive(Clone, Debug)]
pub struct Choice {
    pub label: String,
    pub hint: Option<&'static str>,
    pub recommended: bool,
    pub side: Option<Side>,
    /// A key or swipe only arms it; a second one, or a click, does it.
    pub arm: bool,
    pub danger: bool,
    pub reply: Reply,
    /// Only a step inside the card (the first of several clarifications).
    pub step: bool,
}

impl Choice {
    fn new(label: impl Into<String>, reply: Reply) -> Self {
        Self {
            label: label.into(),
            hint: None,
            recommended: false,
            side: None,
            arm: false,
            danger: false,
            reply,
            step: false,
        }
    }
}

/// A free-text answer on the card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    /// "Eigene Antwort" (key R).
    Reply,
    /// "Was soll sich ändern?" on a Freigabe.
    Change,
    /// "Zugangsdaten übergeben": a private, masked field.
    Credential,
}

impl Field {
    pub fn key(self) -> &'static str {
        match self {
            Field::Reply => "request-reply",
            Field::Change => "request-change",
            Field::Credential => "request-credential",
        }
    }
    pub fn caption(self) -> &'static str {
        match self {
            Field::Reply => "Antworten",
            Field::Change => "Ändern",
            Field::Credential => "Zugangsdaten übergeben",
        }
    }
    pub fn hint(self) -> &'static str {
        match self {
            Field::Reply => "Eigene Antwort",
            Field::Change => "Was soll sich ändern?",
            Field::Credential => "Zugangsdaten",
        }
    }
}

/// Everything a request card offers. `picked` are the clarifications already chosen.
pub fn choices(request: &Request, me: &str, picked: &[String]) -> (Vec<Choice>, Vec<Field>) {
    let seen = || {
        let mut seen = Choice::new("Gesehen", Reply::Seen);
        seen.side = Some(Side::Right);
        seen
    };
    // Withdrawn by the asker: the server takes no answer, so it is only taken note of (a
    // record under Notiert, not counted), as on the web.
    if request.state == RequestState::Withdrawn {
        return (vec![seen()], vec![]);
    }
    let expired = request.expired();
    match request.form() {
        Form::Approval => {
            let payload = request.complete_payload();
            if expired {
                return (vec![seen()], vec![]);
            }
            let mut out = Vec::new();
            if payload.is_some() {
                let mut yes = Choice::new("Freigeben", Reply::Verdict("yes", None));
                yes.side = Some(Side::Right);
                yes.arm = true;
                out.push(yes);
            }
            let mut no = Choice::new("Nein", Reply::Verdict("no", None));
            no.side = Some(Side::Down);
            no.danger = true;
            out.push(no);
            (out, if payload.is_some() { vec![Field::Change] } else { vec![] })
        }
        Form::Action => {
            let mut done = Choice::new("Erledigt", Reply::Text("Erledigt".into()));
            done.side = Some(Side::Right);
            (vec![done], vec![])
        }
        Form::Clarify => {
            let clarify = request.clarify.as_deref().unwrap_or_default();
            let step = picked.len().min(clarify.len().saturating_sub(1));
            let Some(current) = clarify.get(step) else { return (vec![seen()], vec![]) };
            let last = step + 1 == clarify.len();
            let out = current
                .options
                .iter()
                .take(4)
                .map(|option| {
                    let mut chosen = picked[..step].to_vec();
                    chosen.push(option.clone());
                    let mut choice = Choice::new(option, Reply::Selections(chosen));
                    choice.recommended = *option == current.recommended;
                    choice.hint = choice.recommended.then_some("Empfohlen");
                    choice.side = choice.recommended.then_some(Side::Right);
                    choice.step = !last;
                    choice
                })
                .collect();
            (out, vec![])
        }
        Form::Handoff => {
            let mine = request.reviewer_id.as_deref().unwrap_or(&request.owner_id) == me;
            if expired || request.decision.is_some() || !mine {
                return (vec![seen()], vec![]);
            }
            let mut once = Choice::new("Einmal erlauben", Reply::Decide("once"));
            once.side = Some(Side::Right);
            once.arm = true;
            let mut deny = Choice::new("Ablehnen", Reply::Decide("deny"));
            deny.side = Some(Side::Down);
            deny.arm = true;
            deny.danger = true;
            (vec![once, deny], vec![])
        }
        Form::Ask | Form::Prompt => {
            if request.terminal_only() {
                let pending = request.prompt.as_ref().is_some_and(|p| !p.interactive)
                    && request.state == RequestState::Pending;
                let mut only = if pending {
                    Choice::new("Gesehen", Reply::Text("Gesehen".into()))
                } else {
                    Choice::new("Gesehen", Reply::Seen)
                };
                only.side = Some(Side::Right);
                return (vec![only], vec![]);
            }
            // A delivery the person makes for a handoff: only what the server takes for it.
            if let Some(handoff) = request.handoff.as_ref().filter(|_| request.to.is_none()) {
                let field = if handoff.form == "credential" { Field::Credential } else { Field::Reply };
                return (vec![], vec![field]);
            }
            let q = &request.question;
            let out = q
                .options
                .iter()
                .take(4)
                .map(|option| {
                    // Multiple choice is answered with selections; this version picks one
                    // (ticking several is an open difference, see the README).
                    let reply = if q.multiple { Reply::Selections(vec![option.clone()]) } else { Reply::Text(option.clone()) };
                    let mut choice = Choice::new(option, reply);
                    choice.recommended = *option == q.recommended;
                    choice.hint = choice.recommended.then_some("Empfohlen");
                    choice.side = choice.recommended.then_some(Side::Right);
                    choice
                })
                .collect();
            let fields = if q.multiple {
                // The server takes neither free text nor a credential for multiple choice.
                vec![]
            } else if request.prompt.is_some() {
                vec![Field::Reply]
            } else {
                vec![Field::Reply, Field::Credential]
            };
            (out, fields)
        }
    }
}

/// The choices of an inbox item that points at a request. A request this version has not
/// read offers none.
pub fn item_choices(item: &InboxItem, me: &str, picked: &[String]) -> (Vec<Choice>, Vec<Field>) {
    match &item.request {
        Some(request) => choices(request, me, picked),
        // Not read yet (a failed or still missing lookup): the next refresh tries again, and
        // nothing on the card lets a person clear a question that may still be waiting.
        None => (vec![], vec![]),
    }
}

/// Blocker or record. A blocker stops a person or an agent until this person acts and is a
/// card in the pile. A record ("Notiert") is something an agent wrote down for its own work,
/// or for another agent of the same owner: nobody waits for it, it is not in the pile and not
/// in the rail's number. This is the one place that decides, as the web's `inbox/classify.ts`
/// does; when the server sends the field, this function reads it and nothing else changes.
pub fn is_record(item: &InboxItem, data: &Snapshot) -> bool {
    match item.kind {
        // Hearing that someone mentioned you needs nothing from you.
        InboxKind::Mention => true,
        InboxKind::Draft if item.from_kind.as_deref() == Some("agent") => {
            let maker = data.actor(None, item.from.as_deref());
            let Some(task) = &item.task else { return false };
            let named = task.assignee_id.is_some() || task.assignee.is_some();
            // Nobody named: the agent's own bookkeeping, or a harvested proposal (those are
            // one line in Notiert, gone through together). A person named, or someone this
            // version cannot place: "may I put this on your plan", which is a blocker.
            match data.actor(task.assignee_id.as_deref(), task.assignee.as_deref()) {
                None => !named,
                Some(target) => {
                    target.agent()
                        && maker.is_some_and(|m| m.owner_id.is_some() && m.owner_id == target.owner_id)
                }
            }
        }
        // A card whose only option is to take note of it is not waiting for anyone.
        InboxKind::Request => {
            let (options, fields) = item_choices(item, &data.me.id, &[]);
            fields.is_empty() && options.len() == 1 && options[0].label == "Gesehen"
        }
        _ => false,
    }
}

/// The harvest a draft belongs to: the source it was taken from, as the web's `batch`. Only
/// records are grouped by it; a harvested draft that names a person is a card like any other.
pub fn harvest(item: &InboxItem) -> Option<&str> {
    (item.kind == InboxKind::Draft).then_some(item.task.as_ref()?.source_id.as_deref()?)
}

/// The deadline or due date a card is ordered by (ISO date or time).
fn due(item: &InboxItem) -> Option<String> {
    if let Some(request) = &item.request {
        return Some(request.deadline.clone()).filter(|d| !d.is_empty());
    }
    let task = item.task.as_ref()?;
    if item.kind == InboxKind::Expiry {
        return task.expires_at.map(|at| at.to_rfc3339());
    }
    task.due_on.clone()
}

/// 0 blocks someone else (an agent waiting for an answer or an approval), 1 is due within two
/// days, 2 the rest.
fn tier(item: &InboxItem) -> u8 {
    if matches!(item.kind, InboxKind::Request | InboxKind::Approval | InboxKind::Answer) {
        return 0;
    }
    let soon = (chrono::Local::now() + chrono::Days::new(2)).format("%Y-%m-%d").to_string();
    if item.kind == InboxKind::Expiry || due(item).is_some_and(|d| d.get(..10).unwrap_or(&d) <= soon.as_str()) {
        1
    } else {
        2
    }
}

/// Whether a card comes from an agent (people's come first).
pub fn from_agent(item: &InboxItem, data: &Snapshot) -> bool {
    if item.kind == InboxKind::Request {
        return true;
    }
    data.actor(None, item.from.as_deref()).map_or(item.from_kind.as_deref() == Some("agent"), |a| a.agent())
}

/// The one order of the pile, as the web's `inbox/order.ts`: people before agents, then what
/// blocks someone, what is due, the rest; inside, the earlier deadline, then the older card.
pub fn compare(a: &InboxItem, b: &InboxItem, data: &Snapshot) -> std::cmp::Ordering {
    from_agent(a, data)
        .cmp(&from_agent(b, data))
        .then_with(|| tier(a).cmp(&tier(b)))
        .then_with(|| match (due(a), due(b)) {
            (Some(x), Some(y)) => x.cmp(&y),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        })
        .then_with(|| a.created_at.cmp(&b.created_at))
        .then_with(|| a.id.cmp(&b.id))
}

/// Who sent a card, at a glance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sender {
    /// A colleague (or yourself).
    Person(String),
    /// One of your own agents.
    MyAgent(String),
    /// A colleague's agent, and whose.
    TheirAgent(String, String),
    /// Zack itself (an expiring backlog task).
    System,
}

pub fn sender(item: &InboxItem, data: &Snapshot) -> Sender {
    let handle = item
        .request
        .as_ref()
        .and_then(|r| r.from.clone())
        .or_else(|| item.from.clone());
    let Some(handle) = handle else { return Sender::System };
    let actor = data.actor(None, Some(&handle));
    let agent = actor.map_or(
        item.kind == InboxKind::Request || item.from_kind.as_deref() == Some("agent"),
        |a| a.agent(),
    );
    if !agent {
        return Sender::Person(actor.map_or(handle, |a| a.name.clone()));
    }
    let owner = actor.and_then(|a| a.owner_id.as_deref());
    match owner {
        Some(owner) if owner == data.me.id => Sender::MyAgent(handle),
        Some(owner) => {
            let name = data
                .actor(Some(owner), None)
                .map_or_else(|| "jemand anderem".to_string(), |o| o.name.clone());
            Sender::TheirAgent(handle, name)
        }
        None if item.kind == InboxKind::Request => Sender::MyAgent(handle),
        None => Sender::TheirAgent(handle, "jemand anderem".into()),
    }
}

impl Sender {
    pub fn agent(&self) -> bool {
        matches!(self, Sender::MyAgent(_) | Sender::TheirAgent(..))
    }
    /// "Dein Agent", "Agent von Mara Feld", "" for people.
    pub fn relation(&self) -> Option<String> {
        match self {
            Sender::MyAgent(_) => Some("Dein Agent".into()),
            Sender::TheirAgent(_, owner) => Some(format!("Agent von {owner}")),
            Sender::Person(_) | Sender::System => None,
        }
    }
    pub fn name(&self) -> &str {
        match self {
            Sender::Person(name) | Sender::MyAgent(name) | Sender::TheirAgent(name, _) => name,
            Sender::System => "Zack",
        }
    }
}

/// The text of a system notification for a new blocker: the question itself, not the kind.
pub fn notification(item: &InboxItem) -> (String, String) {
    if let Some(request) = &item.request {
        let title = match request.form() {
            Form::Approval => "Freigabe erforderlich",
            Form::Action => "Kurz übernehmen",
            Form::Clarify => "Auftrag klären",
            Form::Handoff => "Übergabe prüfen",
            Form::Prompt => "Sitzung wartet auf dich",
            Form::Ask => "Frage an dich",
        };
        let body = if request.question.question.trim().is_empty() {
            facts(request).first().map(|(_, v)| v.clone()).unwrap_or_default()
        } else {
            request.question.question.clone()
        };
        return (format!("{title} · {}", request.who()), body);
    }
    let title = item.task.as_ref().map_or("Neuer Eintrag", |t| t.title.as_str());
    ("Neu in deiner Inbox".into(), title.into())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_partial_approval_payload_offers_no_yes() {
        let request: Request = serde_json::from_value(serde_json::json!({
            "approval": { "payload": { "kind": "send-external", "target": "", "values": [] } }
        }))
        .unwrap();
        let (choices, fields) = choices(&request, "me", &[]);
        assert!(choices.iter().all(|c| c.label != "Freigeben"));
        assert!(fields.is_empty());
    }

    #[test]
    fn an_approval_with_a_parameter_missing_its_name_or_value_cannot_be_granted() {
        let approval = |values: serde_json::Value| -> Request {
            serde_json::from_value(serde_json::json!({
                "approval": { "payload": { "kind": "send-external", "target": "Angebot senden", "values": values } }
            }))
            .unwrap()
        };
        let yes = |request: &Request| choices(request, "me", &[]).0.iter().any(|c| c.label == "Freigeben");
        assert!(yes(&approval(serde_json::json!([{ "name": "Betrag", "value": 12 }, { "name": "An", "value": "a@b.example" }]))));
        for broken in [
            serde_json::json!([{ "name": "Betrag", "value": 12 }, { "value": "a@b.example" }]),
            serde_json::json!([{ "name": "Betrag", "value": 12 }, { "name": "  ", "value": "x" }]),
            serde_json::json!([{ "name": "Betrag" }]),
            serde_json::json!([{ "name": "Betrag", "value": null }]),
            serde_json::json!([{ "name": "Betrag", "value": { "cent": 12 } }]),
            serde_json::json!([{ "name": "Betrag", "value": [12] }]),
        ] {
            let request = approval(broken.clone());
            assert!(request.complete_payload().is_none(), "{broken}");
            assert!(!yes(&request), "{broken}");
        }
    }

    #[test]
    fn a_multiple_choice_question_is_answered_with_selections_only() {
        let request: Request = serde_json::from_value(serde_json::json!({
            "question": { "question": "Welche Seiten?", "options": ["Start", "Preise"], "recommended": "Start", "multiple": true }
        }))
        .unwrap();
        let (choices, fields) = choices(&request, "me", &[]);
        assert!(matches!(&choices[1].reply, Reply::Selections(s) if s == &["Preise".to_string()]));
        assert!(fields.is_empty());
    }

    #[test]
    fn a_withdrawn_request_is_a_notice_to_take_note_of() {
        let mut item = item("r", InboxKind::Request, "helper", None);
        item.request = Some(Box::new(serde_json::from_value(serde_json::json!({
            "state": "withdrawn",
            "question": { "question": "Welche Variante?", "options": ["A", "B"], "recommended": "A" }
        })).unwrap()));
        let (options, fields) = item_choices(&item, "me", &[]);
        assert_eq!(options.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["Gesehen"]);
        assert!(fields.is_empty());
        assert!(is_record(&item, &data()));
    }

    #[test]
    fn an_unread_request_cannot_be_cleared_and_stays_in_the_pile() {
        let item = item("r", InboxKind::Request, "helper", None);
        let (options, fields) = item_choices(&item, "me", &[]);
        assert!(options.is_empty() && fields.is_empty());
        assert!(!is_record(&item, &data()));
    }

    #[test]
    fn a_draft_for_someone_this_version_cannot_place_is_a_blocker() {
        let item = item("d", InboxKind::Draft, "helper", Some("unbekannt"));
        assert!(!is_record(&item, &data()));
    }

    use super::*;
    use crate::api::{Actor, Task};
    use serde_json::json;

    fn actor(id: &str, kind: &str, owner: Option<&str>) -> Actor {
        Actor {
            id: id.into(),
            handle: id.into(),
            name: id.to_uppercase(),
            kind: kind.into(),
            owner_id: owner.map(Into::into),
            ..Actor::default()
        }
    }

    fn data() -> Snapshot {
        Snapshot {
            me: actor("me", "human", None),
            actors: vec![
                actor("me", "human", None),
                actor("mara", "human", None),
                actor("bot", "agent", Some("me")),
                actor("helper", "agent", Some("me")),
                actor("maras-bot", "agent", Some("mara")),
            ],
            ..Snapshot::default()
        }
    }

    fn item(id: &str, kind: InboxKind, from: &str, assignee: Option<&str>) -> InboxItem {
        let data = data();
        InboxItem {
            id: id.into(),
            kind,
            task: Some(Task {
                id: id.into(),
                assignee: assignee.map(Into::into),
                assignee_id: assignee.map(Into::into),
                ..Task::default()
            }),
            comment_id: None,
            from: Some(from.into()),
            from_kind: data.actor(None, Some(from)).map(|a| a.kind.clone()),
            comment: None,
            patch: None,
            created_at: None,
            also: Vec::new(),
            request: None,
            title: None,
            time_week_id: None,
            week: None,
            week_actor: None,
            week_note: None,
            time_entry_id: None,
        }
    }

    fn request(value: serde_json::Value) -> Request {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn an_agents_own_draft_is_a_record_and_a_draft_for_a_person_is_a_blocker() {
        let data = data();
        assert!(is_record(&item("a", InboxKind::Draft, "bot", None), &data));
        assert!(is_record(&item("b", InboxKind::Draft, "bot", Some("helper")), &data));
        assert!(!is_record(&item("c", InboxKind::Draft, "bot", Some("me")), &data));
        assert!(!is_record(&item("d", InboxKind::Draft, "bot", Some("maras-bot")), &data));
        assert!(!is_record(&item("e", InboxKind::Draft, "mara", None), &data));
        assert!(is_record(&item("f", InboxKind::Mention, "mara", Some("me")), &data));
        assert!(!is_record(&item("g", InboxKind::Assigned, "maras-bot", Some("me")), &data));
    }

    #[test]
    fn people_come_before_agents_then_deadline_then_age() {
        let data = data();
        let mut cards = vec![
            item("agent-old", InboxKind::Assigned, "bot", Some("me")),
            item("person", InboxKind::Assigned, "mara", Some("me")),
            item("their-agent", InboxKind::Assigned, "maras-bot", Some("me")),
        ];
        cards[0].created_at = Some("2026-12-01T00:00:00Z".into());
        cards[2].created_at = Some("2026-12-02T00:00:00Z".into());
        let mut asked = item("question", InboxKind::Request, "bot", None);
        asked.task = None;
        asked.request = Some(Box::new(request(json!({
            "id": "r1", "deadline": "2026-12-03T00:00:00Z", "from": "bot",
            "question": {"question": "Welche?", "options": ["A", "B"], "recommended": "A"}
        }))));
        cards.push(asked);
        cards.sort_by(|a, b| compare(a, b, &data));
        let order: Vec<_> = cards.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(order, ["person", "question", "agent-old", "their-agent"]);
    }

    #[test]
    fn a_question_offers_its_options_with_the_recommended_one_on_the_right() {
        let asked = request(json!({
            "id": "r1", "ownerId": "me", "state": "pending", "deadline": "2026-12-09T17:00:00Z",
            "question": {
                "question": "Welche Variante?", "options": ["Schmal", "Breit", "Beide"],
                "recommended": "Breit", "fallback": "Ich nehme Breit."
            },
            "somethingNew": {"the": "server grew"}
        }));
        let (options, fields) = choices(&asked, "me", &[]);
        assert_eq!(options.len(), 3);
        assert_eq!(options.iter().filter(|o| o.side == Some(Side::Right)).count(), 1);
        assert_eq!(options[1].hint, Some("Empfohlen"));
        assert_eq!(fields, [Field::Reply, Field::Credential]);
        assert!(until(&asked).unwrap().ends_with("Ich nehme Breit."));
    }

    #[test]
    fn an_approval_shows_exactly_what_is_bound_and_arms_before_yes() {
        let approval = request(json!({
            "id": "r2", "ownerId": "me", "state": "pending",
            "question": {"question": "Rechnung senden"},
            "approval": {"fingerprint": "x", "payload": {
                "kind": "send-external", "target": "Rechnung an Kunde Nord",
                "values": [{"name": "Empfänger", "value": "buchhaltung@nord.example"},
                           {"name": "Betrag (Cent)", "value": 129900}]
            }}
        }));
        assert_eq!(approval.form(), Form::Approval);
        let facts = facts(&approval);
        assert_eq!(facts[0], ("Art der Aktion".into(), "Extern senden".into()));
        assert_eq!(facts[2].1, "129900");
        let (options, fields) = choices(&approval, "me", &[]);
        assert!(options[0].arm && options[0].side == Some(Side::Right));
        assert_eq!(options[1].side, Some(Side::Down));
        assert_eq!(fields, [Field::Change]);
    }

    #[test]
    fn unknown_values_and_a_finished_prompt_become_records() {
        let prompt = request(json!({
            "id": "r3", "state": "somethingelse",
            "prompt": {"harness": "codex", "machine": "m", "cwd": "/", "session": "s", "interactive": false}
        }));
        assert_eq!(prompt.state, RequestState::Unknown);
        let mut row = item("p", InboxKind::Request, "bot", None);
        row.request = Some(Box::new(prompt));
        assert!(is_record(&row, &data()));
    }

    #[test]
    fn clarifications_step_through_and_send_all_selections() {
        let clarify = request(json!({
            "id": "r4", "state": "pending",
            "clarify": [
                {"question": "Wer?", "options": ["Wir", "Sie"], "recommended": "Wir"},
                {"question": "Wann?", "options": ["Jetzt", "Später"], "recommended": "Später"}
            ]
        }));
        let (first, _) = choices(&clarify, "me", &[]);
        assert!(first.iter().all(|c| c.step));
        let (second, _) = choices(&clarify, "me", &["Sie".into()]);
        assert!(second.iter().all(|c| !c.step));
        assert!(matches!(&second[1].reply, Reply::Selections(s) if s == &["Sie".to_string(), "Später".to_string()]));
    }

    #[test]
    fn senders_say_whose_agent_it_is() {
        let data = data();
        assert_eq!(sender(&item("a", InboxKind::Assigned, "mara", None), &data), Sender::Person("MARA".into()));
        assert_eq!(sender(&item("b", InboxKind::Assigned, "bot", None), &data), Sender::MyAgent("bot".into()));
        assert_eq!(
            sender(&item("c", InboxKind::Assigned, "maras-bot", None), &data),
            Sender::TheirAgent("maras-bot".into(), "MARA".into())
        );
    }

    #[test]
    fn a_secret_never_prints() {
        let secret = Secret::new("hunter2".into());
        assert_eq!(format!("{secret:?}"), "Secret([redacted])");
        let edit = RequestEdit {
            item: item("x", InboxKind::Request, "bot", None),
            reply: Reply::Credential(secret),
        };
        assert!(!format!("{edit:?}").contains("hunter2"));
        assert!(!edit.reply.undoable());
    }
}
