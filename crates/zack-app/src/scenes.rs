//! Named still states for `--scene`, which no released app has. Each one is reached through the same actions a person would use.
use crate::model::{Ask, AskKind, Db, Suggested};
use crate::papers::Paper;
use crate::signin::{Agent, Step};
use crate::state::adding::{Add, Item, Stage};
use crate::state::contacts::ContactAct;
use crate::state::voice::{Fetching, Field, Now, Place, Voice};
use crate::state::*;
use crate::theme::{Accent, Theme};
use rune::TextEdit;
use serde_json::json;
use zack_proto::card::{Base, suggestion};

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
/// The dialog for documents with these in it.
fn adding(s: &mut State, items: Vec<(&str, Stage)>) {
    at(s, [Act::Go(Screen::Wiki), Act::Adding(Add::Open(None))]);
    let item = |(id, (name, stage)): (usize, (&str, Stage))| Item {
        id: id as u64,
        page: zack_proto::Id::from_u128(id as u128),
        name: name.into(),
        stage,
        stop: Default::default(),
    };
    s.adding.items = items.into_iter().enumerate().map(item).collect();
}
fn paper(name: &str, title: &str, bytes: Option<usize>, md: &str) -> Stage {
    Stage::Ready(Box::new(Paper {
        name: name.into(),
        title: title.into(),
        md: md.into(),
        bytes: bytes.map(|n| vec![0; n]),
        ..Default::default()
    }))
}
/// Somebody is speaking into this field.
fn speaks(s: &mut State, into: Field) {
    s.speech.now = Now::Listening {
        into,
        level: 0.7,
        secs: 8,
        held: None,
        end: std::sync::mpsc::channel().0,
    };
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
    ("adding-empty", |s| adding(s, vec![])),
    ("adding-files", |s| {
        let table = paper("Prices 2027.docx", "Prices 2027", Some(48_200), "Text");
        let mut scan = paper("Contract.pdf", "Contract", Some(2_140_000), "");
        if let Stage::Ready(p) = &mut scan {
            p.pictures = (vec![1, 2, 3], 3);
        }
        let wrong = Stage::Failed("It is locked with a password".into(), None);
        let items = vec![
            ("Prices 2027.docx", table),
            ("Contract.pdf", scan),
            ("Report.pdf", Stage::Reading),
            ("Salaries.xlsx", wrong),
        ];
        adding(s, items);
    }),
    ("adding-recording", |s| {
        let weekly = paper("Weekly.vtt", "Weekly", Some(21_000), "Text");
        let items = vec![
            ("Weekly.vtt", weekly),
            ("Kickoff.m4a", Stage::Waits("Kickoff.m4a".into())),
        ];
        adding(s, items);
    }),
    ("adding-models", |s| {
        let items = vec![("Kickoff.m4a", Stage::Waits("Kickoff.m4a".into()))];
        adding(s, items);
        s.speech.fetching = Some(Fetching {
            have: 212_000_000,
            all: 636_461_664,
            stop: Default::default(),
        });
    }),
    ("adding-hearing", |s| {
        let done = paper("Weekly.mp3", "Weekly", None, "Text");
        let items = vec![("Weekly.mp3", done), ("Kickoff.m4a", Stage::Hearing(0.43))];
        adding(s, items);
    }),
    ("speak-ask", |s| {
        let press = Act::Voice(Voice::Press(Place::Draft));
        at(s, [Act::New("Refunds".into()), press]);
    }),
    ("speak-draft", |s| {
        at(s, [Act::New("Refunds".into())]);
        speaks(s, Field::Details);
    }),
    ("speak-comment", |s| {
        at(s, [Act::Go(Screen::Issues), Act::Open("Z-42".into())]);
        speaks(s, Field::Comment("Z-42".into()));
    }),
    ("speak-reply", |s| {
        at(s, [Act::Go(Screen::Inbox)]);
        if let Some(id) = s.item.clone() {
            speaks(s, Field::Reply(id));
        }
    }),
    ("speak-writing", |s| {
        contacts(s, [ContactAct::Open("lena".into())]);
        s.speech.now = Now::Writing(Field::Note("lena".into()));
    }),
    ("speak-page", |s| {
        at(s, [Act::OpenPage("payments".into())]);
        let first = s.wiki.ed.doc.blocks[0].id;
        speaks(s, Field::Page("payments".into(), first.into()));
    }),
    ("contacts-list", |s| contacts(s, [])),
    ("contacts-board", |s| contacts(s, [ContactAct::Board(true)])),
    ("contacts-open", |s| {
        contacts(s, [ContactAct::Open("lena".into())])
    }),
];
