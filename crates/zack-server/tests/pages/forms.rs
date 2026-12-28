//! What every form that writes promises, whatever happens on the way: nothing is written
//! twice, nothing older wins without a question, and every typed letter comes back.
use super::{phone::*, *};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    New,
    Edit,
    Wiki,
    Comment,
    Answer,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Refusal {
    Expired,
    SignedOut,
    Invalid,
    Conflict,
    Broken,
}
type Fields = Vec<(String, String)>;

/// Long, with every sign that could end a field, and with a last word to look for.
fn words(start: &str, letters: usize) -> String {
    let odd = "a \"b\" & <i>c</i> &amp; </textarea> 'é' 😀\n\n- one\n\t\u{202E}two ";
    let mut text = format!("{start} {odd}");
    while text.chars().count() + 30 < letters {
        text.push_str("and so on & on\n");
    }
    text + "THE LAST WORD"
}
struct World {
    lab: Lab,
    /// The same server without a working database.
    broken: Lab,
    kind: Kind,
    email: String,
    cookie: String,
    /// Somebody else in the same workspace.
    other: String,
    agent: Device,
    me: Id,
    made: std::cell::Cell<i64>,
}
impl World {
    async fn new(kind: Kind) -> Self {
        let lab = Lab::new().await;
        let (me, email) = lab.human("mara", "owner").await;
        let cookie = lab.sign_in(&email).await;
        let (_, theirs) = lab.human("noor", "member").await;
        let other = lab.sign_in(&theirs).await;
        let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
        let dead = PgPoolOptions::new()
            .acquire_timeout(std::time::Duration::from_millis(50))
            .connect_lazy("postgres://zack:zack@127.0.0.1:1/nothing")
            .unwrap();
        let mut core = Core::new(dead, Some(root()));
        core.public_origin = ORIGIN.into();
        core.dev_mode = true;
        let broken = lab.restarted(core, ServerConfig::default());
        Self {
            lab,
            broken,
            kind,
            email,
            cookie,
            other,
            agent,
            me,
            made: 1.into(),
        }
    }
    /// How often anything was written through a form.
    async fn writes(&self) -> i64 {
        self.lab
            .count(
                "SELECT count(*) FROM audit_events WHERE workspace_id=$1 AND op IN
                 ('issue.create','issue.update','issue.transition','issue.comment','page.save','request.answer')",
            )
            .await
    }
    /// A record of its own: the page its form is on, and the address of the form.
    async fn open(&self) -> (String, String) {
        let n = self.made.get();
        self.made.set(n + 1);
        let lab = &self.lab;
        match self.kind {
            Kind::New => ("/issues/new".into(), "/issues/new".into()),
            Kind::Edit | Kind::Comment => {
                let id = lab.put_issue(self.me, n, "First title", "workspace").await;
                if self.kind == Kind::Edit {
                    let path = format!("/issues/{id}/edit");
                    (path.clone(), path)
                } else {
                    (format!("/issues/{id}"), format!("/issues/{id}/comments"))
                }
            }
            Kind::Wiki => {
                let text = "# Refunds\n\nAsk first.\n";
                let id = lab
                    .put_page(self.me, &format!("p{n}"), "First title", "workspace", text)
                    .await;
                lab.exec("INSERT INTO page_versions(workspace_id,page_id,rev,title,slug,markdown,author_id)
                    SELECT workspace_id,id,rev,title,slug,markdown,author_id FROM pages WHERE workspace_id=$1 ON CONFLICT DO NOTHING")
                    .await;
                let path = format!("/pages/{id}/edit");
                (path.clone(), path)
            }
            Kind::Answer => {
                let ask = json!({ "id": Id::new_v4(), "to": self.me, "question": "When?",
                    "options": ["Now", "Later"], "deadline": Utc::now() + TimeDelta::minutes(60) });
                let asked = self
                    .agent
                    .op(
                        lab,
                        "request.ask",
                        ask.clone(),
                        &format!("ask-{}", Id::new_v4()),
                    )
                    .await;
                asked.is(200);
                let path = format!("/approve/{}", ask["id"].as_str().unwrap());
                (path.clone(), path)
            }
        }
    }
    /// The form with something typed into it.
    fn typed(&self, form: &Fields, text: &str) -> Fields {
        match self.kind {
            Kind::New | Kind::Edit => with(
                form.clone(),
                &[("title", "My \"title\" & more"), ("text", text)],
            ),
            Kind::Wiki => with(form.clone(), &[("title", "My title"), ("text", text)]),
            Kind::Comment => with(form.clone(), &[("text", text)]),
            Kind::Answer => with(form.clone(), &[("answer", text), ("action", "answer")]),
        }
    }
    fn letters(&self) -> usize {
        if self.kind == Kind::Wiki {
            9_000
        } else {
            3_500
        }
    }
    fn too_much(&self, fields: &Fields) -> Fields {
        match self.kind {
            Kind::Wiki => with(
                fields.clone(),
                &[("title", &words("Title", 400).replace('\n', " "))],
            ),
            Kind::Answer => with(fields.clone(), &[("answer", &words("Mine", 4_500))]),
            _ => with(fields.clone(), &[("text", &words("Mine", 4_500))]),
        }
    }
    /// Somebody else changes what this form is about.
    async fn overtake(&self, page: &str, action: &str) {
        match self.kind {
            Kind::Edit | Kind::Wiki => {
                let form = self.lab.get(page, &self.other).await.is(200);
                let fields = with(
                    filled(&form, action),
                    &[("text", "THEIRS"), ("title", "Their title")],
                );
                self.lab.press(action, &self.other, &fields).await.is(303);
            }
            Kind::Answer => {
                self.lab
                    .exec("UPDATE requests SET rev=rev+1 WHERE workspace_id=$1 AND state='pending'")
                    .await;
            }
            Kind::New | Kind::Comment => {}
        }
    }
    /// Sends the form so that it is refused. Gives the page that came back, and who is signed
    /// in on it. A reply that only got lost may lead on right away.
    async fn refused(&self, why: Refusal, action: &str, fields: &Fields) -> (Res, String) {
        let same = self.cookie.clone();
        match why {
            Refusal::Expired => {
                let old = with(fields.clone(), &[("csrf", "AAAA")]);
                (self.lab.press(action, &same, &old).await, same)
            }
            Refusal::Invalid | Refusal::Conflict => {
                (self.lab.press(action, &same, fields).await, same)
            }
            Refusal::Broken => {
                let page = self.broken.press(action, &same, fields).await.is(503);
                (page, same)
            }
            Refusal::SignedOut => {
                let door = self.lab.press(action, "", fields).await.is(401);
                self.comes_back(&door, fields);
                let pre = door.cookie();
                let mail = with(
                    filled(&door, action),
                    &[("action", "email"), ("email", &self.email)],
                );
                let code = self.lab.press(action, &pre, &mail).await.is(200);
                self.comes_back(&code, fields);
                let id: Id = code.hidden("challenge").parse().unwrap();
                let ring = keys::KeyRing::new(Some(&root()));
                sqlx::query("UPDATE auth_challenges SET verifier_digest=$2 WHERE id=$1")
                    .bind(id)
                    .bind(ring.mac("otp", &[id.as_bytes(), b"123456"]).as_slice())
                    .execute(&self.lab.pool)
                    .await
                    .unwrap();
                let code = with(
                    filled(&code, action),
                    &[("action", "verify"), ("otp", "123456")],
                );
                // The sign-in itself can fail, and that takes nothing away either.
                let down = self.broken.press(action, &pre, &code).await.is(503);
                self.comes_back(&down, fields);
                let page = self.lab.press(action, &pre, &code).await;
                let cookie = page.cookie();
                (page, cookie)
            }
        }
    }
    /// Every typed letter is on the page.
    #[track_caller]
    fn comes_back(&self, page: &Res, fields: &Fields) {
        let all = unescaped(&page.body);
        assert!(!page.body.contains("page is too large"));
        for (name, value) in fields {
            if ["title", "text", "answer"].contains(&name.as_str()) {
                let value = value.replace("\r\n", "\n");
                assert!(
                    all.contains(value.trim()),
                    "{:?}: {name} is not whole",
                    self.kind
                );
            }
        }
    }
}
fn field(fields: &Fields, name: &str) -> String {
    let found = fields.iter().find(|(n, _)| n == name);
    found.map_or(String::new(), |(_, value)| value.clone())
}

/// Each form, each way to be refused, and then a lost reply, Back, and an old request again.
async fn keeps_its_promises(kind: Kind) {
    use Refusal::*;
    let world = World::new(kind).await;
    let lab = &world.lab;
    for why in [Expired, SignedOut, Invalid, Conflict, Broken] {
        if why == Conflict && matches!(kind, Kind::New | Kind::Comment) {
            continue;
        }
        let name = format!("{kind:?}, {why:?}");
        println!("{name}");
        let (page, action) = world.open().await;
        let blank = filled(&lab.get(&page, &world.cookie).await.is(200), &action);
        let text = words("Mine", world.letters());
        let good = world.typed(&blank, &text);
        let sent = if why == Invalid {
            world.too_much(&good)
        } else {
            good.clone()
        };
        if why == Conflict {
            world.overtake(&page, &action).await;
        }
        let start = world.writes().await;

        // Refused: nothing is written, all of it is there, and it is still the same write.
        let (back, cookie) = world.refused(why, &action, &sent).await;
        assert!(back.status.as_u16() != 303, "{name}");
        assert_eq!(world.writes().await, start, "{name}");
        world.comes_back(&back, &sent);
        let again = filled(&back, &action);
        assert_eq!(field(&again, "once"), field(&good, "once"), "{name}");
        for base in ["seen", "rev", "part"] {
            // Where a part is now depends on what stands around it.
            if why == Conflict && base == "part" {
                continue;
            }
            let same = field(&again, base) == field(&good, base);
            let moved = why == Conflict && !field(&good, base).is_empty();
            assert!(same != moved, "{name}: {base}");
        }
        if why == Conflict && kind != Kind::Answer {
            // Both sides are there, theirs first.
            let place = |text: &str| {
                back.body
                    .find(text)
                    .unwrap_or_else(|| panic!("{name}: {text}"))
            };
            assert!(place("THEIRS") < place("Mine"));
            assert!(place("Their title") < place("Mine"));
            assert!(place("Mine") < place("Replace theirs"));
        }
        // Sent from there, it is written once.
        let fine = world.typed(&again, &text);
        lab.press(&action, &cookie, &fine).await.is(303);
        assert_eq!(world.writes().await, start + 1, "{name}");

        // The reply got lost, so the first request is sent again, on the same bad way.
        if why != Invalid && why != Conflict {
            let (back, cookie) = world.refused(why, &action, &good).await;
            if back.status.as_u16() != 303 {
                world.comes_back(&back, &good);
                let again = world.typed(&filled(&back, &action), &text);
                lab.press(&action, &cookie, &again).await.is(303);
            }
            assert_eq!(world.writes().await, start + 1, "{name}: lost reply");
        }
        // Back, and something else typed into the form that was already sent.
        let more = world.typed(&good, &words("Second", world.letters()));
        let back = lab.press(&action, &world.cookie, &more).await;
        assert!(
            [409, 410].contains(&back.status.as_u16()),
            "{name}: {}",
            back.status
        );
        world.comes_back(&back, &more);
        assert_eq!(world.writes().await, start + 1, "{name}: back");
        if kind == Kind::Answer {
            continue;
        }
        assert!(back.body.contains("You already sent this"), "{name}");
        assert!(back.body.contains("Send as another one"), "{name}");
        let other = world.typed(&filled(&back, &action), &words("Second", world.letters()));
        assert_ne!(field(&other, "once"), field(&good, "once"), "{name}");
        lab.press(&action, &world.cookie, &other).await.is(303);
        assert_eq!(world.writes().await, start + 2, "{name}: another one");

        // An old request after somebody else went on changes nothing.
        world.overtake(&page, &action).await;
        let now = world.writes().await;
        lab.press(&action, &world.cookie, &good).await;
        assert_eq!(world.writes().await, now, "{name}: replay");
    }
}
#[tokio::test]
async fn a_new_issue_is_made_once_and_never_lost() {
    keeps_its_promises(Kind::New).await;
}
#[tokio::test]
async fn an_edit_is_saved_once_and_never_lost() {
    keeps_its_promises(Kind::Edit).await;
}
#[tokio::test]
async fn a_wiki_page_is_saved_once_and_never_lost() {
    keeps_its_promises(Kind::Wiki).await;
}
#[tokio::test]
async fn a_comment_is_sent_once_and_never_lost() {
    keeps_its_promises(Kind::Comment).await;
}
#[tokio::test]
async fn an_answer_is_given_once_and_never_lost() {
    keeps_its_promises(Kind::Answer).await;
}

#[tokio::test]
async fn an_old_close_never_closes_again() {
    let lab = Lab::new().await;
    let (mara, cookie) = lab.owner().await;
    let id = lab.put_issue(mara, 1, "Ink", "workspace").await;
    let (path, step) = (format!("/issues/{id}"), format!("/issues/{id}/status"));
    let status = async || lab.text("SELECT status FROM issues WHERE id=$1", id).await;
    let form = async || filled(&lab.get(&path, &cookie).await.is(200), &step);
    let tap = async |fields: &Fields, to: &str| {
        let fields = with(fields.clone(), &[("status", to)]);
        lab.press(&step, &cookie, &fields).await
    };
    // From wherever it was, closing is taken back in one tap.
    for before in ["triage", "backlog", "todo", "in_progress", "in_review"] {
        let set = "UPDATE issues SET status=$2,rev=rev+1,
            expires_at=CASE WHEN $2='backlog' THEN now()+interval '30 days' END WHERE id=$1";
        sqlx::query(set)
            .bind(id)
            .bind(before)
            .execute(&lab.pool)
            .await
            .unwrap();
        let close = form().await;
        tap(&close, "done").await.is(303);
        let page = lab.get(&path, &cookie).await.is(200);
        assert!(
            page.body
                .contains(&format!("value=\"{before}\">Open it again")),
            "{before}"
        );
        let open = filled(&page, &step);
        tap(&open, before).await.is(303);
        assert_eq!(status().await, before);
        // The first tap arrives once more.
        let late = tap(&close, "done").await.is(409);
        assert!(late.body.contains("your tap changed nothing"));
        assert_eq!(status().await, before);
        tap(&open, before).await.is(303);
        assert_eq!(status().await, before);
    }
    // Something else changed since the page was opened. It is shown first.
    let old = form().await;
    lab.exec("UPDATE issues SET title='Paper',rev=rev+1 WHERE workspace_id=$1")
        .await;
    let page = tap(&old, "done").await.is(409);
    assert!(page.body.contains("Paper") && page.body.contains("Mark as done"));
    let now = filled(&page, &step);
    tap(&now, "done").await.is(303);
    assert_eq!(status().await, "done");
}

#[tokio::test]
async fn ids_of_others_say_nothing() {
    let lab = Lab::new().await;
    let (mara, cookie) = lab.owner().await;
    let (noor, email) = lab.human("noor", "member").await;
    let theirs = lab.sign_in(&email).await;
    let hidden = lab.put_issue(noor, 7, "NOORSECRET", "private").await;
    let open = lab.put_issue(mara, 8, "Shared", "workspace").await;
    let blank = filled(
        &lab.get("/issues/new", &cookie).await.is(200),
        "/issues/new",
    );
    let form = with(blank, &[("title", "Mine"), ("text", "Mine")]);
    // The id of a hidden record, of one that can be read, of another person's write, and one
    // that nobody ever used, all make a new issue.
    let used = field(&form, "once");
    lab.press("/issues/new", &theirs, &{
        let own = filled(
            &lab.get("/issues/new", &theirs).await.is(200),
            "/issues/new",
        );
        with(own, &[("title", "Theirs"), ("once", &used)])
    })
    .await
    .is(303);
    let mut made = HashSet::new();
    for id in [
        hidden.to_string(),
        open.to_string(),
        used,
        Id::new_v4().to_string(),
    ] {
        let form = with(form.clone(), &[("once", &id)]);
        let reply = lab.press("/issues/new", &cookie, &form).await.is(303);
        made.insert(place(&reply));
    }
    assert_eq!(made.len(), 4);
    // Upper case is the same id. No id at all is an old page, not a way around.
    let id = Id::new_v4().to_string();
    let first = with(form.clone(), &[("once", &id)]);
    let first = lab.press("/issues/new", &cookie, &first).await.is(303);
    let loud = with(form.clone(), &[("once", &id.to_uppercase())]);
    let loud = lab.press("/issues/new", &cookie, &loud).await.is(303);
    assert_eq!(place(&first), place(&loud));
    let none = with(form, &[("once", "")]);
    let page = lab.press("/issues/new", &cookie, &none).await.is(403);
    assert!(page.body.contains("value=\"Mine\""));
    // A record that is gone and one that never was answer alike, with all that was typed.
    let mut pages = vec![];
    for id in [hidden, Id::new_v4()] {
        let action = format!("/issues/{id}/comments");
        let form = [
            ("once", Id::new_v4().to_string()),
            ("text", "Typed <b>".into()),
        ];
        let form = form.map(|(k, v)| (k.to_owned(), v));
        let page = lab.press(&action, &cookie, &form).await.is(404);
        assert!(page.body.contains("Typed &lt;b>"));
        pages.push(page.body);
    }
    assert_eq!(pages[0], pages[1]);
}

#[tokio::test]
async fn what_was_typed_is_for_the_person_who_typed_it() {
    let lab = Lab::new().await;
    let (mara, cookie) = lab.owner().await;
    let page = lab.get("/issues/new", &cookie).await.is(200);
    // The browser knows whose drafts these are on every page that knows who is signed in.
    for path in ["/", "/issues/new", "/keys", "/search"] {
        let page = lab.get(path, &cookie).await.is(200);
        assert!(page.body.contains(&format!("data-me=\"{mara}\"")), "{path}");
        assert!(page.body.contains("<script src=\"/assets/app-"), "{path}");
        let page = lab.get(path, "").await.is(200);
        assert!(!page.body.contains("data-me") && page.body.contains("<script src=\"/assets/app-"));
    }
    // Signing out takes the drafts along.
    let home = lab.get("/", &cookie).await.is(200);
    let out = lab
        .press("/logout", &cookie, &filled(&home, "/logout"))
        .await
        .is(303);
    assert_eq!(out.header("clear-site-data"), "\"storage\"");
    // Somebody else signs in where a text of the first person waits.
    let (_, email) = lab.human("noor", "member").await;
    let form = with(filled(&page, "/issues/new"), &[("title", "Only for Mara")]);
    let door = lab.press("/issues/new", "", &form).await.is(401);
    let pre = door.cookie();
    let mail = with(
        filled(&door, "/issues/new"),
        &[("action", "email"), ("email", &email)],
    );
    let code = lab.press("/issues/new", &pre, &mail).await.is(200);
    let id: Id = code.hidden("challenge").parse().unwrap();
    let ring = keys::KeyRing::new(Some(&root()));
    sqlx::query("UPDATE auth_challenges SET verifier_digest=$2 WHERE id=$1")
        .bind(id)
        .bind(ring.mac("otp", &[id.as_bytes(), b"123456"]).as_slice())
        .execute(&lab.pool)
        .await
        .unwrap();
    let code = with(
        filled(&code, "/issues/new"),
        &[("action", "verify"), ("otp", "123456")],
    );
    let other = lab.press("/issues/new", &pre, &code).await.is(303);
    assert_eq!(other.header("location"), "/issues/new");
    assert!(!other.body.contains("Only for Mara"));
    let fresh = lab.get("/issues/new", &other.cookie()).await.is(200);
    assert!(!fresh.body.contains("Only for Mara"));
}

/// Nothing happens from a card that leaves something out, whatever kind it is.
#[tokio::test]
async fn nobody_lets_through_what_the_card_does_not_show() {
    let lab = Lab::new().await;
    let (owner, cookie) = lab.owner().await;
    let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
    let ask = async |question: &str, options: Vec<String>| {
        let id = Id::new_v4();
        let input = json!({ "id": id, "to": owner, "question": question, "options": options,
            "deadline": Utc::now() + TimeDelta::minutes(60) });
        agent
            .op(&lab, "request.ask", input, &format!("ask-{id}"))
            .await
            .is(200);
        format!("/approve/{id}")
    };
    let long = |start: &str| format!("{start} {}THE END", "and more to think about ".repeat(80));
    for (question, options, press) in [
        (
            long("Which?"),
            vec!["Left".into(), "Right".into()],
            "option:0",
        ),
        (
            "Which?".into(),
            vec![long("Left"), "Right".into()],
            "option:0",
        ),
        (
            "Which?".into(),
            vec![long("Left"), "Right".into()],
            "option:1",
        ),
        (
            long("Which?"),
            vec!["Left".into(), "Right".into()],
            "answer",
        ),
    ] {
        let path = ask(&question, options).await;
        let card = lab.get(&path, &cookie).await.is(200);
        check_page("card, cut", &card);
        assert!(!card.body.contains("THE END") && !card.body.contains("value=\"option:"));
        assert!(!card.body.contains("<textarea"));
        let action = [("action", press), ("answer", "My own words")];
        let early = with(filled(&card, &path), &action);
        let page = lab.press(&path, &cookie, &early).await.is(413);
        assert!(page.body.contains("My own words"));
        // All of it, and at its end the buttons.
        let mut at = link(&page, "Read all of it");
        let mut last = None;
        while let Some(part) = at {
            let page = lab.get(&part, &cookie).await.is(200);
            check_page("card, all of it", &page);
            at = link(&page, "Read on →");
            last = Some(page);
        }
        let last = last.unwrap();
        assert!(last.body.contains("THE END") || question.len() < 20);
        lab.press(&path, &cookie, &with(filled(&last, &path), &action))
            .await
            .is(303);
        let done = lab.get(&path, &cookie).await.is(200);
        assert!(done.body.contains("This is answered."));
    }
}
