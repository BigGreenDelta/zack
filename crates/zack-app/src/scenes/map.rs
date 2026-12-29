//! Sample companies for the map, from nobody to two hundred points. Every name is invented.
use crate::demo;
use crate::model::*;
use crate::state::{AccessTab, Act, State};
use crate::theme::Theme;
use chrono::{TimeDelta, Utc};

const PEOPLE: [&str; 6] = ["Leo", "Mara", "Jonas", "Aylin", "Tomas", "Nia"];
const TOOLS: [&str; 6] = ["claude", "codex", "opencode", "gemini", "cursor", "hermes"];
const PLACES: [&str; 14] = [
    "hetzner-01",
    "MacBook Pro",
    "Mac Studio",
    "MacBook Air",
    "ThinkPad",
    "XPS 13",
    "MacBook 14",
    "Mac mini",
    "hetzner-02",
    "vps-fra-2",
    "build-01",
    "Front desk PC",
    "Tax office PC",
    "Studio laptop",
];
const KEYS: [&str; 16] = [
    "Github",
    "Stripe",
    "Postgres",
    "Sentry",
    "Railway",
    "Backups",
    "Cloudflare",
    "Slack",
    "Mail",
    "Drive",
    "Maps",
    "Search",
    "Figma",
    "Store",
    "Phone",
    "Print",
];

/// How many of each kind: people, agents, machines, keys.
fn parts(points: usize) -> [usize; 4] {
    match points {
        0 => [1, 0, 0, 0],
        3 => [1, 1, 1, 0],
        12 => [2, 4, 3, 3],
        60 => [6, 24, 14, 16],
        n => [n / 10, n / 2, n * 3 / 20, n / 4],
    }
}
/// The names go round, and from the second time on each one has a number.
fn name(all: &[&str], n: usize) -> String {
    match n / all.len() {
        0 => all[n].into(),
        round => format!("{} {}", all[n % all.len()], round + 1),
    }
}

/// A company with so many points. Something moves on a road or a key for about every third of the
/// first agents, one handover is on its way, and one question waits.
pub fn company(points: usize) -> Db {
    let [people, agents, machines, keys] = parts(points);
    let mut db = demo::db();
    let now = Utc::now();
    let ago = |seconds: i64| Some(now - TimeDelta::seconds(seconds));
    let clock = Clock(Some((now, std::time::Instant::now())));
    let one = |id: &str, name: &str, human: bool, boss: &str| Who {
        id: id.into(),
        name: name.into(),
        human,
        boss: boss.into(),
        short: name.chars().take(1).collect(),
        gone: false,
        client: String::new(),
        admin: false,
        remote: None,
    };
    let person = |n: usize| match n {
        0 => db.me.clone(),
        n => name(&PEOPLE, n).to_lowercase(),
    };
    let mut who: Vec<Who> = (0..people)
        .map(|n| one(&person(n), &name(&PEOPLE, n), true, ""))
        .collect();
    let id = |n: usize| {
        let place = name(&PLACES, n % machines.max(1)).to_lowercase();
        format!("{}-{}", TOOLS[n % TOOLS.len()], place.replace(' ', "-"))
    };
    let mut ids: Vec<String> = vec![];
    for n in 0..agents {
        let mut id = id(n);
        if ids.contains(&id) {
            id += &format!("-{n}");
        }
        // A computer belongs to one person, and so do all agents on it.
        let boss = person(n % machines.max(1) % people);
        who.push(one(&id, &id, false, &boss));
        ids.push(id);
    }
    // The work comes from the sample issues, which have real titles and projects.
    let mut work: Vec<String> = db
        .issues
        .iter()
        .filter(|i| !i.draft && i.id != "Z-42")
        .map(|i| i.id.clone())
        .collect();
    work.sort();
    let moving = match points {
        3 => 1,
        12 => 1,
        60 => 5,
        n => n / 12,
    };
    let issue = |n: usize| work[(n * 7 + 5) % work.len()].clone();
    let agent = |n: usize, state, on: String, heard| Agent {
        id: ids[n].clone(),
        state,
        halted: None,
        on,
        machine: name(&PLACES, n % machines),
        wake: "Instantly".into(),
        access: String::new(),
        target: None,
        session: None,
        heard,
        t3: None,
        moved: heard,
        seen: None,
    };
    let mut on: Vec<Agent> = (0..agents)
        .map(|n| match n {
            n if n < moving => agent(
                n,
                AgentState::Working,
                issue(n),
                ago([20, 260, 9, 4000, 31][n % 5]),
            ),
            n => agent(n, AgentState::Idle, String::new(), None),
        })
        .collect();
    let slug = |n: usize| name(&KEYS, n);
    db.vault = (0..keys)
        .map(|n| Collection {
            name: slug(n),
            keys: vec![(format!("{}_KEY", slug(n).to_uppercase()), String::new())],
            open_to: (0..agents)
                .filter(|a| (a * 5 + n * 3) % 11 < 2)
                .map(|a| ids[a].clone())
                .chain([person(n % people)])
                .collect(),
            ..Collection::default()
        })
        .collect();
    let lease =
        |n: usize, who: usize, from: usize, left: i64, given: i64, used: Option<i64>| Lease {
            id: format!("l{n}"),
            key: format!("{}_KEY", slug(from).to_uppercase()),
            who: ids[who].clone(),
            machine: String::new(),
            min: left,
            from: slug(from),
            // Half a minute more, so the picture shows the same number for a while.
            until: Some(now + TimeDelta::seconds(left * 60 + 30)),
            used: used.and_then(ago),
            given: Some(given),
            ..Lease::default()
        };
    let (mut leases, mut asks) = (vec![], vec![]);
    if points >= 12 {
        let last = agents - 1;
        for (n, a) in (moving..)
            .take(if points > 12 { points / 20 } else { 2 })
            .enumerate()
        {
            on[a] = agent(a, AgentState::Working, issue(a), ago(20));
            let (left, given) = [(42, 60), (6, 60), (190, 480), (455, 480)][n % 4];
            let used = [Some(4), Some(70), None][n % 3];
            leases.push(lease(n, a, (n * 3) % keys, left, given, used));
        }
        let mut ask = db.inbox.iter().find(|a| a.kind == AskKind::Keys).cloned();
        if let Some(mut ask) = ask.take() {
            (ask.id, ask.from) = ("map-ask".into(), ids[last].clone());
            (ask.asked, ask.issue) = (db.me.clone(), issue(last));
            ask.keys.truncate(1);
            ask.keys[0].name = format!("{}/KEY", slug(1).to_lowercase());
            on[last] = agent(last, AgentState::Waiting, ask.issue.clone(), ago(90));
            asks.push(ask);
        }
        let (from, to) = (0, last);
        db.handed = vec![Handed {
            id: "h1".into(),
            issue: "Z-42".into(),
            from: ids[from].clone(),
            to: ids[to].clone(),
            at: ago(12),
            seen: None,
        }];
    }
    db.who = who.into();
    db.agents = on.into();
    db.leases = leases.into();
    db.inbox = asks.into();
    (db.snoozed, db.quiet) = (vec![].into(), vec![].into());
    db.elsewhere = vec![].into();
    db.clock = clock;
    db
}
/// The same with names that are as long as names get.
pub fn long(points: usize) -> Db {
    let mut db = company(points);
    let ids: Vec<String> = db.who.iter().map(|w| w.id.clone()).collect();
    for id in ids {
        if let Some(w) = db.who.row(|w| w.id == id) {
            w.name += "-for-the-regional-accounting-department";
        }
    }
    let ids: Vec<String> = db.agents.iter().map(|a| a.id.clone()).collect();
    for id in ids {
        if let Some(a) = db.agent_mut(&id) {
            a.machine += " in the server room on the second floor";
        }
    }
    let ids: Vec<String> = db.issues.iter().map(|i| i.id.clone()).collect();
    for id in ids {
        if let Some(i) = db.issue_mut(&id) {
            i.title += ", and tell everybody who waits for it that it is done";
        }
    }
    db
}
pub(super) fn show(s: &mut State, db: Db, theme: Theme) {
    s.replace_db(db);
    // The companies have no services or visitors of their own.
    s.allowed = Some(Default::default());
    let map = Act::AccessTab(AccessTab::Map);
    super::at(s, [Act::Theme(theme), map]);
}
