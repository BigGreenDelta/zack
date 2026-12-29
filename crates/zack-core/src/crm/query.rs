//! The rules of a view as SQL. `zack_proto::rules` says the same for records in memory.
use crate::access::wrong;
use zack_proto::*;

/// The one place where `contact.list` and `company.list` meet the rules and the order of a view.
/// Until these are SQL here, a list says that it does not know them, and goes by name.
pub(crate) fn later(rules: &Option<Rules>, sort: &Option<Vec<Sort>>) -> Result<(), ErrorCode> {
    if rules.as_ref().is_some_and(|r| !r.any.is_empty()) {
        return Err(wrong("rules"));
    }
    match sort {
        Some(sort) if !sort.is_empty() => Err(wrong("sort")),
        _ => Ok(()),
    }
}
/// The words of a search as patterns. A record has to have all of them, anywhere.
pub(crate) fn words(text: Option<&str>) -> Vec<String> {
    let words = text.unwrap_or_default().split_whitespace().take(10);
    words
        .map(|w| {
            let w = w
                .replace('\\', r"\\")
                .replace('%', r"\%")
                .replace('_', r"\_");
            format!("%{w}%")
        })
        .collect()
}
