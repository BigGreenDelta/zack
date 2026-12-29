//! Tasks out of another program, as issues only their owner sees. One look before, and no task twice.
use super::*;
use chrono::{DateTime, Local as Here, NaiveDate, Utc};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// At once. A second look at the same file offers the rest.
const MOST: usize = 500;
/// What an issue holds, in characters.
const TITLE: usize = 180;
const BODY: usize = 4000;
/// More than years of tasks. Reading it never holds the window.
const SIZE: u64 = 8 * 1024 * 1024;

/// One task that would become an issue.
#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    /// The name the other program gave it, the same in each of its files.
    key: String,
    /// The task above, by its key.
    above: String,
    pub title: String,
    pub body: String,
    pub list: String,
    pub prio: u8,
    pub due: Option<NaiveDate>,
}
/// What is in a file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    /// Not here yet. A task stands behind the one above it.
    pub new: Vec<Task>,
    /// Is an issue already.
    pub here: usize,
    pub done: usize,
    pub notes: usize,
    pub repeats: usize,
    /// Too long for an issue.
    pub cut: usize,
    /// For the next time.
    pub later: usize,
}

/// The rows of a CSV file as RFC 4180 has them. A field in quotes may hold commas and lines.
fn rows(text: &str) -> Vec<Vec<String>> {
    let (mut all, mut row, mut field) = (vec![], vec![], String::new());
    let mut quoted = false;
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                field.push('"');
            }
            '"' => quoted = !quoted,
            ',' if !quoted => row.push(std::mem::take(&mut field)),
            '\r' if !quoted => {}
            '\n' if !quoted => {
                row.push(std::mem::take(&mut field));
                all.push(std::mem::take(&mut row));
            }
            c => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        all.push(row);
    }
    all
}
/// The day of a task. The file has the moment in UTC, and a task for a whole day is due at midnight
/// where it was written. Noon after that midnight is the same day everywhere.
fn day(at: &str, whole: bool) -> Option<NaiveDate> {
    let at = DateTime::parse_from_str(at, "%Y-%m-%dT%H:%M:%S%z").ok()?;
    let at = at.with_timezone(&Utc);
    Some(match whole {
        true => (at + chrono::Duration::hours(12)).date_naive(),
        false => at.with_timezone(&Here).date_naive(),
    })
}
fn short(text: &str, most: usize) -> (String, bool) {
    match text.char_indices().nth(most) {
        Some((at, _)) => (text[..at].trim_end().into(), true),
        None => (text.into(), false),
    }
}

/// Reads a backup of TickTick. `known` says whether a task is an issue already.
pub fn read(text: &str, known: impl Fn(&Task) -> bool) -> Result<Found, &'static str> {
    let mut rows = rows(text).into_iter();
    // Some lines about the file stand above its columns.
    let head = rows.find(|r| r.iter().any(|c| c == "Title") && r.iter().any(|c| c == "List Name"));
    let head = head.ok_or(t!("linear-edit.this_is_not_a_ticktick_backup"))?;
    let at: HashMap<&str, usize> = head.iter().map(|c| c.trim()).zip(0..).collect();
    let mut found = Found::default();
    let mut tasks = vec![];
    for (n, r) in rows.enumerate() {
        let get = |name: &str| {
            let field = at.get(name).and_then(|i| r.get(*i));
            field.map_or("", |s| s.trim())
        };
        let content = get("Content").replace('\r', "\n");
        // A task without a title has its words below.
        let title = match get("Title") {
            "" => content.lines().next().unwrap_or("").trim(),
            title => title,
        };
        if title.is_empty() {
            continue;
        }
        if !matches!(get("Status"), "" | "0") {
            found.done += 1;
            continue;
        }
        if get("Kind") == "NOTE" {
            found.notes += 1;
            continue;
        }
        let mut lines = vec![];
        for line in content.lines() {
            // The points of a checklist, open and done.
            lines.push(match line.trim_start().chars().next() {
                Some(c @ ('▫' | '▪')) => {
                    let mark = if c == '▪' { "x" } else { " " };
                    let words = line.trim_start().trim_start_matches(c).trim();
                    format!("- [{mark}] {words}")
                }
                _ => line.to_string(),
            });
        }
        let mut from = vec![];
        let (list, tags, again) = (get("List Name"), get("Tags"), get("Repeat"));
        for (name, value) in [("List", list), ("Tags", tags), ("Repeats", again)] {
            if !value.is_empty() {
                from.push(format!("{name}: {value}"));
            }
        }
        let from = from.join(" · ");
        let room = BODY.saturating_sub(from.chars().count() + 2);
        let (mut body, cut_body) = short(lines.join("\n").trim(), room);
        if !from.is_empty() {
            let space = if body.is_empty() { "" } else { "\n\n" };
            body = short(&format!("{body}{space}{from}"), BODY).0;
        }
        let (title, cut_title) = short(&title.replace('\n', " "), TITLE);
        let whole = !get("Is All Day").eq_ignore_ascii_case("false");
        let start = || day(get("Start Date"), whole);
        let key = match get("taskId") {
            "" => format!("{list}\n{title}\n{}\n{n}", get("Created Time")),
            id => id.into(),
        };
        let task = Task {
            key,
            above: get("parentId").into(),
            due: day(get("Due Date"), whole).or_else(start),
            prio: match get("Priority") {
                "5" => 3,
                "3" => 2,
                "1" => 1,
                _ => 0,
            },
            list: list.into(),
            title,
            body,
        };
        if known(&task) {
            found.here += 1;
            continue;
        }
        tasks.push((task, cut_body || cut_title, !again.is_empty()));
    }
    // The one above comes first, or the server would not know it yet.
    let names: HashSet<String> = tasks.iter().map(|t| t.0.key.clone()).collect();
    let mut placed = HashSet::new();
    let mut sorted = vec![];
    while !tasks.is_empty() {
        let before = tasks.len();
        let (ready, rest): (Vec<_>, Vec<_>) = tasks
            .into_iter()
            .partition(|(t, ..)| placed.contains(&t.above) || !names.contains(&t.above));
        placed.extend(ready.iter().map(|t| t.0.key.clone()));
        sorted.extend(ready);
        tasks = rest;
        // Two that stand above each other stand beside each other.
        if tasks.len() == before {
            tasks.iter_mut().for_each(|t| t.0.above.clear());
        }
    }
    found.later = sorted.len().saturating_sub(MOST);
    sorted.truncate(MOST);
    found.cut = sorted.iter().filter(|t| t.1).count();
    found.repeats = sorted.iter().filter(|t| t.2).count();
    found.new = sorted.into_iter().map(|t| t.0).collect();
    Ok(found)
}

impl State {
    /// The issue a task becomes: the same one each time, and another one for another person.
    fn issue_of(&self, key: &str) -> String {
        let me = self.db.person(&self.db.me).and_then(|w| w.remote.as_ref());
        let me = me.map_or(self.db.me.as_str(), |r| r.id.as_str());
        let hash = Sha256::digest(format!("ticktick\n{me}\n{key}"));
        let mut bytes = [0; 16];
        bytes.copy_from_slice(&hash[..16]);
        let id = uuid::Builder::from_random_bytes(bytes).into_uuid();
        id.to_string()
    }
    /// Shows what a file holds. Nothing is made yet.
    pub fn look_into(&mut self, path: &Path) {
        let read_all = || match std::fs::metadata(path) {
            Ok(m) if m.len() > SIZE => Err(t!("linear-edit.this_file_is_too_large_for").into()),
            Ok(_) => std::fs::read(path).map_err(|e| e.to_string()),
            Err(e) => Err(e.to_string()),
        };
        let bytes = match read_all() {
            Ok(bytes) => bytes,
            Err(e) => return self.warn(e, ToastAct::None),
        };
        let mut ids: HashSet<String> = HashSet::new();
        let mut mine: HashSet<(String, Option<i32>)> = HashSet::new();
        let put_away = self.db.archived.iter().flat_map(|a| &a.issues);
        for i in self.db.issues.iter().chain(put_away) {
            ids.insert(i.id.clone());
            ids.extend(i.remote.as_ref().map(|r| r.id.clone()));
        }
        // Somebody may have written it down by hand.
        for i in self.db.issues.iter().filter(|i| i.private) {
            mine.insert((i.title.clone(), i.due.as_ref().map(|d| d.day)));
        }
        let known = |t: &Task| {
            let day = t.due.map(|d| self.due_on(d).day);
            ids.contains(&self.issue_of(&t.key)) || mine.contains(&(t.title.clone(), day))
        };
        match read(&String::from_utf8_lossy(&bytes), known) {
            Ok(found) => self.ov = Some(Overlay::Import(Arc::new(found))),
            Err(why) => self.warn(why, ToastAct::None),
        }
    }
    /// Makes the issues of the open look.
    pub(super) fn bring_in(&mut self) {
        let Some(Overlay::Import(found)) = self.ov.clone() else {
            return;
        };
        if found.new.is_empty() {
            return;
        }
        self.ov = None;
        let live = self.live.is_some();
        let me = self.db.me.clone();
        let who = self.person_id(&me);
        let (mut issues, mut inputs) = (vec![], vec![]);
        let mut ids: HashMap<&str, String> = HashMap::new();
        for t in &found.new {
            self.seq += 1;
            let new = self.issue_of(&t.key);
            let id = match live {
                true => new.clone(),
                false => format!("Z-{}", self.seq),
            };
            // One that was here before keeps its place.
            let old = self.issue_of(&t.above);
            let old = self.db.issue(&old).map(|i| i.id.clone());
            let above = ids.get(t.above.as_str()).cloned().or(old);
            ids.insert(&t.key, id.clone());
            let stored = if live { Stored::Triage } else { Stored::Todo };
            issues.push(Issue {
                prio: t.prio,
                who: me.clone(),
                creator: me.clone(),
                up: "now".into(),
                desc: t.body.clone(),
                due: t.due.map(|d| self.due_on(d)),
                private: true,
                parent: above.clone().unwrap_or_default(),
                remote: live.then(|| Remote {
                    id: new.clone(),
                    rev: "0".into(),
                }),
                ..Issue::new(&id, &t.title, stored)
            });
            let above = above.and_then(|a| match self.db.issue(&a) {
                Some(i) => i.remote.as_ref().map(|r| r.id.clone()),
                None => Some(a),
            });
            let mut fields = json!({
                "title": t.title, "body": t.body, "assignee": who, "scope": "private",
                "priority": PRIORITY_WIRE[t.prio as usize], "parent": above,
                "due_on": t.due.map(|d| d.to_string()),
            });
            if let Some(f) = fields.as_object_mut() {
                f.retain(|_, v| !v.is_null());
            }
            inputs.push(json!({"id": new, "mode": zack_proto::Mode::Commit, "fields": fields}));
        }
        let told = match issues.len() {
            1 => t!("linear-edit.1_private_issue_added").to_string(),
            n => t!("linear-edit.private_issues_added", n = n),
        };
        self.change(told, |db| {
            for i in issues {
                if let Some(above) = db.issue_mut(&i.parent) {
                    above.subs.push(i.id.clone());
                }
                db.issues.push(Arc::new(i));
            }
        });
        for input in inputs {
            self.send("issue.create", None, input);
        }
        self.apply(Act::Go(Screen::My));
    }
    pub(super) fn import_dialog(&self, tx: &mut Tx) {
        let options = rune::FileDialogOptions {
            title: t!("linear-edit.choose_a_ticktick_backup").into(),
            ..Default::default()
        };
        tx.open_files(options, |s: &mut Self, found, _| match found {
            Ok(Some(paths)) => {
                if let Some(path) = paths.first() {
                    s.look_into(path);
                }
            }
            Ok(None) => {}
            Err(e) => s.warn(e.to_string(), ToastAct::None),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "\u{feff}\"Date: 2027-01-02+0000\"\r\n\"Version: 7.1\"\r\n\"Status: \n0 Normal\n1 Completed\n2 Archived\"\r\n\
\"Folder Name\",\"List Name\",\"Title\",\"Kind\",\"Tags\",\"Content\",\"Is Check list\",\"Start Date\",\"Due Date\",\"Reminder\",\"Repeat\",\"Priority\",\"Status\",\"Created Time\",\"Completed Time\",\"Order\",\"Timezone\",\"Is All Day\",\"Is Floating\",\"Column Name\",\"Column Order\",\"View Mode\",\"taskId\",\"parentId\"\r\n\
\"\",\"Home\",\"Buy a \"\"big\"\" plant\",\"TEXT\",\"\",\"\",\"N\",\"\",\"\",\"\",\"\",\"0\",\"0\",\"2026-11-02T08:00:00+0000\",\"\",\"0\",\"Europe/Berlin\",\"true\",\"false\",\"\",\"\",\"list\",\"2\",\"1\"\r\n\
\"\",\"Home\",\"Garden\",\"CHECKLIST\",\"green\",\"▫Water, daily\n▪Seeds\",\"Y\",\"\",\"2027-01-07T23:00:00+0000\",\"\",\"FREQ=WEEKLY\",\"5\",\"0\",\"2026-11-01T08:00:00+0000\",\"\",\"0\",\"Europe/Berlin\",\"true\",\"false\",\"\",\"\",\"list\",\"1\",\"\"\r\n\
\"\",\"Home\",\"Old\",\"TEXT\",\"\",\"\",\"N\",\"\",\"\",\"\",\"\",\"0\",\"2\",\"2026-11-01T08:00:00+0000\",\"\",\"0\",\"Europe/Berlin\",\"true\",\"false\",\"\",\"\",\"list\",\"3\",\"\"\r\n\
\"\",\"Home\",\"Ideas\",\"NOTE\",\"\",\"\",\"N\",\"\",\"\",\"\",\"\",\"0\",\"0\",\"2026-11-01T08:00:00+0000\",\"\",\"0\",\"Europe/Berlin\",\"true\",\"false\",\"\",\"\",\"list\",\"4\",\"\"\r\n";

    #[test]
    fn a_backup_is_read_with_its_days_points_and_order() {
        let found = read(FILE, |_| false).unwrap();
        let titles: Vec<_> = found.new.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(titles, ["Garden", "Buy a \"big\" plant"], "above first");
        let garden = &found.new[0];
        assert_eq!(garden.due, NaiveDate::from_ymd_opt(2027, 1, 8));
        assert_eq!(garden.prio, 3);
        assert_eq!(
            garden.body,
            "- [ ] Water, daily\n- [x] Seeds\n\nList: Home · Tags: green · Repeats: FREQ=WEEKLY"
        );
        assert_eq!((found.done, found.notes, found.repeats), (1, 1, 1));
        let again = read(FILE, |t| t.title == "Garden").unwrap();
        assert_eq!((again.new.len(), again.here), (1, 1));
        assert!(read("a,b\n1,2\n", |_| false).is_err());
    }

    #[test]
    fn what_is_too_much_waits_and_what_is_too_long_is_cut() {
        let mut file = "\"List Name\",\"Title\",\"Content\",\"taskId\",\"parentId\"\n".to_string();
        file += &format!(
            "a,{},{},x,y\nb,Loop,,y,x\n",
            "ä".repeat(200),
            "ö".repeat(5000)
        );
        for n in 0..MOST {
            file += &format!("a,T{n},,{n},\n");
        }
        let found = read(&file, |_| false).unwrap();
        assert_eq!((found.new.len(), found.later), (MOST, 2));
        let only: String = file.lines().take(3).collect::<Vec<_>>().join("\n");
        let found = read(&only, |_| false).unwrap();
        assert_eq!((found.new.len(), found.cut), (2, 1));
        assert_eq!(found.new[0].title.chars().count(), TITLE);
        assert!(found.new[0].body.chars().count() <= BODY);
        assert!(found.new[0].body.ends_with("List: a"));
    }

    /// The same file twice makes nothing new.
    #[test]
    fn a_file_is_looked_at_first_and_never_doubles() {
        let path = std::env::temp_dir().join(format!("zack-tick-{}.csv", uuid::Uuid::new_v4()));
        std::fs::write(&path, FILE).unwrap();
        let mut s = State::mock();
        let before = s.db.issues.len();
        s.look_into(&path);
        assert_eq!(s.db.issues.len(), before, "only a look");
        s.apply(Act::Import);
        assert_eq!(s.db.issues.len(), before + 2);
        let plant = s.db.issues.iter().find(|i| i.title.contains("plant"));
        let plant = plant.unwrap().clone();
        assert!(plant.private && s.db.is_mine(&plant.who));
        let garden = s.db.issue(&plant.parent).unwrap();
        assert_eq!((&*garden.title, garden.subs.len()), ("Garden", 1));
        s.look_into(&path);
        let Some(Overlay::Import(found)) = &s.ov else {
            panic!("no look")
        };
        assert_eq!((found.new.len(), found.here), (0, 2));
        std::fs::remove_file(&path).unwrap();
    }
}
