//! `me` in place of the id of a person. An agent has no id at hand, and for it `me` is the person it
//! works for.
//!
//! The server puts the id in before it reads the input, so nothing behind it knows the word. It does
//! so in the bytes: an input that was read and written again would hide a field that stands there
//! twice.
use crate::{Id, operation};
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde_json::Value;

/// What the schema says of a field that takes it. Nothing else decides where `me` is a person: a key
/// that somebody made up is none of ours, whatever it is called.
const SAYS: &str = "Id or `me`.";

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
        json_schema!({"type": "string", "description": SAYS})
    }
}

/// Where `me` stands for a person in the input of this operation.
pub fn named(op: &str, input: &[u8]) -> Vec<usize> {
    // Most inputs do not have the word, and need no schema.
    if !input.windows(4).any(|w| w == b"\"me\"") {
        return vec![];
    }
    let Some(op) = operation(op) else {
        return vec![];
    };
    let schema = Value::Object(op.input(false));
    let mut walk = Walk {
        schema: &schema,
        input,
        at: 0,
        found: vec![],
    };
    // What is no JSON is refused by whoever reads it.
    let _ = walk.value(&walk.shapes([&schema]), 0);
    walk.found
}
/// Goes through an input and its schema side by side.
struct Walk<'a> {
    schema: &'a Value,
    input: &'a [u8],
    at: usize,
    found: Vec<usize>,
}
impl<'a> Walk<'a> {
    /// These, and everything that each of them can be instead.
    fn shapes(&self, of: impl IntoIterator<Item = &'a Value>) -> Vec<&'a Value> {
        let mut all: Vec<&Value> = of.into_iter().collect();
        let mut at = 0;
        while let Some(one) = all.get(at).copied() {
            at += 1;
            let named = one["$ref"].as_str().and_then(|r| r.strip_prefix('#'));
            let several = ["anyOf", "oneOf", "allOf"];
            let several = several.iter().filter_map(|k| one[k].as_array()).flatten();
            for more in named
                .and_then(|r| self.schema.pointer(r))
                .into_iter()
                .chain(several)
            {
                if !all.iter().any(|known| std::ptr::eq(*known, more)) {
                    all.push(more);
                }
            }
        }
        all
    }
    fn space(&mut self) {
        while self.input.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
    }
    /// Whether this comes next. Then it lies behind.
    fn next(&mut self, byte: u8) -> bool {
        self.space();
        let there = self.input.get(self.at) == Some(&byte);
        self.at += usize::from(there);
        there
    }
    /// What stands between the two marks.
    fn text(&mut self) -> Option<&'a [u8]> {
        let start = self.at;
        while *self.input.get(self.at)? != b'"' {
            self.at += if self.input[self.at] == b'\\' { 2 } else { 1 };
        }
        self.at += 1;
        self.input.get(start..self.at - 1)
    }
    fn value(&mut self, shapes: &[&'a Value], deep: usize) -> Option<()> {
        // Whoever reads it goes no deeper either.
        if deep > 128 {
            return None;
        }
        if self.next(b'"') {
            let start = self.at;
            let says = |s: &&Value| s["description"].as_str().is_some_and(|d| d.contains(SAYS));
            if self.text()? == b"me" && shapes.iter().any(says) {
                self.found.push(start);
            }
        } else if self.next(b'{') {
            while !self.next(b'}') {
                if !self.next(b'"') {
                    return None;
                }
                let start = self.at - 1;
                self.text()?;
                let name: String = serde_json::from_slice(&self.input[start..self.at]).ok()?;
                let fields = shapes.iter().filter_map(|s| s["properties"].get(&name));
                let field = self.shapes(fields.collect::<Vec<_>>());
                if !self.next(b':') {
                    return None;
                }
                self.value(&field, deep + 1)?;
                self.next(b',');
            }
        } else if self.next(b'[') {
            let items = shapes.iter().filter_map(|s| s.get("items"));
            let items = self.shapes(items.collect::<Vec<_>>());
            while !self.next(b']') {
                self.value(&items, deep + 1)?;
                self.next(b',');
            }
        } else {
            let ends = |b: &u8| matches!(b, b',' | b'}' | b']') || b.is_ascii_whitespace();
            let rest = self.input.get(self.at..)?;
            let long = rest.iter().position(ends).unwrap_or(rest.len());
            // Nothing where something has to be: it would never end.
            self.at += Some(long).filter(|n| *n > 0)?;
        }
        Some(())
    }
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

    #[test]
    fn only_a_person_is_replaced() {
        let id = Id::nil();
        let put = |op: &str, input: &str| {
            let places = named(op, input.as_bytes());
            String::from_utf8(put(input.as_bytes(), &places, id)).unwrap()
        };
        let given = r#"{"text":"me","cursor":"\"owner\":\"me\" \\","filter" : {"assignee" : "me","assignees":["me","x"]},"b":"me"}"#;
        let wanted = given.replacen(
            r#""assignee" : "me""#,
            &format!(r#""assignee" : "{id}""#),
            1,
        );
        let wanted = wanted.replace(r#"["me""#, &format!(r#"["{id}""#));
        assert_eq!(put("issue.list", given), wanted);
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

    /// A key that somebody made up is none of ours, whatever it is called.
    #[test]
    fn only_a_field_of_the_schema_holds_a_person() {
        let count = |op: &str, input: &str| named(op, input.as_bytes()).len();
        for op in ["contact.save", "company.save", "deal.save"] {
            let own = r#"{"fields":{"owner":"me","person":"me","assignees":["me"]}}"#;
            assert_eq!(count(op, own), 0, "{op}");
            let both = r#"{"fields":{"owner":"me"},"owner":"me","name":"me"}"#;
            assert_eq!(named(op, both.as_bytes()), [34], "{op}");
        }
        // The arguments of a service are its own.
        let call = r#"{"name":"x","arguments":{"owner":"me","a":[{"person":"me"}]}}"#;
        for op in described() {
            assert_eq!(count(op.name, call), 0, "{}", op.name);
        }
        // Where the schema takes one of several things, and in a list.
        assert_eq!(
            count(
                "issue.list",
                r#"{"filter":{"assignees":["me",{"owner":"me"}]}}"#
            ),
            1
        );
        assert_eq!(
            count(
                "issue.update",
                r#"{"patch":{"assignee":"me","owner":"me"}}"#
            ),
            1
        );
    }

    /// The fields that hold a person. A new one is added here, and one of another meaning is not.
    fn takes(op: &str, field: &str) -> bool {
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
        FIELDS.contains(&field)
            || matches!((op, field), ("request.ask", "to") | ("directory", "actor"))
    }
    /// Every field that says it takes `me`, and no other that is called the same.
    #[test]
    fn what_a_schema_says_is_true() {
        fn walk(op: &str, value: &Value, seen: &mut usize) {
            for (name, field) in value["properties"].as_object().into_iter().flatten() {
                let says = [field, &field["items"]]
                    .iter()
                    .any(|f| f["description"].as_str().is_some_and(|d| d.contains(SAYS)));
                assert!(says == takes(op, name), "{op} {name}: {field}");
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
