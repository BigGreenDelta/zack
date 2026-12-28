use super::*;
use serde_json::json;

const A: &str = "00000000-0000-4000-8000-00000000000a";

#[test]
fn project() {
    retry_after_restart(
        "project.save",
        "health",
        "unknown",
        "off_track",
        "on_track",
        "goal",
    );
}

#[test]
fn contact() {
    retry_after_restart("contact.save", "company", "Old", "Mine", "Theirs", "phone");
}

#[test]
fn note() {
    retry_after_restart("note.save", "text", "Old", "Mine", "Theirs", "kind");
}

#[test]
fn page() {
    retry_after_restart("page.save", "markdown", "Old", "Mine", "Theirs", "title");
}

fn retry_after_restart(op: &str, field: &str, old: &str, mine: &str, theirs: &str, other: &str) {
    for same_field in [false, true] {
        let dir = std::env::temp_dir().join(format!("zack-retry-{}", uuid::Uuid::new_v4()));
        let path = dir.join("db");
        let open = || Store::open(Some(&path)).unwrap();
        let mut s = open();
        let mut row = Row {
            kind: replacement(op).unwrap().into(),
            id: A.into(),
            rev: "1".into(),
            data: json!({field:old, other:"note"}),
        };
        s.replace(MAIN, std::slice::from_ref(&row), "1", "1")
            .unwrap();
        let p = Pending {
            op: op.into(),
            key: "mine".into(),
            base_rev: "1".into(),
            input: json!({"id":A, "expected":"1", field:mine, other:"note"}),
        };
        s.push(&p).unwrap();
        row.rev = "2".into();
        if same_field {
            row.data[field] = json!(theirs);
        }
        row.data[other] = json!("meeting");
        s.replace(MAIN, std::slice::from_ref(&row), "2", "1")
            .unwrap();
        s.conflict(&p, &json!({"code":"stale_revision","current_rev":"2"}))
            .unwrap();
        drop(s);

        let s = open();
        assert!(s.keep("mine", true).unwrap());
        drop(s);
        let mut s = open();
        assert!(s.conflicts().unwrap().is_empty() && s.pending().unwrap().is_empty());
        assert_eq!(s.rows().unwrap(), [row.clone()]);
        assert!(s.keep("mine", false).unwrap());
        row.rev = "3".into();
        s.replace(MAIN, &[row], "3", "1").unwrap();
        assert!(s.retry("mine", "again").unwrap());
        drop(s);
        let s = open();
        let sent = s.pending().unwrap().pop().unwrap();
        assert_eq!(sent.input[field], mine, "{op}");
        assert_eq!(sent.input[other], "meeting", "{op}");
        assert_eq!(sent.input["expected"], "3", "{op}");
        assert_eq!(sent.base_rev, "3", "{op}");
        assert!(s.conflicts().unwrap().is_empty());
        drop(s);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn retry_keeps_an_unrelated_local_edit_and_skips_a_satisfied_intent() {
    for satisfied in [false, true] {
        let mut s = Store::open(None).unwrap();
        let mut r = Row {
            kind: "project".into(),
            id: A.into(),
            rev: "1".into(),
            data: json!({"health":"unknown","name":"Old"}),
        };
        s.replace(MAIN, std::slice::from_ref(&r), "1", "1").unwrap();
        let p = Pending {
            op: "project.save".into(),
            key: "mine".into(),
            base_rev: "1".into(),
            input: json!({"id":A,"expected":"1","name":"Old","health":"off_track"}),
        };
        s.push(&p).unwrap();
        s.conflict(&p, &json!({"code":"stale_revision","current_rev":"2"}))
            .unwrap();
        r.rev = "2".into();
        let health = if satisfied { "off_track" } else { "on_track" };
        r.data = json!({"health":health,"name":"Theirs","goal":"Added"});
        s.replace(MAIN, &[r], "2", "1").unwrap();
        s.push(&Pending {
            op: "project.save".into(),
            key: "later".into(),
            base_rev: "2".into(),
            input: json!({"id":A,"expected":"2","name":"Newer","health":health,"goal":"Added"}),
        })
        .unwrap();
        assert!(s.retry("mine", "again").unwrap());
        let queue = s.pending().unwrap();
        assert_eq!(queue.len(), if satisfied { 1 } else { 2 });
        let input = &queue.last().unwrap().input;
        assert_eq!(input["health"], "off_track");
        assert_eq!(input["name"], "Newer");
        assert_eq!(input["goal"], "Added");
        assert!(s.conflicts().unwrap().is_empty());
    }
}
