//! `me` in place of the id of a person. An agent has no id at hand, and for it `me` is the person it
//! works for.
//!
//! The server puts the id in before it reads the input, so nothing behind it knows the word. It does
//! so in the bytes: an input that was read and written again would hide a field that stands there
//! twice.
use crate::Id;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};

/// The fields that take it. What their schema says is [`Somebody`].
const FIELDS: [&str; 8] = [
    "assignee",
    "assignees",
    "owner",
    "person",
    "lead_id",
    "visible_to",
    "writers",
    "approvers",
];
fn takes(op: &str, field: &str) -> bool {
    FIELDS.contains(&field) || matches!((op, field), ("request.ask", "to") | ("directory", "actor"))
}

/// How the schema of such a field reads. On the wire it is an [`Id`].
pub(crate) struct Somebody;
impl JsonSchema for Somebody {
    fn inline_schema() -> bool {
        true
    }
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Somebody".into()
    }
    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({"type": "string", "description": "Id or `me`."})
    }
}

/// Where `me` stands for a person in the input of this operation.
pub fn named(op: &str, input: &[u8]) -> Vec<usize> {
    let (mut found, mut at) = (vec![], 0);
    let mut field: &[u8] = b"";
    while at < input.len() {
        if input[at] != b'"' {
            at += 1;
            continue;
        }
        let start = at + 1;
        let mut end = start;
        while end < input.len() && input[end] != b'"' {
            end += if input[end] == b'\\' { 2 } else { 1 };
        }
        let Some(word) = input.get(start..end) else {
            break;
        };
        at = end + 1;
        let next = input[at.min(input.len())..].iter();
        if next.copied().find(|b| !b.is_ascii_whitespace()) == Some(b':') {
            field = word;
        } else if word == b"me" && std::str::from_utf8(field).is_ok_and(|f| takes(op, f)) {
            found.push(start);
        }
    }
    found
}
/// The input with this person there.
pub fn put(input: &[u8], places: &[usize], person: Id) -> Vec<u8> {
    let (mut out, mut done) = (Vec::with_capacity(input.len() + 34 * places.len()), 0);
    for &place in places {
        out.extend_from_slice(&input[done..place]);
        out.extend_from_slice(person.to_string().as_bytes());
        done = place + "me".len();
    }
    out.extend_from_slice(&input[done..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::described;
    use serde_json::Value;

    #[test]
    fn only_a_person_is_replaced() {
        let id = Id::nil();
        let put = |op: &str, input: &str| {
            let places = named(op, input.as_bytes());
            String::from_utf8(put(input.as_bytes(), &places, id)).unwrap()
        };
        let given = r#"{"title":"me","body":"\"owner\":\"me\" \\","owner" : "me","a":{"assignees":["me","x"]},"b":"me"}"#;
        let wanted = given.replacen(r#""owner" : "me""#, &format!(r#""owner" : "{id}""#), 1);
        let wanted = wanted.replace(r#"["me""#, &format!(r#"["{id}""#));
        assert_eq!(put("issue.create", given), wanted);
        assert_eq!(
            put("request.ask", r#"{"to":"me"}"#),
            format!(r#"{{"to":"{id}"}}"#)
        );
        for same in [
            r#"{"to":"me"}"#,
            r#"{"owner":"Me"}"#,
            r#"{"owner":"me\"#,
            "",
        ] {
            assert_eq!(put("note.save", same), same);
        }
    }

    /// Every field that says it takes `me`, and no other that is called the same.
    #[test]
    fn what_a_schema_says_is_true() {
        fn walk(op: &str, value: &Value, seen: &mut usize) {
            for (name, field) in value["properties"].as_object().into_iter().flatten() {
                let says = [field, &field["items"]].iter().any(|f| {
                    f["description"]
                        .as_str()
                        .is_some_and(|d| d.contains("`me`"))
                });
                let known = matches!(name.as_str(), "owners" | "value" | "target");
                assert!(known || says == takes(op, name), "{op} {name}: {field}");
                *seen += usize::from(says);
            }
            match value {
                Value::Object(all) => all.values().for_each(|v| walk(op, v, seen)),
                Value::Array(all) => all.iter().for_each(|v| walk(op, v, seen)),
                _ => {}
            }
        }
        let mut seen = 0;
        for op in described().filter(|op| op.tool().is_some() && op.listed) {
            walk(op.name, &op.input(true).into(), &mut seen);
        }
        assert!(seen > 15, "{seen}");
    }
}
