//! Named still states for `--scene`, which no released app has. Each one is reached through the same actions a person would use.
use crate::model::{self, AgentState, Ask, AskKind, Clock, Db, Does, Opt, Suggested};
use crate::signin::{Agent, Step};
use crate::state::contacts::ContactAct;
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
fn light(s: &mut State, scene: impl FnOnce(&mut State)) {
    at(s, [Act::Theme(Theme::Light)]);
    scene(s);
}
fn pick_two(s: &mut State) {
    card(s, "i4", |_, a| {
        a.pick = zack_proto::pick::Pick::new(Some(2), Some(3), 4);
        a.opts.iter_mut().skip(1).for_each(|o| o.on = false);
    });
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
/// What Claude Code asks in its own window, as `zack hook` sends it.
fn window_command(_: &mut Db, a: &mut Ask) {
    window(
        a,
        "May it run this command?",
        ["Deny", "Allow once", "Stop asking here"],
    );
    a.cx = "cargo test --workspace --locked\ndescription: Run all tests\ntimeout: 600000".into();
}
fn window_plan(_: &mut Db, a: &mut Ask) {
    window(a, "Is this plan good?", ["Go ahead", "Keep planning", ""]);
    a.cx = "1. Read the signature check of the webhooks\n2. Refuse one that is older than five minutes\n3. Test it with a clock that is off by an hour".into();
}
fn window(a: &mut Ask, q: &str, answers: [&str; 3]) {
    let answers = answers.into_iter().filter(|label| !label.is_empty());
    a.kind = AskKind::Single;
    a.q = q.into();
    a.opts = answers.map(|label| Opt::new(label, Does::Answer)).collect();
}
/// A picture and a film came with the question, and one more picture goes along with the answer.
fn files(s: &mut State) {
    let shot = uuid::Uuid::from_u128(1);
    card(s, "i2", |_, a| {
        let file = |id, name: &str, mime: &str, size| model::Hung {
            id: uuid::Uuid::from_u128(id),
            name: name.into(),
            mime: mime.into(),
            size,
            by: a.from.clone(),
        };
        a.files = vec![
            file(1, "settings.png", "image/png", 214_000),
            file(2, "walkthrough.mp4", "video/mp4", 8_400_000),
        ];
    });
    let picture = include_bytes!("../assets/icon/dmg.png");
    s.sample_picture(shot, picture.to_vec());
    s.sample_held("i2", "wanted.png");
}
/// An agent of this person that said nothing for six minutes.
fn quiet(s: &mut State) {
    let now = chrono::Utc::now();
    let mut db = s.db.clone();
    db.clock = Clock(Some((now, std::time::Instant::now())));
    let me = db.me.clone();
    let at_work = |a: &&mut model::Agent| a.state == AgentState::Working && !a.on.is_empty();
    let Some(a) = db.agents.iter_mut().find(at_work) else {
        return;
    };
    a.heard = Some(now - chrono::Duration::minutes(6));
    a.session = Some("sample".into());
    let (who, on) = (a.id.clone(), a.on.clone());
    db.who
        .iter_mut()
        .filter(|w| w.id == who)
        .for_each(|w| w.boss.clone_from(&me));
    s.replace_db(db);
    at(s, [Act::Go(Screen::Issues), Act::Open(on)]);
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
    ("card-pick-two", pick_two),
    ("card-pick-two-light", |s| light(s, pick_two)),
    ("card-files", files),
    ("card-files-light", |s| light(s, files)),
    ("card-window-command-light", |s| {
        light(s, |s| card(s, "i2", window_command))
    }),
    ("card-window-plan-light", |s| {
        light(s, |s| card(s, "i2", window_plan))
    }),
    ("issue-quiet-light", |s| light(s, quiet)),
    ("card-window-command", |s| card(s, "i2", window_command)),
    ("card-window-plan", |s| card(s, "i2", window_plan)),
    ("card-refused-always", |s| {
        s.reply
            .insert("i2".into(), TextEdit::new("Never on a Friday"));
        at(s, [Act::Go(Screen::Inbox), Act::Item("i2".into())]);
        at(s, [Act::Reply("i2".into())]);
    }),
    ("house-always", |s| {
        at(s, [Act::Always("Never on a Friday".into())])
    }),
    ("issue-quiet", quiet),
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
    ("contacts-list", |s| contacts(s, [])),
    ("contacts-board", |s| contacts(s, [ContactAct::Board(true)])),
    ("contacts-open", |s| {
        contacts(s, [ContactAct::Open("lena".into())])
    }),
];
