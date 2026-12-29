//! Programs that people have installed read the answers of a newer server, and stop at a field they do
//! not know. `old_clients.json` holds what two of them know: the released one, which names nothing in
//! the header, and the one after it, by the header it sends. `a(b c)` is a field `a` that holds `b` and
//! `c`, and `> page.save` is an input.
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use zack_proto::*;

type Fields = BTreeSet<Vec<String>>;

/// Every field of a schema, as the path to it.
fn walk(root: &Value, schema: &Value, at: &[String], open: &mut Vec<String>, out: &mut Fields) {
    if let Some(name) = schema["$ref"].as_str().map(str::to_owned)
        && !open.contains(&name)
    {
        open.push(name.clone());
        let to = root.pointer(name.strip_prefix('#').unwrap()).unwrap();
        walk(root, to, at, open, out);
        open.pop();
    }
    for all in ["anyOf", "oneOf", "allOf"].map(|k| schema[k].as_array()) {
        for one in all.into_iter().flatten() {
            walk(root, one, at, open, out);
        }
    }
    for (name, field) in schema["properties"].as_object().into_iter().flatten() {
        let at = [at, std::slice::from_ref(name)].concat();
        out.insert(at.clone());
        walk(root, field, &at, open, out);
    }
    if let Some(items) = schema.get("items") {
        walk(root, items, at, open, out);
    }
    if let Some(any) = schema.get("additionalProperties").filter(|a| a.is_object()) {
        walk(root, any, &[at, &["*".to_owned()]].concat(), open, out);
    }
}
fn fields(schema: Map<String, Value>) -> Fields {
    let (root, mut out) = (Value::Object(schema), Fields::new());
    walk(&root, &root, &[], &mut vec![], &mut out);
    out
}
fn known(text: &str) -> Fields {
    let (mut at, mut word, mut out) = (vec![], String::new(), Fields::new());
    for c in text.chars().chain([' ']) {
        if !matches!(c, '(' | ')' | ' ') {
            word.push(c);
            continue;
        }
        let name = std::mem::take(&mut word);
        if !name.is_empty() {
            at.push(name);
            out.insert(at.clone());
            if c != '(' {
                at.pop();
            }
        }
        if c == ')' {
            at.pop();
        }
    }
    out
}
fn old_clients() -> BTreeMap<String, BTreeMap<String, String>> {
    serde_json::from_str(include_str!("old_clients.json")).unwrap()
}

/// Operations of the released version that the next one took away. Whoever calls them hears that.
const GONE: [&str; 6] = [
    "graph.get",
    "graph.link",
    "memory.embed",
    "request.ack",
    "request.takeover",
    "skill.export",
];
#[test]
fn an_older_client_gets_exactly_the_fields_it_knows() {
    let mut now: BTreeMap<String, Fields> = OPERATIONS
        .iter()
        .map(|op| (op.name.to_owned(), fields(op.output())))
        .collect();
    for (kind, schema) in replica_schemas() {
        let schema = schema.to_value().as_object().unwrap().clone();
        now.insert(format!("row.{kind}"), fields(schema));
    }
    let mut wrong = vec![];
    for (header, places) in old_clients() {
        // What it has never heard of it does not ask for, and it skips such records.
        for (place, text) in places.iter().filter(|(p, _)| !p.starts_with('>')) {
            if GONE.contains(&&**place) {
                assert!(header.is_empty() && !now.contains_key(place), "{place}");
                continue;
            }
            let (Some(now), knows) = (now.get(place), known(text)) else {
                wrong.push(format!("{place} is gone, and {header:?} still reads it"));
                continue;
            };
            let gone = unknown_fields(place, &header);
            let stripped = |path: &[String]| {
                (0..path.len()).any(|n| {
                    let parents = path[..n].iter().rev();
                    let parent = parents.map(String::as_str).find(|p| *p != "*");
                    gone.iter()
                        .any(|f| is_field(f, parent.unwrap_or_default(), &path[n]))
                })
            };
            for path in now {
                match (knows.contains(path), stripped(path)) {
                    (false, false) => wrong.push(format!(
                        "{place}: a client that sends {header:?} stops at {}. Name it in ADDITIONS.",
                        path.join(".")
                    )),
                    (true, true) => wrong.push(format!(
                        "{place}: a client that sends {header:?} knows {} and does not get it.",
                        path.join(".")
                    )),
                    _ => {}
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(names(&knows(), NEWEST));
    for op in OPERATIONS {
        assert!(unknown_fields(op.name, &knows()).is_empty());
    }
}

/// What a suggestion holds is no part of its schema, so it is compared on its own. The released
/// version knew three of these.
#[test]
fn a_suggestion_holds_only_what_an_older_client_knows() {
    let ops = [
        "issue.create",
        "issue.update",
        "page.save",
        "issue.transition",
        "project.save",
        "label.save",
    ];
    for (header, places) in old_clients() {
        for op in &ops[..if header.is_empty() { 3 } else { 6 }] {
            let old = known(&places[&format!("> {op}")]);
            let mut all = fields(operation(op).unwrap().input(false));
            all.retain(|path| !path.contains(&"*".to_owned()));
            // One value in every field, and what is left of it.
            let mut input = json!({});
            for path in &all {
                let at = path.iter().fold(&mut input, |at, name| {
                    if !at.is_object() {
                        *at = json!({});
                    }
                    &mut at[name]
                });
                *at = json!(1);
            }
            for place in ["proposal.list", "row.proposal"] {
                let mut row = json!({"op": op, "input": input});
                leave_out(place, &header, &mut row);
                for path in &all {
                    let there = row.pointer(&format!("/input/{}", path.join("/")));
                    let knows = old.contains(path);
                    assert_eq!(there.is_some(), knows, "{header:?} {op} {path:?}");
                }
            }
        }
    }
}

#[test]
fn comment_edits_keep_the_shape_of_an_older_clients_answers() {
    let known = "key-call,2026-12";
    let comment = json!({"body":"Words","edited_at":"now","external":true});
    let plain = json!({"body":"Words"});
    for place in ["issue.comment", "row.comment"] {
        let mut old = comment.clone();
        leave_out(place, known, &mut old);
        assert_eq!(old, plain);
    }
    let issue = json!({"comments":{"items":[comment]},"position":1});
    let mut old = issue.clone();
    leave_out("issue.get", known, &mut old);
    assert_eq!(old, json!({"comments":{"items":[plain]},"position":1}));
    let mut new = issue.clone();
    leave_out("issue.get", &knows(), &mut new);
    assert_eq!(new, issue);
}

#[test]
fn either_citation_client_can_read_the_same_fact_fields() {
    for place in ["fact.list", "fact.record", "row.fact"] {
        let fact = json!({"source":"Report","quote":"April"});
        for known in [PAGE_REVIEW, SAVED_CHATS] {
            let mut answer = fact.clone();
            leave_out(place, known, &mut answer);
            assert_eq!(answer, fact);
        }
        let mut old = fact;
        leave_out(place, DEC_2026, &mut old);
        assert_eq!(old, json!({}));
    }
    let mut page = json!({"review":{"due":true}});
    leave_out("page.get", SAVED_CHATS, &mut page);
    assert_eq!(page, json!({}));
}

#[test]
fn an_installation_without_project_numbers_keeps_workspace_numbers() {
    let old = "key-call,2026-12";
    let mut issue = json!({"key":"WEB-1", "aliases":["WEB-1"], "number":7, "position":2});
    leave_out("issue.get", old, &mut issue);
    assert_eq!(issue, json!({"number":7, "position":2}));
    let mut project = json!({"prefix":"WEB", "color":"blue"});
    leave_out("row.project", old, &mut project);
    assert_eq!(project, json!({"color":"blue"}));
}

/// Every record of a sync page is stripped by its kind.
#[test]
fn a_sync_page_is_cut_for_an_older_client() {
    let row = |kind: &str, data: Value| json!({"kind": kind, "id": "x", "rev": "1", "data": data});
    let project = |color: &str| row("project", json!({"name": "A", "color": color}));
    let link = row("pr_link", json!({"url": "u", "issue": "i"}));
    let edge = row("issue_relation", json!({"issue": "i", "position": 1}));
    let page = json!({"mode": "snapshot", "objects": [project("red"), link, edge],
        "frames": [{"seq": "1", "changes": [{"type": "upsert", "row": project("blue")},
            {"type": "remove", "kind": "project", "id": "x", "rev": "2"}]}]});
    let mut old = page.clone();
    leave_out_of_page("key-call", &mut old);
    let plain = row("project", json!({"name": "A"}));
    assert_eq!(old["objects"][0], plain);
    assert_eq!(old["objects"][1]["data"], json!({"url": "u"}));
    assert_eq!(old["objects"][2], page["objects"][2]);
    assert_eq!(old["frames"][0]["changes"][0]["row"], plain);
    assert_eq!(
        old["frames"][0]["changes"][1],
        page["frames"][0]["changes"][1]
    );
    let mut new = page.clone();
    leave_out_of_page(&knows(), &mut new);
    assert_eq!(new, page);
}

/// This version reads what a newer server says, however deep the new field is.
#[test]
fn an_answer_of_a_newer_server_is_read() {
    let id = "00000000-0000-4000-8000-000000000001";
    let view = json!({"id": id, "rev": "1", "name": "Mine", "owner": id, "layout": "list",
        "visibility": "private", "filter": {"status": ["todo"]}, "display": {"sort": "manual"}});
    let plain: View = read_reply(&view).unwrap();
    let mut newer = view.clone();
    newer["mood"] = json!({"any": [1]});
    newer["filter"]["mood"] = json!("new");
    newer["display"]["mood"] = json!(["new"]);
    assert!(serde_json::from_value::<View>(newer.clone()).is_err());
    assert_eq!(read_reply::<View>(&newer).unwrap(), plain);
    let list = json!({"items": [newer], "total_count": 1, "mood": 1});
    assert_eq!(read_reply::<List<View>>(&list).unwrap().items, [plain]);
    // A value that is wrong stays wrong.
    newer = view;
    newer["layout"] = json!("sphere");
    assert!(read_reply::<View>(&newer).is_err());
}
