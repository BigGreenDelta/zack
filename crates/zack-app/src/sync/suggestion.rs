//! A change that somebody suggests to this person, as a card in the Inbox: what, why, and every value
//! before and after.
use super::*;

/// Nobody approves a change they cannot see whole. A card with more text than this only rejects.
const SHOWN: usize = 20_000;
const OUTDATED: &str = "This was suggested for an older version, so it cannot be approved any more. Reject it and ask for a fresh suggestion.";
const UNSEEN: &str =
    "The current version is not available to you, so this cannot be approved here.";
const TOO_LONG: &str = "This change is too long to show in full, so it cannot be approved here.";

type Rows<'a> = BTreeMap<&'a str, Vec<&'a Row>>;

/// None if there is nothing left to decide, or if somebody else decides.
pub(super) fn card(
    r: &Row,
    by: &Rows,
    me: Option<Id>,
    person: impl Fn(&Value) -> String,
) -> Option<Ask> {
    let d = &r.data;
    let due = d["expires_at"]
        .as_str()
        .and_then(|t| DateTime::parse_from_rfc3339(t).ok());
    if d["state"] != "pending"
        || due.is_some_and(|t| t <= Utc::now())
        || d["reviewer"] != json!(me?)
    {
        return None;
    }
    let (op, input) = (d["op"].as_str()?, &d["input"]);
    let (kind, fields) = match op {
        "issue.create" => ("issue", &input["fields"]),
        "issue.update" => ("issue", &input["patch"]),
        "issue.transition" => ("issue", input),
        "project.save" => ("project", input),
        "label.save" => ("label", input),
        _ => ("page", input),
    };
    // A draft and a first version replace nothing.
    let fresh = matches!(input["expected"].as_str(), None | Some("0"));
    let now = by
        .get(kind)
        .into_iter()
        .flatten()
        .find(|x| input["id"] == x.id.as_str());
    let old = now.filter(|_| !fresh).map(|x| &x.data);
    let title = |v: &Value| {
        v["title"]
            .as_str()
            .or(v["name"].as_str())
            .map(plain)
            .unwrap_or_default()
    };
    let (new, was) = (title(fields), old.map(title).unwrap_or_default());
    let q = match op {
        "issue.create" => format!("Create the issue “{new}”?"),
        "issue.transition" if old.is_none() => "Cancel an issue?".into(),
        "issue.update" if old.is_none() => "Change an issue?".into(),
        "issue.transition" if input["status"] == "canceled" => format!("Cancel “{was}”?"),
        "issue.update" | "issue.transition" => format!("Change “{was}”?"),
        "project.save" => format!("Save the project “{new}”?"),
        "label.save" => format!("Save the label “{new}”?"),
        _ => format!("Publish the page “{new}”?"),
    };

    let mut lines = vec![];
    if let Some(why) = d["evidence"]["note"].as_str() {
        lines.push(format!("Reason: {}", plain(why)));
    }
    // These are saved whole, so what the suggestion leaves out is cleared.
    let cleared: &[&str] = match op {
        "project.save" => &["side", "goal", "lead_id", "start_date", "target_date"],
        "page.save" => &["project"],
        _ => &[],
    };
    let left_out = cleared
        .iter()
        .filter(|k| !fresh && fields.get(**k).is_none());
    let sent = fields
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, v)| (k.as_str(), v));
    for (field, value) in sent.chain(left_out.map(|k| (*k, &Value::Null))) {
        if matches!(field, "id" | "expected" | "evidence") {
            continue;
        }
        let (before, after) = (old.map(|o| shown(by, &o[field])), shown(by, value));
        let field = heading(field);
        match before {
            Some(before) if before == after => {}
            Some(before) => lines.push(format!("{field}: {before} → {after}")),
            None => lines.push(format!("{field}: {after}")),
        }
    }
    let outdated = now.is_some_and(|x| !fresh && input["expected"] != x.rev.as_str());
    let stop = if outdated {
        Some(OUTDATED)
    } else if !fresh && now.is_none() {
        Some(UNSEEN)
    } else {
        (lines.iter().map(String::len).sum::<usize>() > SHOWN).then_some(TOO_LONG)
    };
    if let Some(why) = stop {
        for l in &mut lines {
            *l = short_text(l);
        }
        lines.push(why.into());
    }
    let number = now
        .filter(|_| kind == "issue")
        .and_then(|x| x.data["number"].as_u64());
    let opts = [APPROVE, REJECT]
        .into_iter()
        .filter(|o| stop.is_none() || *o != APPROVE);
    Some(Ask {
        id: r.id.clone(),
        issue: number.map(|n| format!("Z-{n}")).unwrap_or_default(),
        kind: AskKind::Proposal,
        from: person(&d["author"]),
        to: person(&d["reviewer"]),
        at: String::new(),
        q,
        cx: lines.join("\n"),
        key: String::new(),
        collection: String::new(),
        opts: opts
            .map(|o| Opt {
                label: o.into(),
                note: String::new(),
                on: false,
            })
            .collect(),
        keys: vec![],
        minutes: None,
        remote: Some(Remote {
            id: r.id.clone(),
            rev: r.rev.clone(),
        }),
        target: None,
    })
}
fn short_text(s: &str) -> String {
    match s.char_indices().nth(600) {
        Some((at, _)) => format!("{}…", &s[..at]),
        None => s.into(),
    }
}
fn heading(field: &str) -> String {
    match field {
        "body" => "Description".into(),
        "markdown" => "Text".into(),
        "lead_id" => "Lead".into(),
        "due_on" => "Due".into(),
        "planned_on" => "Planned".into(),
        _ => {
            let mut c = field.chars();
            let first = c.next().map(|c| c.to_ascii_uppercase());
            first
                .into_iter()
                .chain(c)
                .collect::<String>()
                .replace('_', " ")
        }
    }
}
/// On one line, so no text can pass for another line of the card, and with nothing invisible in it.
fn plain(s: &str) -> String {
    let words = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::with_capacity(words.len());
    for c in words.chars() {
        let hidden = matches!(c, '\u{ad}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
        if hidden || c.is_control() {
            out.extend(c.escape_unicode());
        } else {
            out.push(c);
        }
    }
    out
}
/// A value in words. An id becomes the name of what it stands for.
fn shown(by: &Rows, v: &Value) -> String {
    let text = match v {
        Value::Null => String::new(),
        Value::String(s) => match s.parse::<Id>().ok().and_then(|_| named(by, s)) {
            Some(name) => name,
            None => plain(s),
        },
        Value::Bool(b) => if *b { "yes" } else { "no" }.into(),
        Value::Array(l) => l
            .iter()
            .map(|v| shown(by, v))
            .collect::<Vec<_>>()
            .join(", "),
        Value::Object(m) => {
            let part = |(k, v): (&String, &Value)| format!("{}: {}", heading(k), shown(by, v));
            m.iter().map(part).collect::<Vec<_>>().join(", ")
        }
        other => other.to_string(),
    };
    if text.is_empty() {
        "empty".into()
    } else {
        text
    }
}
/// What a person calls the object behind an id, if they can see it.
pub(super) fn named(by: &Rows, id: &str) -> Option<String> {
    let kinds = [
        "actor",
        "project",
        "label",
        "milestone",
        "cycle",
        "issue",
        "page",
    ];
    let row = kinds
        .iter()
        .filter_map(|k| by.get(k))
        .flatten()
        .find(|r| r.id == id)?;
    let d = &row.data;
    let name = d["name"].as_str().or(d["title"].as_str())?;
    Some(match d["number"].as_u64() {
        Some(n) => format!("Z-{n} {name}"),
        None => name.into(),
    })
}

/// What stands behind a finished or canceled issue. The source is named as a person knows it.
pub(super) fn proof(rows: &[Row], v: &Value) -> Option<Proof> {
    let mut by: Rows = BTreeMap::new();
    for r in rows {
        by.entry(r.kind.as_str()).or_default().push(r);
    }
    let cited = v["source_ref"].as_str()?;
    let find = |kind: &str, f: &dyn Fn(&Row) -> bool| {
        by.get(kind).into_iter().flatten().copied().find(|r| f(r))
    };
    let (kind, key) = cited.split_once(':').unwrap_or(("issue", cited));
    let source = match kind {
        "comment" => find(kind, &|r| r.id == key).map(|r| {
            let d = &r.data;
            let on = d["issue"].as_str().and_then(|i| named(&by, i));
            let who = shown(&by, &d["author"]);
            let on = on.map(|i| format!(" on {i}")).unwrap_or_default();
            format!("Comment by {who}{on}")
        }),
        "wiki" => find("page", &|r| r.data["slug"] == key).and_then(|r| named(&by, &r.id)),
        "issue" => find(kind, &|r| {
            let n = key.strip_prefix("Z-").and_then(|n| n.parse::<u64>().ok());
            r.id == key || (n.is_some() && r.data["number"].as_u64() == n)
        })
        .and_then(|r| named(&by, &r.id)),
        _ => named(&by, key),
    };
    Some(Proof {
        note: v["note"].as_str().unwrap_or_default().into(),
        quote: v["quote"].as_str().unwrap_or_default().into(),
        by: match v["by"].as_str() {
            Some("pull_request") => "The pull request was merged",
            Some("person") => "A person",
            _ => "Only the agent itself",
        },
        source: source.unwrap_or_else(|| cited.into()),
    })
}
