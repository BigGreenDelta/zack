//! Named still states for `--scene`, which no released app has. Each one is reached through the same actions a person would use.
use crate::model::{Ask, AskKind, Closed, Db, Suggested};
use crate::signin::{Agent, Step};
use crate::state::contacts::ContactAct;
use crate::state::time::bring::{Tried, Whose};
use crate::state::time::{Doubt, Spot, TimeAct};
use crate::state::*;
use crate::theme::{Accent, Theme};
use rune::TextEdit;
use serde_json::json;
use zack_proto::card::{Base, suggestion};
use zack_proto::{LockState, phrase};

fn at(s: &mut State, acts: impl IntoIterator<Item = Act>) {
    for a in acts {
        s.apply(a);
    }
    s.pointer = false;
    s.freeze();
}
fn issues(s: &mut State) {
    at(s, [Act::Go(Screen::Issues)]);
}
fn palette(s: &mut State, q: &str) {
    issues(s);
    at(s, [Act::Palette]);
    s.query = TextEdit::new(q);
    s.palette_typed();
}
/// The open handoff, with nothing over it. The launch film cuts between these.
fn theme(s: &mut State, t: Theme) {
    at(s, [Act::Go(Screen::Inbox), Act::Theme(t)]);
}
fn theme_popover(s: &mut State, t: Theme) {
    theme(s, t);
    at(s, [Act::ThemePicker]);
}
fn look(s: &mut State, id: &str) {
    theme_popover(s, Theme::Dark);
    at(s, [Act::Look(id.into())]);
}
fn accent(s: &mut State, a: Accent) {
    at(s, [Act::Go(Screen::Inbox), Act::Accent(a)]);
}
/// Somebody else answers the handoff while a reply to it is being written.
fn interrupted(s: &mut State, t: Theme) {
    theme(s, t);
    let mut reply = TextEdit::new("Keep the old webhook until Friday");
    reply.focused = true;
    s.reply.insert("i1".into(), reply);
    let before = s.before_news();
    let mut db = s.db.clone();
    db.inbox.retain(|a| a.id != "i1");
    s.replace_db(db);
    s.after_news(before, false);
}
/// One question alone in the Inbox.
fn card(s: &mut State, id: &str, f: impl FnOnce(&mut Db, &mut Ask)) {
    let mut db = s.db.clone();
    db.inbox.retain(|a| a.id == id);
    let mut a = db.inbox.remove(0);
    f(&mut db, &mut a);
    db.inbox.push(a);
    s.replace_db(db);
    at(s, [Act::Go(Screen::Inbox), Act::Item(id.into())]);
}
/// Before and after differ in the last characters only.
fn price(_: &mut Db, a: &mut Ask) {
    let now = json!({"id": "x", "number": 42, "title": "Approve payment EUR 1000"});
    let input = json!({"id": "x", "expected": "1", "patch": {"title": "Approve payment EUR 1999"}});
    let card = suggestion("issue.update", &input, Some(&now), Base::Same, &[]);
    suggests(a, "Change “Approve payment EUR 1000”?", card);
}
/// The only line that changes is the last one, below the edge.
fn read_on(_: &mut Db, a: &mut Ask) {
    let text = |end: &str| format!("{}Total {end}", "Reference\n".repeat(36));
    let now = json!({"id": "x", "number": 42, "title": "Payments", "body": text("1000")});
    let input = json!({"id": "x", "expected": "1", "patch": {"body": text("1999")}});
    let card = suggestion("issue.update", &input, Some(&now), Base::Same, &[]);
    suggests(a, "Change “Payments”?", card);
}
/// What sync makes of work an agent has finished.
fn finished(db: &mut Db, a: &mut Ask) {
    let issue = db.issue_mut(&a.issue);
    if let Some(stand) = issue.and_then(|i| i.stand.as_mut()) {
        stand.done = "Every webhook is checked for its signature and its age".into();
        stand.next.clear();
    }
    a.kind = AskKind::Review;
    a.q = "Verify webhooks".into();
    for gone in [&mut a.cx, &mut a.to, &mut a.key, &mut a.collection] {
        gone.clear();
    }
    a.keys.clear();
    a.opts.truncate(1);
    a.opts[0].label = "Accept".into();
    a.opts[0].note = format!("Closes {}", a.issue);
    let fact = |name, value: &str, more: &str| (name, value.into(), more.into());
    a.facts = vec![
        fact(
            "Proof",
            "All 14 checks pass, also with a signature that is too old.",
            "Only the agent says so, citing a comment by Codex: All green",
        ),
        fact("Where", "branch webhooks", ""),
        fact(
            "Pull request",
            "#7, open",
            "https://github.com/acme/shop/pull/7",
        ),
    ];
}
fn suggests(a: &mut Ask, q: &str, card: zack_proto::card::Card) {
    let x = Suggested::new(card, "/approve/x".into());
    a.kind = AskKind::Proposal;
    a.issue = "Z-42".into();
    a.q = q.into();
    a.opts = x.options();
    a.suggested = Some(x);
}
/// Two agents, a key and a scope with names that fit on no line.
fn long_names(db: &mut Db, a: &mut Ask) {
    let names = [&mut a.from, &mut a.to];
    for (who, end) in names.into_iter().zip(["one", "two"]) {
        let name = format!("deliveries-international-communications-{end}");
        let mut agent = db.agents[0].clone();
        agent.id.clone_from(&name);
        db.agents.push(agent);
        *who = name;
    }
    a.q = format!("Hand Stripe webhooks to {}?", a.to);
    a.key = "STRIPE_RESTRICTED_KEY_FOR_INTERNATIONAL_DELIVERIES_1".into();
    a.collection = "Live, webhooks and charges, read only, for international deliveries".into();
    a.opts[0].note = format!("{} starts now", a.to);
    a.opts[2].label = format!("Keep it with {}", a.from);
}
fn long_answers(_: &mut Db, a: &mut Ask) {
    a.q = "Which addresses may the deploy call?".into();
    for (n, o) in a.opts.iter_mut().enumerate() {
        o.label = format!(
            "https://{}example.com/{n}",
            "deliveries.international.".repeat(3)
        );
        o.note = "Read only, until the first release is out".into();
        o.on = n < 2;
    }
}
fn projects(s: &mut State, t: PTab) {
    at(s, [Act::Go(Screen::Projects), Act::ProjectTab(t)]);
}

/// The first screen, without a workspace behind it.
fn welcome(s: &mut State, step: Step) {
    let t = s.t.clone();
    *s = State::welcome(Some("https://zack.example".into()), None);
    s.t = t;
    if let Some(w) = &mut s.welcome {
        w.step = step;
    }
    s.freeze();
}
fn approve() -> Step {
    Step::Approve {
        link: "https://zack.example/connect/K7Q4-M2XD".into(),
        code: "K7Q4-M2XD".into(),
    }
}
fn agents(note: Option<&str>) -> Step {
    let agent = |name: &str, text: &str| Agent {
        name: name.into(),
        text: text.into(),
        ok: true,
    };
    let found = vec![
        agent("Claude Code", "connected"),
        agent("Codex", "connected"),
        agent("Cursor", "already connected"),
        agent("OpenCode", "connected"),
    ];
    Step::Agents(found, note.map(String::from))
}
fn contacts(s: &mut State, acts: impl IntoIterator<Item = ContactAct>) {
    at(s, [Act::OpenProject("checkout".into())]);
    let acts = [ContactAct::Tab(true)].into_iter().chain(acts);
    at(s, acts.map(Act::Contact));
}

fn time(s: &mut State, acts: impl IntoIterator<Item = TimeAct>) {
    let acts = acts.into_iter().map(Act::Time);
    at(s, [Act::Go(Screen::Time)].into_iter().chain(acts));
}
/// The timer of this person runs since that many hours.
fn runs(s: &mut State, hours: i64) {
    at(s, [Act::Time(TimeAct::Toggle(Some("Z-42".into())))]);
    let id = s.running().map(|w| w.id.clone()).unwrap_or_default();
    if let Some(w) = s.db.work_mut(&id) {
        w.start -= chrono::Duration::minutes(hours * 60 + 12);
    }
}
/// What another program exports: a project nobody has here, a person nobody knows, a broken line.
const REPORT: &str = "Project,Description,User,Billable,Start Date,Start Time,End Date,End Time
Checkout,Call about Z-42,Leo,Yes,14/12/2026,09:00,14/12/2026,10:30
Online shop of the previous agency,Review,Mara,No,15/12/2026,11:00,15/12/2026,12:00
Checkout,,Somebody Else,No,15/12/2026,11:00,15/12/2026,12:00
Checkout,,Leo,No,,,,
";
/// Everybody of that report is somebody here, or nobody.
fn assigned() -> [TimeAct; 3] {
    [
        TimeAct::Assign(0, Whose::Is("leo".into())),
        TimeAct::Assign(1, Whose::Is("mara".into())),
        TimeAct::Assign(2, Whose::Out),
    ]
}
/// Two weeks that wait, one that came back, and an hour that came too late.
fn weeks(s: &mut State) {
    let mut db = s.db.clone();
    let monday = phrase::monday(s.today());
    let week = |who: &str, state, note: &str| Closed {
        id: format!("week-{who}"),
        who: Some(who.into()),
        from: Some(monday),
        until: monday + chrono::Days::new(6),
        state,
        note: note.into(),
    };
    db.closed = vec![
        week("mara", LockState::HandedIn, ""),
        week("aylin", LockState::HandedIn, ""),
        week(
            "leo",
            LockState::Returned,
            "Wednesday is missing, and the call with Acme is billable",
        ),
    ]
    .into();
    let late = db
        .work
        .iter()
        .find(|w| w.who == "mara")
        .map(|w| w.id.clone());
    let all: Vec<String> = db.work.iter().map(|w| w.id.clone()).collect();
    for id in all {
        let Some(w) = db.work_mut(&id) else { continue };
        w.locked = matches!(&*w.who, "mara" | "aylin");
        w.late = Some(&id) == late.as_ref();
    }
    s.db = db;
}
/// Many entries, on things with long names and with short ones.
fn many(s: &mut State, count: usize) {
    let long = "Reconcile international settlement reports with the ledger of the previous year";
    let names = [long, "Q", "Verify everything once more"];
    let mut db = s.db.clone();
    for (n, i) in (0_usize..).zip(["Z-42", "Z-45", "Z-53"]) {
        if let Some(i) = db.issue_mut(i) {
            i.title = names[n].into();
        }
    }
    if let Some(p) = db.projects.row(|p| p.id == "checkout") {
        p.name = "Checkout for Germany, Austria and Switzerland with invoices".into();
    }
    let whole: Vec<_> = db.work.iter().cloned().collect();
    let here = |n: usize| &whole[n % whole.len()];
    let more = (0..count).map(|n| {
        let mut w = (**here(n)).clone();
        w.id = format!("many-{n}");
        w.note = long.repeat(1 + n % 3);
        if n % 2 == 0 {
            w.day = s.today();
            (w.issue, w.project) = (String::new(), db.projects[n % 4].id.clone());
        }
        std::sync::Arc::new(w)
    });
    let more: Vec<_> = more.collect();
    db.work.extend(more);
    s.replace_db(db);
}

type Scene = (&'static str, fn(&mut State));

pub static SCENES: &[Scene] = &[
    ("inbox-dark", |s| at(s, [Act::Go(Screen::Inbox)])),
    ("inbox-released", |s| at(s, [Act::Choose("i1".into(), 0)])),
    ("inbox-interrupted-dark", |s| interrupted(s, Theme::Dark)),
    ("inbox-interrupted-light", |s| interrupted(s, Theme::Light)),
    ("card-price", |s| card(s, "i2", price)),
    ("card-handoff", |s| card(s, "i1", long_names)),
    ("card-read-on", |s| card(s, "i2", read_on)),
    ("card-refused", |s| {
        card(s, "i2", read_on);
        s.warn(REST, ToastAct::None);
    }),
    ("card-answers", |s| card(s, "i4", long_answers)),
    ("card-finished", |s| card(s, "i1", finished)),
    ("issues-dark", issues),
    ("issues-cursor-dark", |s| {
        issues(s);
        s.cur = "Z-45".into();
        s.sel.extend(["Z-45".to_string(), "Z-53".to_string()]);
    }),
    ("board-dark", |s| {
        at(s, [Act::Go(Screen::Issues), Act::Board(true)])
    }),
    ("palette-1", |s| palette(s, "")),
    ("palette-2", |s| palette(s, "str")),
    ("palette-3", |s| palette(s, "stripe")),
    ("peek-dark", |s| {
        issues(s);
        s.ov = Some(Overlay::Peek { id: "Z-42".into() });
    }),
    ("draft-kept", |s| {
        let words = "Invoice PDFs are empty in Safari";
        at(s, [Act::New(words.into()), Act::CloseOverlay]);
        at(s, [Act::New(String::new())]);
    }),
    ("theme-light", |s| theme(s, Theme::Light)),
    ("theme-obsidian", |s| theme(s, Theme::Dark)),
    ("theme-black", |s| theme(s, Theme::Black)),
    ("theme-glass", |s| theme(s, Theme::Glass)),
    ("theme-popover-glass", |s| theme_popover(s, Theme::Glass)),
    ("theme-popover-light", |s| theme_popover(s, Theme::Light)),
    ("look-evening", |s| look(s, "evening")),
    ("look-frost", |s| look(s, "frost")),
    ("accent-ember", |s| accent(s, Accent::Ember)),
    ("accent-cobalt", |s| accent(s, Accent::Cobalt)),
    ("accent-emerald", |s| accent(s, Accent::Emerald)),
    ("accent-indigo", |s| accent(s, Accent::Indigo)),
    ("wiki-payments", |s| {
        at(s, [Act::OpenPage("payments".into())])
    }),
    ("wiki-facts", |s| {
        at(s, [Act::OpenPage("payments".into())]);
        s.scene_scroll = Some("facts");
    }),
    ("agents-connect", |s| at(s, [Act::Go(Screen::Agents)])),
    ("agents-connected", |s| {
        at(s, [Act::Go(Screen::Agents), Act::CopyPrompt]);
        s.connect_studio();
    }),
    ("projects-overview", |s| projects(s, PTab::Overview)),
    ("projects-roadmap", |s| projects(s, PTab::Roadmap)),
    ("projects-archive", |s| {
        let issue = s.db.issues.iter().find(|i| !i.draft);
        let issue = issue.map(|i| i.id.clone()).unwrap_or_default();
        let project = s.db.projects[1].id.clone();
        at(s, [Act::Archive(issue), Act::ArchiveProject(project)]);
        projects(s, PTab::Archive);
    }),
    ("vault-dark", |s| at(s, [Act::OpenVault])),
    ("welcome-dark", |s| welcome(s, Step::Ready)),
    ("welcome-light", |s| {
        theme(s, Theme::Light);
        welcome(s, Step::Ready);
    }),
    ("welcome-address", |s| {
        *s = State::welcome(None, None);
        s.freeze();
    }),
    ("welcome-approve", |s| welcome(s, approve())),
    ("welcome-agents", |s| welcome(s, agents(None))),
    ("welcome-agents-switched", |s| {
        let note = t!("signin.your_agents_act_for_you", name = "Mara");
        welcome(s, agents(Some(&note)));
    }),
    ("welcome-failed", |s| {
        let why = "The code expired before it was approved.";
        welcome(s, Step::Failed(why.into()));
    }),
    ("agents-unknown", |s| {
        at(s, [Act::Go(Screen::Inbox)]);
        s.agents_open =
            Some("The agents on this computer may still belong to somebody else.".into());
    }),
    ("welcome-sample", |s| {
        *s = State::demo();
        at(s, [Act::Go(Screen::Inbox)]);
    }),
    ("time-week", |s| time(s, [])),
    ("time-light", |s| {
        theme(s, Theme::Light);
        time(s, []);
    }),
    ("time-team", |s| time(s, [TimeAct::Team(true)])),
    ("time-team-light", |s| {
        theme(s, Theme::Light);
        time(s, [TimeAct::Team(true)]);
    }),
    ("time-filter", |s| {
        time(s, [TimeAct::Team(true), TimeAct::FilterMenu])
    }),
    ("time-export", |s| time(s, [TimeAct::ExportMenu])),
    ("time-empty", |s| time(s, [TimeAct::Turn(-3)])),
    ("time-team-empty", |s| {
        time(s, [TimeAct::Team(true), TimeAct::Turn(-3)])
    }),
    ("time-cell", |s| {
        let who = s.db.me.clone();
        let spot = Spot {
            who,
            project: "checkout".into(),
            issue: "Z-45".into(),
        };
        time(s, [TimeAct::Cell(spot, 1)]);
    }),
    ("time-fix", |s| time(s, [TimeAct::Fix("w10".into())])),
    ("time-more", |s| time(s, [TimeAct::More("w10".into())])),
    ("time-running", |s| {
        runs(s, 1);
        time(s, []);
    }),
    ("time-mini", |s| {
        runs(s, 1);
        time(s, []);
        at(s, [Act::Mini]);
    }),
    ("time-open", |s| {
        time(s, []);
        at(s, [Act::Open("Z-42".into())]);
    }),
    ("time-again", |s| time(s, [TimeAct::AgainMenu])),
    ("time-doubt", |s| {
        runs(s, 11);
        time(s, []);
        s.time.doubt = s.running().map(|w| Doubt {
            id: w.id.clone(),
            end: w.start + chrono::Duration::hours(8),
            slept: false,
            ahead: false,
        });
    }),
    ("time-ahead", |s| {
        at(s, [Act::Time(TimeAct::Toggle(Some("Z-42".into())))]);
        s.time.doubt = s.running().map(|w| Doubt {
            id: w.id.clone(),
            end: w.start,
            slept: false,
            ahead: true,
        });
        time(s, []);
        s.toast = None;
    }),
    ("time-slept", |s| {
        theme(s, Theme::Light);
        runs(s, 4);
        time(s, []);
        s.time.doubt = s.running().map(|w| Doubt {
            id: w.id.clone(),
            end: w.start + chrono::Duration::hours(1),
            slept: true,
            ahead: false,
        });
    }),
    ("time-import", |s| {
        time(s, []);
        let _ = s.read_table(REPORT);
    }),
    ("time-import-asks", |s| {
        time(s, []);
        let _ = s.read_table(&REPORT.replace("14/12", "03/12").replace("15/12", "04/12"));
        s.time.zone = rune::TextEdit::new("Europe/Berlin");
        time(s, [TimeAct::DayFirst(true)]);
    }),
    ("time-import-ready", |s| {
        time(s, []);
        let _ = s.read_table(REPORT);
        time(s, assigned());
        if let Some(b) = &mut s.time.brought {
            b.tried = Tried::Is([2, 1, 14, 3, 1]);
        }
    }),
    ("time-import-light", |s| {
        theme(s, Theme::Light);
        time(s, []);
        let _ = s.read_table(REPORT);
        time(s, assigned());
    }),
    ("time-handed-in", |s| {
        time(s, [TimeAct::HandIn]);
        s.toast = None;
    }),
    ("time-returned", |s| {
        weeks(s);
        time(s, []);
    }),
    ("time-returned-light", |s| {
        theme(s, Theme::Light);
        weeks(s);
        time(s, []);
    }),
    ("time-weeks", |s| {
        weeks(s);
        time(s, [TimeAct::Team(true)]);
    }),
    ("time-weeks-light", |s| {
        theme(s, Theme::Light);
        weeks(s);
        time(s, [TimeAct::Team(true)]);
    }),
    ("time-send-back", |s| {
        weeks(s);
        time(
            s,
            [TimeAct::Team(true), TimeAct::Why(Some("week-mara".into()))],
        );
    }),
    ("time-many", |s| {
        many(s, 200);
        time(s, []);
    }),
    ("time-team-many", |s| {
        many(s, 200);
        time(s, [TimeAct::Team(true)]);
    }),
    ("time-issue", |s| {
        runs(s, 1);
        issues(s);
        at(s, [Act::Open("Z-42".into())]);
    }),
    ("time-project", |s| {
        at(s, [Act::OpenProject("checkout".into())])
    }),
    ("contacts-list", |s| contacts(s, [])),
    ("contacts-board", |s| contacts(s, [ContactAct::Board(true)])),
    ("contacts-open", |s| {
        contacts(s, [ContactAct::Open("lena".into())])
    }),
];
