//! Customers as an agent meets them: only what the texts say, and nothing that is filed where nobody
//! looks. Everybody here is invented.
use super::*;

struct Desk {
    lab: Lab,
    mara: Id,
    cookie: String,
    agent: Device,
    firm: Id,
    anna: Id,
    deal: Id,
}
impl Desk {
    async fn new() -> Self {
        let lab = Lab::new().await;
        let (mara, cookie) = lab.owner().await;
        let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
        let (firm, anna, deal) = (Id::new_v4(), Id::new_v4(), Id::new_v4());
        for (op, new) in [
            (
                "company.save",
                json!({"id":firm,"expected":"0","name":"Nordwind Optik GmbH"}),
            ),
            (
                "contact.save",
                json!({"id":anna,"expected":"0","name":"Anna Berger","companies":[firm]}),
            ),
            (
                "deal.save",
                json!({"id":deal,"expected":"0","name":"New till","companies":[firm]}),
            ),
        ] {
            lab.browser_op(&cookie, op, &new).await.is(200);
        }
        Self {
            lab,
            mara,
            cookie,
            agent,
            firm,
            anna,
            deal,
        }
    }
    /// One call of the agent over MCP, as `data` or as the error.
    async fn call(&self, op: &str, input: Value) -> Result<Value, Value> {
        let read = zack_proto::operation(op).unwrap().kind == zack_proto::Kind::Read;
        let mut call = json!({"op":op,"input":input});
        if !read {
            call["idempotency_key"] = json!(format!("desk-{}", Id::new_v4()));
        }
        let tool = if read { "zack_read" } else { "zack_write" };
        let (mut said, error) = self.agent.tool_full(&self.lab, "/mcp", tool, call).await;
        match error {
            true => Err(said["error"].take()),
            false => Ok(said["data"].take()),
        }
    }
    async fn ok(&self, op: &str, input: Value) -> Value {
        let answer = self.call(op, input.clone()).await;
        answer.unwrap_or_else(|e| panic!("{op} {input}: {e}"))
    }
    /// The whole refusal.
    async fn no(&self, op: &str, input: Value) -> String {
        match self.call(op, input.clone()).await {
            Err(error) => format!("{} {}", text(&error["message"]), text(&error["next_step"])),
            Ok(data) => panic!("{op} {input} was accepted: {data}"),
        }
    }
    async fn stages(&self) -> Vec<Value> {
        let setup = self.ok("crm.setup", json!({"of":"deal"})).await;
        setup["pipelines"][0]["stages"].as_array().unwrap().clone()
    }
}
fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

/// The stage and the next step that a contact had in 1.0 are of no use beside the real ones.
#[tokio::test]
async fn an_old_field_is_refused_with_the_call_that_does_it_now() {
    let desk = Desk::new().await;
    let (anna, deal) = (desk.anna, desk.deal);
    let issue = Id::new_v4();
    for (op, input, instead) in [
        (
            "contact.save",
            json!({"id":anna,"expected":"1","stage":"offer"}),
            "deal.save",
        ),
        (
            "contact.save",
            json!({"id":anna,"expected":"1","stage":"Angebot"}),
            "deal.save",
        ),
        (
            "contact.save",
            json!({"id":anna,"expected":"1","next_step":"Call","next_on":"2027-01-08"}),
            "issue.create",
        ),
        (
            "contact.save",
            json!({"id":anna,"expected":"1","next":issue}),
            "issue.create",
        ),
        (
            "deal.save",
            json!({"id":deal,"expected":"1","next":"Call"}),
            "issue.create",
        ),
        ("contact.list", json!({"stage":"offer"}), "deal.list"),
        ("deal.list", json!({"quiet_days":14}), "company.list"),
    ] {
        let said = desk.no(op, input.clone()).await;
        assert!(
            said.contains(instead) && said.len() < 200,
            "{op} {input}: {said}"
        );
        // Nor does its input name them, and a person's own newer program hears the same.
        let shape = desk.ok("ops", json!({"name":op})).await;
        let fields = shape["input"]["properties"].as_object().unwrap();
        for name in ["stage", "next", "next_step", "next_on", "quiet_days"] {
            let sent = input.get(name).is_some();
            assert!(!(sent && fields.contains_key(name)), "{op} {name}");
        }
        let person = desk.lab.browser_op(&desk.cookie, op, &input).await;
        let said = person.is(400).json()["error"].to_string();
        assert!(said.contains(instead), "{said}");
    }
    let list = desk.ok("contact.list", json!({})).await;
    let saved = json!({"id":anna,"expected":"1","role":"Owner"});
    let saved = desk.ok("contact.save", saved).await;
    for contact in [&list["items"][0]["contact"], &saved] {
        assert_eq!(contact["name"], "Anna Berger");
        for name in ["stage", "next", "next_step", "next_on"] {
            assert!(contact.get(name).is_none(), "{contact}");
        }
    }
}

/// A program of 1.0 knows nothing else.
#[tokio::test]
async fn a_program_of_the_first_version_may_still_send_them() {
    let desk = Desk::new().await;
    let lab = &desk.lab;
    let project = Id::new_v4();
    let new = json!({"id":project,"expected":"0","slug":"shops","name":"Shops","tier":"produkt","health":"unknown","archived":false});
    lab.browser_op(&desk.cookie, "project.save", &new)
        .await
        .is(200);
    let input = json!({"id":Id::new_v4(),"expected":"0","project":project,"name":"Ben",
        "stage":"offer","next_step":"Call"});
    let request = Request::post("/api/v1/op/contact.save")
        .header(header::COOKIE, &desk.cookie)
        .header(header::ORIGIN, "null")
        .header("sec-fetch-site", "same-origin")
        .header(header::CONTENT_TYPE, "application/json")
        .header(zack_proto::KNOWS, "contact-details")
        .header("idempotency-key", format!("old-{}", Id::new_v4()));
    let request = request.body(Body::from(input.to_string())).unwrap();
    let saved = lab.send(request).await.is(200).json()["data"].clone();
    assert_eq!(
        (&saved["stage"], &saved["next_step"]),
        (&json!("offer"), &json!("Call"))
    );
}

#[tokio::test]
async fn me_is_the_person_wherever_one_is_asked_for() {
    let desk = Desk::new().await;
    let mara = json!(desk.mara);
    let (task, ben) = (Id::new_v4(), Id::new_v4());
    let fields = json!({"title":"Call \"assignee\":\"me\"","assignee":"me","about":{"companies":[desk.firm]}});
    let new = json!({"id":task,"mode":"commit","fields":fields});
    desk.ok("issue.create", new).await;
    let made = desk.ok("issue.get", json!({"ref":task})).await;
    assert_eq!(made["assignee"], mara, "{made}");
    assert_eq!(made["title"], "Call \"assignee\":\"me\"");
    let mine = json!({"filter":{"assignees":["me"]}});
    assert_eq!(desk.ok("issue.list", mine).await["total_count"], 1);
    let patch = json!({"id":task,"expected":made["rev"],"patch":{"assignee":"me"}});
    desk.ok("issue.update", patch).await;
    let new = json!({"id":ben,"expected":"0","name":"me","owner":"me"});
    let made = desk.ok("contact.save", new).await;
    assert_eq!((&made["owner"], &made["name"]), (&mara, &json!("me")));
    let deal = json!({"id":desk.deal,"expected":"1","owner":"me"});
    assert_eq!(desk.ok("deal.save", deal).await["owner"], mara);
    for (op, count) in [("contact.list", 1), ("deal.list", 1), ("company.list", 0)] {
        let list = desk.ok(op, json!({"owner":"me"})).await;
        assert_eq!(list["total_count"], count, "{op}");
        let shape = desk.ok("ops", json!({"name":op})).await;
        let owner = shape["input"]["properties"]["owner"].to_string();
        assert!(owner.contains("`me`"), "{owner}");
    }
    let named = json!({"id":desk.firm,"expected":"1","labels":["me"]});
    desk.no("company.save", named).await;
    // The same for a person at the REST door.
    let mine = json!({"owner":"me"});
    let person = desk.lab.browser_op(&desk.cookie, "contact.list", &mine);
    assert_eq!(person.await.is(200).json()["data"]["total_count"], 1);
}

#[tokio::test]
async fn a_deal_moves_to_a_stage_by_its_name() {
    let desk = Desk::new().await;
    let stages = desk.stages().await;
    // Its own name is another one, and whoever is asked to move a customer knows only theirs.
    let contacts = json!({"id":desk.deal,"expected":"1","contacts":[desk.anna]});
    desk.lab
        .browser_op(&desk.cookie, "deal.save", &contacts)
        .await
        .is(200);
    for (text, count) in [
        ("nordwind", 1),
        ("berger optik till", 1),
        ("berger ostwind", 0),
    ] {
        let found = desk.ok("deal.list", json!({"text":text})).await;
        assert_eq!(found["total_count"], count, "{text}");
    }
    let named = |n: usize| text(&stages[n]["name"]).to_uppercase();
    let to = |rev: &str, stage: String| json!({"id":desk.deal,"expected":rev,"stage":stage});
    let moved = desk.ok("deal.save", to("2", named(1))).await;
    assert_eq!(moved["stage"], stages[1]["id"]);
    let there = desk.ok("deal.list", json!({"stage":named(1)})).await;
    assert_eq!(there["total_count"], 1);
    // What there is not is refused with what there is.
    let said = desk.no("deal.save", to("3", "Warp".into())).await;
    for stage in &stages {
        assert!(said.contains(text(&stage["name"])), "{said}");
    }
    // In another pipeline the same name means another one, so the own one counts, and for a list
    // both would.
    let ids: Vec<Id> = (0..3).map(|_| Id::new_v4()).collect();
    let second = json!({"pipeline":{"id":Id::new_v4(),"expected":"0","name":"Repairs","stages":[
        {"id":ids[0],"name":named(0),"kind":"open"},{"id":ids[1],"name":"Fixed","kind":"won"},
        {"id":ids[2],"name":"Broken","kind":"lost"}]}});
    let made = desk.lab.browser_op(&desk.cookie, "crm.save", &second).await;
    made.is(200);
    let back = desk.ok("deal.save", to("3", named(0))).await;
    assert_eq!(back["stage"], stages[0]["id"]);
    let over = desk.ok("deal.save", to("4", "fixed".into())).await;
    assert_eq!(over["stage"], json!(ids[1]));
    let said = desk.no("deal.list", json!({"stage":named(0)})).await;
    assert!(said.contains("Repairs"), "{said}");
}

/// Firms in one list, people without one in the other, and nobody in both.
#[tokio::test]
async fn who_has_not_heard_from_us_is_asked_of_customers() {
    let desk = Desk::new().await;
    let (alone, spoken) = (Id::new_v4(), Id::new_v4());
    for (id, name) in [(alone, "Cem"), (spoken, "Dora")] {
        let new = json!({"id":id,"expected":"0","name":name});
        desk.ok("contact.save", new).await;
    }
    let call = |about: Value| json!({"id":Id::new_v4(),"expected":"0","kind":"call","outcome":"connected","text":"Spoke","about":about});
    let quiet = async |op: &str, of: &str| -> Vec<String> {
        let list = desk.ok(op, json!({"quiet_days":14})).await;
        let items = list["items"].as_array().unwrap().iter();
        items
            .map(|i| text(&i[of]["name"]).to_owned())
            .collect::<Vec<_>>()
    };
    let both = async || {
        (
            quiet("company.list", "company").await,
            quiet("contact.list", "contact").await,
        )
    };
    let (firms, people) = both().await;
    assert_eq!(firms, ["Nordwind Optik GmbH"]);
    assert_eq!(people, ["Cem", "Dora"]);
    // On the firm alone, as the phone page writes it.
    desk.ok("note.save", call(json!({"companies":[desk.firm]})))
        .await;
    desk.ok("note.save", call(json!({"contacts":[spoken]})))
        .await;
    let (firms, people) = both().await;
    assert_eq!((firms.len(), people), (0, vec!["Cem".to_owned()]));
    for op in ["company.list", "contact.list"] {
        let shape = desk.ok("ops", json!({"name":op})).await;
        let told = text(&shape["input"]["properties"]["quiet_days"]["description"]).to_owned();
        assert!(
            told.contains("a mail we sent") && told.contains("without a firm"),
            "{told}"
        );
    }
}

#[tokio::test]
async fn the_name_of_a_firm_links_its_person() {
    let desk = Desk::new().await;
    let new = |company: &str| json!({"id":Id::new_v4(),"expected":"0","name":"Ben Kurz","company":company});
    let ben = desk.ok("contact.save", new("nordwind optik gmbh")).await;
    assert_eq!(ben["companies"], json!([desk.firm]));
    assert_eq!(ben["company"], "Nordwind Optik GmbH");
    // Somebody who is there gets it as well, and a name that fits no firm stays a word.
    let cem = desk.ok("contact.save", new("Nordwind")).await;
    assert_eq!(
        (&cem["company"], cem.get("companies")),
        (&json!("Nordwind"), None)
    );
    let later = json!({"id":cem["id"],"expected":"1","company":"Nordwind Optik GmbH"});
    let later = desk.ok("contact.save", later).await;
    assert_eq!(later["companies"], json!([desk.firm]));
    let firm = desk.ok("company.list", json!({"id":desk.firm})).await;
    assert_eq!(firm["items"][0]["contacts"], 3);
    let shape = desk.ok("ops", json!({"name":"contact.save"})).await;
    let companies = shape["input"]["properties"]["companies"]["description"].to_string();
    assert!(companies.contains("whole list"), "{companies}");
}

const CUSTOMER: &str = "A customer is a company or a person without one. Its stage is on its deal, its next step is an issue.";
#[tokio::test]
async fn an_agent_hears_first_what_a_customer_is() {
    let desk = Desk::new().await;
    let names = desk.ok("ops", json!({})).await;
    assert!(text(&names["next"]).contains(CUSTOMER), "{names}");
    desk.lab
        .exec("INSERT INTO workspace_parts(workspace_id,id,off) VALUES($1,$1,'{contacts}')")
        .await;
    let names = desk.ok("ops", json!({})).await;
    assert!(!text(&names["next"]).contains("customer"), "{names}");
}

/// What somebody asks of their agent in the words of every day: at most three calls each, and
/// nothing to know that the texts do not say.
#[tokio::test]
async fn four_everyday_tasks_take_three_calls_at_most() {
    let desk = Desk::new().await;
    // Who has not heard from us for two weeks? Two calls.
    for (op, count) in [("company.list", 1), ("contact.list", 0)] {
        let list = desk.ok(op, json!({"quiet_days":14})).await;
        assert_eq!(list["total_count"], count, "{op}");
    }
    // I just called Anna. Write it down and remind me on Friday. Three calls.
    let found = desk.ok("contact.list", json!({"text":"Anna"})).await;
    let anna = found["items"][0]["contact"]["id"].clone();
    let said = json!({"id":Id::new_v4(),"expected":"0","contact":anna,"kind":"call",
        "outcome":"connected","text":"Wants two tills"});
    desk.ok("note.save", said).await;
    let fields = json!({"title":"Call Anna","due_on":"2027-01-01","assignee":"me","about":{"contacts":[anna]}});
    let remind = json!({"id":Id::new_v4(),"mode":"commit","fields":fields});
    desk.ok("issue.create", remind).await;
    let page = desk.ok("contact.list", json!({"text":"Anna"})).await;
    assert_eq!(
        page["items"][0]["next_task"]["title"], "Call Anna",
        "{page}"
    );
    let quiet = desk.ok("company.list", json!({"quiet_days":14})).await;
    assert_eq!(quiet["total_count"], 0);
    // Move Nordwind Optik to Offer. Two calls.
    let found = desk.ok("deal.list", json!({"text":"Nordwind Optik"})).await;
    let deal = &found["items"][0];
    let moved = json!({"id":deal["id"],"expected":deal["rev"],"stage":"Offer"});
    let moved = desk.ok("deal.save", moved).await;
    assert_eq!(moved["stage"], desk.stages().await[2]["id"]);
    // Ben works at Nordwind Optik now. One call.
    let ben =
        json!({"id":Id::new_v4(),"expected":"0","name":"Ben Kraft","company":"Nordwind Optik"});
    let ben = desk.ok("contact.save", ben).await;
    assert_eq!(ben["companies"], json!([desk.firm]));
}
