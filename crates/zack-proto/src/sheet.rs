//! Worked hours as a table. The app and `zack export` write the same one, so an invoice does not
//! depend on where somebody took it from.
use crate::{Date, Time, TimeEntry, csv, phrase};

/// One line of it.
pub struct Hours {
    pub day: Date,
    pub person: String,
    /// Who wrote it down. For the own work of an agent that is the agent.
    pub author: String,
    /// The own work of an agent, which is nobody's time.
    pub agent: bool,
    pub project: String,
    pub issue: String,
    pub title: String,
    pub note: String,
    pub start: Time,
    /// Nothing while it runs.
    pub end: Option<Time>,
    /// Minutes ahead of UTC, where that person was. The clocks may change in between.
    pub offsets: [i32; 2],
    pub billable: bool,
    /// Cents an hour, and the currency.
    pub rate: Option<(u32, String)>,
    pub settled: Settled,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Settled {
    No,
    /// An admin has not looked at it yet.
    HandedIn,
    Yes,
    /// It ended after its day was settled.
    Late,
}

impl Settled {
    pub fn of(entry: &TimeEntry) -> Self {
        match () {
            _ if entry.late => Self::Late,
            _ if entry.settled => Self::Yes,
            _ if entry.locked => Self::HandedIn,
            _ => Self::No,
        }
    }
}

/// The table as of `now`: what still runs has no end and counts until then. Without `money` it has
/// no columns for it.
pub fn table(rows: impl IntoIterator<Item = Hours>, now: Time, money: bool) -> String {
    let mut head = vec![
        "Day",
        "Person",
        "Entered by",
        "Agent work",
        "Project",
        "Issue",
        "Title",
        "Note",
        "Start",
        "End",
        "Minutes",
        "Billable",
        "Settled",
    ];
    if money {
        head.extend(["Hourly rate", "Amount", "Currency"]);
    }
    let yes = |x: bool| if x { "yes" } else { "no" }.to_owned();
    let plain = |cents: i64| format!("{}.{:02}", cents / 100, cents % 100);
    let at = |t: Time, offset: i32| {
        let there = t.naive_utc() + chrono::Duration::minutes(offset.into());
        there.format("%Y-%m-%d %H:%M").to_string()
    };
    let mut out = csv::line(head);
    for h in rows {
        let minutes = phrase::between(h.start, h.end.unwrap_or(now));
        let mut row = vec![
            h.day.to_string(),
            h.person,
            h.author,
            yes(h.agent),
            h.project,
            h.issue,
            h.title,
            h.note,
            at(h.start, h.offsets[0]),
            h.end.map(|end| at(end, h.offsets[1])).unwrap_or_default(),
            minutes.to_string(),
            yes(h.billable),
            match h.settled {
                Settled::No => "no",
                Settled::HandedIn => "handed in",
                Settled::Yes => "yes",
                Settled::Late => "late",
            }
            .to_owned(),
        ];
        if money {
            let rate = h.rate.filter(|_| h.billable);
            row.extend(match rate {
                Some((rate, currency)) => [
                    plain(rate.into()),
                    plain(phrase::worth(minutes, rate)),
                    currency,
                ],
                None => Default::default(),
            });
        }
        out += &csv::line(row.iter().map(String::as_str));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each time has the offset of its own moment, and what runs counts until the table was made.
    #[test]
    fn a_table_follows_the_clocks_and_ends_now() {
        let t = |s: &str| s.parse::<Time>().unwrap();
        let hours = |start, end: Option<&str>, offsets| Hours {
            day: "2026-03-29".parse().unwrap(),
            person: "Mara".into(),
            author: "codex".into(),
            agent: false,
            project: String::new(),
            issue: String::new(),
            title: String::new(),
            note: String::new(),
            start: t(start),
            end: end.map(t),
            offsets,
            billable: true,
            rate: Some((9000, "CHF".into())),
            settled: Settled::Late,
        };
        let now = t("2026-12-01T10:00:00Z");
        let line = |h| {
            let text = table([h], now, true);
            csv::read(&text).pop().unwrap()
        };
        let spring = line(hours(
            "2026-03-29T00:30:00Z",
            Some("2026-03-29T01:30:00Z"),
            [60, 120],
        ));
        assert_eq!(spring[1..4], ["Mara", "codex", "no"]);
        assert_eq!(
            spring[8..],
            [
                "2026-03-29 01:30",
                "2026-03-29 03:30",
                "60",
                "yes",
                "late",
                "90.00",
                "90.00",
                "CHF"
            ]
        );
        let autumn = line(hours(
            "2026-10-25T00:30:00Z",
            Some("2026-10-25T01:30:00Z"),
            [120, 60],
        ));
        assert_eq!(
            autumn[8..11],
            ["2026-10-25 02:30", "2026-10-25 02:30", "60"]
        );
        let runs = line(hours("2026-12-01T09:15:00Z", None, [60, 60]));
        assert_eq!(runs[8..11], ["2026-12-01 10:15", "", "45"]);
        assert!(!table([], now, false).contains("Amount"));
    }
}
