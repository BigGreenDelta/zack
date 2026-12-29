//! Only provider labels and proof sentences from the connector. Never translate a person's text.
use crate::{t, worded};
use std::borrow::Cow;

pub fn label(en: &'static str) -> Cow<'static, str> {
    match en {
        "Closed" => t!("github.closed").into(),
        "Draft" => t!("github.draft").into(),
        "Approved" => t!("github.approved").into(),
        _ => worded(en),
    }
}

/// Old and new clients store the same English proof with an issue. The status is itself a label.
pub fn proof(en: &str) -> Cow<'_, str> {
    if crate::now() == 0 {
        return en.into();
    }
    let Some(rest) = en.strip_prefix("GitHub moved it ") else {
        return en.into();
    };
    let Some((status, pull)) = rest
        .strip_prefix("back to ")
        .or_else(|| rest.strip_prefix("to "))
        .and_then(|s| s.split_once(", #"))
    else {
        return worded(en);
    };
    let Some((number, action)) = pull
        .split_once(' ')
        .filter(|(n, _)| n.parse::<u32>().is_ok())
    else {
        return en.into();
    };
    let status = worded(status);
    match action {
        "was opened" => t!("github.moved_open", status = status, number = number),
        "was merged" => t!("github.moved_merged", status = status, number = number),
        "was closed" => t!("github.moved_closed", status = status, number = number),
        "no longer closes it" => t!("github.moved_released", status = status, number = number),
        "no longer names it" => t!("github.moved_unnamed", status = status, number = number),
        _ => return en.into(),
    }
    .into()
}
