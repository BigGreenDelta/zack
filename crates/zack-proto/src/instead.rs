//! What an operation took once, and where it is written now.
//!
//! Version 1.0 kept a stage and a next step on the contact itself. Beside the deal and the issue that
//! hold them now, they are fields that nobody looks at. A program of 1.0 still gets and sends them.
//! Everybody else is told what to call.
use crate::Input;
use serde_json::Value;

const STAGE: (&str, &str) = (
    "The stage of a customer is on its deal.",
    "Move the deal with deal.save and stage.",
);
const STEP: (&str, &str) = (
    "The next step of a customer is an issue.",
    "Add it with issue.create, with the customer in about and the day in due_on.",
);
const OF_CONTACT: [&str; 4] = ["stage", "next", "next_step", "next_on"];

/// What to say to whoever sends this field, and what to do.
pub fn instead(op: &str, field: &str) -> Option<(&'static str, &'static str)> {
    match (op, field) {
        ("contact.save", "stage") => Some(STAGE),
        ("contact.save", "next" | "next_step" | "next_on") | ("deal.save", "next") => Some(STEP),
        ("contact.list", "stage") => Some((STAGE.0, "Ask deal.list with stage.")),
        ("deal.list", "quiet_days") => Some((
            "Customers have not heard from us, not deals.",
            "Ask company.list with quiet_days, and contact.list for people without a firm.",
        )),
        _ => None,
    }
}
/// The same for an input that can be read, because a program of 1.0 may send it.
pub fn instead_of(input: &Input) -> Option<(&'static str, &'static str)> {
    let sent = match input {
        Input::ContactSave(v) => [
            v.stage.is_some(),
            v.next.is_some(),
            v.next_step.is_some(),
            v.next_on.is_some(),
        ],
        Input::ContactList(v) => [v.stage.is_some(), false, false, false],
        Input::DealSave(v) => [false, v.next.is_some(), false, false],
        _ => return None,
    };
    let (field, _) = OF_CONTACT.into_iter().zip(sent).find(|(_, sent)| *sent)?;
    instead(input.name(), field)
}
/// Takes these fields out of the answer of an operation.
pub fn without_old(op: &str, answer: &mut Value) {
    fn strip(record: Option<&mut Value>, fields: &[&str]) {
        if let Some(record) = record.and_then(Value::as_object_mut) {
            record.retain(|name, _| !fields.contains(&name.as_str()));
        }
    }
    let list = |answer: &mut Value| answer["items"].as_array_mut().map(std::mem::take);
    match op {
        "contact.save" => strip(Some(answer), &OF_CONTACT),
        "deal.save" => strip(Some(answer), &["next"]),
        "contact.list" => {
            let mut items = list(answer).unwrap_or_default();
            items
                .iter_mut()
                .for_each(|i| strip(i.get_mut("contact"), &OF_CONTACT));
            answer["items"] = items.into();
        }
        "deal.list" => {
            let mut items = list(answer).unwrap_or_default();
            items.iter_mut().for_each(|d| strip(Some(d), &["next"]));
            answer["items"] = items.into();
        }
        "crm.merge" => {
            strip(answer.get_mut("contact"), &OF_CONTACT);
            strip(answer.get_mut("deal"), &["next"]);
        }
        _ => {}
    }
}
