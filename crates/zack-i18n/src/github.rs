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

/// A GitHub name as shown in the source line and on the card.
pub fn login(text: &str) -> Option<&str> {
    let name = text.strip_suffix("[bot]").unwrap_or(text);
    ((1..=100).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)))
    .then_some(text)
}

/// A short excerpt for the issue card. The description is editable, so this
/// must never identify a Zack actor or change who may act on the issue.
pub fn opened_by(body: &str) -> Option<&str> {
    let mut lines = body.strip_prefix("GitHub · ")?.lines();
    let (author, source) = lines.next()?.split_once(" opened ")?;
    let login = login(author)?;
    let (repo, number) = source.rsplit_once('#')?;
    let link = lines.next()?.strip_prefix("https://github.com/")?;
    (link.strip_prefix(repo)?.strip_prefix("/issues/")? == number && number.parse::<u64>().is_ok())
        .then_some(login)
}

#[test]
fn the_card_only_shortens_a_matching_github_source() {
    let body =
        "GitHub · stranger opened acme/site#87\nhttps://github.com/acme/site/issues/87\n\n> A note";
    assert_eq!(opened_by(body), Some("stranger"));
    assert_eq!(opened_by(&body.replace("#87", "#88")), None);
    assert_eq!(
        opened_by(&body.replace("stranger", "worker[bot]")),
        Some("worker[bot]")
    );
    assert_eq!(opened_by(&body.replace("stranger", "a person")), None);
    assert_eq!(opened_by(&format!("> {body}")), None);
}
