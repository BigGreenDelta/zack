//! A mail to the address of the team, by the webhook of Resend. Every mail and address here is
//! invented.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{collections::HashMap, sync::Mutex};
use zack_core::crm::mail;

const DOMAIN: &str = "in.example.test";
const API_KEY: &str = "re_test_key";

/// The key of the webhook, as Resend shows it.
fn webhook_secret() -> String {
    format!("whsec_{}", STANDARD.encode([7u8; 32]))
}

struct Post {
    lab: Lab,
    /// The browser of the owner.
    cookie: String,
    address: String,
    /// What the stand-in for Resend knows, by id.
    received: Arc<Mutex<HashMap<String, Value>>>,
    mara: Id,
    jon: Id,
}

async fn resend_stand_in(received: Arc<Mutex<HashMap<String, Value>>>) -> String {
    use axum::{extract::Path as Segment, routing::get};
    let answer = move |Segment(id): Segment<String>, headers: HeaderMap| {
        let received = received.clone();
        async move {
            let bearer = format!("Bearer {API_KEY}");
            let allowed = headers.get("authorization").and_then(|a| a.to_str().ok());
            match received.lock().unwrap().get(&id) {
                Some(mail) if allowed == Some(&bearer) => (StatusCode::OK, mail.to_string()),
                _ => (StatusCode::NOT_FOUND, String::new()),
            }
        }
    };
    let router = Router::new().route("/emails/receiving/{id}", get(answer));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    format!("http://{address}")
}

impl Post {
    async fn new() -> Self {
        let base = Lab::new().await;
        let (mara, cookie) = base.owner().await;
        let (jon, _) = base.human("jon", "member").await;
        let received = Arc::default();
        let config = ServerConfig {
            mail_domain: Some(DOMAIN.into()),
            mail_webhook_secret: Some(webhook_secret()),
            resend_api_key: Some(API_KEY.into()),
            mail_api_url: Some(resend_stand_in(Arc::clone(&received)).await),
            ..ServerConfig::default()
        };
        let mut core = Core::new(base.core.pool.clone(), Some(root()));
        core.public_origin = ORIGIN.into();
        core.dev_mode = true;
        core.mail_domain = Some(DOMAIN.into());
        let lab = base.restarted(core, config);
        let address = mail::address(&lab.core, lab.ws).await.unwrap().unwrap();
        Self {
            lab,
            cookie,
            address,
            received,
            mara,
            jon,
        }
    }

    /// A delivery of Resend for this mail, signed `age` seconds ago with `secret`.
    async fn delivery(&self, mail: &Value, age: i64, secret: &str) -> Res {
        let id = Id::new_v4().to_string();
        self.received
            .lock()
            .unwrap()
            .insert(id.clone(), mail.clone());
        let body = json!({"type": "email.received", "data": {"email_id": id,
            "from": mail["from"], "to": mail["to"], "cc": mail["cc"],
            "received_for": [self.address]}})
        .to_string();
        let at = (Utc::now().timestamp() - age).to_string();
        let secret = STANDARD
            .decode(secret.trim_start_matches("whsec_"))
            .unwrap();
        let key = hmac::Key::new(hmac::HMAC_SHA256, &secret);
        let tag = hmac::sign(&key, format!("msg_1.{at}.{body}").as_bytes());
        let request = Request::post("/hooks/mail/resend")
            .header(header::CONTENT_TYPE, "application/json")
            .header("svix-id", "msg_1")
            .header("svix-timestamp", at)
            .header("svix-signature", format!("v1,{}", STANDARD.encode(tag)));
        self.lab.send(request.body(Body::from(body)).unwrap()).await
    }
    async fn deliver(&self, mail: &Value) -> String {
        let reply = self.delivery(mail, 0, &webhook_secret()).await.is(200);
        reply.json()["status"].as_str().unwrap().into()
    }

    async fn settings(&self) -> Value {
        let nothing = json!({});
        let asked = self.lab.browser_op(&self.cookie, "crm.setup", &nothing);
        asked.await.is(200).json()["data"]["settings"].clone()
    }
    /// What `crm.save` answers to whoever wants another address.
    async fn new_address(&self) -> Value {
        let rev = self.settings().await["rev"].clone();
        let input = json!({"settings": {"expected": rev, "new_mail": true}});
        let saved = self.lab.browser_op(&self.cookie, "crm.save", &input);
        saved.await.is(200).json()
    }

    async fn texts(&self, sql: &str) -> Vec<String> {
        sqlx::query_scalar(sql)
            .bind(self.lab.ws)
            .fetch_all(&self.lab.pool)
            .await
            .unwrap()
    }
    /// The addresses of the contacts.
    async fn contacts(&self) -> Vec<String> {
        self.texts("SELECT coalesce(email,'') FROM contacts WHERE workspace_id=$1 ORDER BY 1")
            .await
    }
    /// Each note as one line: kind, direction, sender, receivers, title, the addresses it is about,
    /// and who wrote it.
    async fn notes(&self) -> Vec<String> {
        self.texts(
            "SELECT concat_ws('|',n.kind,coalesce(n.direction,'-'),n.sender,array_to_string(n.receivers,','),n.title,
                 (SELECT string_agg(k.email,',' ORDER BY k.email) FROM contacts k
                    WHERE k.workspace_id=n.workspace_id AND k.id=ANY(n.contacts)),
                 (SELECT a.handle FROM actors a WHERE a.workspace_id=n.workspace_id AND a.id=n.author_id))
             FROM contact_notes n WHERE n.workspace_id=$1 ORDER BY n.created_at,n.id",
        )
        .await
    }
    async fn text(&self) -> Vec<String> {
        self.texts("SELECT text FROM contact_notes WHERE workspace_id=$1 ORDER BY created_at,id")
            .await
    }
}

/// As the API of Resend tells a mail.
fn mail(from: &str, to: &str, cc: &str, subject: &str, text: &str) -> Value {
    let listed = |header: &str| -> Vec<String> {
        header
            .split(',')
            .map(|a| a.trim())
            .filter(|a| !a.is_empty())
            .map(|a| a.rsplit('<').next().unwrap().trim_end_matches('>').into())
            .collect()
    };
    json!({"from": listed(from)[0], "to": listed(to), "cc": listed(cc), "subject": subject,
        "text": text, "html": null, "message_id": format!("<{}@example.test>", Id::new_v4()),
        "headers": {"from": from, "to": to, "cc": cc},
        "authentication": {"spf": "pass", "dkim": "pass", "dmarc": "pass"},
        "attachments": []})
}
fn offer() -> Value {
    mail(
        "Mara <mara@example.test>",
        "Ada Lane <ada@example.com>, Jon <jon@example.test>",
        "bo@example.com",
        "Offer",
        "Here it is.\n\n-- \nMara",
    )
}

#[tokio::test]
async fn a_delivery_has_to_be_signed_and_fresh() {
    let post = Post::new().await;
    let other = format!("whsec_{}", STANDARD.encode([8u8; 32]));
    post.delivery(&offer(), 0, &other).await.is(401);
    post.delivery(&offer(), 400, &webhook_secret())
        .await
        .is(401);
    post.delivery(&offer(), -400, &webhook_secret())
        .await
        .is(401);
    assert!(post.contacts().await.is_empty() && post.notes().await.is_empty());
    // A server that is not set up for mail takes none.
    let bare = post.lab.restarted(
        Core::new(post.lab.core.pool.clone(), None),
        ServerConfig::default(),
    );
    bare.post_json("/hooks/mail/resend", json!({}))
        .await
        .is(503);
}

#[tokio::test]
async fn a_mail_of_a_member_lands_on_its_people_once() {
    let post = Post::new().await;
    let offer = offer();
    assert_eq!(post.deliver(&offer).await, "filed");
    assert_eq!(post.deliver(&offer).await, "duplicate");
    // The colleague and the sender are no contacts.
    assert_eq!(post.contacts().await, ["ada@example.com", "bo@example.com"]);
    let names = post
        .texts("SELECT name FROM contacts WHERE workspace_id=$1 ORDER BY 1")
        .await;
    assert_eq!(names, ["Ada Lane", "bo"]);
    assert_eq!(
        post.notes().await,
        [
            "email|out|mara@example.test|ada@example.com,jon@example.test,bo@example.com|Offer|ada@example.com,bo@example.com|mara"
        ]
    );
    assert_eq!(post.text().await, ["Here it is."]);
    // The company of their domain.
    let companies = post
        .texts("SELECT domain FROM companies WHERE workspace_id=$1")
        .await;
    assert_eq!(companies, ["example.com"]);
    // The identity it wrote with is gone again.
    let open = post
        .texts("SELECT client_id FROM connections WHERE workspace_id=$1 AND client_id='zack-mail' AND revoked_at IS NULL")
        .await;
    assert!(open.is_empty());
    // Attachments are named, not kept, and the next mail finds the same people.
    let mut more = mail(
        "mara@example.test",
        "ADA@example.com",
        "",
        "Again",
        "See the file.",
    );
    more["attachments"] = json!([
        {"filename": "offer.pdf", "content_disposition": "attachment"},
        {"filename": "logo.png", "content_disposition": "inline"}
    ]);
    assert_eq!(post.deliver(&more).await, "filed");
    assert_eq!(post.contacts().await.len(), 2);
    assert_eq!(post.text().await[1], "See the file.\n\n📎 offer.pdf");
}

#[tokio::test]
async fn only_a_proven_member_counts() {
    let post = Post::new().await;
    let stranger = mail("sam@stranger.test", "ada@example.com", "", "Hi", "Hi");
    assert_eq!(post.deliver(&stranger).await, "ignored");
    for authentication in [
        json!({"spf": "pass", "dkim": "gray", "dmarc": "gray"}),
        json!({"spf": "pass", "dkim": "fail", "dmarc": "fail"}),
        json!(null),
    ] {
        let mut forged = offer();
        forged["authentication"] = authentication;
        assert_eq!(post.deliver(&forged).await, "ignored", "{forged}");
    }
    // Nobody outside, so nothing to file it on.
    let inside = mail("mara@example.test", "jon@example.test", "", "Lunch", "Now?");
    assert_eq!(post.deliver(&inside).await, "ignored");
    // Somebody who left counts no more.
    post.lab
        .exec("UPDATE actors SET enabled=false WHERE workspace_id=$1 AND handle='jon'")
        .await;
    let left = mail("jon@example.test", "ada@example.com", "", "Bye", "Bye");
    assert_eq!(post.deliver(&left).await, "ignored");
    assert!(post.contacts().await.is_empty() && post.notes().await.is_empty());
}

#[tokio::test]
async fn a_forwarded_mail_comes_in_from_whoever_wrote_it() {
    let post = Post::new().await;
    let text = "fyi\n\n---------- Forwarded message ---------\nFrom: Ada Lane <ada@example.com>\n\
                Subject: Question\nTo: Mara <mara@example.test>\n\nCan you call me?";
    let forward = mail(
        "mara@example.test",
        &post.address,
        "",
        "Fwd: Question",
        text,
    );
    assert_eq!(post.deliver(&forward).await, "filed");
    assert_eq!(
        post.notes().await,
        ["email|in|ada@example.com|mara@example.test|Question|ada@example.com|mara"]
    );
    assert_eq!(post.text().await, ["Can you call me?"]);
    // Without a readable header it is a note of the member, on whom it names and nobody new.
    let lost = mail(
        "mara@example.test",
        &post.address,
        "",
        "Fwd: Call",
        "ada@example.com and zed@example.com want a call.",
    );
    assert_eq!(post.deliver(&lost).await, "filed");
    assert_eq!(post.contacts().await, ["ada@example.com"]);
    assert_eq!(
        post.notes().await[1],
        "note|-|mara@example.test||Fwd: Call|ada@example.com|mara"
    );
}

#[tokio::test]
async fn a_private_contact_of_somebody_else_stays_theirs() {
    let post = Post::new().await;
    let (theirs, mine) = (Id::new_v4(), Id::new_v4());
    for (id, whose, address) in [
        (theirs, post.jon, "ada@example.com"),
        (mine, post.mara, "bo@example.com"),
    ] {
        sqlx::query(
            "INSERT INTO contacts(workspace_id,id,creator_id,name,email,stage,scope)
             VALUES($1,$2,$3,'Held alone',$4,'lead','private')",
        )
        .bind(post.lab.ws)
        .bind(id)
        .bind(whose)
        .bind(address)
        .execute(&post.lab.pool)
        .await
        .unwrap();
    }
    assert_eq!(post.deliver(&offer()).await, "filed");
    let about: Vec<Id> = sqlx::query_scalar(
        "SELECT unnest(contacts) FROM contact_notes WHERE workspace_id=$1 AND author_id=$2",
    )
    .bind(post.lab.ws)
    .bind(post.mara)
    .fetch_all(&post.lab.pool)
    .await
    .unwrap();
    assert!(
        about.len() == 2 && about.contains(&mine) && !about.contains(&theirs),
        "{about:?}"
    );
}

#[tokio::test]
async fn nothing_lands_without_the_crm_or_on_an_old_address() {
    let post = Post::new().await;
    post.lab
        .exec("INSERT INTO workspace_parts(workspace_id,id,off) VALUES($1,$1,'{contacts}')")
        .await;
    assert_eq!(post.deliver(&offer()).await, "ignored");
    post.lab
        .exec("UPDATE workspace_parts SET off='{}' WHERE workspace_id=$1")
        .await;
    post.new_address().await;
    assert_eq!(post.deliver(&offer()).await, "ignored", "the old address");
    assert!(post.contacts().await.is_empty());
}

#[tokio::test]
async fn the_settings_say_where_mail_goes_and_a_new_address_ends_the_old() {
    let post = Post::new().await;
    assert_eq!(post.settings().await["mail"], post.address.as_str());

    let saved = post.new_address().await;
    let now = saved["data"]["settings"]["mail"].as_str().unwrap();
    assert!(
        now != post.address && now.ends_with("@in.example.test"),
        "{now}"
    );
    assert_eq!(post.settings().await["mail"], now);
    // Undo does not bring back an address that was thrown away.
    let undo = json!({"event_id": saved["event_id"]});
    let refused = post.lab.browser_op(&post.cookie, "event.undo", &undo).await;
    assert!(!refused.status.is_success(), "{}", refused.json());
    assert_eq!(post.settings().await["mail"], now);

    // A server that cannot receive mail any more shows none, and every computer hears of it.
    let rev = post.settings().await["rev"].clone();
    let mut without = Core::new(post.lab.core.pool.clone(), Some(root()));
    without.public_origin = ORIGIN.into();
    assert_eq!(mail::address(&without, post.lab.ws).await.unwrap(), None);
    let stored = "SELECT count(*) FROM mail_boxes WHERE workspace_id=$1 AND address IS NULL";
    assert_eq!(post.lab.count(stored).await, 1);
    let bumped = format!(
        "SELECT count(*) FROM crm_settings WHERE workspace_id=$1 AND rev>{}",
        rev.as_str().unwrap()
    );
    assert_eq!(post.lab.count(&bumped).await, 1);
    // With the domain back, it is the same address again.
    assert_eq!(post.settings().await["mail"], now);
}

#[tokio::test]
async fn a_colleague_without_an_account_is_no_customer() {
    let post = Post::new().await;
    let inside = mail("mara@example.test", "lea@example.test", "", "Pay", "Now?");
    assert_eq!(post.deliver(&inside).await, "ignored");
    let to = "Ada <ada@example.com>, Lea <lea@example.test>";
    let both = mail("mara@example.test", to, "sales@example.test", "Hi", "Hi");
    assert_eq!(post.deliver(&both).await, "filed");
    assert_eq!(post.contacts().await, ["ada@example.com"]);
    let companies = "SELECT domain FROM companies WHERE workspace_id=$1";
    assert_eq!(post.texts(companies).await, ["example.com"]);
    // A colleague's mail that is filed later went out from the team as well.
    let text = "From: Lea <lea@example.test>\nTo: Bo <bo@example.com>\nSubject: Offer\n\nHere.";
    let later = mail("mara@example.test", &post.address, "", "Fwd: Offer", text);
    assert_eq!(post.deliver(&later).await, "filed");
    assert_eq!(
        post.notes().await[1],
        "email|out|lea@example.test|bo@example.com|Offer|bo@example.com|mara"
    );
    // At a mail provider everybody is a stranger, also beside a member who is there.
    post.lab
        .exec("UPDATE actors SET verified_email='mara@gmail.com' WHERE workspace_id=$1 AND handle='mara'")
        .await;
    let home = mail("mara@gmail.com", "cy@gmail.com", "", "Hi", "Hi");
    assert_eq!(post.deliver(&home).await, "filed");
    assert!(post.contacts().await.contains(&"cy@gmail.com".into()));
}

#[tokio::test]
async fn a_mail_that_is_filed_later_keeps_its_day() {
    let post = Post::new().await;
    let at = "SELECT to_char(at AT TIME ZONE 'UTC','YYYY-MM-DD HH24:MI') FROM contact_notes WHERE workspace_id=$1 ORDER BY created_at,id";
    let heard = "SELECT to_char(contacted_at AT TIME ZONE 'UTC','YYYY-MM-DD') FROM contacts WHERE workspace_id=$1 ORDER BY email";
    let mut late = mail("mara@example.test", "ada@example.com", "", "Hi", "Hi");
    late["headers"]["date"] = json!("Mon, 02 Mar 2026 09:00:00 +0100");
    assert_eq!(post.deliver(&late).await, "filed");
    assert_eq!(post.texts(at).await, ["2026-03-02 08:00"]);
    let text = "---------- Forwarded message ---------\nFrom: Mara <mara@example.test>\n\
                Date: Tue, Mar 3, 2026 at 4:30 PM\nSubject: Offer\nTo: Bo <bo@example.com>\n\nHere.";
    let mut own = mail("mara@example.test", &post.address, "", "Fwd: Offer", text);
    own["headers"]["date"] = json!("Fri, 13 Mar 2026 09:00:00 +0100");
    assert_eq!(post.deliver(&own).await, "filed");
    assert_eq!(post.texts(at).await[1], "2026-03-03 15:30");
    assert_eq!(post.texts(heard).await, ["2026-03-02", "2026-03-03"]);
}

#[tokio::test]
async fn a_forward_inside_a_forward_belongs_to_the_outer_one() {
    let post = Post::new().await;
    let inner = "---------- Forwarded message ---------\nFrom: Bo <bo@example.com>\n\
                 Date: Mon, Mar 2, 2026 at 9:00 AM\nSubject: Old\nTo: ada@example.com\n\nBo's words.";
    let text = format!(
        "________________________________\nFrom: Ada Lane <ada@example.com>\n\
         Sent: Tuesday, March 3, 2026 9:00 AM\nTo: Mara <mara@example.test>\nSubject: Fwd: Old\n\n\
         Ada's words.\n\n{inner}"
    );
    let forward = mail(
        "mara@example.test",
        &post.address,
        "",
        "FW: Fwd: Old",
        &text,
    );
    assert_eq!(post.deliver(&forward).await, "filed");
    assert_eq!(post.contacts().await, ["ada@example.com"]);
    let told = post.text().await;
    assert!(told[0].starts_with("Ada's words."), "{told:?}");
    // An answer to such a mail is an answer, and its history goes like any other.
    let quoted = inner.replace('\n', "\n> ");
    let answer = format!(
        "Thanks.\n\nOn Tue, Mar 3, 2026 at 9:00 AM Ada Lane <ada@example.com> wrote:\n> {quoted}"
    );
    let answer = mail(
        "mara@example.test",
        "ada@example.com",
        "",
        "Re: Old",
        &answer,
    );
    assert_eq!(post.deliver(&answer).await, "filed");
    assert_eq!(post.text().await[1], "Thanks.");
}

#[tokio::test]
async fn a_private_person_does_not_hide_the_mail_from_the_team() {
    let post = Post::new().await;
    sqlx::query(
        "INSERT INTO contacts(workspace_id,id,creator_id,name,email,stage,scope)
         VALUES($1,$2,$3,'Bo','bo@example.com','lead','private')",
    )
    .bind(post.lab.ws)
    .bind(Id::new_v4())
    .bind(post.mara)
    .execute(&post.lab.pool)
    .await
    .unwrap();
    assert_eq!(post.deliver(&offer()).await, "filed");
    let mut notes = post.notes().await;
    notes.sort();
    // The one of the team does not say who else got it.
    assert_eq!(
        notes,
        [
            "email|out|mara@example.test|ada@example.com,jon@example.test,bo@example.com|Offer|bo@example.com|mara",
            "email|out|mara@example.test|ada@example.com,jon@example.test|Offer|ada@example.com|mara",
        ]
    );
    let heard =
        "SELECT email FROM contacts WHERE workspace_id=$1 AND contacted_at IS NOT NULL ORDER BY 1";
    assert_eq!(
        post.texts(heard).await,
        ["ada@example.com", "bo@example.com"]
    );
    // A mail to nobody but them is answered like any other, and Jon learns nothing of it.
    let hush = mail("mara@example.test", "bo@example.com", "", "Hush", "Hush");
    let answer = post.delivery(&hush, 0, &webhook_secret()).await.is(200);
    assert_eq!(answer.json(), json!({"status": "filed"}));
    let jons = post.lab.sign_in("jon@example.test").await;
    for (op, input) in [
        ("contact.list", json!({"text": "bo@"})),
        (
            "contact.list",
            json!({"rules": [{"field": "contacted", "is": "filled"}], "text": "Bo"}),
        ),
        ("company.list", json!({"text": "Bo"})),
        ("deal.list", json!({})),
        ("search", json!({"query": "Hush"})),
        ("search", json!({"query": "bo@example.com"})),
    ] {
        let seen = post.lab.browser_op(&jons, op, &input).await.is(200);
        assert!(
            !seen.body.contains("Hush") && !seen.body.contains("bo@"),
            "{op}: {}",
            seen.body
        );
    }
}

#[tokio::test]
async fn what_can_never_be_filed_is_not_asked_for_again() {
    let post = Post::new().await;
    let nul = mail("mara@example.test", "ada@example.com", "", "Hi", "a\0b");
    assert_eq!(post.deliver(&nul).await, "filed");
    assert_eq!(post.text().await, ["ab"]);
}

/// What the provider tells of a mail can be longer than anybody reads at once.
#[tokio::test]
async fn a_mail_that_is_too_large_keeps_what_there_is() {
    let post = Post::new().await;
    let sent = |subject: &str, text: &str, html: String| {
        let mut sent = mail("mara@example.test", "ada@example.com", "", subject, text);
        sent["html"] = html.into();
        sent
    };
    let style = format!(
        "<style>{}</style>",
        "p{color:#ffaa00}\u{e4}\"\n".repeat(700_000)
    );
    let long = format!("<p>We accept.</p>{style}<p>Lost</p>");
    for (mail, wanted) in [
        // The provider tells the text behind the page.
        (sent("Plain", "We accept.", style.clone()), "We accept."),
        (sent("Page", "", long), "We accept.\n\n"),
        (sent("Neither", "", style), ""),
    ] {
        assert_eq!(post.deliver(&mail).await, "filed");
        let told = post.text().await.pop().unwrap();
        let subject = mail["subject"].as_str().unwrap();
        match subject {
            "Plain" => assert_eq!(told, wanted),
            _ => assert_eq!(told, format!("{wanted}{TOO_LONG}"), "{subject}"),
        }
        let note = post.notes().await.pop().unwrap();
        let wanted = format!("email|out|mara@example.test|ada@example.com|{subject}|");
        assert!(note.starts_with(&wanted), "{note}");
    }
    // A text beyond every limit begins like it does, and says that it goes on.
    let endless = sent("Endless", &"We \u{1f600}".repeat(3_000_000), String::new());
    assert_eq!(post.deliver(&endless).await, "filed");
    let told = post.text().await.pop().unwrap();
    assert_eq!(told.chars().count(), 20_000);
    assert!(told.starts_with("We \u{1f600}We") && told.ends_with('…'));
    // Whoever reads German reads that in German.
    post.lab
        .exec("UPDATE actors SET digest_language='de' WHERE workspace_id=$1 AND handle='mara'")
        .await;
    let page = format!("<style>{}</style>", "p{}".repeat(4_000_000));
    assert_eq!(post.deliver(&sent("Hallo", "", page)).await, "filed");
    let told = post.text().await.pop().unwrap();
    assert!(told.contains("zu lang"), "{told}");
}
const TOO_LONG: &str = "The text of this mail was too long to keep all of it.";

/// Fifty people is what a note can be about. The note still says who got the mail.
#[tokio::test]
async fn a_mail_to_many_says_who_got_it() {
    let post = Post::new().await;
    let to = |n: usize| -> String {
        let all: Vec<_> = (0..n).map(|n| format!("p{n:03}@example.com")).collect();
        all.join(",")
    };
    let mail = |n: usize, id: &str| mail("mara@example.test", &to(n), "", id, "Hello");
    assert_eq!(post.deliver(&mail(51, "Few")).await, "filed");
    assert_eq!(post.contacts().await.len(), 50);
    let told = "SELECT cardinality(contacts)||' of '||cardinality(receivers)||': '||text FROM contact_notes WHERE workspace_id=$1 ORDER BY created_at,id";
    assert_eq!(post.texts(told).await, ["50 of 51: Hello"]);
    assert_eq!(post.deliver(&mail(103, "Many")).await, "filed");
    assert_eq!(
        post.texts(told).await[1],
        "50 of 100: Hello\n\nMore receivers who are not shown here: 3."
    );
}

#[tokio::test]
async fn a_forward_without_a_blank_line_keeps_its_text() {
    let post = Post::new().await;
    let header = "---------- Forwarded message ---------\nFrom: Ada Lane <ada@example.com>\n\
                  Date: Mon, Mar 2, 2026 at 9:00 AM\nSubject: Offer\nTo: Mara <mara@example.test>";
    let forward = |text: String| mail("mara@example.test", &post.address, "", "Fwd: Offer", &text);
    // With nothing left in the forward itself, the whole mail is the text.
    let whole = [
        format!("They accept.\n\n{header}"),
        format!("{header}\nContact me at <bill@example.org>"),
    ];
    for (text, wanted) in [
        (format!("{header}\nWe accept."), "We accept."),
        (format!("{}\n", whole[0]), &whole[0]),
        (whole[1].clone(), &whole[1]),
    ] {
        assert_eq!(post.deliver(&forward(text)).await, "filed");
        assert_eq!(post.text().await.pop().unwrap(), wanted);
        assert_eq!(
            post.notes().await.pop().unwrap(),
            "email|in|ada@example.com|mara@example.test|Offer|ada@example.com|mara"
        );
    }
}

#[tokio::test]
async fn a_name_that_was_only_guessed_is_nobodys_word() {
    let post = Post::new().await;
    assert_eq!(post.deliver(&offer()).await, "filed");
    let hand = "SELECT name||':'||('name'=ANY(by_hand))::text FROM contacts WHERE workspace_id=$1 ORDER BY name";
    assert_eq!(post.texts(hand).await, ["Ada Lane:true", "bo:false"]);
}
