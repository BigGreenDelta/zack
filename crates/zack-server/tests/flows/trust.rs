//! Two yeses for the keys that hurt most, a running key on a second computer, and the SSH key of a
//! person. Each rule with its yes and its no.
use super::key_doors::{Person, press, wants};
use super::*;

const LEASES: &str = "SELECT count(*) FROM key_leases WHERE workspace_id=$1 AND state='active'";
const FIRST: &str = "Say the first yes";

impl Lab {
    /// A collection whose keys need two yeses, with one key `TOKEN`.
    async fn guarded(&self, by: &Person, slug: &str, sees: &[Id], approvers: &[Id]) -> Id {
        let id = self.shared(by, slug, sees, approvers).await;
        self.stored(by, &format!("{slug}/TOKEN")).await;
        self.rule(by, id, slug, sees, approvers, true).await.is(200);
        id
    }
    async fn rule(
        &self,
        by: &Person,
        id: Id,
        slug: &str,
        sees: &[Id],
        approvers: &[Id],
        two: bool,
    ) -> Res {
        let (_, rev, _, _, _) = self.rights(slug).await;
        let input = json!({ "id": id, "expected": rev.to_string(), "slug": slug, "purpose": "",
            "visible_to": sees, "writers": [], "approvers": approvers, "two_yeses": two });
        self.browser_op(&by.cookie, "key.collection", &input).await
    }
    async fn needs_two(&self, slug: &str) -> bool {
        sqlx::query_scalar(
            "SELECT two_yeses FROM key_collections WHERE workspace_id=$1 AND slug=$2",
        )
        .bind(self.ws)
        .bind(slug)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }
    async fn says_yes(&self, who: &Person, path: &str) {
        let page = self.get(path, &who.cookie).await.is(200);
        assert!(page.body.contains("value=\"approve\""), "{}", page.body);
        press(self, path, &who.cookie, &page, "approve")
            .await
            .is(303);
    }
    async fn batch(&self, path: &str) -> (String, i64) {
        let id: Id = path.rsplit('/').next().unwrap().parse().unwrap();
        sqlx::query_as(
            "SELECT state,extract(epoch FROM deadline-now())::bigint FROM key_batches WHERE workspace_id=$1 AND id=$2",
        )
        .bind(self.ws)
        .bind(id)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }
    async fn enabled(&self, who: &Person, on: bool) {
        sqlx::query("UPDATE actors SET enabled=$3 WHERE workspace_id=$1 AND id=$2")
            .bind(self.ws)
            .bind(who.id)
            .bind(on)
            .execute(&self.pool)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn two_people_release_a_key_and_one_does_not() {
    let lab = Lab::new().await;
    let mara = Person::new(&lab, "mara", "owner").await;
    let noor = Person::new(&lab, "noor", "member").await;
    let stranger = Person::new(&lab, "sam", "admin").await;
    let agent = lab.on(&mara, "Codex", "studio").await;
    let me = agent.id("actor_id");
    lab.guarded(&mara, "pay", &[me], &[mara.id, noor.id]).await;
    let path = wants(&lab, &agent, &["pay/TOKEN".into()]).await;
    let page = lab.get(&path, &mara.cookie).await.is(200);
    check_page("approve, the first of two yeses", &page);
    assert!(page.body.contains(FIRST) && page.body.contains("Two people have to say yes"));
    lab.get(&path, &stranger.cookie).await.is(404);
    let late = lab.get(&path, &noor.cookie).await.is(200);

    lab.says_yes(&mara, &path).await;
    let (state, left) = lab.batch(&path).await;
    assert_eq!((state.as_str(), lab.count(LEASES).await), ("pending", 0));
    assert!((3_500..=3_600).contains(&left), "one hour, not {left} s");
    // What the first one sees: done, but still able to say no. Their list is empty again.
    let mine = lab.get(&path, &mara.cookie).await.is(200);
    check_page("approve, waiting for the second yes", &mine);
    assert!(mine.body.contains("You said yes."));
    assert!(!mine.body.contains("value=\"approve\"") && mine.body.contains("value=\"reject\""));
    assert!(!lab.get("/", &mara.cookie).await.body.contains(&path));
    // Twice the same person is one person, also with a form made by hand.
    let again = press(&lab, &path, &mara.cookie, &mine, "approve").await;
    assert_ne!(again.status, 303, "{}", again.body);
    assert_eq!(lab.count(LEASES).await, 0);

    // A page from before the first yes does not decide, the current one names who said it.
    press(&lab, &path, &noor.cookie, &late, "approve")
        .await
        .is(409);
    assert!(lab.get("/", &noor.cookie).await.body.contains(&path));
    let page = lab.get(&path, &noor.cookie).await.is(200);
    assert!(page.body.contains("mara said yes.") && !page.body.contains(FIRST));
    lab.says_yes(&noor, &path).await;
    assert_eq!(lab.batch(&path).await.0, "approved");
    assert_eq!(lab.count(LEASES).await, 1);
    let page = lab.get(&path, &mara.cookie).await.is(200);
    assert!(
        page.body.contains("You and noor approved this."),
        "{}",
        page.body
    );
    // Whoever leaves later still released it.
    lab.enabled(&mara, false).await;
    let page = lab.get(&path, &noor.cookie).await.is(200);
    assert!(
        page.body.contains("You and mara approved this."),
        "{}",
        page.body
    );
}

/// The requests that a computer holds, kept as the app keeps them.
struct Copy<'a> {
    of: &'a Device,
    rows: std::collections::BTreeMap<String, Value>,
    seq: String,
    epoch: String,
}
impl<'a> Copy<'a> {
    async fn new(lab: &Lab, of: &'a Device) -> Self {
        let mut copy = Self {
            of,
            rows: Default::default(),
            seq: "0".into(),
            epoch: String::new(),
        };
        copy.pull(lab).await;
        copy
    }
    async fn pull(&mut self, lab: &Lab) {
        let mut path = format!("/api/v1/sync?since={}&limit=500", self.seq);
        if !self.epoch.is_empty() {
            path += &format!("&epoch={}", self.epoch);
        }
        let page = self.of.read(lab, &path).await.is(200).json();
        assert_eq!(page["more"], false);
        let deltas = page["frames"].as_array().into_iter().flatten();
        let deltas = deltas.flat_map(|frame| frame["changes"].as_array().unwrap());
        for change in deltas {
            let gone = change["type"] == "remove";
            let row = if gone { change } else { &change["row"] };
            if row["kind"] == "request" {
                let id = row["id"].as_str().unwrap();
                match gone {
                    true => self.rows.remove(id),
                    false => self.rows.insert(id.into(), row["data"].clone()),
                };
            }
        }
        for row in page["objects"].as_array().into_iter().flatten() {
            if row["kind"] == "request" {
                let id = row["id"].as_str().unwrap().into();
                self.rows.insert(id, row["data"].clone());
            }
        }
        self.seq = page["through"].as_str().unwrap().into();
        self.epoch = page["epoch"].as_str().unwrap().into();
    }
    /// Goes on from what it has, and must end where a computer without anything begins.
    async fn follows(&mut self, lab: &Lab) {
        self.pull(lab).await;
        assert_eq!(self.rows, Copy::new(lab, self.of).await.rows);
    }
}

#[tokio::test]
async fn the_card_moves_to_the_second_person_on_every_computer() {
    let lab = Lab::new().await;
    let mut both = [
        Person::new(&lab, "mara", "owner").await,
        Person::new(&lab, "noor", "owner").await,
    ];
    // Whoever has the lower id is asked first. The agent belongs to the other one, so the first has
    // no other part in the request.
    both.sort_by_key(|p| p.id);
    let [first, second] = &both;
    let agent = lab.on(second, "Codex", "studio").await;
    let me = agent.id("actor_id");
    let approvers = [first.id, second.id];
    let id = lab.shared(second, "pay", &[me], &approvers).await;
    lab.stored(second, "pay/TOKEN").await;
    let app = "Zack for Mac";
    let mine = lab.connect(&first.cookie, app, "zack-app").await;
    let theirs = lab.connect(&second.cookie, app, "zack-app").await;

    // It is asked for under the old rule, and the rule comes while the card waits.
    let path = wants(&lab, &agent, &["pay/TOKEN".into()]).await;
    let request = path.rsplit('/').next().unwrap().to_owned();
    lab.rule(second, id, "pay", &[me], &approvers, true)
        .await
        .is(200);
    let mut here = Copy::new(&lab, &mine).await;
    let mut there = Copy::new(&lab, &theirs).await;
    assert_eq!(here.rows[&request]["card"]["recipient"], json!(first.id));

    lab.says_yes(first, &path).await;
    here.follows(&lab).await;
    there.follows(&lab).await;
    assert!(!here.rows.contains_key(&request), "the card is done here");
    let access = |card: &Value| {
        assert_eq!(card["recipient"], json!(second.id));
        let after = &card["changes"][0]["after"];
        assert_eq!(after["two_yeses"], true, "{after}");
        assert_eq!(after["yeses"], json!([first.id]));
    };
    access(&there.rows[&request]["card"]);
    let inbox = theirs.op(&lab, "inbox.list", json!({}), "inbox").await;
    let inbox = inbox.is(200).json();
    let items = inbox["data"]["items"].as_array().unwrap();
    let card = items.iter().find(|item| item["id"] == request.as_str());
    access(card.unwrap_or_else(|| panic!("{inbox}")));

    lab.says_yes(second, &path).await;
    here.follows(&lab).await;
    there.follows(&lab).await;
    assert_eq!(there.rows[&request]["state"], "approved");
    assert_eq!(lab.count(LEASES).await, 1);
}

#[tokio::test]
async fn a_no_an_hour_or_a_person_who_left_ends_or_voids_a_first_yes() {
    let lab = Lab::new().await;
    let mara = Person::new(&lab, "mara", "owner").await;
    let noor = Person::new(&lab, "noor", "member").await;
    let ida = Person::new(&lab, "ida", "member").await;
    let agent = lab.on(&mara, "Codex", "studio").await;
    let me = agent.id("actor_id");
    lab.guarded(&mara, "pay", &[me], &[mara.id, noor.id, ida.id])
        .await;
    let key = ["pay/TOKEN".to_owned()];
    // One no is enough, also from somebody who said yes.
    for nay in [&noor, &mara] {
        let path = wants(&lab, &agent, &key).await;
        lab.says_yes(&mara, &path).await;
        let page = lab.get(&path, &nay.cookie).await.is(200);
        press(&lab, &path, &nay.cookie, &page, "reject")
            .await
            .is(303);
        assert_eq!(lab.batch(&path).await.0, "rejected");
        let page = lab.get(&path, &ida.cookie).await.is(200);
        let name = if nay.id == noor.id { "noor" } else { "mara" };
        assert!(page.body.contains(&format!("{name} rejected this.")));
    }
    // The hour is over.
    let path = wants(&lab, &agent, &key).await;
    lab.says_yes(&mara, &path).await;
    let page = lab.get(&path, &noor.cookie).await.is(200);
    for table in ["requests", "key_batches"] {
        lab.exec(&format!(
            "UPDATE {table} SET deadline=now()-interval '1 second' WHERE workspace_id=$1 AND state='pending'"
        ))
        .await;
    }
    press(&lab, &path, &noor.cookie, &page, "approve")
        .await
        .is(410);
    // The yes of somebody who left is worth nothing any more.
    let path = wants(&lab, &agent, &key).await;
    lab.says_yes(&noor, &path).await;
    lab.enabled(&noor, false).await;
    let page = lab.get(&path, &mara.cookie).await.is(200);
    assert!(page.body.contains(FIRST));
    lab.says_yes(&mara, &path).await;
    assert_eq!(lab.batch(&path).await.0, "pending");
    assert_eq!(lab.count(LEASES).await, 0);
    lab.says_yes(&ida, &path).await;
    assert_eq!(lab.count(LEASES).await, 1);
    let page = lab.get(&path, &mara.cookie).await.is(200);
    assert!(page.body.contains("You and ida approved this."));
    // With one person left nobody can ask, and that person gets out alone.
    lab.enabled(&ida, false).await;
    let input = json!({ "refs": [{ "ref": key[0], "version": "1" }], "minutes": 60, "reason": "To deploy",
        "target": { "actor": agent.text("actor_id"), "connection": agent.text("connection_id") } });
    agent
        .op(&lab, "key.request", input, "alone-0000000001")
        .await
        .is(403);
    let (id, all) = (lab.collection("pay").await, [mara.id, noor.id, ida.id]);
    lab.rule(&mara, id, "pay", &[me], &all, false).await.is(200);
    assert!(!lab.needs_two("pay").await);
}

impl Lab {
    async fn collection(&self, slug: &str) -> Id {
        sqlx::query_scalar("SELECT id FROM key_collections WHERE workspace_id=$1 AND slug=$2")
            .bind(self.ws)
            .bind(slug)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn the_rule_needs_two_people_to_begin_and_to_end() {
    let lab = Lab::new().await;
    let mara = Person::new(&lab, "mara", "owner").await;
    let noor = Person::new(&lab, "noor", "member").await;
    let agent = lab.on(&mara, "Codex", "studio").await;
    let me = agent.id("actor_id");
    let id = lab.shared(&mara, "pay", &[me], &[mara.id]).await;
    lab.stored(&mara, "pay/TOKEN").await;
    // Alone nobody switches it on, and an agent does not count as somebody.
    for approvers in [vec![mara.id], vec![mara.id, me], vec![mara.id, mara.id]] {
        let done = lab.rule(&mara, id, "pay", &[me], &approvers, true).await;
        assert_eq!(done.status, 400, "{}", done.body);
    }
    let both = [mara.id, noor.id];
    lab.rule(&mara, id, "pay", &[me], &both, true).await.is(200);
    // While it is on, one approver is too few, and a save from before the rule keeps it.
    lab.rule(&mara, id, "pay", &[me], &both[..1], true)
        .await
        .is(400);
    lab.rule(&mara, id, "pay", &[me], &both[..1], false)
        .await
        .is(400);
    let (_, rev, ..) = lab.rights("pay").await;
    let old = json!({ "id": id, "expected": rev.to_string(), "slug": "pay", "purpose": "", "visible_to": [me],
        "writers": [], "approvers": both });
    lab.browser_op(&mara.cookie, "key.collection", &old)
        .await
        .is(200);
    assert!(lab.needs_two("pay").await);

    // A request keeps the rule it was made under.
    let before = wants(&lab, &agent, &["pay/TOKEN".into()]).await;
    // One asks, twice changes nothing, and a stranger to the rule cannot agree.
    for _ in 0..2 {
        lab.rule(&mara, id, "pay", &[me], &both, false)
            .await
            .is(200);
        assert!(lab.needs_two("pay").await);
    }
    let asked = lab.get("/keys", &mara.cookie).await.is(200);
    assert!(asked.body.contains("You want one yes to be enough"));
    let page = lab.get("/keys", &noor.cookie).await.is(200);
    check_page("keys, somebody wants to end two yeses", &page);
    assert!(page.body.contains("mara wants one yes to be enough"));
    let asks = json!({ "collection": "pay" });
    let list = agent.op(&lab, "key.list", asks.clone(), "list").await;
    assert_eq!(list.json()["data"]["items"][0]["ending"], json!(mara.id));
    let (_, rev, ..) = lab.rights("pay").await;
    let rev = rev.to_string();
    let at = page.body.find("wants one yes").unwrap();
    let form = Res {
        body: page.body[..at].rsplit("<form").next().unwrap().into(),
        ..page
    };
    let token = form.hidden("csrf");
    let id_text = id.to_string();
    let fields = [
        ("csrf", token.as_str()),
        ("id", &id_text),
        ("rev", &rev),
        ("action", "end"),
    ];
    // An hour later the question is gone.
    lab.exec("UPDATE key_collections SET end_asked_at=now()-interval '61 minutes' WHERE workspace_id=$1 AND end_asked_by IS NOT NULL")
        .await;
    let list = agent.op(&lab, "key.list", asks, "later").await.is(200);
    assert_eq!(list.json()["data"]["items"][0]["ending"], Value::Null);
    lab.submit("/keys/collections", &noor.cookie, &fields)
        .await
        .is(409);
    assert!(lab.needs_two("pay").await);
    lab.exec("UPDATE key_collections SET end_asked_at=now() WHERE workspace_id=$1 AND end_asked_by IS NOT NULL")
        .await;
    let page = lab.get("/keys", &noor.cookie).await.is(200);
    let token = page.body.split("wants one yes").next().unwrap();
    let token = Res {
        body: token.rsplit("<form").next().unwrap().into(),
        ..page
    }
    .hidden("csrf");
    let fields = [
        ("csrf", token.as_str()),
        ("id", &id_text),
        ("rev", &rev),
        ("action", "end"),
    ];
    lab.submit("/keys/collections", &noor.cookie, &fields)
        .await
        .is(303);
    assert!(!lab.needs_two("pay").await);

    lab.says_yes(&mara, &before).await;
    assert_eq!(lab.count(LEASES).await, 0);
    let after = wants(&lab, &agent, &["pay/TOKEN".into()]).await;
    lab.says_yes(&mara, &after).await;
    assert_eq!(lab.count(LEASES).await, 1);
}

#[tokio::test]
async fn a_handoff_starts_and_its_keys_wait_for_the_second_yes() {
    let lab = Lab::new().await;
    let mara = Person::new(&lab, "mara", "owner").await;
    let noor = Person::new(&lab, "noor", "member").await;
    let agent = lab.on(&mara, "Codex", "studio").await;
    let worker = lab.on(&mara, "Claude", "studio").await;
    let sees = [&agent, &worker].map(|d| d.id("actor_id"));
    lab.guarded(&mara, "pay", &sees, &[mara.id, noor.id]).await;
    let id = Id::new_v4();
    let handoff = json!({ "id": id, "target": worker.text("actor_id"), "domain": "deploy", "need": "Ship it",
        "reason": "The key is there", "success": "It is out", "form": "text",
        "deadline": Utc::now() + TimeDelta::hours(1),
        "key_batch": { "refs": [{ "ref": "pay/TOKEN", "version": "1" }], "minutes": 60 } });
    agent
        .op(&lab, "request.handoff", handoff, "handoff-00000001")
        .await
        .is(200);
    worker
        .op(
            &lab,
            "request.claim",
            json!({ "id": id, "expected": "1" }),
            "claim-0000000001",
        )
        .await
        .is(200);
    let path = format!("/approve/{id}");
    let page = lab.get(&path, &mara.cookie).await.is(200);
    assert!(page.body.contains("The work starts with your yes"));
    press(&lab, &path, &mara.cookie, &page, "with_key")
        .await
        .is(303);
    let (state, batch): (String, Id) = sqlx::query_as(
        "SELECT state,key_batch_id FROM requests WHERE workspace_id=$1 AND kind='handoff'",
    )
    .bind(lab.ws)
    .fetch_one(&lab.pool)
    .await
    .unwrap();
    assert_eq!((state.as_str(), lab.count(LEASES).await), ("released", 0));
    lab.says_yes(&noor, &format!("/approve/{batch}")).await;
    assert_eq!(lab.count(LEASES).await, 1);
}

#[tokio::test]
async fn a_running_key_comes_along_to_an_own_computer_only() {
    let lab = Lab::new().await;
    let mara = Person::new(&lab, "mara", "owner").await;
    let noor = Person::new(&lab, "noor", "member").await;
    let here = lab.on(&mara, "Codex", "studio").await;
    let there = lab.on(&mara, "Codex", "laptop").await;
    let blind = lab.on(&mara, "Gemini", "tower").await;
    let foreign = lab.on(&noor, "Claude", "noors").await;
    let sees = [&here, &there, &foreign].map(|d| d.id("actor_id"));
    lab.shared(&mara, "deploy", &sees, &[mara.id, noor.id])
        .await;
    lab.stored(&mara, "deploy/TOKEN").await;
    let path = wants(&lab, &here, &["deploy/TOKEN".into()]).await;
    lab.says_yes(&mara, &path).await;
    let page = lab.get(&path, &mara.cookie).await.is(200);
    check_page("approve, take it along", &page);
    assert!(page.body.contains(" on laptop</button>"), "{}", page.body);
    // Neither somebody else's computer nor one whose agent may not ask for this key is offered.
    assert!(!page.body.contains("noors") && !page.body.contains("tower"));
    // The other approver sees that it was released, and has nothing to press there.
    let other = lab.get(&path, &noor.cookie).await.is(200);
    assert!(!other.body.contains("laptop") && !other.body.contains("<form"));

    // The server says the same to a request made by hand.
    let (lease, rev): (Id, i64) =
        sqlx::query_as("SELECT id,rev FROM key_leases WHERE workspace_id=$1")
            .bind(lab.ws)
            .fetch_one(&lab.pool)
            .await
            .unwrap();
    let extend = |to: &Device| {
        json!({ "id": lease, "expected": rev.to_string(),
            "target": { "actor": to.text("actor_id"), "connection": to.text("connection_id") } })
    };
    for (who, to) in [
        (&mara, &foreign),
        (&mara, &blind),
        (&noor, &foreign),
        (&noor, &there),
    ] {
        lab.browser_op(&who.cookie, "key.extend", &extend(to))
            .await
            .is(403);
    }
    // The browser of the same person proves no computer.
    let browser: Id = sqlx::query_scalar(
        "SELECT id FROM connections WHERE workspace_id=$1 AND actor_id=$2 AND client_id='zack-web'",
    )
    .bind(lab.ws)
    .bind(mara.id)
    .fetch_one(&lab.pool)
    .await
    .unwrap();
    let input = json!({ "id": lease, "expected": rev.to_string(), "target": { "actor": mara.id, "connection": browser } });
    lab.browser_op(&mara.cookie, "key.extend", &input)
        .await
        .is(403);

    let (csrf, rev_text) = (page.hidden("csrf"), page.hidden("rev"));
    let (lease_text, card) = (lease.to_string(), page.hidden("card"));
    let fields = [
        ("csrf", csrf.as_str()),
        ("lease", &lease_text),
        ("rev", &rev_text),
        ("card", &card),
        ("to", there.text("connection_id")),
    ];
    let done = lab.submit("/keys/use", &mara.cookie, &fields).await.is(303);
    assert_eq!(done.header("location"), path);
    let ends: i64 = sqlx::query_scalar(
        "SELECT count(DISTINCT expires_at) FROM key_leases WHERE workspace_id=$1",
    )
    .bind(lab.ws)
    .fetch_one(&lab.pool)
    .await
    .unwrap();
    assert_eq!((lab.count(LEASES).await, ends), (2, 1));
    let written = "SELECT count(*) FROM audit_events WHERE workspace_id=$1 AND op='key.extend'";
    assert_eq!(lab.count(written).await, 1);
    let page = lab.get("/keys/use", &mara.cookie).await.is(200);
    check_page("keys in use", &page);
    assert!(page.body.contains(" on laptop") && !page.body.contains("on laptop</button>"));
    // Stop ends it on both.
    let (csrf, rev_text) = (page.hidden("csrf"), page.hidden("rev"));
    let fields = [
        ("csrf", csrf.as_str()),
        ("lease", &lease_text),
        ("rev", &rev_text),
        ("to", "stop"),
    ];
    lab.submit("/keys/use", &mara.cookie, &fields).await.is(303);
    assert_eq!(lab.count(LEASES).await, 0);

    // Two people agreed to one computer, so nobody widens that alone.
    lab.guarded(&mara, "pay", &sees, &[mara.id, noor.id]).await;
    let path = wants(&lab, &here, &["pay/TOKEN".into()]).await;
    lab.says_yes(&mara, &path).await;
    lab.says_yes(&noor, &path).await;
    let page = lab.get(&path, &mara.cookie).await.is(200);
    assert!(!page.body.contains("laptop") && page.body.contains("value=\"stop\""));
    let lease: Id =
        sqlx::query_scalar("SELECT id FROM key_leases WHERE workspace_id=$1 AND state='active'")
            .bind(lab.ws)
            .fetch_one(&lab.pool)
            .await
            .unwrap();
    for (to, minutes) in [(&there, None), (&here, Some(60))] {
        let mut input = extend(to);
        input["id"] = json!(lease);
        input["expected"] = json!("1");
        if let Some(minutes) = minutes {
            input["minutes"] = json!(minutes);
        }
        lab.browser_op(&mara.cookie, "key.extend", &input)
            .await
            .is(403);
    }
}

#[tokio::test]
async fn an_ssh_key_is_entered_by_its_person_and_confirmed_by_another() {
    let lab = Lab::new().await;
    let mara = Person::new(&lab, "mara", "owner").await;
    let ada = Person::new(&lab, "ada", "admin").await;
    let noor = Person::new(&lab, "noor", "member").await;
    let line = |seed: u8| {
        let mut wire = b"\0\0\0\x0bssh-ed25519\0\0\0\x20".to_vec();
        let pair = Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap();
        wire.extend_from_slice(pair.public_key().as_ref());
        use base64::{Engine, engine::general_purpose::STANDARD};
        format!("ssh-ed25519 {} noor@laptop", STANDARD.encode(wire))
    };
    const PATH: &str = "/ssh-key";
    let save = async |who: &Person, key: &str| {
        let page = lab.get(PATH, &who.cookie).await.is(200);
        let (csrf, id, rev) = (page.hidden("csrf"), page.hidden("id"), page.hidden("rev"));
        let fields = [
            ("csrf", csrf.as_str()),
            ("id", &id),
            ("rev", &rev),
            ("key", key),
            ("action", "save"),
        ];
        lab.submit(PATH, &who.cookie, &fields).await
    };
    let confirmed =
        "SELECT count(*) FROM actor_public_keys WHERE workspace_id=$1 AND verified_by IS NOT NULL";
    for wrong in [
        "hello",
        "ssh-rsa AAAA",
        "-----BEGIN OPENSSH PRIVATE KEY-----",
    ] {
        save(&noor, wrong).await.is(400);
    }
    save(&noor, &line(1)).await.is(303);
    let page = lab.get(PATH, &noor.cookie).await.is(200);
    check_page("ssh key, waiting", &page);
    assert!(page.body.contains("SHA256:") && page.body.contains("Not confirmed yet"));
    assert!(!page.body.contains("value=\"confirm\""));

    // The buttons that an admin has, for anybody.
    let row = |page: &Res| {
        let at = page.body.find("Keys to confirm").expect("a key to confirm");
        let part = Res {
            status: page.status,
            headers: page.headers.clone(),
            body: page.body[at..].into(),
        };
        (part.hidden("id"), part.hidden("rev"), page.hidden("csrf"))
    };
    let confirm = async |who: &Person, id: &str, rev: &str| {
        let csrf = lab.get(PATH, &who.cookie).await.is(200).hidden("csrf");
        let fields = [
            ("csrf", csrf.as_str()),
            ("id", id),
            ("rev", rev),
            ("action", "confirm"),
        ];
        lab.submit(PATH, &who.cookie, &fields).await
    };
    let page = lab.get(PATH, &ada.cookie).await.is(200);
    check_page("ssh key, to confirm", &page);
    let (id, rev, _) = row(&page);
    // Nobody confirms their own key, and a member confirms none.
    confirm(&noor, &id, &rev).await.is(403);
    assert_eq!(lab.count(confirmed).await, 0);
    confirm(&ada, &id, &rev).await.is(303);
    assert_eq!(lab.count(confirmed).await, 1);
    let page = lab.get(PATH, &noor.cookie).await.is(200);
    assert!(page.body.contains("Confirmed, ada"));
    // The same key once more changes nothing, whatever name stands behind it.
    save(&noor, &line(1).replace("noor@laptop", "desk"))
        .await
        .is(303);
    assert_eq!(lab.count(confirmed).await, 1);
    // Another key starts again, and what an admin looked at before does not confirm it.
    save(&noor, &line(2)).await.is(303);
    assert_eq!(lab.count(confirmed).await, 0);
    confirm(&ada, &id, &rev).await.is(409);
    assert_eq!(lab.count(confirmed).await, 0);
    // An owner's own key waits for somebody else as well.
    save(&mara, &line(3)).await.is(303);
    let page = lab.get(PATH, &mara.cookie).await.is(200);
    confirm(&mara, &page.hidden("id"), &page.hidden("rev"))
        .await
        .is(403);
}
