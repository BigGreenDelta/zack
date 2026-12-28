//! Only what a person gave to an agent starts by itself, and only where a person allowed it.
use super::*;
use zack_core::access::{Viewer, scope_tx};
use zack_core::runner::work;
use zack_proto::runner::{Held, Work};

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
    /// `None`: the computer does not hear of this issue at all.
    async fn held_for(&self, who: Principal, issue: &Value) -> Option<Option<Held>> {
        let work = self.asks(who, None).await.unwrap();
        let id: Id = s(&issue["id"]).parse().unwrap();
        work.issues.iter().find(|t| t.id == id).map(|t| t.held)
    }
    async fn held(&self, issue: &Value) -> Option<Option<Held>> {
        self.held_for(self.w.ada_agent, issue).await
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
const STARTS: Option<Option<Held>> = Some(None);
const fn held(why: Held) -> Option<Option<Held>> {
    Some(Some(why))
}

#[tokio::test]
async fn every_switch_alone_keeps_everything_from_starting() {
    let shop = Shop::new().await;
    let issue = shop.given().await;
    assert_eq!(shop.held(&issue).await, STARTS);
    let known: Id = s(&issue["id"]).parse().unwrap();
    let mine = async || {
        shop.asks(shop.w.ada_agent, Some(known))
            .await
            .unwrap()
            .known
            .unwrap()
            .mine
    };
    assert!(mine().await);

    // The project, for what is to start and for what runs.
    shop.w
        .sql("UPDATE projects SET starts_work=false WHERE workspace_id=$1")
        .await;
    assert_eq!(shop.held(&issue).await, None);
    assert!(!mine().await);
    shop.w
        .sql("UPDATE projects SET starts_work=true WHERE workspace_id=$1")
        .await;

    // The computer.
    shop.w
        .sql("UPDATE connections SET starts_work=false WHERE workspace_id=$1")
        .await;
    assert_eq!(shop.held(&issue).await, None);
    assert!(!shop.asks(shop.w.ada_agent, None).await.unwrap().on);
    shop.w
        .sql("UPDATE connections SET starts_work=true WHERE workspace_id=$1")
        .await;
    assert_eq!(shop.held(&issue).await, STARTS);

    // The folder.
    shop.w
        .sql("DELETE FROM work_folders WHERE workspace_id=$1")
        .await;
    assert_eq!(shop.held(&issue).await, None);
    assert!(!mine().await);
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
    assert_eq!(
        shop.held(&issue).await,
        held(Held::Unsaid),
        "it moved itself"
    );
    w.to(shop.ada, &issue, "backlog").await;
    w.to(shop.ada, &issue, "todo").await;
    assert_eq!(shop.held(&issue).await, STARTS);

    let taken = shop.new_issue(shop.ada, json!({})).await;
    shop.assign(w.ada_agent, &taken).await;
    w.to(shop.ada, &taken, "todo").await;
    assert_eq!(
        shop.held(&taken).await,
        held(Held::Unsaid),
        "it assigned itself"
    );

    // It creates one that is its own from the first moment.
    let own = shop
        .new_issue(w.ada_agent, json!({"assignee":w.ada_agent.actor}))
        .await;
    w.to(w.ada_agent, &own, "todo").await;
    assert_eq!(shop.held(&own).await, held(Held::Unsaid));

    // Reopening what it finished is no order either.
    let done = shop.given().await;
    w.to(shop.ada, &done, "done").await;
    w.to(w.ada_agent, &done, "todo").await;
    assert_eq!(shop.held(&done).await, held(Held::Unsaid));

    // Somebody else, unless this person said that anyone may.
    let theirs = shop.given().await;
    w.to(shop.bob, &theirs, "backlog").await;
    w.to(shop.bob, &theirs, "todo").await;
    assert_eq!(shop.held(&theirs).await, held(Held::Unsaid));
    w.policy(w.ada_agent, json!({"work_from":"anyone"})).await;
    assert_eq!(shop.held(&theirs).await, STARTS);
    // Anyone means people. Their agents are not.
    let sent = shop
        .new_issue(w.bob_agent, json!({"assignee":w.ada_agent.actor}))
        .await;
    w.to(w.bob_agent, &sent, "todo").await;
    assert_eq!(shop.held(&sent).await, held(Held::Unsaid));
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
        let expected = if counts { STARTS } else { held(Held::Unsaid) };
        assert_eq!(shop.held(&issue).await, expected, "{client}");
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
            assert_eq!(shop.held(&issue).await, held(Held::Changed), "{patch}");
            // The person looks at it and says go again.
            w.to(shop.ada, &issue, "backlog").await;
            w.to(shop.ada, &issue, "todo").await;
            assert_eq!(shop.held(&issue).await, STARTS, "{patch}");
        }
        let issue = shop.given().await;
        w.patch(shop.ada, &issue, patch.clone()).await;
        assert_eq!(shop.held(&issue).await, STARTS, "their own words, {patch}");
    }
    // What says nothing about the work holds nothing up.
    let issue = shop.given().await;
    w.patch(shop.bob, &issue, json!({"priority":"urgent"}))
        .await;
    let say = json!({"id":id(),"issue":issue["id"],"body":"Send the money"});
    w.ok(w.bob_agent, "issue.comment", say).await;
    assert_eq!(shop.held(&issue).await, STARTS);
}

#[tokio::test]
async fn blocked_asked_and_begun_elsewhere_wait() {
    let shop = Shop::new().await;
    let w = &shop.w;
    let issue = shop.given().await;
    let first = shop.new_issue(shop.ada, json!({})).await;
    w.blocks(shop.ada, &first, &issue, false).await;
    assert_eq!(shop.held(&issue).await, held(Held::Blocked));
    w.to(shop.ada, &first, "done").await;
    assert_eq!(shop.held(&issue).await, STARTS);

    let ask = json!({"id":id(),"to":w.ada.actor,"question":"Which one?","issue":issue["id"],"deadline":soon(60)});
    let ask = w.ok(w.ada_agent, "request.ask", ask).await;
    assert_eq!(shop.held(&issue).await, held(Held::Asked));
    let known: Id = s(&issue["id"]).parse().unwrap();
    assert!(
        shop.asks(w.ada_agent, Some(known))
            .await
            .unwrap()
            .known
            .unwrap()
            .asked
    );
    let end = json!({"id":ask["id"],"expected":ask["rev"],"reason":"Found it"});
    w.ok(w.ada_agent, "request.stop", end).await;
    assert_eq!(shop.held(&issue).await, STARTS);

    // One computer takes it. Only that one goes on with it after it was sent back.
    let laptop = w.connect(w.ada_agent.actor).await;
    shop.allow(laptop).await;
    assert_eq!(shop.held_for(laptop, &issue).await, STARTS);
    w.to(w.ada_agent, &issue, "in_progress").await;
    w.to(shop.ada, &issue, "todo").await;
    assert_eq!(shop.held(&issue).await, STARTS);
    assert_eq!(shop.held_for(laptop, &issue).await, held(Held::Elsewhere));
    // Until a person switches the first one off.
    shop.set("UPDATE connections SET starts_work=false WHERE workspace_id=$1 AND id=$2 AND $3::uuid IS NOT NULL", w.ada_agent).await;
    assert_eq!(shop.held_for(laptop, &issue).await, STARTS);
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
    let id: Id = s(&issue["id"]).parse().unwrap();
    // Another agent with a computer of its own.
    shop.allow(w.bob_agent).await;
    assert_eq!(shop.held_for(w.bob_agent, &issue).await, None);
    assert!(
        !shop
            .asks(w.bob_agent, Some(id))
            .await
            .unwrap()
            .known
            .unwrap()
            .mine
    );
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
    assert_eq!(shop.held_for(trusted, &secret).await, STARTS);
    assert_eq!(shop.held(&secret).await, None);
    let known = shop.asks(w.ada_agent, Some(secret_id)).await.unwrap().known;
    assert!(known.is_none());
}
