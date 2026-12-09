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
    /// Taken back by the asker (`request.stop` with a reason): a notice, nothing to answer.
    pub withdrawal: Option<Withdrawal>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Withdrawal {
    /// The handle of who took it back.
    pub by: String,
    pub reason: String,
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
    /// A key request (`resource: key-review`): which keys, for whom, for how long.
    pub review: Option<KeyReview>,
}

/// A key request as the server writes it for this reviewer (`KeyReviewCard` in the schema):
/// the data every app writes its sentence from.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct KeyReview {
    /// The batch `key.status` reports on.
    pub batch: String,
    /// `person` (the agent's own person decides first) or `owner` (a collection's owner).
    pub stage: String,
    /// Every key this reviewer decides; approving takes a subset of them.
    pub keys: Vec<String>,
    pub card: Option<KeyCard>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct KeyWho {
    pub id: String,
    pub handle: String,
    pub name: String,
    pub kind: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct KeyPart {
    /// The collection's name.
    pub bundle: String,
    pub purpose: String,
    /// A person's own keys rather than a shared collection.
    pub personal: bool,
    pub keys: Vec<String>,
    pub owner: KeyWho,
    /// Who decides after this card; `None` when this card is the last.
    pub next: Option<KeyWho>,
    pub prior: Option<PriorKeyRelease>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct PriorKeyRelease {
    pub handle: String,
    pub machine: Option<String>,
    pub installation: bool,
    pub until: String,
    pub names: Vec<String>,
    pub differences: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Vouched {
    pub removed: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct KeyCard {
    pub agent: KeyWho,
    pub person: KeyWho,
    pub reason: String,
    pub minutes: u32,
    pub machine: Option<String>,
    pub installation: bool,
    pub task: Option<u32>,
    pub items: Vec<KeyPart>,
    pub vouched: Option<Vouched>,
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
    pub shared: bool,
    pub evidence_needed: String,
    pub form: String,
    pub slot: Option<String>,
    /// Set when the person took the hand-over over from a lost run.
    pub recovered_run_id: Option<String>,
    /// Given back with a reason (`request.return`): a notice for the one who handed it over.
    pub returned_at: Option<String>,
    /// Who gave it back, last one last.
    pub returned_by: Vec<String>,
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
    /// The options picked: of a multiple choice, or one per clarification.
    pub selections: Option<Vec<String>>,
    /// The asking agent's handle.
    pub from: Option<String>,
    /// The agent a handoff goes to.
    pub to: Option<String>,
    /// The linked task's number.
    pub task: Option<u32>,
    /// The linked task's title: the secondary line under the asking agent's words.
    pub task_title: Option<String>,
    pub answered_at: Option<String>,
    pub fallback_at: Option<String>,
    /// A Freigabe's or a takeover's verdict: `yes`, `change` or `no` (a takeover that can't be done).
    pub verdict: Option<String>,
    pub closed_at: Option<String>,
    pub stopped_at: Option<String>,
    /// Who a hand-over goes to (an agent, or the person who took it over).
    pub target_id: Option<String>,
    /// The lost run a recovery question is about.
    pub recovery_run_id: Option<String>,
    /// Where a hand-over stands, in the words of the A2A task states (`submitted`, `working`,
    /// `input_required`, `completed`, `rejected`, `canceled`, `failed`).
    pub status: Option<String>,
    /// Whether a credential was delivered; the reference itself is not kept.
    pub secret_ref: Option<serde::de::IgnoredAny>,
    /// The autonomy preset an automatic hand-over ran under.
    pub autonomy: Option<String>,
    /// What the agent that did a hand-over showed for it.
    pub evidence: Option<String>,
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
        } else if self.handoff.as_ref().is_some_and(|h| h.recovered_run_id.is_none()) && self.to.is_some() {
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

    /// The person took this hand-over over from a lost run: they deliver it, or give it back.
    pub fn took_over(&self, me: &str) -> bool {
        self.handoff.as_ref().is_some_and(|h| h.recovered_run_id.is_some()) && self.target_id.as_deref() == Some(me)
    }

    /// A key request this person decides: the keys, the collections and the sentence.
    pub fn key_review(&self) -> Option<(&KeyReview, &KeyCard)> {
        let review = self.approval.as_ref()?.review.as_ref()?;
        Some((review, review.card.as_ref()?))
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
    if let Some(request) = request {
        if request.question.withdrawal.is_some() || request.state == RequestState::Withdrawn {
            return "Zurückgezogen";
        }
        if request.handoff.as_ref().is_some_and(|h| h.returned_at.is_some()) {
            return "Zurückgegeben";
        }
        if request.key_review().is_some() {
            return "Schlüssel-Anfrage";
        }
        if request.recovery_run_id.is_some() {
            return "Verlorener Lauf";
        }
        if request.handoff.as_ref().is_some_and(|h| h.recovered_run_id.is_some()) {
            return "Übergabe übernommen";
        }
    }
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
    if let Some((_, card)) = request.key_review() {
        return format!("Wofür: {}", card.reason);
    }
    if request.handoff.as_ref().is_some_and(|h| h.recovered_run_id.is_some()) {
        return "Du hast diese Übergabe übernommen.".into();
    }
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
        Form::Action if request.expired() => settled_status(request),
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
    /// A key request approved for exactly these keys (`request.answer verdict yes approvedKeys`).
    Keys(Vec<String>),
    /// A key request declined, with the note the agent reads (`request.answer verdict no`).
    KeysDeclined(Option<String>),
    /// A hand-over the person took over, given back with a reason (`request.return`).
    Return(String),
    /// Nothing to answer any more: the card is only taken note of (`inbox.clear`).
    Seen,
}

impl Reply {
    /// Whether the server can take it back (`history.revert`).
    pub fn undoable(&self) -> bool {
        !matches!(self, Reply::Credential(_) | Reply::Decide(_) | Reply::Keys(_) | Reply::KeysDeclined(_) | Reply::Return(_))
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
            Reply::Verdict("no", _) if self.item.request.as_ref().is_some_and(|r| r.action.is_some()) => {
                crate::i18n::messages::inbox_takeover_cannot_done().into()
            }
            Reply::Verdict("no", _) => "Abgelehnt".into(),
            Reply::Verdict(..) => "Änderung erbeten".into(),
            Reply::Selections(picked) => picked.iter().map(|p| format!("„{p}“")).collect::<Vec<_>>().join(", "),
            Reply::Credential(_) => match self.item.request.as_ref().and_then(|r| r.credential_delivery()) {
                Some(Some(slot)) => format!("Zugangsdaten an „{slot}“ übergeben"),
                _ => "Zugangsdaten übergeben".into(),
            },
            Reply::Decide("once" | "always") => "Erlaubt".into(),
            Reply::Decide(_) => "Abgelehnt".into(),
            Reply::Seen => return "Gesehen".into(),
            // A key decision's own sentence comes from `key.status` once it went through.
            Reply::Keys(keys) => return format!("{} für {} freigegeben", list_names(keys), key_agent(&self.item)),
            Reply::KeysDeclined(_) => return format!("Anfrage von {} abgelehnt", key_agent(&self.item)),
            Reply::Return(_) => return "Zurückgegeben".into(),
        };
        format!("{what} · {who} arbeitet weiter")
    }
}

/// "SPEECH_KEY", "SPEECH_KEY und SEARCH_KEY", "A, B und C" (the web's `listNames`).
pub fn list_names(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} und {last}", rest.join(", ")),
    }
}

/// "10 Minuten", "2 Stunden", "1 Tag" (the web's `minutesText`).
pub fn minutes_text(minutes: u32) -> String {
    if minutes > 0 && minutes % 1440 == 0 {
        let days = minutes / 1440;
        format!("{days} {}", if days == 1 { "Tag" } else { "Tage" })
    } else if minutes > 0 && minutes % 60 == 0 {
        let hours = minutes / 60;
        format!("{hours} {}", if hours == 1 { "Stunde" } else { "Stunden" })
    } else {
        format!("{minutes} {}", if minutes == 1 { "Minute" } else { "Minuten" })
    }
}

/// Who a key request is for: "@funke", or the person asking for themselves.
fn key_agent(item: &InboxItem) -> String {
    match item.request.as_deref().and_then(Request::key_review) {
        Some((_, card)) if card.agent.kind == "agent" => format!("@{}", card.agent.handle),
        Some((_, card)) => card.person.name.clone(),
        None => "den Agent".into(),
    }
}

/// Where a key lives, in words: „praxis“, or someone's own keys.
fn collection_words(part: &KeyPart) -> String {
    if part.personal { format!("den eigenen von {}", part.owner.name) } else { format!("„{}“", part.bundle) }
}

/// A collection's heading on the card: "Sammlung praxis", or "Robins eigene Schlüssel".
pub fn collection_heading(part: &KeyPart) -> String {
    if part.personal { format!("{}s eigene Schlüssel", part.owner.name) } else { format!("Sammlung {}", part.bundle) }
}

/// Keys with their collection: "DATABASE_URL und STRIPE_KEY aus „praxis“ und SPEECH_KEY aus …".
fn from_collections(parts: &[(&KeyPart, Vec<String>)]) -> String {
    parts
        .iter()
        .filter(|(_, keys)| !keys.is_empty())
        .map(|(part, keys)| format!("{} aus {}", list_names(keys), collection_words(part)))
        .collect::<Vec<_>>()
        .join(" und ")
}

/// The value the server offered for a key of a collection: `collection/NAME` since keys are
/// named per collection, a bare name on cards from before. `None` when it offered neither.
pub fn offered(part: &KeyPart, key: &str, offered: &[String]) -> Option<String> {
    [format!("{}/{key}", part.bundle), key.to_string()].into_iter().find(|value| offered.contains(value))
}

/// The checkboxes of a key request, one group per collection (the web's `keyGroups`). Each
/// box is `(value, label)`: the value goes back to the server as it came, the label is the
/// name. Anything offered that the card does not explain stays visible under "Weitere".
pub struct KeyGroup<'a> {
    pub heading: String,
    /// The collection, or `None` for the "Weitere" group.
    pub part: Option<&'a KeyPart>,
    pub choices: Vec<(String, String)>,
}

pub fn key_groups<'a>(card: &'a KeyCard, offered_values: &[String]) -> Vec<KeyGroup<'a>> {
    let mut groups: Vec<KeyGroup> = card
        .items
        .iter()
        .map(|part| KeyGroup {
            heading: collection_heading(part),
            part: Some(part),
            choices: part
                .keys
                .iter()
                .filter_map(|key| offered(part, key, offered_values).map(|value| (value, key.clone())))
                .collect(),
        })
        .collect();
    let placed: Vec<&String> = groups.iter().flat_map(|g| g.choices.iter().map(|(value, _)| value)).collect();
    let rest: Vec<(String, String)> =
        offered_values.iter().filter(|v| !placed.contains(v)).map(|v| (v.clone(), v.clone())).collect();
    if !rest.is_empty() {
        groups.push(KeyGroup { heading: "Weitere".into(), part: None, choices: rest });
    }
    groups.retain(|g| !g.choices.is_empty());
    groups
}

/// The key request's sentence, short for the card title (the web's `keySentence`, short):
/// "@funke möchte SPEECH_KEY aus „praxis“ nutzen.", "@funke möchte 3 Schlüssel aus „praxis“ nutzen."
pub fn key_sentence(card: &KeyCard, me: &str) -> String {
    let all: Vec<String> = card.items.iter().flat_map(|part| part.keys.clone()).collect();
    let keys = if all.len() > 2 {
        match card.items.as_slice() {
            [only] => format!("{} Schlüssel aus {}", all.len(), collection_words(only)),
            _ => format!("{} Schlüssel", all.len()),
        }
    } else {
        from_collections(&card.items.iter().map(|part| (part, part.keys.clone())).collect::<Vec<_>>())
    };
    if card.agent.kind != "agent" {
        return if card.person.id == me {
            format!("Du möchtest {keys} nutzen.")
        } else {
            format!("{} möchte {keys} nutzen.", card.person.name)
        };
    }
    format!("@{} möchte {keys} nutzen.", card.agent.handle)
}

pub fn key_machine_label(machine: Option<&str>, installation: bool) -> String {
    use crate::i18n::messages;
    match machine {
        Some(machine) if installation => messages::key_extensions_verified_installation(machine),
        Some(machine) => messages::key_extensions_reported_machine(machine),
        None => messages::key_extensions_any_machine().into(),
    }
}

pub fn key_extension(card: &KeyCard) -> bool {
    card.installation && !card.items.is_empty() && card.items.iter().all(|part|
        part.prior.as_ref().is_some_and(|prior| prior.differences.is_empty()))
}

pub fn key_release_lines(card: &KeyCard, until: impl Fn(&str) -> String) -> Vec<String> {
    use crate::i18n::messages;
    let mut lines = Vec::new();
    for part in &card.items {
        let Some(prior) = &part.prior else { continue };
        let machine = key_machine_label(prior.machine.as_deref(), prior.installation);
        lines.push(messages::key_extensions_prior(&prior.handle, &part.bundle, machine, until(&prior.until)));
        for difference in &prior.differences {
            let text = match difference.as_str() {
                "names" => messages::key_extensions_names_differ(list_names(&prior.names)),
                "time" => messages::key_extensions_time_differs().into(),
                "scope" => messages::key_extensions_scope_differs().into(),
                "machine" => messages::key_extensions_machine_differs().into(),
                _ => continue,
            };
            lines.push(text);
        }
    }
    if key_extension(card) {
        let machine = key_machine_label(card.machine.as_deref(), card.installation);
        lines.push(messages::key_extensions_extend_prompt(&card.agent.handle, machine));
    }
    lines
}

/// When each ticked key starts to apply (the web's `keyTiming`): at this approval for keys
/// this person decides alone, after the collection owner's for the others. `ticked` holds the
/// values as offered (`collection/NAME`, or bare names on cards from before collections).
pub fn key_timing(card: &KeyCard, ticked: &[String]) -> String {
    let time = minutes_text(card.minutes);
    let chosen = |part: &KeyPart| -> Vec<String> {
        part.keys
            .iter()
            .filter(|k| ticked.contains(&format!("{}/{k}", part.bundle)) || ticked.contains(k))
            .cloned()
            .collect()
    };
    // Several collections on one card: say which key comes from where.
    let named = |parts: &[&KeyPart]| {
        if card.items.len() > 1 {
            from_collections(&parts.iter().map(|part| (*part, chosen(part))).collect::<Vec<_>>())
        } else {
            list_names(&parts.iter().flat_map(|part| chosen(part)).collect::<Vec<_>>())
        }
    };
    let now: Vec<&KeyPart> = card.items.iter().filter(|part| part.next.is_none() && !chosen(part).is_empty()).collect();
    let mut later: Vec<(String, Vec<&KeyPart>)> = Vec::new();
    for part in &card.items {
        let Some(next) = &part.next else { continue };
        if chosen(part).is_empty() {
            continue;
        }
        match later.iter_mut().find(|(name, _)| *name == next.name) {
            Some((_, list)) => list.push(part),
            None => later.push((next.name.clone(), vec![part])),
        }
    }
    if later.is_empty() {
        return format!("Gilt {time} ab deiner Freigabe.");
    }
    if now.is_empty() && later.len() == 1 {
        let name = &later[0].0;
        return format!("Gilt {time}, sobald auch {name} freigibt, denn es ist die Sammlung von {name}.");
    }
    let mut parts = Vec::new();
    if !now.is_empty() {
        let count: usize = now.iter().map(|part| chosen(part).len()).sum();
        parts.push(format!("{} {} ab deiner Freigabe", named(&now), if count > 1 { "gelten" } else { "gilt" }));
    }
    for (name, items) in &later {
        parts.push(format!("{} erst, wenn auch {name} freigibt", named(items)));
    }
    format!("Je {time}: {}.", parts.join(", "))
}

/// What the person decides on, in full (the web's `keyFacts`).
pub fn key_facts(card: &KeyCard) -> Vec<(String, String)> {
    let mut facts = Vec::new();
    if let Some(vouched) = &card.vouched {
        let removed = if vouched.removed.is_empty() {
            String::new()
        } else {
            format!(" und {} herausgenommen", list_names(&vouched.removed))
        };
        facts.push(("Schon entschieden".to_string(), format!("{} hat zugestimmt{removed}.", card.person.name)));
    }
    for part in &card.items {
        let name = collection_heading(part);
        let purpose = if !part.purpose.is_empty() && !part.personal { format!(" · {}", part.purpose) } else { String::new() };
        facts.push((name, format!("{}{purpose}", list_names(&part.keys))));
    }
    use crate::i18n::messages;
    facts.push((messages::key_extensions_machine().into(), key_machine_label(card.machine.as_deref(), card.installation)));
    if let Some(task) = card.task {
        facts.push(("Aufgabe".into(), format!("Z-{task}")));
    }
    facts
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
    /// A hint worked out for this card ("10 Minuten", "danach Mara").
    pub hint_text: Option<String>,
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
            hint_text: None,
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
    /// "Mit Nachricht ablehnen" on a key request: the note the agent reads with the refusal.
    Decline,
    /// "Zurückgeben" on a hand-over the person took over: the reason it goes back with.
    Return,
    /// "Geht nicht" on a takeover: the reason the agent reads (`verdict no`).
    Cannot,
}

impl Field {
    pub fn key(self) -> &'static str {
        match self {
            Field::Reply => "request-reply",
            Field::Change => "request-change",
            Field::Credential => "request-credential",
            Field::Decline => "request-decline",
            Field::Return => "request-return",
            Field::Cannot => "request-cannot",
        }
    }
    pub fn caption(self) -> &'static str {
        match self {
            Field::Reply => "Antworten",
            Field::Change => "Ändern",
            Field::Credential => "Zugangsdaten übergeben",
            Field::Decline => "Mit Nachricht ablehnen",
            Field::Return => "Zurückgeben",
            Field::Cannot => crate::i18n::messages::inbox_takeover_cannot(),
        }
    }
    pub fn hint(self) -> &'static str {
        match self {
            Field::Reply => "Eigene Antwort",
            Field::Change => "Was soll sich ändern?",
            Field::Credential => "Zugangsdaten",
            Field::Decline => "Nachricht an den Agent",
            Field::Return => "Grund für die Rückgabe",
            Field::Cannot => crate::i18n::messages::inbox_takeover_cannot(),
        }
    }
}

/// Everything a request card offers. `picked` are the clarifications already chosen, `off`
/// the keys of a key request the person unticked.
pub fn choices(request: &Request, me: &str, picked: &[String], off: &[String], may_grant: bool) -> (Vec<Choice>, Vec<Field>) {
    let seen = || {
        let mut seen = Choice::new("Gesehen", Reply::Seen);
        seen.side = Some(Side::Right);
        seen
    };
    // Withdrawn by the asker: the server takes no answer, so it is only taken note of (a
    // record under Notiert, not counted), as on the web.
    if request.state == RequestState::Withdrawn || request.question.withdrawal.is_some() {
        return (vec![seen()], vec![]);
    }
    // Given back by whoever took it over: only to read, under Notiert.
    if request.handoff.as_ref().is_some_and(|h| h.returned_at.is_some()) {
        return (vec![seen()], vec![]);
    }
    if request.state == RequestState::Answered || request.stopped_at.is_some() {
        return (vec![seen()], vec![]);
    }
    let expired = request.expired();
    // A key request: approve all or the ticked keys, or decline (with a note). Nothing of it can
    // be taken back from history, so a swipe or an arrow only arms the approval.
    if let Some((review, card)) = request.key_review().filter(|_| !expired) {
        use crate::i18n::messages;
        let extension = key_extension(card);
        let values: Vec<String> = review.keys.iter().filter(|k| extension || !off.contains(k)).cloned().collect();
        let mut out = Vec::new();
        if !values.is_empty() {
            let label = if extension {
                messages::key_extensions_extend_button().into()
            } else if values.len() == review.keys.len() {
                if review.keys.len() == 1 { "Freigeben".to_string() } else { "Alle freigeben".to_string() }
            } else {
                format!("{} von {} freigeben", values.len(), review.keys.len())
            };
            let mut yes = Choice::new(label, Reply::Keys(values));
            yes.side = Some(Side::Right);
            yes.arm = true;
            yes.hint_text = Some(match card.items.iter().find_map(|part| part.next.as_ref()) {
                Some(next) => format!("danach {}", next.name),
                None if extension => messages::key_extensions_expiry_unchanged().into(),
                None => minutes_text(card.minutes),
            });
            out.push(yes);
        }
        let mut no = Choice::new("Ablehnen", Reply::KeysDeclined(None));
        no.side = Some(Side::Down);
        no.danger = true;
        out.push(no);
        return (out, vec![Field::Decline]);
    }
    // A takeover past its deadline: the agent went on with its fallback.
    if (request.took_over(me) || request.action.is_some()) && expired {
        return (vec![seen()], vec![]);
    }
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
        // One click releases the agent either way: done, or can't with a reason.
        Form::Action => {
            let mut done = Choice::new(crate::i18n::messages::inbox_takeover_done(), Reply::Text("Erledigt".into()));
            done.side = Some(Side::Right);
            done.recommended = true;
            (vec![done], vec![Field::Cannot])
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
            let mut options = vec![once, deny];
            if let Some(handoff) = request.handoff.as_ref().filter(|handoff| {
                may_grant && handoff.shared && handoff.form == "text"
            }) && let Some(capability) = handoff.capability.as_ref().filter(|tag| !tag.is_empty()) {
                let mut always = Choice::new("Bis Mitternacht erlauben", Reply::Decide("always"));
                always.hint_text = Some(capability.clone());
                always.arm = true;
                options.push(always);
            }
            (options, vec![])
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
            // A hand-over the person took over: deliver the result, or give it back with a reason.
            if request.took_over(me) {
                return (vec![], vec![Field::Reply, Field::Return]);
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
pub fn item_choices(item: &InboxItem, me: &str, picked: &[String], off: &[String], may_grant: bool) -> (Vec<Choice>, Vec<Field>) {
    match &item.request {
        Some(request) => choices(request, me, picked, off, may_grant),
        // Not read yet (a failed or still missing lookup): the next refresh tries again, and
        // nothing on the card lets a person clear a question that may still be waiting.
        None => (vec![], vec![]),
    }
}

/// The harvest a draft belongs to: the source it was taken from, as the web's `batch`. Only
/// records are grouped by it; a harvested draft that names a person is a card like any other.
///
/// Drafts without a source that an agent made for the person (not an agent's own note, whose
/// assignee is an agent) are one line by their agent, `drafts:<handle>`: the server keeps a
/// person's own agents' drafts out of the pile (`ownAgentDraft` in `inbox-cards.ts`).
pub fn harvest(item: &InboxItem) -> Option<String> {
    if item.kind != InboxKind::Draft {
        return None;
    }
    let task = item.task.as_ref()?;
    if let Some(source) = &task.source_id {
        return Some(source.clone());
    }
    let from = item.from.as_deref()?;
    (task.assignee_kind.as_deref() != Some("agent")).then(|| format!("drafts:{from}"))
}

/// The deadline or due date a card is ordered by (ISO date or time), as the web's cards set
/// `due`: a request's deadline, an expiring task's day, a task's due date.
fn due(item: &InboxItem) -> Option<String> {
    if let Some(request) = &item.request {
        return Some(request.deadline.clone()).filter(|d| !d.is_empty());
    }
    if item.is_burst() {
        return None;
    }
    let task = item.task.as_ref()?;
    if item.kind == InboxKind::Expiry {
        return task.expires_at.map(|at| at.date_naive().to_string());
    }
    task.due_on.clone()
}

/// Whether a card comes from an agent (people's come first).
pub fn from_agent(item: &InboxItem, data: &Snapshot) -> bool {
    if item.kind == InboxKind::Request {
        return true;
    }
    data.actor(None, item.from.as_deref()).map_or(item.from_kind.as_deref() == Some("agent"), |a| a.agent())
}

/// The one order of the pile, as the web's `inbox/order.ts`: people before agents; then the
/// earlier deadline; then arrival; then key. The pile holds blockers only, so no kind is special.
pub fn compare(a: &InboxItem, b: &InboxItem, data: &Snapshot) -> std::cmp::Ordering {
    // A draft (one or a bundle) is a proposal: after everything an agent is blocked on.
    let proposal = |item: &InboxItem| item.kind == InboxKind::Draft || item.is_burst();
    from_agent(a, data)
        .cmp(&from_agent(b, data))
        .then_with(|| proposal(a).cmp(&proposal(b)))
        .then_with(|| match (due(a), due(b)) {
            (Some(x), Some(y)) => x.cmp(&y),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        })
        .then_with(|| a.created_at.cmp(&b.created_at))
        .then_with(|| a.card.cmp(&b.card))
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

/// Whether a request read by its id still asks for an answer in Zack: pending, not taken back,
/// closed or stopped, and not a prompt only its terminal can answer.
pub fn waits(request: &Request) -> bool {
    request.state == RequestState::Pending
        && request.question.withdrawal.is_none()
        && request.closed_at.is_none()
        && request.stopped_at.is_none()
        && !request.terminal_only()
}

/// How a request that no longer waits ended, for a link that opens it: done, can't, answered,
/// expired with what the agent did instead, withdrawn, or closed with its task.
pub fn settled_status(request: &Request) -> Option<String> {
    use crate::i18n::messages as m;
    let agent = request.from.clone().unwrap_or_default();
    let at = request
        .answered_at
        .as_deref()
        .or(request.fallback_at.as_deref())
        .unwrap_or(&request.deadline);
    let at = chrono::DateTime::parse_from_rfc3339(at)
        .map(|at| at.with_timezone(&chrono::Local).format("%d.%m.%Y %H:%M").to_string())
        .unwrap_or_else(|_| at.to_string());
    if let Some(withdrawal) = &request.question.withdrawal {
        return Some(m::inbox_settled_withdrawn(&withdrawal.by, &withdrawal.reason));
    }
    if request.closed_at.is_some() {
        return Some(m::inbox_settled_closed().into());
    }
    if request.action.is_some() && request.answered_at.is_some() {
        return Some(if request.verdict.as_deref() == Some("no") {
            m::inbox_settled_cannot(&at, request.answer.as_deref().unwrap_or_default())
        } else {
            m::inbox_settled_done(&agent, &at)
        });
    }
    if request.answered_at.is_some() || request.state == RequestState::Answered {
        return Some(m::inbox_settled_answered(&at));
    }
    if request.state == RequestState::Fallback {
        return Some(m::inbox_settled_expired(&agent, &at, &request.question.fallback));
    }
    None
}

/// What an answered request said, under its status on a link: the verdict, then the answer or
/// the options picked, as the web's settled card lists them. A takeover's status says it all.
pub fn settled_lines(request: &Request) -> Vec<String> {
    use crate::i18n::messages as m;
    if request.action.is_some() {
        return Vec::new();
    }
    let mut lines: Vec<String> = request.verdict.as_deref().map(m::inbox_settled_verdict).into_iter().collect();
    let picked = request.selections.as_deref().unwrap_or_default();
    match request.clarify.as_deref().filter(|c| !c.is_empty()) {
        Some(clarify) => lines.extend(clarify.iter().zip(picked).map(|(c, p)| format!("{} · {p}", c.question))),
        None if request.question.multiple && !picked.is_empty() => lines.push(picked.join(" · ")),
        None => lines.extend(request.answer.as_deref().filter(|a| !a.is_empty()).map(m::inbox_settled_reply)),
    }
    lines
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
        let (choices, fields) = choices(&request, "me", &[], &[], true);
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
        let yes = |request: &Request| choices(request, "me", &[], &[], true).0.iter().any(|c| c.label == "Freigeben");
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
        let (choices, fields) = choices(&request, "me", &[], &[], true);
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
        let (options, fields) = item_choices(&item, "me", &[], &[], true);
        assert_eq!(options.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["Gesehen"]);
        assert!(fields.is_empty());
    }

    #[test]
    fn an_unread_request_cannot_be_cleared_and_stays_in_the_pile() {
        let item = item("r", InboxKind::Request, "helper", None);
        let (options, fields) = item_choices(&item, "me", &[], &[], true);
        assert!(options.is_empty() && fields.is_empty());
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
            from: Some(from.into()),
            from_kind: data.actor(None, Some(from)).map(|a| a.kind.clone()),
            ..Default::default()
        }
    }

    fn request(value: serde_json::Value) -> Request {
        serde_json::from_value(value).unwrap()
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
        let (options, fields) = choices(&asked, "me", &[], &[], true);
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
        let (options, fields) = choices(&approval, "me", &[], &[], true);
        assert!(options[0].arm && options[0].side == Some(Side::Right));
        assert_eq!(options[1].side, Some(Side::Down));
        assert_eq!(fields, [Field::Change]);
    }

    #[test]
    fn unknown_request_states_are_read_as_unknown() {
        let prompt = request(json!({
            "id": "r3", "state": "somethingelse",
            "prompt": {"harness": "codex", "machine": "m", "cwd": "/", "session": "s", "interactive": false}
        }));
        assert_eq!(prompt.state, RequestState::Unknown);
    }

    /// A key request as the server sends it, with the review's offered values: bare names from
    /// before keys were named per collection, `collection/NAME` after.
    fn key_request(keys: &[&str], removed: &[&str]) -> Request {
        let who = |id: &str, name: &str, kind: &str| json!({ "id": id, "handle": id, "name": name, "kind": kind });
        serde_json::from_value(json!({
            "id": "k9", "state": "pending", "ownerId": "me", "deadline": "2999-01-01T00:00:00Z",
            "question": { "question": "Schlüssel", "options": [] },
            "approval": { "review": { "batch": "kb-9", "stage": "owner", "keys": keys, "card": {
                "agent": who("funke", "funke", "agent"), "person": who("mara", "Mara", "human"),
                "reason": "Rechnungen prüfen", "minutes": 60, "machine": null, "task": null,
                "vouched": { "removed": removed },
                "items": [
                    { "bundle": "praxis", "purpose": "Praxis-Server", "personal": false,
                      "keys": ["DATABASE_URL", "STRIPE_KEY"], "owner": who("me", "Robin", "human") },
                    { "bundle": "personal", "purpose": "", "personal": true,
                      "keys": ["SPEECH_KEY"], "owner": who("jonas", "Jonas", "human"), "next": who("jonas", "Jonas", "human") }
                ]
            } } }
        }))
        .unwrap()
    }

    #[test]
    fn a_key_card_reads_bare_names_and_collection_names_alike() {
        let old = key_request(&["DATABASE_URL", "STRIPE_KEY", "SPEECH_KEY"], &["EXPORT_KEY"]);
        let new = key_request(&["praxis/DATABASE_URL", "praxis/STRIPE_KEY", "personal/SPEECH_KEY"], &["praxis/EXPORT_KEY"]);
        for (request, offered) in [(&old, ["DATABASE_URL", "STRIPE_KEY", "SPEECH_KEY"]), (&new, ["praxis/DATABASE_URL", "praxis/STRIPE_KEY", "personal/SPEECH_KEY"])] {
            let (review, card) = request.key_review().unwrap();
            // One group per collection; each box goes back as the server offered it.
            let groups: Vec<(String, Vec<(String, String)>)> =
                key_groups(card, &review.keys).into_iter().map(|g| (g.heading, g.choices)).collect();
            let pair = |value: &str, name: &str| (value.to_string(), name.to_string());
            assert_eq!(groups, [
                ("Sammlung praxis".to_string(), vec![pair(offered[0], "DATABASE_URL"), pair(offered[1], "STRIPE_KEY")]),
                ("Jonass eigene Schlüssel".to_string(), vec![pair(offered[2], "SPEECH_KEY")]),
            ]);
            assert_eq!(key_sentence(card, "me"), "@funke möchte 3 Schlüssel nutzen.");
            // When each starts to apply, per collection.
            assert_eq!(
                key_timing(card, &review.keys),
                "Je 1 Stunde: DATABASE_URL und STRIPE_KEY aus „praxis“ gelten ab deiner Freigabe, SPEECH_KEY aus den eigenen von Jonas erst, wenn auch Jonas freigibt."
            );
            assert_eq!(key_timing(card, &[offered[0].to_string()]), "Gilt 1 Stunde ab deiner Freigabe.");
            // Approving some sends the ticked values back unchanged.
            let (choices, fields) = choices(request, "me", &[], &[offered[1].to_string()], true);
            assert_eq!(choices[0].label, "2 von 3 freigeben");
            assert!(matches!(&choices[0].reply, Reply::Keys(keys) if keys == &[offered[0].to_string(), offered[2].to_string()]));
            assert_eq!(fields, [Field::Decline]);
            let facts = key_facts(card);
            assert_eq!(facts[1].0, "Sammlung praxis");
            assert!(facts[0].1.contains("EXPORT_KEY"));
        }
        // A value the card does not explain stays visible under its full name.
        let mut odd = key_request(&["praxis/DATABASE_URL", "other/TOKEN"], &[]);
        let review = odd.approval.as_mut().unwrap().review.as_mut().unwrap();
        let card = review.card.as_ref().unwrap();
        let groups = key_groups(card, &review.keys);
        assert_eq!(groups.last().map(|g| (g.heading.as_str(), g.choices.clone())), Some(("Weitere", vec![("other/TOKEN".into(), "other/TOKEN".into())])));
        // One collection, two keys: the title names where they come from.
        let one = key_request(&["praxis/DATABASE_URL"], &[]);
        let mut card = one.key_review().unwrap().1.clone();
        card.items.truncate(1);
        assert_eq!(key_sentence(&card, "me"), "@funke möchte DATABASE_URL und STRIPE_KEY aus „praxis“ nutzen.");
    }

    #[test]
    fn a_release_extension_offers_the_exact_key_set() {
        let offered = ["praxis/DATABASE_URL", "praxis/STRIPE_KEY"];
        let mut request = key_request(&offered, &[]);
        let review = request.approval.as_mut().unwrap().review.as_mut().unwrap();
        let card = review.card.as_mut().unwrap();
        card.items.truncate(1);
        card.installation = true;
        card.items[0].prior = Some(PriorKeyRelease {
            handle: "wren-ash".into(),
            machine: Some("amber-box".into()),
            until: "2026-12-09T15:00:00Z".into(),
            ..Default::default()
        });
        let (actions, _) = choices(&request, "me", &[], &[offered[1].into()], true);
        assert!(matches!(&actions[0].reply, Reply::Keys(keys) if keys.iter().map(String::as_str).eq(offered)));
        let (_, card) = request.key_review().unwrap();
        let lines = key_release_lines(card, |_| "16:00".into());
        assert!(lines[0].contains("@wren-ash") && lines[0].contains("amber-box") && lines[0].contains("16:00"));
    }

    #[test]
    fn only_a_reviewable_shared_text_handoff_offers_scoped_approval() {
        let mut row = request(json!({
            "id": "shared", "state": "pending", "ownerId": "me", "to": "scout-robin",
            "handoff": { "shared": true, "form": "text", "capability": "testnotiz" }
        }));
        let offered = |row: &Request, reviewer, may_grant| {
            choices(row, reviewer, &[], &[], may_grant).0.into_iter().find(|choice| {
                matches!(choice.reply, Reply::Decide("always"))
            })
        };
        let choice = offered(&row, "me", true).unwrap();
        assert_eq!(choice.hint_text.as_deref(), Some("testnotiz"));
        assert!(choice.arm && !choice.reply.undoable());
        assert!(offered(&row, "someone-else", true).is_none());
        assert!(offered(&row, "me", false).is_none());
        row.handoff.as_mut().unwrap().form = "credential".into();
        assert!(offered(&row, "me", true).is_none());
        row.handoff.as_mut().unwrap().form = "text".into();
        row.state = RequestState::Answered;
        assert!(matches!(choices(&row, "me", &[], &[], true).0.as_slice(), [Choice { reply: Reply::Seen, .. }]));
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
        let (first, _) = choices(&clarify, "me", &[], &[], true);
        assert!(first.iter().all(|c| c.step));
        let (second, _) = choices(&clarify, "me", &["Sie".into()], &[], true);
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
