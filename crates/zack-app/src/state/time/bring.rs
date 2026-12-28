//! Hours from another program: the table that Clockify exports, or the one `zack time clockify` writes.
//! Nothing is sent before somebody saw what is in it.
use super::*;
use zack_proto::csv;

/// What a file holds, ready to be sent.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Brought {
    pub rows: Vec<Value>,
    /// What is in it, and what is not.
    pub text: String,
    pub more: String,
}
/// The server takes this many at once.
const BATCH: usize = 250;

/// Whether the day comes before the month. Clockify writes dates the way each account wants them.
fn day_first(dates: &[&str]) -> bool {
    let parts = |d: &&str| {
        let mut n = d
            .split(['/', '-', '.'])
            .map(|p| p.parse::<u32>().unwrap_or(0));
        Some((n.next()?, n.next()?))
    };
    dates.iter().any(|d| d.contains('.'))
        || dates
            .iter()
            .filter_map(parts)
            .any(|(a, _)| a > 12 && a <= 31)
}
fn date(text: &str, day_first: bool) -> Option<NaiveDate> {
    let mut n = text.trim().split(['/', '-', '.']).map(str::parse::<u32>);
    let (a, b, c) = (n.next()?.ok()?, n.next()?.ok()?, n.next()?.ok()?);
    let (y, m, d) = match (a > 31, day_first) {
        (true, _) => (a, b, c),
        (_, true) => (c, b, a),
        (_, false) => (c, a, b),
    };
    NaiveDate::from_ymd_opt(i32::try_from(y).ok()?, m, d)
}
fn hour(text: &str) -> Option<NaiveTime> {
    let text = text.trim();
    let all = ["%H:%M:%S", "%H:%M", "%I:%M:%S %p", "%I:%M %p"];
    all.iter()
        .find_map(|f| NaiveTime::parse_from_str(text, f).ok())
}
/// "a, b and 3 more".
fn few(names: &std::collections::BTreeSet<String>) -> String {
    let some: Vec<&str> = names.iter().take(3).map(String::as_str).collect();
    match names.len().saturating_sub(3) {
        0 => some.join(", "),
        more => format!("{} and {more} more", some.join(", ")),
    }
}

impl State {
    /// Whose name that is here. A first name is enough where nobody else has it.
    fn person_called(&self, name: &str) -> Option<String> {
        let low = name.trim().to_lowercase();
        let people = || self.db.who.iter().filter(|w| w.human && !w.gone);
        let first = |n: &str| {
            n.split_whitespace()
                .next()
                .unwrap_or_default()
                .to_lowercase()
        };
        if let Some(w) = people().find(|w| w.name.to_lowercase() == low) {
            return Some(w.id.clone());
        }
        let mut same = people().filter(|w| first(&w.name) == first(&low));
        same.next()
            .filter(|_| same.next().is_none())
            .map(|w| w.id.clone())
    }
    /// Reads a table and says in words what would come of it.
    pub(crate) fn read_table(&self, text: &str) -> Result<Brought, String> {
        let mut table = csv::read(text).into_iter();
        let head: Vec<String> = table.next().unwrap_or_default();
        let head: Vec<String> = head.iter().map(|h| h.trim().to_lowercase()).collect();
        let at = |name: &str| head.iter().position(|h| h == name);
        let starts = |name: &str| head.iter().position(|h| h.starts_with(name));
        let whole = at("start").zip(at("end"));
        let parts = at("start date")
            .zip(at("start time"))
            .zip(at("end date").zip(at("end time")));
        if whole.is_none() && parts.is_none() {
            return Err("This is not a table with a start and an end. In Clockify, export the detailed report as CSV.".into());
        }
        let rows: Vec<Vec<String>> = table.collect();
        let cell = |row: &Vec<String>, at: Option<usize>| -> String {
            let text = at
                .and_then(|n| row.get(n))
                .map(|c| c.trim())
                .unwrap_or_default();
            // The sign that keeps a spreadsheet from running it.
            let plain = text
                .strip_prefix('\'')
                .filter(|t| t.starts_with(['=', '+', '-', '@']));
            plain.unwrap_or(text).to_owned()
        };
        let days = parts.map(|p| {
            let all = rows.iter().filter_map(|r| r.get(p.0.0));
            day_first(&all.map(String::as_str).collect::<Vec<_>>())
        });
        let users: std::collections::BTreeSet<String> =
            rows.iter().map(|r| cell(r, at("user"))).collect();
        let admin = self.db.is_admin();
        let (mut out, mut span) = (Brought::default(), None::<(NaiveDate, NaiveDate)>);
        let mut seen: HashMap<String, usize> = HashMap::new();
        let (mut people, mut nobody, mut nowhere) = (
            std::collections::BTreeSet::new(),
            std::collections::BTreeSet::new(),
            std::collections::BTreeSet::new(),
        );
        let (mut left, mut broken) = (0, 0);
        for r in &rows {
            let time = match (whole, parts, days) {
                (Some((a, b)), ..) => {
                    let at = |n| cell(r, Some(n)).parse::<DateTime<Utc>>().ok();
                    at(a).zip(at(b))
                }
                (_, Some(((ad, at), (bd, bt))), Some(first)) => {
                    let one = |d, t| {
                        let (day, time) =
                            (date(&cell(r, Some(d)), first)?, hour(&cell(r, Some(t)))?);
                        Some(phrase::local(&Local, day, time))
                    };
                    one(ad, at).zip(one(bd, bt))
                }
                _ => None,
            };
            let Some((start, end)) = time.filter(|(a, b)| a <= b) else {
                broken += 1;
                continue;
            };
            let user = cell(r, at("user"));
            // A table of one person is yours, whatever that program calls you.
            let who = match users.len() {
                1 if !admin || user.is_empty() => Some(self.db.me.clone()),
                1 => self.person_called(&user).or(Some(self.db.me.clone())),
                _ => self.person_called(&user),
            };
            let Some(who) = who.filter(|w| admin || *w == self.db.me) else {
                nobody.insert(user);
                left += 1;
                continue;
            };
            let words = cell(r, at("description"));
            let mut note = words.clone();
            let mut row = json!({"start": start, "end": end});
            let named = words.split(|c: char| !c.is_ascii_alphanumeric() && c != '-');
            let issue = named
                .filter(|w| w.starts_with("Z-"))
                .find_map(|w| self.db.issue(w));
            let project = cell(r, at("project"));
            let here = self
                .db
                .projects
                .iter()
                .find(|p| p.name.to_lowercase() == project.to_lowercase());
            if let Some(i) = issue.filter(|i| !i.draft) {
                row["issue"] = json!(self.db.lasting_issue(&i.id));
            } else if let Some(p) = here {
                row["project"] = json!(self.db.lasting_project(&p.id));
            } else if !project.is_empty() {
                note = [&*project, &*words]
                    .into_iter()
                    .filter(|w| !w.is_empty())
                    .collect::<Vec<_>>()
                    .join(": ");
                nowhere.insert(project.clone());
            }
            if !note.is_empty() {
                row["note"] = json!(note.chars().take(4000).collect::<String>());
            }
            let billable = matches!(
                &*cell(r, at("billable")).to_lowercase(),
                "yes" | "true" | "ja"
            );
            row["billable"] = json!(billable);
            let rate = cell(r, at("hourly rate").or_else(|| starts("billable rate")));
            if let Some(Some(cents)) = cents(&rate).filter(|_| admin && billable) {
                row["rate_cents"] = json!(cents);
            }
            row["person"] = json!(self.person_id(&who));
            let id = cell(r, at("id"));
            row["external_ref"] = json!(if id.is_empty() {
                // Clockify leaves its name out here. The same line is the same entry.
                let same = format!(
                    "{} {} {}",
                    start.timestamp(),
                    end.timestamp(),
                    user.to_lowercase()
                );
                let n = seen.entry(same.clone()).or_default();
                *n += 1;
                format!("clockify-csv:{}", crate::store::hex(format!("{same} {n}")))
            } else {
                format!("clockify:{id}")
            });
            let day = start.with_timezone(&Local).date_naive();
            let (a, b) = span.unwrap_or((day, day));
            span = Some((a.min(day), b.max(day)));
            people.insert(who);
            out.rows.push(row);
        }
        let Some((a, b)) = span else {
            return Err(match nobody.is_empty() {
                true => "There is no finished entry in this file.".into(),
                false => format!("Nobody here is called {}.", few(&nobody)),
            });
        };
        let number =
            |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        let day = |d: NaiveDate| d.format("%b %-d, %Y");
        out.text = format!(
            "{} from {} to {}",
            number(out.rows.len(), "entry", "entries"),
            day(a),
            day(b)
        );
        if people.len() > 1 {
            out.text += &format!(" of {} people", people.len());
        }
        let mut more = vec![];
        if !nowhere.is_empty() {
            let one = nowhere.len() == 1;
            more.push(format!(
                "{} {} not in Zack, so the name goes into the note. Add {} first, or import again later.",
                few(&nowhere),
                if one { "is" } else { "are" },
                if one { "it" } else { "them" }
            ));
        }
        if left > 0 {
            more.push(format!(
                "{} of {} left out, nobody here has that name.",
                number(left, "entry", "entries"),
                few(&nobody)
            ));
        }
        if broken > 0 {
            more.push(format!(
                "{} without a readable time left out.",
                number(broken, "line", "lines")
            ));
        }
        if more.is_empty() {
            more.push("Importing the same file again changes nothing.".into());
        }
        out.more = more.join(" ");
        Ok(out)
    }
    /// Reads a file that somebody chose. Nothing is sent before a yes.
    pub fn take_table(&mut self, path: &std::path::Path) {
        let big = std::fs::metadata(path).is_ok_and(|m| m.len() > 64 * 1024 * 1024);
        let text = if big { None } else { std::fs::read(path).ok() };
        let text = text.map(|b| String::from_utf8_lossy(&b).into_owned());
        match text
            .ok_or("This file cannot be read.".to_owned())
            .and_then(|t| self.read_table(&t))
        {
            Ok(found) => self.time.brought = Some(found),
            Err(why) => self.warn(why, ToastAct::None),
        }
    }
    /// Sends what was read. Without network it waits like everything else.
    pub(super) fn bring(&mut self) {
        let Some(found) = self.time.brought.take() else {
            return;
        };
        let zone = phrase::zone();
        for rows in found.rows.chunks(BATCH) {
            let input = json!({"dry_run": false, "zone": zone, "rows": rows});
            self.send("time.import", None, input);
        }
        self.say(format!("Importing {}", found.text), ToastAct::None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPORT: &str = "\"Project\",\"Client\",\"Description\",\"User\",\"Email\",\"Billable\",\"Start Date\",\"Start Time\",\"End Date\",\"End Time\",\"Billable Rate (EUR)\"
\"Checkout\",\"Acme\",\"Call, Z-42\",\"Leo Example\",\"leo@example.test\",\"Yes\",\"14/12/2026\",\"09:00:00 AM\",\"14/12/2026\",\"10:30:00 AM\",\"90.00\"
\"Old shop\",\"\",\"Review\",\"Mara\",\"mara@example.test\",\"No\",\"03/12/2026\",\"11:00:00 PM\",\"04/12/2026\",\"01:00:00 AM\",\"\"
\"Checkout\",\"\",\"\",\"Tom\",\"tom@example.test\",\"No\",\"03/12/2026\",\"11:00:00 AM\",\"03/12/2026\",\"12:00:00 PM\",\"\"
";

    #[test]
    fn a_report_of_clockify_becomes_entries() {
        let s = State::mock();
        let found = s.read_table(REPORT).unwrap();
        assert_eq!(
            found.text,
            "2 entries from Dec 3, 2026 to Dec 14, 2026 of 2 people"
        );
        assert!(
            found.more.contains("Old shop is not in Zack")
                && found.more.contains("1 entry of Tom left out")
        );
        let [call, review] = &found.rows[..] else {
            panic!("{found:?}")
        };
        assert_eq!(
            (&call["issue"], &call["rate_cents"], &call["billable"]),
            (&json!("Z-42"), &json!(9000), &json!(true))
        );
        assert_eq!(review["note"], "Old shop: Review");
        let at = |v: &Value| v.as_str().unwrap().parse::<DateTime<Utc>>().unwrap();
        assert_eq!(
            (at(&review["end"]) - at(&review["start"])).num_minutes(),
            120
        );
        // The same file says the same, so nothing comes twice.
        assert_eq!(s.read_table(REPORT).unwrap(), found);
        assert!(s.read_table("a,b\n1,2\n").is_err());
    }
    #[test]
    fn months_and_days_are_told_apart() {
        assert!(day_first(&["03/12/2026", "14/12/2026"]) && day_first(&["3.4.2026"]));
        assert!(!day_first(&["12/14/2026"]) && !day_first(&["2026-12-14"]));
        let on = NaiveDate::from_ymd_opt(2026, 12, 14);
        assert_eq!(
            (
                date("14/12/2026", true),
                date("12/14/2026", false),
                date("2026-12-14", false)
            ),
            (on, on, on)
        );
    }
}
