//! What becomes of a record here when the other program says something about it.
//!
//! What somebody wrote in Zack stays. Blanks are filled, and a field follows the other program only as
//! long as nobody here touched it, which is known from what it said there the last time (`seen`).
use super::shape::Shaped;
use serde_json::{Map, Value};
use zack_proto::*;

/// Columns of one table that an import writes. Own fields lie flat beside them as `fields.key`.
pub(super) const fn columns(of: ImportKind) -> &'static [&'static str] {
    match of {
        ImportKind::Contact => &[
            "name",
            "company",
            "email",
            "emails",
            "phone",
            "mobile",
            "role",
            "website",
            "linkedin",
            "address",
            "zip",
            "city",
            "country",
            "owner_id",
            "no_mail",
            "companies",
        ],
        ImportKind::Company => &[
            "name", "domain", "domains", "phone", "website", "address", "zip", "city", "country",
            "about", "owner_id",
        ],
        ImportKind::Deal => &[
            "name",
            "cents",
            "currency",
            "close_on",
            "owner_id",
            "next",
            "about",
            "reason",
            "companies",
            "contacts",
            "pipeline_id",
            "stage_id",
            "state",
            "closed_at",
            "stage_since",
        ],
        ImportKind::Note => &[
            "kind",
            "at",
            "title",
            "text",
            "outcome",
            "direction",
            "minutes",
            "sender",
            "receivers",
            "attendees",
            "author_id",
            "contacts",
            "companies",
            "deals",
        ],
        ImportKind::Task => &[
            "title",
            "body",
            "status",
            "priority",
            "assignee_id",
            "due_on",
            "due_time",
            "task",
            "about_contacts",
            "about_companies",
            "about_deals",
        ],
        ImportKind::Pipeline | ImportKind::Field => &[],
    }
}
/// What all of these say together, so they change together.
pub(super) const STAGE: [&str; 5] = [
    "pipeline_id",
    "stage_id",
    "state",
    "closed_at",
    "stage_since",
];

/// The name of a column in the record that everybody reads.
pub(super) fn word(column: &str) -> &str {
    match column {
        "owner_id" => "owner",
        "pipeline_id" => "pipeline",
        "stage_id" => "stage",
        other => other,
    }
}
pub(super) fn blank(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null | Value::Bool(false)) => true,
        Some(Value::String(s)) => s.is_empty(),
        Some(Value::Array(a)) => a.is_empty(),
        Some(_) => false,
    }
}
/// The same value, whichever program wrote it down.
pub(super) fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        (Value::String(a), Value::String(b)) if a != b && a.len() >= 20 && b.len() >= 20 => {
            let at = |t: &str| chrono::DateTime::parse_from_rfc3339(t).ok();
            at(a).is_some_and(|a| Some(a) == at(b))
        }
        _ => a == b || blank(Some(a)) && blank(Some(b)),
    }
}

enum Take {
    Same,
    Yes,
    Keep,
}
fn takes(here: Option<&Value>, seen: Option<&Value>, there: &Value, by_hand: bool) -> Take {
    if here.is_some_and(|h| same(h, there)) || seen.is_some_and(|s| same(s, there)) {
        return Take::Same;
    }
    match here.filter(|h| !blank(Some(h))).zip(seen) {
        // Somebody emptied it on purpose.
        None if by_hand => Take::Keep,
        None if blank(here) => Take::Yes,
        Some((here, seen)) if same(here, seen) && !by_hand => Take::Yes,
        _ => Take::Keep,
    }
}

pub(super) struct Here<'a> {
    pub now: &'a Map<String, Value>,
    pub by_hand: &'a [String],
    pub seen: &'a Map<String, Value>,
    /// The other program never said `seen`. The table began with what was here.
    pub began: bool,
}
impl Here<'_> {
    fn hand(&self, column: &str) -> bool {
        self.by_hand.iter().any(|f| f == word(column))
    }
    fn takes(&self, column: &str, there: &Value) -> Take {
        takes(
            self.now.get(column),
            self.seen.get(column),
            there,
            self.hand(column),
        )
    }
}
#[derive(Default)]
pub(super) struct Blend {
    /// The columns that change, with their new values.
    pub change: Map<String, Value>,
    /// What the other program says now.
    pub seen: Map<String, Value>,
    /// Fields where both sides say something else.
    pub kept: Vec<String>,
}

/// `refs` are the ids of the records here, by column.
pub(super) fn blend(
    of: ImportKind,
    here: &Here,
    there: &Shaped,
    refs: &[(&'static str, Vec<Id>)],
) -> Blend {
    let mut out = Blend::default();
    if !here.began {
        out.seen = here.seen.clone();
    }
    let mut there_all = there.cols.clone();
    there_all.extend(
        there
            .own
            .iter()
            .map(|(key, value)| (format!("fields.{key}"), value.clone())),
    );
    match of {
        ImportKind::Note | ImportKind::Task => {
            text(of, here, &there_all, &there.weak, &mut out);
        }
        _ => {
            for (one, many) in [("email", "emails"), ("domain", "domains")] {
                addresses(
                    here,
                    one,
                    many,
                    there.weak.contains(&one),
                    &mut there_all,
                    &mut out,
                );
            }
            // The name alone says less than the company that is there already.
            if !blank(here.now.get("companies")) && blank(here.now.get("company")) {
                there_all.remove("company");
            }
            if of == ImportKind::Deal {
                money(here, there, &mut there_all, &mut out);
                stage(here, &there.stage, &mut there_all, &mut out);
            }
            for (column, value) in there_all {
                let weak = there.weak.iter().any(|w| *w == column);
                if weak && !blank(here.now.get(&column)) {
                    continue;
                }
                // Whoever does not want mail said it in one of the two places. That counts in both.
                let wins = column == "no_mail";
                match here.takes(&column, &value) {
                    // Unless it said so before and somebody here switched it off since.
                    Take::Keep if wins => drop(out.change.insert(column.clone(), value.clone())),
                    Take::Yes => drop(out.change.insert(column.clone(), value.clone())),
                    Take::Keep => out.kept.push(word(&column).to_owned()),
                    Take::Same => {}
                }
                if !weak {
                    out.seen.insert(column, value);
                }
            }
        }
    }
    for (column, ids) in refs {
        let most = if of == ImportKind::Contact { 20 } else { 50 };
        links(here, column, ids, most, &mut out);
    }
    out
}

fn texts(value: Option<&Value>) -> Vec<String> {
    let all = value.and_then(Value::as_array).into_iter().flatten();
    all.filter_map(Value::as_str).map(str::to_owned).collect()
}
/// The main address and the others. None of them is ever lost.
fn addresses(
    here: &Here,
    one: &str,
    many: &str,
    weak: bool,
    there: &mut Map<String, Value>,
    out: &mut Blend,
) {
    let (main, more) = (there.remove(one), there.remove(many));
    let has = |all: &[String], t: &str| all.iter().any(|a| a.eq_ignore_ascii_case(t));
    let first = here.now.get(one).and_then(Value::as_str).map(str::to_owned);
    let held = texts(here.now.get(many));
    let mut all = held.clone();
    let mut now = first.clone();
    let seen = texts(here.seen.get(many));
    if let Some(text) = main.as_ref().and_then(Value::as_str) {
        let known = first
            .as_deref()
            .is_some_and(|f| f.eq_ignore_ascii_case(text));
        match here.takes(one, &text.into()) {
            Take::Yes if !known => {
                all.extend(now.replace(text.to_owned()));
            }
            // One that somebody took away does not come back beside the others either.
            Take::Keep if first.is_none() => out.kept.push(one.to_owned()),
            Take::Keep if !known && !weak => all.push(text.to_owned()),
            _ => {}
        }
        if !weak {
            out.seen.insert(one.into(), text.into());
        }
    }
    let more = texts(more.as_ref());
    match held.is_empty() && here.hand(many) {
        true if more.iter().any(|m| !has(&seen, m)) => out.kept.push(many.to_owned()),
        true => {}
        false => all.extend(more.iter().filter(|m| !has(&seen, m)).cloned()),
    }
    if !more.is_empty() {
        out.seen.insert(many.into(), more.into());
    }
    let mut once: Vec<String> = vec![];
    for text in all {
        if !has(&once, &text)
            && !now
                .as_deref()
                .is_some_and(|n| n.eq_ignore_ascii_case(&text))
        {
            once.push(text);
        }
    }
    once.truncate(20);
    if now != first {
        out.change.insert(one.into(), now.into());
    }
    if once != held {
        out.change.insert(many.into(), once.into());
    }
}
/// An amount without its currency is another amount.
fn money(here: &Here, there: &Shaped, all: &mut Map<String, Value>, out: &mut Blend) {
    let Some(cents) = all.remove("cents") else {
        // A currency alone says nothing about a deal that has an amount.
        if !blank(here.now.get("cents")) {
            all.remove("currency");
        }
        return;
    };
    let currency = all.remove("currency").unwrap_or_default();
    let free = blank(here.now.get("cents"));
    let guess = there.weak.contains(&"currency");
    let fits = guess || here.now.get("currency").is_none_or(|c| *c == currency);
    let both = match (
        here.takes("cents", &cents),
        here.takes("currency", &currency),
    ) {
        (Take::Same, _) if fits => Take::Same,
        (Take::Same, Take::Same) => Take::Same,
        (Take::Yes, _) if free || fits => Take::Yes,
        (Take::Yes | Take::Same, Take::Yes) => Take::Yes,
        _ => Take::Keep,
    };
    match both {
        Take::Yes => {
            if !here.now.get("cents").is_some_and(|h| same(h, &cents)) {
                out.change.insert("cents".into(), cents.clone());
            }
            let none = blank(here.now.get("currency"));
            if none || !fits || free && !guess && here.now.get("currency") != Some(&currency) {
                out.change.insert("currency".into(), currency.clone());
            }
        }
        Take::Keep => out.kept.push("cents".into()),
        Take::Same => {}
    }
    out.seen.insert("cents".into(), cents);
    if !guess || !out.seen.contains_key("currency") {
        out.seen.insert("currency".into(), currency);
    }
}
fn stage(here: &Here, there: &Map<String, Value>, all: &mut Map<String, Value>, out: &mut Blend) {
    let Some(place) = there.get("stage_id") else {
        return;
    };
    match here.takes("stage_id", place) {
        Take::Yes => out.change.extend(there.clone()),
        Take::Keep => {
            out.kept.push("stage".into());
            // Why it was won there says nothing about a deal that is somewhere else here.
            all.remove("reason");
        }
        Take::Same => {}
    }
    out.seen.insert("stage_id".into(), place.clone());
}
fn links(here: &Here, column: &str, ids: &[Id], most: usize, out: &mut Blend) {
    if ids.is_empty() {
        return;
    }
    let there: Vec<String> = ids.iter().map(Id::to_string).collect();
    let held = texts(here.now.get(column));
    let seen = here.seen.get(column).map(|s| texts(Some(s)));
    let mut now = held.clone();
    if held.is_empty() && here.hand(column) {
        // Somebody took them all away.
        if seen.as_ref() != Some(&there) {
            out.kept.push(column.to_owned());
        }
    } else if seen.as_ref() != Some(&there) {
        if seen.as_ref() == Some(&held) && !here.hand(column) {
            now = there.clone();
        } else {
            let seen = seen.unwrap_or_default();
            now.extend(
                there
                    .iter()
                    .filter(|id| !held.contains(id) && !seen.contains(id))
                    .cloned(),
            );
        }
        now.truncate(most);
    }
    if now != held {
        out.change.insert(column.into(), now.into());
    }
    out.seen.insert(column.into(), there.into());
}

/// What was said and what is to do is one piece: it follows the other program as a whole, until
/// somebody here writes in it.
fn text(of: ImportKind, here: &Here, there: &Map<String, Value>, weak: &[&str], out: &mut Blend) {
    let print = |all: &Map<String, Value>| {
        let mut said = String::new();
        for column in columns(of).iter().filter(|c| !SELF.contains(c)) {
            let value = all.get(*column).filter(|v| !blank(Some(v)));
            said.push_str(&value.map(Value::to_string).unwrap_or_default());
            said.push('\n');
        }
        use sha2::Digest;
        hex::encode(&sha2::Sha256::digest(said)[..12])
    };
    let word = |name: &str| here.seen.get(name).and_then(Value::as_str);
    let new = print(there);
    if word("there") == Some(&new) {
        return;
    }
    let held = print(here.now);
    let mut said = there.clone();
    said.retain(|c, _| !weak.contains(&&**c));
    if here.now.contains_key("id") && (held == new || held == print(&said)) {
        // It says the same without ever having come from there.
        out.seen.insert("here".into(), held.into());
    } else if !here.now.contains_key("id") || word("here") == Some(&held) {
        let mut after = here.now.clone();
        for column in columns(of)
            .iter()
            .filter(|c| **c != "author_id" && !LISTS.contains(c))
        {
            let value = there.get(*column).cloned().unwrap_or(Value::Null);
            let held = here.now.get(*column).unwrap_or(&Value::Null);
            if !same(held, &value) && !(value.is_null() && NEEDED.contains(column)) {
                out.change.insert((*column).into(), value.clone());
                after.insert((*column).into(), value);
            }
        }
        if let Some(author) = there.get("author_id")
            && here.now.get("author_id") != Some(author)
        {
            out.change.insert("author_id".into(), author.clone());
        }
        out.seen.insert("here".into(), print(&after).into());
    } else {
        out.kept.push(
            if of == ImportKind::Note {
                "text"
            } else {
                "title"
            }
            .into(),
        );
    }
    out.seen.insert("there".into(), new.into());
}
/// These are compared by themselves, or come back in another writing.
const SELF: [&str; 8] = [
    "at",
    "author_id",
    "contacts",
    "companies",
    "deals",
    "about_contacts",
    "about_companies",
    "about_deals",
];
const LISTS: [&str; 6] = [
    "contacts",
    "companies",
    "deals",
    "about_contacts",
    "about_companies",
    "about_deals",
];
/// The database wants something in them.
const NEEDED: [&str; 6] = ["kind", "at", "text", "title", "status", "priority"];

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn map(value: Value) -> Map<String, Value> {
        value.as_object().cloned().unwrap()
    }
    fn shaped(cols: Value) -> Shaped {
        Shaped {
            cols: map(cols),
            ..Shaped::default()
        }
    }
    fn go(
        of: ImportKind,
        now: Value,
        by_hand: &[&str],
        seen: Value,
        there: &Shaped,
    ) -> (Value, Vec<String>) {
        let by_hand: Vec<String> = by_hand.iter().map(|s| s.to_string()).collect();
        let (now, seen) = (map(now), map(seen));
        let here = Here {
            now: &now,
            by_hand: &by_hand,
            seen: &seen,
            began: false,
        };
        let out = blend(of, &here, there, &[]);
        (out.change.into(), out.kept)
    }

    #[test]
    fn blanks_are_filled_and_nothing_of_a_person_is_replaced() {
        let of = ImportKind::Contact;
        let there = shaped(json!({"name":"Ida Holm","phone":"2","city":"Kiel"}));
        // Never seen before: only what is empty.
        let (change, kept) = go(
            of,
            json!({"name":"Ida H.","phone":null}),
            &[],
            json!({}),
            &there,
        );
        assert_eq!(
            (change, kept),
            (json!({"phone":"2","city":"Kiel"}), vec!["name".to_owned()])
        );
        // It said the same here as there, so it follows. What somebody wrote or emptied does not.
        let seen = json!({"name":"Ida H.","phone":"1","city":"Bonn"});
        let now = json!({"name":"Ida H.","phone":"9","city":null});
        let (change, kept) = go(of, now, &["phone", "city"], seen, &there);
        assert_eq!(change, json!({"name":"Ida Holm"}));
        assert_eq!(kept, ["city", "phone"]);
        // Emptied before the first import is emptied too.
        let now = json!({"name":"Ida Holm","phone":null});
        let (change, kept) = go(of, now, &["phone"], json!({}), &there);
        assert_eq!(
            (change, kept),
            (json!({"city":"Kiel"}), vec!["phone".to_owned()])
        );
        // Nothing new there is nothing at all.
        let seen = json!({"name":"Ida Holm","phone":"2","city":"Kiel"});
        assert_eq!(
            go(of, json!({"name":"X"}), &["name"], seen, &there),
            (json!({}), vec![])
        );
    }
    #[test]
    fn an_address_is_never_lost_and_no_mail_wins() {
        let of = ImportKind::Contact;
        let there =
            shaped(json!({"email":"new@example.com","emails":["b@example.com"],"no_mail":true}));
        let now = json!({"email":"old@example.com","emails":[],"no_mail":false});
        let (change, kept) = go(of, now.clone(), &["email"], json!({}), &there);
        assert_eq!(
            change,
            json!({"emails":["new@example.com","b@example.com"],"no_mail":true})
        );
        assert!(kept.is_empty());
        let (change, _) = go(
            of,
            now,
            &[],
            json!({"email":"old@example.com","no_mail":false}),
            &there,
        );
        assert_eq!(
            change,
            json!({"email":"new@example.com","emails":["old@example.com","b@example.com"],"no_mail":true})
        );
    }
    #[test]
    fn an_address_that_somebody_took_away_stays_away() {
        let there =
            shaped(json!({"email":"a@example.com","emails":["b@example.com"],"no_mail":true}));
        let by_hand = ["email", "emails", "no_mail"];
        let now = json!({"email":null,"emails":[],"no_mail":false});
        let (change, kept) = go(
            ImportKind::Contact,
            now.clone(),
            &by_hand,
            json!({}),
            &there,
        );
        assert_eq!(change, json!({"no_mail":true}));
        assert_eq!(kept, ["email", "emails"]);
        // Known from before, there is nothing to say about it.
        let seen = json!({"email":"a@example.com","emails":["b@example.com"],"no_mail":true});
        let again = go(ImportKind::Contact, now, &by_hand, seen, &there);
        assert_eq!(again, (json!({}), vec![]));
    }
    #[test]
    fn an_amount_goes_with_its_currency_and_a_stage_with_all_of_it() {
        let mut there = shaped(json!({"cents":500,"currency":"USD","reason":"price"}));
        there.stage =
            map(json!({"stage_id":"s2","state":"lost","closed_at":"2026-01-01T00:00:00Z"}));
        let now = json!({"cents":400,"currency":"EUR","stage_id":"s1","state":"open"});
        let seen = json!({"cents":400,"currency":"EUR","stage_id":"s1"});
        let (change, kept) = go(
            ImportKind::Deal,
            now.clone(),
            &["cents", "stage"],
            seen.clone(),
            &there,
        );
        assert_eq!(
            (change, kept),
            (json!({}), vec!["cents".to_owned(), "stage".to_owned()])
        );
        let (change, _) = go(ImportKind::Deal, now, &[], seen, &there);
        let all = json!({"cents":500,"currency":"USD","reason":"price","stage_id":"s2","state":"lost","closed_at":"2026-01-01T00:00:00Z"});
        assert_eq!(change, all);
    }
    #[test]
    fn a_note_follows_until_somebody_writes_in_it() {
        let of = ImportKind::Note;
        let (none, base) = (Map::new(), map(json!({"text":"","receivers":[]})));
        let first = shaped(json!({"kind":"note","text":"one","at":"2026-01-01T00:00:00Z"}));
        let made = blend(
            of,
            &Here {
                now: &base,
                by_hand: &[],
                seen: &none,
                began: false,
            },
            &first,
            &[],
        );
        let mut now = base;
        now.extend(made.change);
        now.insert("id".into(), "x".into());
        let again = blend(
            of,
            &Here {
                now: &now,
                by_hand: &[],
                seen: &made.seen,
                began: false,
            },
            &first,
            &[],
        );
        assert!(again.change.is_empty() && again.kept.is_empty() && again.seen == made.seen);
        let second = shaped(json!({"kind":"note","text":"two","at":"2026-01-01T00:00:00Z"}));
        let next = blend(
            of,
            &Here {
                now: &now,
                by_hand: &[],
                seen: &made.seen,
                began: false,
            },
            &second,
            &[],
        );
        assert_eq!(Value::Object(next.change), json!({"text":"two"}));
        now.insert("text".into(), "mine".into());
        let next = blend(
            of,
            &Here {
                now: &now,
                by_hand: &[],
                seen: &made.seen,
                began: false,
            },
            &second,
            &[],
        );
        assert!(next.change.is_empty());
        assert_eq!(next.kept, ["text"]);
    }
    #[test]
    fn links_are_added_and_only_untouched_ones_follow() {
        let ids: Vec<Id> = (1..=4).map(Id::from_u128).collect();
        let text = |all: &[Id]| json!(all.iter().map(Id::to_string).collect::<Vec<_>>());
        let go = |now: Value, by_hand: &[String], seen: Value, there: Vec<Id>| {
            let (now, seen) = (map(json!({"companies": now})), map(seen));
            let mut out = Blend::default();
            links(
                &Here {
                    now: &now,
                    by_hand,
                    seen: &seen,
                    began: false,
                },
                "companies",
                &there,
                20,
                &mut out,
            );
            out.change.get("companies").cloned()
        };
        let there = vec![ids[2], ids[1]];
        // New to Zack: the main one of here stays in front.
        assert_eq!(
            go(text(&ids[..2]), &[], json!({}), there.clone()),
            Some(text(&ids[..3]))
        );
        // Untouched since: it follows, with what went.
        let seen = json!({"companies": text(&ids[..2])});
        assert_eq!(
            go(text(&ids[..2]), &[], seen.clone(), there.clone()),
            Some(text(&there))
        );
        // Somebody took all of them away.
        assert_eq!(
            go(json!([]), &["companies".into()], json!({}), there.clone()),
            None
        );
        // Somebody took one away here. It does not come back.
        assert_eq!(
            go(text(&ids[..1]), &["companies".into()], seen, there),
            Some(text(&[ids[0], ids[2]]))
        );
    }
}
