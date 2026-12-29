//! A mail sent to the address of the team in blind copy lands on its people.
//!
//! The server reads the mail and proves that it comes from whom it says. Here is decided whether it
//! counts, and the people and what happened are written by the ordinary operations, as the member
//! who sent it. So rights, history, sync and the company from a mail address are those of a person
//! who typed it.

use crate::access::{Get, db, refuse, scope_tx};
use crate::sync::{Frame, Origin, hint, next_seq};
use crate::{Core, Envelope, HOLD, Tx, contact_visible, parts};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use zack_proto::{ErrorCode, ErrorCode::InvalidInput, Hint, Id, Input, parts::Part};

/// The most people of one mail, which is what a note can be about.
const PEOPLE: usize = 50;
/// The longest text of a note.
const TEXT: usize = 20_000;

/// A name and an address as a header holds them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
    pub name: Option<String>,
    pub address: String,
}

/// A mail whose sender the server has proven.
pub struct Mail {
    /// The message id, or whatever else is the same for the same mail.
    pub id: String,
    pub from: Person,
    /// To and Cc.
    pub to: Vec<Person>,
    pub subject: String,
    pub text: String,
    pub inside: Inside,
}

/// What a mail carries along.
pub enum Inside {
    /// The sender wrote it to the people in To and Cc.
    Own,
    /// The sender forwarded this one.
    Forwarded(Original),
    /// The sender forwarded something whose header cannot be read.
    Unreadable,
}

/// A forwarded mail as its header tells.
pub struct Original {
    pub from: Person,
    pub to: Vec<Person>,
    pub subject: String,
    pub text: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Landed {
    /// It is on its people now.
    Filed,
    /// This message id was here before.
    Again,
    /// It does not count: no member sent it, there is nobody to file it on, or contacts are off.
    Dropped,
}

/// The address that mails go to: made when somebody asks first, gone when the server cannot
/// receive mail any more. It is kept beside the key, so the settings of the CRM carry it to every
/// computer. A transaction of its own, because whoever asks is often only reading.
pub async fn address(core: &Core, workspace: Id) -> Result<Option<String>, ErrorCode> {
    let domain = core.mail_domain.as_deref();
    let written = |key: &str| domain.map(|domain| format!("crm-{key}@{domain}"));
    let mut tx = core.pool.begin().await.map_err(db)?;
    scope_tx(&mut tx, workspace, None).await?;
    let same = |held: &Option<(String, Option<String>)>| match held {
        Some((key, address)) => *address == written(key),
        None => domain.is_none(),
    };
    let held = boxed(&mut tx, workspace).await?;
    if same(&held) {
        return Ok(held.and_then(|(_, address)| address));
    }
    sqlx::query(HOLD)
        .bind(workspace)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    let held = boxed(&mut tx, workspace).await?;
    if same(&held) {
        return Ok(held.and_then(|(_, address)| address));
    }
    let key = held.map_or_else(secret, |(key, _)| key);
    let address = written(&key);
    sqlx::query(
        "INSERT INTO mail_boxes(workspace_id,key,address) VALUES($1,$2,$3)
         ON CONFLICT (workspace_id) DO UPDATE SET address=excluded.address",
    )
    .bind(workspace)
    .bind(&key)
    .bind(&address)
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    // Settings that nobody has yet are read with the address when they are made.
    let row = sqlx::query(
        "UPDATE crm_settings SET rev=rev+1,updated_at=now() WHERE workspace_id=$1 AND id=$1 RETURNING rev",
    )
    .bind(workspace)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?;
    let Some(row) = row else {
        tx.commit().await.map_err(db)?;
        return Ok(address);
    };
    let mut frame = Frame::default();
    frame.upsert("crm_settings", workspace, row.rev_of("rev")?);
    // Nobody did this, the server only says where its mail goes.
    let origin = Origin {
        workspace,
        actor: Id::nil(),
        connection: None,
    };
    frame.stage_any(&mut tx, origin).await?;
    let seq = next_seq(&mut tx, workspace).await?;
    let hint = hint(&mut tx, workspace, seq).await?;
    tx.commit().await.map_err(db)?;
    core.publish_hint(hint);
    Ok(address)
}

/// The key of the workspace and the address as the settings show it.
async fn boxed(
    tx: &mut Tx<'_>,
    workspace: Id,
) -> Result<Option<(String, Option<String>)>, ErrorCode> {
    sqlx::query_as("SELECT key,address FROM mail_boxes WHERE workspace_id=$1")
        .bind(workspace)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)
}

/// What `settings.mail` says.
pub(crate) async fn stored(tx: &mut Tx<'_>, workspace: Id) -> Result<Option<String>, ErrorCode> {
    Ok(boxed(tx, workspace).await?.and_then(|(_, address)| address))
}

/// Another address. What is sent to the old one is dropped from now on. The caller decides who
/// may ask for this.
pub(crate) async fn replace(core: &Core, tx: &mut Tx<'_>, workspace: Id) -> Result<(), ErrorCode> {
    let Some(domain) = &core.mail_domain else {
        return Err(refuse(
            InvalidInput,
            "This server cannot receive mail, so there is no address to replace.".into(),
            "Whoever runs the server switches it on, see docs/mail-in.md.",
        ));
    };
    let key = secret();
    sqlx::query(
        "INSERT INTO mail_boxes(workspace_id,key,address) VALUES($1,$2,$3)
         ON CONFLICT (workspace_id) DO UPDATE SET key=excluded.key,address=excluded.address,made_at=now()",
    )
    .bind(workspace)
    .bind(&key)
    .bind(format!("crm-{key}@{domain}"))
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}

/// 122 random bits.
fn secret() -> String {
    Id::new_v4().simple().to_string()
}

/// Files a mail on its people, all of it or nothing.
pub async fn land(core: &Core, workspace: Id, mail: Mail) -> Result<Landed, ErrorCode> {
    let mut tx = core.pool.begin().await.map_err(db)?;
    scope_tx(&mut tx, workspace, None).await?;
    sqlx::query(HOLD)
        .bind(workspace)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    if parts::off(&mut tx, workspace)
        .await?
        .contains(&Part::Contacts)
    {
        return Ok(Landed::Dropped);
    }
    let member: Option<Id> = sqlx::query_scalar(
        "SELECT id FROM actors WHERE workspace_id=$1 AND kind='human' AND enabled
           AND archived_at IS NULL AND lower(verified_email)=$2 ORDER BY id LIMIT 1",
    )
    .bind(workspace)
    .bind(mail.from.address.to_lowercase())
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?;
    let Some(member) = member else {
        return Ok(Landed::Dropped);
    };
    scope_tx(&mut tx, workspace, Some(member)).await?;
    let digest = Sha256::digest(mail.id.as_bytes());
    let first = sqlx::query(
        "INSERT INTO mail_seen(workspace_id,digest) VALUES($1,$2) ON CONFLICT DO NOTHING",
    )
    .bind(workspace)
    .bind(digest.as_slice())
    .execute(&mut *tx)
    .await
    .map_err(db)?
    .rows_affected();
    if first == 0 {
        return Ok(Landed::Again);
    }
    let team: HashSet<String> = sqlx::query_scalar(
        "SELECT lower(verified_email) FROM actors WHERE workspace_id=$1 AND verified_email IS NOT NULL",
    )
    .bind(workspace)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?
    .into_iter()
    .collect();
    let filing = filing(mail, &team, core.mail_domain.as_deref());
    if filing.people.is_empty() && filing.named.is_empty() {
        return Ok(Landed::Dropped);
    }
    let connection = seat(&mut tx, workspace, member).await?;
    let principal = crate::Principal {
        workspace,
        actor: member,
        connection,
        private: false,
    };
    let mut writer = Writer {
        core,
        principal,
        key: format!("mail:{}", hex(&digest)),
        written: 0,
        hints: Vec::new(),
    };
    let mut about = Vec::new();
    for person in &filing.people {
        let id = match find(&mut tx, principal, &person.address).await? {
            Some(id) => id,
            None => {
                let id = Id::new_v4();
                let new = json!({"id": id, "expected": "0", "name": name(person),
                    "email": person.address});
                writer.write(&mut tx, "contact.save", new).await?;
                id
            }
        };
        if !about.contains(&id) {
            about.push(id);
        }
    }
    for address in &filing.named {
        if let Some(id) = find(&mut tx, principal, address).await?
            && !about.contains(&id)
            && about.len() < PEOPLE
        {
            about.push(id);
        }
    }
    if about.is_empty() {
        return Ok(Landed::Dropped);
    }
    let mut note = json!({"id": Id::new_v4(), "expected": "0", "about": {"contacts": about},
        "kind": filing.kind, "from": filing.from, "to": filing.to});
    if let Some(direction) = filing.direction {
        note["direction"] = json!(direction);
    }
    if !filing.title.is_empty() {
        note["title"] = json!(filing.title);
    }
    if !filing.text.is_empty() {
        note["text"] = json!(filing.text);
    } else if filing.title.is_empty() {
        note["text"] = json!("—");
    }
    writer.write(&mut tx, "note.save", note).await?;
    // The seat was for this mail alone.
    sqlx::query("UPDATE connections SET revoked_at=now() WHERE workspace_id=$1 AND id=$2")
        .bind(workspace)
        .bind(connection)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    tx.commit().await.map_err(db)?;
    for hint in writer.hints {
        core.publish_hint(hint);
    }
    Ok(Landed::Filed)
}

/// What a mail becomes.
struct Filing {
    kind: &'static str,
    direction: Option<&'static str>,
    /// Those it is about. An unknown one becomes a contact.
    people: Vec<Person>,
    /// Addresses that count only if somebody has them already.
    named: Vec<String>,
    from: String,
    to: Vec<String>,
    title: String,
    text: String,
}

fn filing(mail: Mail, team: &HashSet<String>, domain: Option<&str>) -> Filing {
    let own = |address: &str| {
        domain.is_some_and(|d| {
            address
                .rsplit_once('@')
                .is_some_and(|(_, at)| at.eq_ignore_ascii_case(d))
        })
    };
    let outside = |list: &[Person]| {
        let mut seen = HashSet::new();
        list.iter()
            .filter_map(|p| {
                let address = p.address.to_lowercase();
                let fine = usable(&address) && !team.contains(&address) && !own(&address);
                (fine && seen.insert(address.clone())).then(|| Person {
                    name: p.name.clone(),
                    address,
                })
            })
            .take(PEOPLE)
            .collect::<Vec<_>>()
    };
    let receivers = |list: &[Person]| {
        list.iter()
            .map(|p| p.address.to_lowercase())
            .filter(|a| usable(a) && !own(a))
            .take(100)
            .collect::<Vec<_>>()
    };
    let sender = mail.from.address.to_lowercase();
    let mut filing = Filing {
        kind: "email",
        direction: Some("out"),
        people: outside(&mail.to),
        named: Vec::new(),
        from: sender.clone(),
        to: receivers(&mail.to),
        title: line(&mail.subject, 300),
        text: mail.text,
    };
    // Whoever writes to somebody outside writes a mail of their own, whatever it quotes.
    let inside = match mail.inside {
        Inside::Forwarded(_) | Inside::Unreadable if !filing.people.is_empty() => Inside::Own,
        inside => inside,
    };
    match inside {
        Inside::Own => {}
        Inside::Forwarded(original) => {
            let from = original.from.address.to_lowercase();
            if team.contains(&from) {
                // A mail of the team that is filed after it went out.
                filing.people = outside(&original.to);
            } else {
                filing.direction = Some("in");
                filing.people = outside(std::slice::from_ref(&original.from));
            }
            filing.to = receivers(&original.to);
            if filing.to.is_empty() {
                filing.to = vec![sender];
            }
            filing.from = from;
            filing.title = line(&original.subject, 300);
            filing.text = original.text;
        }
        Inside::Unreadable => {
            filing.kind = "note";
            filing.direction = None;
            filing.named = addresses_in(&filing.text)
                .into_iter()
                .filter(|a| !team.contains(a) && !own(a))
                .collect();
        }
    }
    if !usable(&filing.from) {
        filing.from = String::new();
    }
    filing.text = cut(filing.text.trim(), TEXT).to_owned();
    filing
}

/// Whether this can be the address of a contact.
pub fn usable(address: &str) -> bool {
    address.len() <= 254
        && !address
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || "<>(),;:\"".contains(c))
        && address.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty() && !domain.contains('@') && domain.trim_matches('.').contains('.')
        })
}

/// Every address that stands in a text.
fn addresses_in(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let apart = |c: char| c.is_whitespace() || "<>()[],;:\"'".contains(c);
    for word in text.split(apart) {
        let word = word.trim_matches('.').to_lowercase();
        if word.contains('@') && usable(&word) && !found.contains(&word) {
            found.push(word);
        }
        if found.len() == PEOPLE {
            break;
        }
    }
    found
}

/// The first `most` characters.
fn cut(text: &str, most: usize) -> &str {
    text.char_indices()
        .nth(most)
        .map_or(text, |(at, _)| &text[..at])
}
/// One line of at most `most` characters.
fn line(text: &str, most: usize) -> String {
    let text = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    cut(&text, most).trim_end().to_owned()
}
/// What a new contact is called: the name in the header, else the front of the address.
fn name(person: &Person) -> String {
    let given = line(person.name.as_deref().unwrap_or_default(), 180);
    if !given.is_empty() && !given.contains('@') {
        return given;
    }
    let local = person.address.split('@').next().unwrap_or_default();
    cut(local, 180).to_owned()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The contact with this address that the member sees. A shared one before a private one, so the
/// team sees what happened.
async fn find(
    tx: &mut Tx<'_>,
    principal: crate::Principal,
    address: &str,
) -> Result<Option<Id>, ErrorCode> {
    sqlx::query_scalar(concat!(
        "SELECT k.id FROM contacts k WHERE k.workspace_id=$1
           AND (lower(k.email)=$5 OR EXISTS(SELECT FROM unnest(k.emails) other WHERE lower(other)=$5))
           AND ",
        contact_visible!(),
        " ORDER BY k.archived_at IS NOT NULL,k.scope='private',k.created_at,k.id LIMIT 1"
    ))
    .bind(principal.workspace)
    .bind(principal.actor)
    .bind(principal.actor)
    .bind(true)
    .bind(address)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)
}

/// An identity of the member for this one mail. It signs nobody in and ends with the transaction.
async fn seat(tx: &mut Tx<'_>, workspace: Id, member: Id) -> Result<Id, ErrorCode> {
    let held: Option<Id> = sqlx::query_scalar(
        "UPDATE connections SET revoked_at=NULL WHERE workspace_id=$1 AND id=(SELECT id FROM connections
           WHERE workspace_id=$1 AND actor_id=$2 AND client_id='zack-mail' ORDER BY created_at,id LIMIT 1)
         RETURNING id",
    )
    .bind(workspace)
    .bind(member)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    if let Some(held) = held {
        return Ok(held);
    }
    sqlx::query_scalar(
        "INSERT INTO connections(workspace_id,actor_id,device_label,client_id,proof_public_key)
         VALUES($1,$2,'Mail','zack-mail','') RETURNING id",
    )
    .bind(workspace)
    .bind(member)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)
}

struct Writer<'a> {
    core: &'a Core,
    principal: crate::Principal,
    key: String,
    written: u32,
    hints: Vec<Hint>,
}
impl Writer<'_> {
    /// One operation inside the transaction of the mail.
    async fn write(&mut self, tx: &mut Tx<'_>, op: &str, input: Value) -> Result<(), ErrorCode> {
        let parsed = |v: Value| -> Result<Input, ErrorCode> {
            Ok(match op {
                "contact.save" => Input::ContactSave(Box::new(
                    serde_json::from_value(v).map_err(|_| ErrorCode::InvalidInput)?,
                )),
                _ => Input::NoteSave(Box::new(
                    serde_json::from_value(v).map_err(|_| ErrorCode::InvalidInput)?,
                )),
            })
        };
        self.written += 1;
        let envelope = Envelope {
            input: parsed(input)?,
            idempotency_key: Some(format!("{}:{}", self.key, self.written)),
        };
        let (_, hint) = self.core.within(tx, self.principal, envelope).await?;
        self.hints.extend(hint);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(address: &str) -> Person {
        Person {
            name: None,
            address: address.into(),
        }
    }
    fn mail(to: &[&str], inside: Inside) -> Mail {
        Mail {
            id: "<1@example.com>".into(),
            from: person("Mara@example.test"),
            to: to.iter().map(|a| person(a)).collect(),
            subject: " Offer\r\n for  you ".into(),
            text: "Ada (ada@example.com), see below.".into(),
            inside,
        }
    }
    fn team() -> HashSet<String> {
        ["mara@example.test", "jon@example.test"]
            .map(str::to_owned)
            .into()
    }
    fn addresses(people: &[Person]) -> Vec<&str> {
        people.iter().map(|p| p.address.as_str()).collect()
    }

    #[test]
    fn the_team_and_the_address_itself_are_nobody() {
        let to = [
            "ADA@example.com",
            "jon@example.test",
            "crm-0@example.net",
            "ada@example.com",
            "not an address",
        ];
        let filed = filing(mail(&to, Inside::Own), &team(), Some("example.net"));
        assert_eq!(addresses(&filed.people), ["ada@example.com"]);
        assert_eq!(filed.from, "mara@example.test");
        assert_eq!(filed.title, "Offer for you");
        assert_eq!((filed.kind, filed.direction), ("email", Some("out")));
    }

    #[test]
    fn a_forwarded_mail_comes_in_from_whoever_wrote_it() {
        let original = |from: &str| {
            Inside::Forwarded(Original {
                from: person(from),
                to: vec![person("mara@example.test"), person("bo@example.com")],
                subject: "Question".into(),
                text: "Hello".into(),
            })
        };
        let filed = filing(mail(&[], original("Ada@example.com")), &team(), None);
        assert_eq!(filed.direction, Some("in"));
        assert_eq!(addresses(&filed.people), ["ada@example.com"]);
        assert_eq!(filed.from, "ada@example.com");
        assert_eq!(
            (filed.title.as_str(), filed.text.as_str()),
            ("Question", "Hello")
        );
        // One of the team's own, filed after it went out.
        let filed = filing(mail(&[], original("jon@example.test")), &team(), None);
        assert_eq!(filed.direction, Some("out"));
        assert_eq!(addresses(&filed.people), ["bo@example.com"]);
        // Passed on to a customer, it is a mail to that customer.
        let to = ["cy@example.com"];
        let filed = filing(mail(&to, original("ada@example.com")), &team(), None);
        assert_eq!(filed.direction, Some("out"));
        assert_eq!(addresses(&filed.people), ["cy@example.com"]);
    }

    #[test]
    fn an_unreadable_forward_stays_a_note_on_whom_it_names() {
        let filed = filing(mail(&[], Inside::Unreadable), &team(), None);
        assert_eq!((filed.kind, filed.direction), ("note", None));
        assert!(filed.people.is_empty());
        assert_eq!(filed.named, ["ada@example.com"]);
    }

    #[test]
    fn a_new_contact_is_called_by_the_header_or_the_address() {
        let named = |name: &str| {
            super::name(&Person {
                name: Some(name.into()),
                address: "ada-lane@example.com".into(),
            })
        };
        assert_eq!(named(" Ada\tLane "), "Ada Lane");
        assert_eq!(named("ada-lane@example.com"), "ada-lane");
        assert_eq!(super::name(&person("ada@example.com")), "ada");
        assert_eq!(cut("äöü", 2), "äö");
    }
}
