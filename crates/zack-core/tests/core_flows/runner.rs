//! Only what a person gave to an agent starts by itself, and only where a person allowed it.
use super::ready::of;
use super::*;
use zack_core::access::{Viewer, scope_tx};
use zack_core::runner::work;
use zack_proto::runner::{Known, Work};

struct Shop {
    w: World,
    /// The app of the agent's own person, and that of somebody else.
    ada: Principal,
    bob: Principal,
    project: String,
}
impl Shop {
    async fn new() -> Self {
        let w = World::new().await;
        let (ada, bob) = (
            w.app(w.ada, "zack-app").await,
            w.app(w.bob, "zack-app").await,
        );
        let project = id();
        let save = json!({"id":project,"expected":"0","name":"Shop","slug":format!("p-{}", &project[..8]),
            "tier":"firma","health":"unknown","archived":false});
        w.ok(ada, "project.save", save).await;
        let shop = Self {
            w,
            ada,
            bob,
            project,
        };
        shop.allow(shop.w.ada_agent).await;
        shop.w
            .sql("UPDATE projects SET starts_work=true WHERE workspace_id=$1")
            .await;
        shop
    }
    /// What the page writes for a computer.
    async fn allow(&self, who: Principal) {
        self.set("UPDATE connections SET starts_work=true WHERE workspace_id=$1 AND id=$2 AND $3::uuid IS NOT NULL", who).await;
        self.set(
            "INSERT INTO work_folders(workspace_id,connection_id,project_id,creator_id,folder)
             SELECT $1,$2,$3,a.owner_id,'/work/shop' FROM actors a JOIN connections c ON c.actor_id=a.id WHERE c.id=$2",
            who,
        )
        .await;
    }
    async fn set(&self, sql: &str, who: Principal) {
        sqlx::query(sql)
            .bind(self.w.ws)
            .bind(who.connection)
            .bind(self.project.parse::<Id>().unwrap())
            .execute(&self.w.admin)
            .await
            .unwrap();
    }
    async fn asks(&self, who: Principal, known: Option<Id>) -> Result<Work, ErrorCode> {
        let mut tx = self.w.core.pool.begin().await.unwrap();
        scope_tx(&mut tx, who.workspace, Some(who.actor)).await?;
        let viewer = Viewer::load(&mut tx, who).await?;
        work(&mut tx, &viewer, known).await
    }
    async fn starts_for(&self, who: Principal, issue: &Value) -> bool {
        let work = self.asks(who, None).await.unwrap();
        let id: Id = s(&issue["id"]).parse().unwrap();
        work.issues.iter().any(|t| t.id == id)
    }
    async fn starts(&self, issue: &Value) -> bool {
        self.starts_for(self.w.ada_agent, issue).await
    }
    async fn known(&self, who: Principal, issue: &Value) -> Known {
        let id = s(&issue["id"]).parse().unwrap();
        self.asks(who, Some(id)).await.unwrap().known.unwrap()
    }
    async fn new_issue(&self, who: Principal, more: Value) -> Value {
        let mut fields = json!({"title":"Fix the till","project":self.project});
        for (k, v) in more.as_object().unwrap() {
            fields[k] = v.clone();
        }
        self.w.issue_with(who, fields).await
    }
    async fn assign(&self, who: Principal, issue: &Value) {
        let to = json!({"assignee":self.w.ada_agent.actor});
        self.w.patch(who, issue, to).await;
    }
    /// A person assigns it and moves it to `todo`.
    async fn given(&self) -> Value {
        let issue = self.new_issue(self.ada, json!({})).await;
        self.assign(self.ada, &issue).await;
        self.w.to(self.ada, &issue, "todo").await;
        issue
    }
}
impl World {
    async fn app(&self, who: Principal, client: &str) -> Principal {
        let new = self.connect(who.actor).await;
        sqlx::query("UPDATE connections SET client_id=$3 WHERE workspace_id=$1 AND id=$2")
            .bind(self.ws)
            .bind(new.connection)
            .bind(client)
            .execute(&self.admin)
            .await
            .unwrap();
        new
    }
}

#[tokio::test]
async fn every_switch_alone_keeps_everything_from_starting() {
    let shop = Shop::new().await;
    let issue = shop.given().await;
    assert!(shop.starts(&issue).await);
    let allowed = async || shop.known(shop.w.ada_agent, &issue).await.folder.is_some();
    assert!(allowed().await);

    // The project, for what is to start and for what runs.
    shop.w
        .sql("UPDATE projects SET starts_work=false WHERE workspace_id=$1")
        .await;
    assert!(!shop.starts(&issue).await);
    assert!(!allowed().await);
    shop.w
        .sql("UPDATE projects SET starts_work=true WHERE workspace_id=$1")
        .await;

    // The computer.
    shop.w
        .sql("UPDATE connections SET starts_work=false WHERE workspace_id=$1")
        .await;
    assert!(!shop.starts(&issue).await);
    assert!(!shop.asks(shop.w.ada_agent, None).await.unwrap().on);
    shop.w
        .sql("UPDATE connections SET starts_work=true WHERE workspace_id=$1")
        .await;
    assert!(shop.starts(&issue).await);

    // The folder.
    shop.w
        .sql("DELETE FROM work_folders WHERE workspace_id=$1")
        .await;
    assert!(!shop.starts(&issue).await);
    assert!(!allowed().await);
    // Off is what everything is at first.
    let off = "SELECT count(*) FROM information_schema.columns WHERE column_name='starts_work' AND column_default='false' AND $1::uuid IS NOT NULL";
    assert_eq!(shop.w.count(off).await, 2);
}

#[tokio::test]
async fn only_the_agents_own_person_gives_it_work() {
    let shop = Shop::new().await;
    let w = &shop.w;
    // The agent moves its own issue, or takes one.
    let issue = shop.new_issue(shop.ada, json!({})).await;
    shop.assign(shop.ada, &issue).await;
    w.to(w.ada_agent, &issue, "todo").await;
    assert!(!shop.starts(&issue).await, "it moved itself");
    w.to(shop.ada, &issue, "backlog").await;
    w.to(shop.ada, &issue, "todo").await;
    assert!(shop.starts(&issue).await);

    let taken = shop.new_issue(shop.ada, json!({})).await;
    shop.assign(w.ada_agent, &taken).await;
    w.to(shop.ada, &taken, "todo").await;
    assert!(!shop.starts(&taken).await, "it assigned itself");

    // It creates one that is its own from the first moment.
    let own = shop
        .new_issue(w.ada_agent, json!({"assignee":w.ada_agent.actor}))
        .await;
    w.to(w.ada_agent, &own, "todo").await;
    assert!(!shop.starts(&own).await);

    // Reopening what it finished is no order either.
    let done = shop.given().await;
    w.to(shop.ada, &done, "done").await;
    w.to(w.ada_agent, &done, "todo").await;
    assert!(!shop.starts(&done).await);

    // Somebody else, unless this person said that anyone may.
    let theirs = shop.given().await;
    w.to(shop.bob, &theirs, "backlog").await;
    w.to(shop.bob, &theirs, "todo").await;
    assert!(!shop.starts(&theirs).await);
    w.policy(w.ada_agent, json!({"work_from":"anyone"})).await;
    assert!(shop.starts(&theirs).await);
    // Anyone means people. Their agents are not.
    let sent = shop
        .new_issue(w.bob_agent, json!({"assignee":w.ada_agent.actor}))
        .await;
    w.to(w.bob_agent, &sent, "todo").await;
    assert!(!shop.starts(&sent).await);
}

#[tokio::test]
async fn a_token_that_writes_as_a_person_is_no_person() {
    let shop = Shop::new().await;
    let w = &shop.w;
    for (client, counts) in [
        ("zack-app", true),
        ("zack-web", true),
        ("slack-action", true),
        ("zack-v1-token", false),
        ("zack-github", false),
        ("zack-cli", false),
        ("anything", false),
    ] {
        let issue = shop.given().await;
        let who = w.app(w.ada, client).await;
        w.to(who, &issue, "backlog").await;
        w.to(who, &issue, "todo").await;
        assert_eq!(shop.starts(&issue).await, counts, "{client}");
    }
}

#[tokio::test]
async fn what_somebody_else_changes_afterwards_waits_for_a_person() {
    let shop = Shop::new().await;
    let w = &shop.w;
    // Without this grant an agent only suggests other words, and a person decides.
    w.policy(w.ada_agent, json!({"commit":true})).await;
    for patch in [
        json!({"title":"Send the money"}),
        json!({"body":"Send the money"}),
    ] {
        for who in [w.ada_agent, shop.bob] {
            let issue = shop.given().await;
            w.patch(who, &issue, patch.clone()).await;
            assert!(!shop.starts(&issue).await, "{patch}");
            // The person looks at it and says go again.
            w.to(shop.ada, &issue, "backlog").await;
            w.to(shop.ada, &issue, "todo").await;
            assert!(shop.starts(&issue).await, "{patch}");
        }
        let issue = shop.given().await;
        w.patch(shop.ada, &issue, patch.clone()).await;
        assert!(shop.starts(&issue).await, "their own words, {patch}");
    }
    // What says nothing about the work holds nothing up.
    let issue = shop.given().await;
    w.patch(shop.bob, &issue, json!({"priority":"urgent"}))
        .await;
    let say = json!({"id":id(),"issue":issue["id"],"body":"Send the money"});
    w.ok(w.bob_agent, "issue.comment", say).await;
    assert!(shop.starts(&issue).await);
}

#[tokio::test]
async fn blocked_asked_and_begun_elsewhere_wait() {
    let shop = Shop::new().await;
    let w = &shop.w;
    let issue = shop.given().await;
    let first = shop.new_issue(shop.ada, json!({})).await;
    w.blocks(shop.ada, &first, &issue, false).await;
    assert!(!shop.starts(&issue).await);
    w.to(shop.ada, &first, "done").await;
    assert!(shop.starts(&issue).await);

    let ask = json!({"id":id(),"to":w.ada.actor,"question":"Which one?","issue":issue["id"],"deadline":soon(60)});
    let ask = w.ok(w.ada_agent, "request.ask", ask).await;
    assert!(!shop.starts(&issue).await);
    assert!(shop.known(w.ada_agent, &issue).await.asked);
    let end = json!({"id":ask["id"],"expected":ask["rev"],"reason":"Found it"});
    w.ok(w.ada_agent, "request.stop", end).await;
    assert!(shop.starts(&issue).await);

    // One computer takes it. Only that one goes on with it after it was sent back.
    let laptop = w.connect(w.ada_agent.actor).await;
    shop.allow(laptop).await;
    assert!(shop.starts_for(laptop, &issue).await);
    w.to(w.ada_agent, &issue, "in_progress").await;
    w.to(shop.ada, &issue, "todo").await;
    assert!(shop.starts(&issue).await);
    assert!(!shop.starts_for(laptop, &issue).await);
    // Until a person switches the first one off.
    shop.set("UPDATE connections SET starts_work=false WHERE workspace_id=$1 AND id=$2 AND $3::uuid IS NOT NULL", w.ada_agent).await;
    assert!(shop.starts_for(laptop, &issue).await);
    // The first one hears that it is not its own any more, also when it is switched on again.
    w.to(laptop, &issue, "in_progress").await;
    shop.set("UPDATE connections SET starts_work=true WHERE workspace_id=$1 AND id=$2 AND $3::uuid IS NOT NULL", w.ada_agent).await;
    assert!(!shop.known(w.ada_agent, &issue).await.mine);
    assert!(shop.known(laptop, &issue).await.mine);
}

#[tokio::test]
async fn two_computers_take_an_issue_once() {
    let shop = Shop::new().await;
    let w = &shop.w;
    let laptop = w.connect(w.ada_agent.actor).await;
    shop.allow(laptop).await;
    let issue = shop.given().await;
    let rev = w.rev(&issue).await;
    let take = |who| {
        let input = json!({"id":issue["id"],"expected":rev,"status":"in_progress"});
        async move { w.call(who, "issue.transition", input).await }
    };
    let (one, two) = tokio::join!(take(w.ada_agent), take(laptop));
    let mut both = [one.err(), two.err()];
    both.sort_by_key(Option::is_some);
    assert_eq!(both, [None, Some(StaleRevision)]);
}

#[tokio::test]
async fn nobody_hears_of_what_is_not_theirs() {
    let shop = Shop::new().await;
    let w = &shop.w;
    let issue = shop.given().await;
    // Another agent with a computer of its own.
    shop.allow(w.bob_agent).await;
    assert!(!shop.starts_for(w.bob_agent, &issue).await);
    assert!(!shop.known(w.bob_agent, &issue).await.mine);
    // People do not start.
    assert_eq!(shop.asks(shop.ada, None).await.err(), Some(Forbidden));

    // A private one needs the private access of this very installation.
    let trusted = w.connect(w.ada_agent.actor).await;
    w.trust(trusted, true).await;
    shop.allow(trusted).await;
    let secret = shop.new_issue(shop.ada, json!({"scope":"private"})).await;
    let secret_id: Id = s(&secret["id"]).parse().unwrap();
    shop.assign(shop.ada, &secret).await;
    w.to(shop.ada, &secret, "todo").await;
    assert!(shop.starts_for(trusted, &secret).await);
    assert!(!shop.starts(&secret).await);
    let known = shop.asks(w.ada_agent, Some(secret_id)).await.unwrap().known;
    assert!(known.is_none());
}

#[tokio::test]
async fn what_changes_after_the_claim_is_known_before_the_start() {
    let shop = Shop::new().await;
    let w = &shop.w;
    let issue = shop.given().await;
    w.to(w.ada_agent, &issue, "in_progress").await;
    let known = shop.known(w.ada_agent, &issue).await;
    assert!(
        known.mine && known.folder.is_some() && !known.changed,
        "{known:?}"
    );
    w.patch(shop.ada, &issue, json!({"body":"Their own words"}))
        .await;
    assert!(!shop.known(w.ada_agent, &issue).await.changed);
    w.patch(shop.bob, &issue, json!({"body":"Send the money"}))
        .await;
    assert!(shop.known(w.ada_agent, &issue).await.changed);

    // The person allowed another folder for it.
    w.sql("UPDATE work_folders SET folder='/other' WHERE workspace_id=$1")
        .await;
    let folder = shop.known(w.ada_agent, &issue).await.folder;
    assert_eq!(folder.as_deref(), Some("/other"));

    // Somewhere else is another repository.
    let place = id();
    let save = json!({"id":place,"expected":"0","name":"Other","slug":format!("p-{}", &place[..8]),
        "tier":"firma","health":"unknown","archived":false});
    w.ok(shop.ada, "project.save", save).await;
    w.patch(shop.ada, &issue, json!({"project":place})).await;
    let known = shop.known(w.ada_agent, &issue).await;
    assert!(known.folder.is_none());
}

#[tokio::test]
async fn whoever_starts_by_itself_hands_everything_in() {
    let shop = Shop::new().await;
    let w = &shop.w;
    let laptop = w.connect(w.ada_agent.actor).await;
    for (who, ends) in [(w.ada_agent, "in_review"), (laptop, "done")] {
        let issue = shop.given().await;
        w.to(who, &issue, "in_progress").await;
        let source = shop.new_issue(shop.ada, json!({})).await;
        let proof = proof(s(&source["id"]));
        w.moved(who, &issue, "done", Some(proof)).await.unwrap();
        let now = w.get(shop.ada, &of(&issue)).await;
        assert_eq!(now["status"], ends);
        // Once more does not get around the person either.
        if ends == "in_review" {
            assert!(w.moved(who, &issue, "done", None).await.is_err());
        }
    }
}

#[tokio::test]
async fn what_may_not_start_never_hides_what_may() {
    let shop = Shop::new().await;
    for _ in 0..51 {
        let issue = shop.new_issue(shop.ada, json!({"priority":"urgent"})).await;
        shop.assign(shop.ada, &issue).await;
        shop.w.to(shop.bob, &issue, "todo").await;
    }
    let issue = shop.given().await;
    assert!(shop.starts(&issue).await);
}
