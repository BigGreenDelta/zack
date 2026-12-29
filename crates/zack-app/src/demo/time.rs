//! The week of the sample workspace: what people worked on, and what their agents did meanwhile.
use super::s;
use crate::model::{Db, Work, Worth};
use chrono::{Local, NaiveDate, NaiveTime};
use zack_i18n::worded;
use zack_proto::phrase;

/// Day of the week from Monday, from and to, whose, on what, the note, and whether it is paid for.
type Row = (
    u64,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    bool,
);

const PEOPLE: &[Row] = &[
    (
        0,
        "08:55",
        "10:40",
        "leo",
        "Z-42",
        "Read the failed events of November",
        true,
    ),
    (0, "10:50", "12:20", "leo", "Z-45", "", true),
    (
        0,
        "13:10",
        "15:35",
        "leo",
        "Z-38",
        "Matching rules with Aylin",
        false,
    ),
    (0, "15:45", "17:20", "leo", "infra", "Certificates", false),
    (1, "09:05", "12:10", "leo", "Z-42", "", true),
    (
        1,
        "13:00",
        "13:45",
        "leo",
        "checkout",
        "Call about refunds",
        true,
    ),
    (1, "13:50", "17:05", "leo", "Z-38", "", false),
    (2, "08:40", "11:55", "leo", "Z-45", "", true),
    (
        2,
        "12:45",
        "16:30",
        "leo",
        "Z-42",
        "Fixtures for replayed events",
        true,
    ),
    (
        3,
        "09:10",
        "12:00",
        "leo",
        "Z-49",
        "Release before the holidays",
        false,
    ),
    (6, "10:05", "11:20", "leo", "Z-42", "", true),
    (6, "13:30", "14:10", "leo", "", "Plan for January", false),
    (0, "09:00", "12:30", "mara", "Z-45", "", true),
    (
        0,
        "13:15",
        "17:00",
        "mara",
        "checkout",
        "Workshop with the customer",
        true,
    ),
    (1, "09:30", "16:15", "mara", "Z-45", "", true),
    (2, "09:00", "13:00", "mara", "mobile", "", false),
    (0, "08:30", "16:40", "jonas", "Z-53", "", false),
    (1, "08:35", "16:20", "jonas", "Z-53", "", false),
    (2, "08:30", "12:15", "jonas", "checkout", "Test plan", true),
    (3, "08:30", "12:30", "jonas", "infra", "", false),
    (1, "10:00", "17:30", "aylin", "Z-38", "", false),
    (
        2,
        "10:15",
        "18:00",
        "aylin",
        "importer",
        "Sample files from three shops",
        false,
    ),
];
/// The own work of agents, by the name of the agent. It is for Leo.
const AGENTS: &[Row] = &[
    (0, "10:42", "11:30", "claude-macbook", "Z-42", "", false),
    (1, "14:05", "15:50", "codex-mini", "Z-38", "", false),
    (2, "09:20", "10:05", "claude-macbook", "Z-42", "", false),
    (6, "14:20", "15:05", "claude-macbook", "Z-42", "", false),
    (6, "14:35", "14:58", "codex-mini", "Z-38", "", false),
];

pub fn fill(db: &mut Db, monday: NaiveDate) {
    let at = |day: NaiveDate, t: &str| {
        phrase::local(
            &Local,
            day,
            NaiveTime::parse_from_str(t, "%H:%M").unwrap_or_default(),
        )
    };
    let people = PEOPLE.iter().map(|r| (r, false));
    let rows = people.chain(AGENTS.iter().map(|r| (r, true)));
    let mut all = vec![];
    for (n, ((day, from, to, who, on, note, billable), agent)) in rows.enumerate() {
        let day = monday + chrono::Days::new(*day);
        let issue = db.issue(on);
        all.push(Work {
            id: format!("w{n}"),
            rev: s("1"),
            who: s(if agent { "leo" } else { who }),
            author: s(who),
            agent,
            project: issue.map_or(s(on), |i| i.project.clone()),
            issue: issue.map(|i| i.id.clone()).unwrap_or_default(),
            note: s(&worded(note)),
            start: at(day, from),
            end: Some(at(day, to)),
            day,
            offset: None,
            end_offset: None,
            timer: false,
            cut: false,
            billable: *billable,
            rate: (*on == "checkout" || on.starts_with("Z-4")).then(|| (9500, s("EUR"))),
            locked: false,
            settled: false,
            late: false,
            old: false,
            unsent: false,
            asks: false,
        });
    }
    db.work = all.into_iter().map(std::sync::Arc::new).collect();
    db.worth = vec![Worth {
        id: s("checkout"),
        rev: s("1"),
        billable: true,
        rate: Some(9500),
        budget: Some(48 * 60),
        ..Worth::default()
    }]
    .into();
}
