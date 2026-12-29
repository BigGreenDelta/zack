//! What a person wrote by hand stays, and what a save changed can be put back.
use crate::Tx;
use crate::access::{Viewer, db, json, object, refuse, wire, wrong};
use crate::contacts::some;
use serde_json::{Map, Value};
use zack_proto::{ErrorCode::*, *};

/// What a save does not take, because Zack says it.
const SAID: [&str; 10] = [
    "id",
    "rev",
    "creator",
    "created",
    "author",
    "source",
    "last",
    "contacted",
    "stage_since",
    "closed",
];
/// Whom a record is for and whether it is there have rules of their own, and so does the place on a
/// board. Nobody writes them by hand.
const APART: [&str; 3] = ["scope", "archived", "position"];

/// The names of the fields that differ, own ones as `fields.key`, and whether there was a value.
fn changed(before: &Value, after: &Value) -> Vec<(String, bool)> {
    let none = Map::new();
    let of = |v: &Value| {
        let all = v.as_object().unwrap_or(&none);
        let mut flat: Map<String, Value> = Map::new();
        for (name, value) in all.iter().filter(|(_, v)| !v.is_null()) {
            match value.as_object().filter(|_| name == "fields") {
                Some(own) => {
                    flat.extend(own.iter().map(|(k, v)| (format!("fields.{k}"), v.clone())))
                }
                None => drop(flat.insert(name.clone(), value.clone())),
            }
        }
        flat.retain(|name, _| !SAID.contains(&&**name) && !APART.contains(&&**name));
        flat
    };
    let (before, after) = (of(before), of(after));
    let mut names: Vec<_> = before
        .iter()
        .filter(|(name, value)| after.get(*name) != Some(value))
        .map(|(name, _)| (name.clone(), true))
        .collect();
    let new = after.keys().filter(|name| !before.contains_key(*name));
    names.extend(new.map(|name| (name.clone(), false)));
    names
}

/// The fields of the record that people wrote, once this save is done. An agent fills blanks. It
/// replaces what a person wrote only with `told`. `before` is the record as it was, or what a new
/// one starts with. `derived` names what follows from another field and is nobody's word.
pub(crate) async fn by_hand<T: serde::Serialize>(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    (kind, id): (&str, Id),
    (before, after): (&Value, &T),
    told: bool,
    derived: &[&str],
) -> Result<Vec<String>, ErrorCode> {
    let table = match kind {
        "contact" => "contacts",
        "company" => "companies",
        "deal" => "deals",
        _ => return Err(Unavailable),
    };
    let mut changed = changed(before, &json(after)?);
    changed.retain(|(name, _)| !derived.contains(&&**name));
    let held: Option<Vec<String>> = sqlx::query_scalar(&format!(
        "SELECT by_hand FROM {table} WHERE workspace_id=$1 AND id=$2"
    ))
    .bind(viewer.workspace)
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let mut held = held.unwrap_or_default();
    if viewer.human {
        for (name, _) in changed {
            if !held.contains(&name) {
                held.push(name);
            }
        }
        held.sort();
        return Ok(held);
    }
    let replaced: Vec<String> = changed
        .into_iter()
        .filter(|(_, had)| *had)
        .map(|(name, _)| name)
        .collect();
    if told || replaced.is_empty() || undoing(tx).await? {
        return Ok(held);
    }
    // Companies and deals always had `by_hand`. What only followed from a save is in their history as
    // well, and it is nobody's word.
    let old = match kind {
        "contact" => spoken(tx, viewer.workspace, &object(kind, id), &replaced).await?,
        _ => vec![],
    };
    let theirs: Vec<&str> = replaced
        .iter()
        .filter(|name| held.contains(name) || old.contains(name))
        .map(String::as_str)
        .collect();
    if theirs.is_empty() {
        return Ok(held);
    }
    Err(refuse(
        InvalidTransition,
        format!("A person wrote this by hand: {}.", theirs.join(", ")),
        "Leave these fields out. Only if a person told you to replace them, send told: true.",
    ))
}
/// Whether this write takes an event back. What it puts there was there before.
pub(crate) async fn undoing(tx: &mut Tx<'_>) -> Result<bool, ErrorCode> {
    sqlx::query_scalar("SELECT COALESCE(current_setting('zack.undo',true),'')<>''")
        .fetch_one(&mut **tx)
        .await
        .map_err(db)
}
/// Those of the fields that a person changed last. Contacts from before `by_hand` know it only from
/// their history. The stage that every new one has is nobody's word.
async fn spoken(
    tx: &mut Tx<'_>,
    workspace: Id,
    record: &Ref,
    fields: &[String],
) -> Result<Vec<String>, ErrorCode> {
    sqlx::query_scalar(
        "SELECT field FROM (SELECT DISTINCT ON (c->>'field') c->>'field' AS field,a.kind='human' AS person
           FROM audit_events e JOIN actors a ON a.workspace_id=e.workspace_id AND a.id=e.actor_id
           CROSS JOIN LATERAL jsonb_array_elements(e.safe_changes) c
           WHERE e.workspace_id=$1 AND e.subjects @> ARRAY[$2] AND c->>'subject'=$2 AND c->>'field'=ANY($3)
             AND NOT (c->>'field'='stage' AND c->>'after'='lead' AND COALESCE(c->'before','null')='null')
           ORDER BY c->>'field',e.sync_seq DESC) last WHERE person",
    )
    .bind(workspace)
    .bind(record.to_string())
    .bind(fields)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)
}

/// What a save leaves of a line of text: a field that is not named stays, and an empty one is none.
pub(crate) fn line<const N: usize>(held: &mut Option<String>, input: Option<Option<Short<N>>>) {
    if let Some(new) = input {
        *held = new.and_then(Short::filled);
    }
}
/// What a save leaves of a list. An empty one is none.
pub(crate) fn list<T: PartialEq>(held: &mut Option<Vec<T>>, input: Option<Vec<T>>) {
    if let Some(new) = input {
        let mut once = Vec::with_capacity(new.len());
        for one in new {
            if !once.contains(&one) {
                once.push(one);
            }
        }
        *held = some(once);
    }
}
/// The own fields after a save. A key that is left out stays, and null empties it.
pub(crate) async fn own(
    tx: &mut Tx<'_>,
    workspace: Id,
    of: CrmKind,
    held: Option<FieldValues>,
    patch: FieldPatch,
) -> Result<Option<FieldValues>, ErrorCode> {
    let mut all = held.unwrap_or_default();
    // `check_fields` of `setup.rs` belongs here as soon as it is there. It knows types and options.
    let named: Vec<&String> = patch
        .iter()
        .filter(|(key, value)| value.is_some() && all.get(*key) != value.as_ref())
        .map(|(key, _)| key)
        .collect();
    let known: Vec<String> = sqlx::query_scalar(
        "SELECT key FROM crm_fields WHERE workspace_id=$1 AND of=$2 AND key=ANY($3)",
    )
    .bind(workspace)
    .bind(wire(&of))
    .bind(&named)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    if let Some(key) = named.into_iter().find(|key| !known.contains(key)) {
        return Err(refuse(
            wrong("fields"),
            format!("There is no own field {key}."),
            "crm.setup lists the own fields with their keys.",
        ));
    }
    for (key, value) in patch {
        match value {
            Some(value) => all.insert(key, value),
            None => all.remove(&key),
        };
    }
    Ok((!all.is_empty()).then_some(all))
}

/// The record as an undo compares it. What Zack says itself, and the name of a company that follows
/// from a link, may be another one since. That stands in no undo's way.
pub(crate) fn forgiving(mut now: Value, changes: &[Change]) -> Value {
    let linked = now.get("companies").is_some_and(|c| !c.is_null())
        || changes.iter().any(|c| c.field == "companies");
    for change in changes {
        let field = &*change.field;
        if SAID.contains(&field) || field == "company" && linked {
            now[field] = change.after.clone().unwrap_or(Value::Null);
        }
    }
    now
}
/// The save that puts the changed fields of a contact, a company, a deal or a note back. `now` is the
/// record as it is and `old` with those fields as they were. It names nothing else.
pub(crate) fn put_back(now: &Value, old: &Value, changes: &[Change]) -> Value {
    let mut save = serde_json::json!({"id": now["id"], "expected": now["rev"]});
    for change in changes {
        let field = &*change.field;
        // The first contact of a note follows from what the note is about.
        if SAID.contains(&field) || field == "contact" {
            continue;
        }
        let value = old.get(field).filter(|v| !v.is_null());
        save[field] = match (field, value) {
            ("fields", old) => {
                let old = old.and_then(Value::as_object).cloned();
                let mut patch = old.unwrap_or_default();
                for key in now[field].as_object().into_iter().flat_map(Map::keys) {
                    patch.entry(key).or_insert(Value::Null);
                }
                patch.into()
            }
            // Each list on its own, or one that is left out would stay.
            ("about", Some(old)) if old.is_object() => {
                let mut about = old.clone();
                for list in ["contacts", "companies", "deals"] {
                    if about[list].is_null() {
                        about[list] = Value::Array(vec![]);
                    }
                }
                about
            }
            (_, Some(old)) => old.clone(),
            ("emails" | "domains" | "companies" | "contacts" | "labels" | "to", None) => {
                Value::Array(vec![])
            }
            ("no_mail" | "pinned" | "archived", None) => false.into(),
            (_, None) => Value::Null,
        };
    }
    save
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_change_is_named_down_to_the_own_field() {
        let before =
            json!({"id":"a","rev":"1","name":"Anna","phone":"1","fields":{"size":3,"tone":"dark"}});
        let after = json!({"id":"a","rev":"2","name":"Anna","email":"a@example.com","last":"x","archived":true,
            "fields":{"size":4,"tone":"dark","shop":true}});
        let mut names = changed(&before, &after);
        names.sort();
        let want = [
            ("email", false),
            ("fields.shop", false),
            ("fields.size", true),
            ("phone", true),
        ];
        assert_eq!(names, want.map(|(name, had)| (name.to_owned(), had)));
    }
    #[test]
    fn putting_back_clears_what_was_not_there() {
        let now = json!({"id":"a","rev":"4","emails":["x"],"phone":"1","no_mail":true,"fields":{"size":4,"shop":true}});
        let old = json!({"id":"a","rev":"4","phone":"2","fields":{"size":3}});
        let changes = ["emails", "phone", "no_mail", "fields", "last"].map(|field| Change {
            subject: object("contact", Id::nil()),
            field: field.into(),
            before: None,
            after: None,
        });
        assert_eq!(
            put_back(&now, &old, &changes),
            json!({"id":"a","expected":"4","emails":[],"phone":"2","no_mail":false,"fields":{"size":3,"shop":null}})
        );
    }
}
