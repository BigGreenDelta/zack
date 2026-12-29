//! The customers on the phone: what a salesperson does between two visits, and what nobody else may.
use super::*;

/// The team of one salesperson, with a company, a person there and a deal.
struct Round {
    lab: Lab,
    mara: Id,
    email: String,
    cookie: String,
    company: Id,
    anna: Id,
    deal: Id,
}

/// One write of the signed-in person, as the app would send it.
async fn put(lab: &Lab, cookie: &str, op: &str, input: Value) -> Value {
    lab.browser_op(cookie, op, &input).await.is(200).json()["data"].clone()
}
async fn read(lab: &Lab, cookie: &str, op: &str, input: Value) -> Value {
    lab.browser_op(cookie, op, &input).await.is(200).json()["data"].clone()
}

impl Round {
    async fn new() -> Self {
        let lab = Lab::new().await;
        let (mara, email) = lab.human("mara", "owner").await;
        let cookie = lab.sign_in(&email).await;
        let (company, anna, deal) = (Id::new_v4(), Id::new_v4(), Id::new_v4());
        put(
            &lab,
            &cookie,
            "company.save",
            json!({"id":company,"expected":"0","name":"Nordwind Optik","city":"Kiel",
                   "phone":"+49 431 55 20","domain":"nordwind.example"}),
        )
        .await;
        put(
            &lab,
            &cookie,
            "contact.save",
            json!({"id":anna,"expected":"0","name":"Anna Berger","role":"Owner",
                   "email":"anna@nordwind.example","phone":"+49 (170) 123-45 67",
                   "companies":[company],"owner":mara}),
        )
        .await;
        put(
            &lab,
            &cookie,
            "deal.save",
            json!({"id":deal,"expected":"0","name":"New till for two shops","cents":1_250_000,
                   "currency":"EUR","companies":[company],"contacts":[anna],"owner":mara}),
        )
        .await;
        Self {
            lab,
            mara,
            email,
            cookie,
            company,
            anna,
            deal,
        }
    }
    async fn page(&self, path: &str) -> Res {
        let page = self.lab.get(path, &self.cookie).await.is(200);
        check_page(path, &page);
        page
    }
    fn anna_path(&self) -> String {
        format!("/crm/contact/{}", self.anna)
    }
    /// Fills in the form of a page as it came.
    async fn press(&self, path: &str, fields: &[(&str, &str)]) -> Res {
        let csrf = self.page(path).await.hidden("csrf");
        let mut all = vec![("csrf", csrf.as_str())];
        all.extend_from_slice(fields);
        self.lab.submit(path, &self.cookie, &all).await
    }
    async fn notes(&self) -> Vec<Value> {
        let found = read(
            &self.lab,
            &self.cookie,
            "note.list",
            json!({"contact":self.anna}),
        )
        .await;
        found["items"].as_array().unwrap().clone()
    }
    async fn issues(&self) -> Vec<Value> {
        let found = read(&self.lab, &self.cookie, "issue.list", json!({})).await;
        found["items"].as_array().unwrap().clone()
    }
    async fn writes(&self) -> i64 {
        self.lab
            .count(
                "SELECT count(*) FROM audit_events WHERE workspace_id=$1 AND op IN
                 ('note.save','issue.create','issue.transition','deal.save')",
            )
            .await
    }
    async fn today(&self, ahead: i64) -> String {
        sqlx::query_scalar("SELECT ((now() AT TIME ZONE 'UTC')::date+$1::int)::text")
            .bind(ahead)
            .fetch_one(&self.lab.pool)
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn the_start_page_leads_to_one_list_that_finds_and_rings() {
    let round = Round::new().await;
    let start = round.lab.get("/", &round.cookie).await.is(200).body;
    assert!(start.contains("<a href=\"/crm\">Customers</a>"), "{start}");
    let contacts = round.page("/crm").await.body;
    assert!(contacts.contains("Anna Berger"));
    assert!(contacts.contains("href=\"tel:+491701234567\""));
    assert!(contacts.contains(&format!("href=\"/crm/contact/{}\"", round.anna)));
    let companies = round.page("/crm?show=companies").await.body;
    assert!(companies.contains("Nordwind Optik") && companies.contains("Kiel"));
    assert!(companies.contains("href=\"tel:+494315520\""));
    let deals = round.page("/crm?show=deals").await.body;
    assert!(deals.contains("New till for two shops") && deals.contains("12,500\u{a0}EUR"));
    assert!(deals.contains("Nordwind Optik · Appointment"));
    for (path, there, gone) in [
        ("/crm?q=berger", "Anna Berger", "Nothing found"),
        ("/crm?q=zebra", "Nothing found", "Anna Berger"),
        (
            "/crm?show=companies&q=nordwind",
            "Nordwind Optik",
            "Nothing found",
        ),
        ("/crm?show=deals&q=zebra", "Nothing found", "New till"),
    ] {
        let body = round.page(path).await.body;
        assert!(body.contains(there) && !body.contains(gone), "{path}");
    }
    // Markup that somebody typed stays text.
    let odd = round.page("/crm?q=%22%3E%3Cscript%3E").await.body;
    assert!(odd.contains("&quot;&gt;&lt;script&gt;"));
}

#[tokio::test]
async fn a_call_and_the_next_step_are_one_form() {
    let round = Round::new().await;
    let path = round.anna_path();
    let page = round.page(&path).await.body;
    assert!(page.contains("href=\"tel:+491701234567\""));
    assert!(page.contains("href=\"mailto:anna@nordwind.example\""));
    assert!(page.contains("Nordwind Optik"));
    assert!(page.contains("name=\"kind\" value=\"call\" checked"));
    let csrf = round.page(&path).await.hidden("csrf");
    let fields = [
        ("csrf", csrf.as_str()),
        ("action", "log"),
        ("kind", "call"),
        ("outcome", "connected"),
        ("text", "Wants the offer for two tills.\r\nBudget is fine."),
        ("then", "Send the offer"),
        ("due", "1"),
    ];
    let done = round
        .lab
        .submit(&path, &round.cookie, &fields)
        .await
        .is(303);
    assert_eq!(done.header("location"), format!("{path}?ok=saved"));
    let notes = round.notes().await;
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0]["kind"], "call");
    assert_eq!(notes[0]["outcome"], "connected");
    assert_eq!(notes[0]["direction"], "out");
    assert_eq!(
        notes[0]["text"],
        "Wants the offer for two tills.\nBudget is fine."
    );
    // With the person also their company and the open deal, as in the app.
    assert_eq!(notes[0]["about"]["companies"], json!([round.company]));
    assert_eq!(notes[0]["about"]["deals"], json!([round.deal]));
    let tasks = round.issues().await;
    assert_eq!(tasks.len(), 1);
    let task = &tasks[0];
    assert_eq!(task["title"], "Send the offer");
    assert_eq!(task["task"], "todo");
    assert_eq!(task["due_on"], round.today(1).await);
    assert_eq!(task["assignee"], json!(round.mara));
    assert_eq!(task["about"]["contacts"], json!([round.anna]));
    assert_eq!(task["about"]["companies"], json!([round.company]));
    assert_eq!(task["about"]["deals"], json!([round.deal]));
    // The same form again is the same write.
    round
        .lab
        .submit(&path, &round.cookie, &fields)
        .await
        .is(303);
    assert_eq!(
        (round.notes().await.len(), round.issues().await.len()),
        (1, 1)
    );

    let page = round.page(&format!("{path}?ok=saved")).await.body;
    assert!(page.contains("Saved."));
    assert!(page.contains("Call</b> · Reached") && page.contains("Budget is fine."));
    // What comes next is an ordinary issue, finished on its own page.
    let issue = format!("/issues/{}", task["id"].as_str().unwrap());
    assert!(page.contains("Coming up") && page.contains(&format!("href=\"{issue}\"")));
    let issue = round.lab.get(&issue, &round.cookie).await.is(200).body;
    assert!(issue.contains("Send the offer") && issue.contains("Mark as done"));
}

#[tokio::test]
async fn a_step_alone_and_a_note_alone() {
    let round = Round::new().await;
    let path = round.anna_path();
    // Only a day: the issue says whom to call.
    round
        .press(&path, &[("action", "log"), ("kind", "call"), ("due", "7")])
        .await
        .is(303);
    assert!(round.notes().await.is_empty());
    let first = round.issues().await[0].clone();
    assert_eq!(first["title"], "Call Anna Berger");
    assert_eq!(first["task"], "call");
    assert_eq!(first["due_on"], round.today(7).await);
    // A call that only has a result, and a day said in the line.
    let fields = [
        ("action", "log"),
        ("kind", "call"),
        ("outcome", "no_answer"),
        ("then", "Try again friday"),
    ];
    round.press(&path, &fields).await.is(303);
    let notes = round.notes().await;
    assert_eq!(notes[0]["outcome"], "no_answer");
    assert_eq!(notes[0]["title"], "Call");
    let issues = round.issues().await;
    let again = issues.iter().find(|i| i["title"] == "Try again").unwrap();
    // A new issue starts where every new issue does, as in the app.
    assert_eq!(again["status"], "triage");
    assert!(again["due_on"].is_string());
    // A note alone, then a step with a day typed in the form.
    let fields = [
        ("action", "log"),
        ("kind", "note"),
        ("text", "Moves in May."),
    ];
    round.press(&path, &fields).await.is(303);
    assert_eq!(round.notes().await.len(), 2);
    let fields = [
        ("action", "log"),
        ("kind", "note"),
        ("then", "Visit"),
        ("day", "2031-03-04"),
    ];
    round.press(&path, &fields).await.is(303);
    let issues = round.issues().await;
    let visit = issues.iter().find(|i| i["title"] == "Visit").unwrap();
    assert_eq!(visit["due_on"], "2031-03-04");
    // Nothing said and nothing planned writes nothing, and says so with the form again.
    let before = round.writes().await;
    let page = round
        .press(&path, &[("action", "log"), ("kind", "call")])
        .await
        .is(400);
    assert!(page.body.contains("Write what was said"));
    let long = "x".repeat(4001);
    let page = round
        .press(&path, &[("action", "log"), ("text", &long)])
        .await
        .is(413);
    assert!(page.body.contains(&long), "what was typed comes back");
    assert_eq!(round.writes().await, before);
}

#[tokio::test]
async fn a_deal_rings_its_people() {
    let round = Round::new().await;
    let path = format!("/crm/deal/{}", round.deal);
    let page = round.page(&path).await.body;
    assert!(page.contains("12,500\u{a0}EUR") && page.contains("Appointment"));
    // A deal has no number: its person stands ready above the form, and a call is a call to them.
    assert!(page.find("href=\"tel:+491701234567\"").unwrap() < page.find("<textarea").unwrap());
    assert!(page.contains("name=\"kind\" value=\"call\" checked"));
    round
        .press(&path, &[("action", "log"), ("kind", "call"), ("due", "1")])
        .await
        .is(303);
    assert_eq!(round.issues().await[0]["title"], "Call Anna Berger");
    // The company has a number of its own: its people follow the history.
    let company = round.page(&format!("/crm/company/{}", round.company)).await;
    assert!(company.body.contains("href=\"tel:+494315520\""));
    let history = company.body.find("id=\"history\"").unwrap();
    let person = format!("href=\"/crm/contact/{}\"", round.anna);
    assert!(company.body.find(&person).unwrap() > history);
}

#[tokio::test]
async fn somebody_elses_private_customer_is_nowhere() {
    let round = Round::new().await;
    let lab = &round.lab;
    let (_, email) = lab.human("noor", "member").await;
    let theirs = lab.sign_in(&email).await;
    let secret = Id::new_v4();
    put(
        lab,
        &theirs,
        "contact.save",
        json!({"id":secret,"expected":"0","name":"NOORSECRET Person","phone":"+49 1111",
               "scope":"private"}),
    )
    .await;
    let path = format!("/crm/contact/{secret}");
    for cookie in [&round.cookie] {
        lab.get(&path, cookie).await.is(404);
        for list in ["/crm", "/crm?q=NOORSECRET"] {
            let body = lab.get(list, cookie).await.is(200).body;
            assert!(!body.contains("NOORSECRET Person"), "{list}");
        }
        // A form with a token of another page, sent to the hidden record.
        let csrf = round.page(&round.anna_path()).await.hidden("csrf");
        let fields = [("csrf", csrf.as_str()), ("action", "log"), ("text", "mine")];
        lab.submit(&path, cookie, &fields).await.is(404);
    }
    let theirs_page = lab.get(&path, &theirs).await.is(200);
    assert!(theirs_page.body.contains("NOORSECRET Person"));
    // What the owner writes about it stays with them.
    let csrf = theirs_page.hidden("csrf");
    let fields = [
        ("csrf", csrf.as_str()),
        ("action", "log"),
        ("kind", "call"),
        ("text", "NOORSECRET words"),
        ("then", "NOORSECRET step"),
    ];
    lab.submit(&path, &theirs, &fields).await.is(303);
    for list in ["/crm", "/find", "/", &round.anna_path()] {
        let body = lab.get(list, &round.cookie).await.is(200).body;
        assert!(!body.contains("NOORSECRET"), "{list}");
    }
    // Ids of something that was never there look the same.
    for path in [
        format!("/crm/contact/{}", Id::new_v4()),
        format!("/crm/company/{}", round.anna),
        "/crm/contact/nonsense".into(),
        format!("/crm/robot/{}", round.anna),
    ] {
        lab.get(&path, &round.cookie).await.is(404);
    }
}

#[tokio::test]
async fn switched_off_there_is_no_way_in() {
    let round = Round::new().await;
    let lab = &round.lab;
    let csrf = round.page(&round.anna_path()).await.hidden("csrf");
    lab.exec("INSERT INTO workspace_parts(workspace_id,id,off) VALUES($1,$1,ARRAY['contacts'])")
        .await;
    for path in [
        "/crm".to_owned(),
        "/crm?show=deals".to_owned(),
        round.anna_path(),
        format!("/crm/company/{}", round.company),
    ] {
        let page = lab.get(&path, &round.cookie).await.is(403);
        assert!(page.body.contains("Contacts are switched off"), "{path}");
        assert!(!page.body.contains("Anna Berger") && !page.body.contains("Nordwind"));
    }
    let inbox = lab.get("/", &round.cookie).await.is(200).body;
    assert!(!inbox.contains("href=\"/crm\""));
    let before = round.writes().await;
    let fields = [("csrf", csrf.as_str()), ("action", "log"), ("text", "x")];
    lab.submit(&round.anna_path(), &round.cookie, &fields)
        .await
        .is(403);
    assert_eq!(round.writes().await, before);
}

#[tokio::test]
async fn a_forged_form_writes_nothing_and_a_lost_sign_in_loses_nothing() {
    let round = Round::new().await;
    let lab = &round.lab;
    let path = round.anna_path();
    let csrf = round.page(&path).await.hidden("csrf");
    let start = round.writes().await;
    let page = lab
        .submit(
            &path,
            &round.cookie,
            &[("csrf", "AAAA"), ("action", "log"), ("text", "Kept words")],
        )
        .await
        .is(403);
    assert!(page.body.contains("Kept words"));
    // A token of another page is no token of this one.
    let other = round
        .page(&format!("/crm/deal/{}", round.deal))
        .await
        .hidden("csrf");
    lab.submit(
        &path,
        &round.cookie,
        &[("csrf", &other), ("action", "log"), ("text", "x")],
    )
    .await
    .is(403);
    // From another site.
    let body = format!("csrf={csrf}&action=log&text=x");
    let request = Request::post(&path)
        .header(header::CONTENT_TYPE, FORM)
        .header(header::COOKIE, &round.cookie)
        .header(header::ORIGIN, "https://evil.example")
        .header("sec-fetch-site", "cross-site");
    lab.send(request.body(Body::from(body)).unwrap())
        .await
        .is(403);
    assert_eq!(round.writes().await, start);
    // Signed out while writing: the words wait behind the sign-in.
    let me = round.mara.to_string();
    let typed = [
        ("by", me.as_str()),
        ("kind", "note"),
        ("text", "Said on the road"),
    ];
    let mut all = vec![("csrf", csrf.as_str()), ("action", "log")];
    all.extend(typed);
    let door = lab.submit(&path, "", &all).await;
    assert!(door.body.contains("Said on the road"), "{}", door.body);
    let (pre, csrf) = (door.cookie(), door.hidden("csrf"));
    let mut mail = vec![
        ("csrf", csrf.as_str()),
        ("action", "email"),
        ("email", round.email.as_str()),
    ];
    mail.extend(typed);
    let code = lab.submit(&path, &pre, &mail).await.is(200);
    let magic = keys::b64(&keys::random::<32>());
    lab.plant(&json!(code.hidden("challenge")), &magic).await;
    let csrf = code.hidden("csrf");
    let mut press = vec![
        ("csrf", csrf.as_str()),
        ("action", "verify"),
        ("magic", &magic),
    ];
    press.extend(typed);
    let back = lab.submit(&path, &pre, &press).await.is(200);
    assert!(back.cookie().starts_with("zack_session="));
    assert!(back.body.contains("Said on the road"));
    assert_eq!(round.writes().await, start);
    // And somebody who is not signed in sees nothing of the customer.
    let door = lab.get(&path, "").await.is(200);
    assert!(!door.body.contains("Anna"));
}

/// The pages speak German to a German phone and keep far below their limit with much in them.
#[tokio::test]
async fn german_and_a_long_history_stay_within_a_page() {
    let round = Round::new().await;
    let lab = &round.lab;
    for n in 0..14 {
        put(
            lab,
            &round.cookie,
            "note.save",
            json!({"id":Id::new_v4(),"expected":"0","contact":round.anna,"kind":"note",
                   "text":format!("Entry {n} {}", "\"<&>".repeat(900))}),
        )
        .await;
    }
    let page = round.page(&round.anna_path()).await;
    assert!(page.body.contains("Show older") && page.body.contains("Entry 13"));
    let at = page.body.find("?before=").unwrap();
    let older = page.body[at..].split('#').next().unwrap().to_owned();
    let older = round.page(&format!("{}{older}", round.anna_path())).await;
    assert!(older.body.contains("Entry 0"), "{}", older.body.len());
    let german = async |path: String| {
        let request = Request::get(&path)
            .header(header::COOKIE, &round.cookie)
            .header(header::ACCEPT_LANGUAGE, "de-DE,de;q=0.9");
        let page = lab.send(request.body(Body::empty()).unwrap()).await.is(200);
        check_page(&path, &page);
        page.body
    };
    // A call somebody logged without words in English has no English word left over.
    put(
        lab,
        &round.cookie,
        "note.save",
        json!({"id":Id::new_v4(),"expected":"0","contact":round.anna,"kind":"call","title":"Call"}),
    )
    .await;
    let body = german(round.anna_path()).await;
    assert!(!body.contains("<b>Call</b>"));
    for word in [
        "Anrufen",
        "Was wurde gesagt?",
        "Nächster Schritt",
        "Morgen",
        "Verlauf",
    ] {
        assert!(body.contains(word), "{word}");
    }
    let body = german("/crm?show=deals".into()).await;
    assert!(body.contains("12.500\u{a0}EUR") && body.contains("Deals suchen"));
}
