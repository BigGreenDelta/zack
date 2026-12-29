//! An account at its limit: who sees it, where the work goes, and what a person is asked.
use super::*;
use zack_proto::Time;
use zack_proto::runner::{Account, Halted, Paused};

fn later(minutes: i64) -> Time {
    let at = chrono::Utc::now().timestamp() + 60 * minutes;
    Time::from_timestamp(at, 0).unwrap()
}
fn limited() -> Option<Halted> {
    Some(Halted::LimitedUntil(later(60)))
}
impl Shop {
    /// Another agent of the same person, at a computer that could begin at once.
    async fn spare(&self) -> Principal {
        let other = self.other().await;
        self.is_there(other).await;
        other
    }
    async fn is_there(&self, who: Principal) {
        self.w
            .sql("UPDATE connections SET hands_over=true WHERE workspace_id=$1")
            .await;
        let beat = json!({"session_id":who.connection,"state":"idle","listener":true});
        self.w.ok(who, "session.beat", beat).await;
    }
    async fn passes(&self) {
        self.w
            .sql("UPDATE connections SET passes_on=true WHERE workspace_id=$1")
            .await;
    }
    async fn stops(
        &self,
        who: Principal,
        halted: Option<Halted>,
        issue: Option<&Value>,
        ask: Option<Id>,
    ) -> Result<Paused, ErrorCode> {
        let account = Account {
            halted,
            issue: issue.map(|issue| s(&issue["id"]).parse().unwrap()),
            ask,
            apart: false,
            client: Some("Claude Code".into()),
        };
        self.w.core.account(who, account).await
    }
    async fn who(&self, issue: &Value) -> Value {
        self.w.get(self.ada, &of(issue)).await["assignee"].clone()
    }
    /// The issue is away from `from`, and `to` began it.
    async fn moved(&self, from: Principal, issue: &Value, to: Principal) {
        let run = self.held(from, issue).await.unwrap().run;
        self.says(from, issue, &run, Some(COMMIT)).await.unwrap();
        assert!(self.starts_for(to, issue).await);
        self.w.to(to, issue, "in_progress").await;
    }
}

#[tokio::test]
async fn everybody_sees_how_the_account_of_an_agent_is() {
    let shop = Shop::new().await;
    let w = &shop.w;
    let other = shop.spare().await;
    let issue = shop.at_work().await;
    let seen = async || {
        let list = w.ok(shop.bob, "directory", json!({})).await;
        let all = list["items"].as_array().unwrap();
        let agent = all.iter().find(|a| a["id"] == json!(other.actor)).unwrap();
        let place = shop.place(&issue, other).await.unwrap();
        (place, agent["targets"][0]["halted"].clone())
    };
    assert_eq!(seen().await.0.state, Readiness::Ready);
    let at = later(60);
    for (halted, words) in [
        (Halted::LimitedUntil(at), "limited until then"),
        (Halted::SignedOut, "signed out"),
    ] {
        // The same once more is no news.
        for _ in 0..2 {
            shop.stops(other, Some(halted), None, None).await.unwrap();
        }
        let (place, listed) = seen().await;
        assert_eq!(place.state, Readiness::Working);
        assert_eq!(place.halted, Some(halted));
        assert!(place.words(|_| "then".into()).ends_with(words));
        assert_eq!(listed, json!(halted));
    }
    let told = "SELECT count(*) FROM audit_events WHERE workspace_id=$1 AND op='agent.account'";
    assert_eq!(w.count(told).await, 2);
    // A limit ends by itself, and a word of the computer ends the rest.
    let past = Some(Halted::LimitedUntil(later(-1)));
    for halted in [past, Some(Halted::SignedOut), None] {
        shop.stops(other, halted, None, None).await.unwrap();
        let (place, listed) = seen().await;
        let free = halted != Some(Halted::SignedOut);
        assert_eq!(place.state == Readiness::Ready, free);
        assert_eq!(place.halted.is_none() && listed.is_null(), free);
    }
    // Another client there says nothing about the one that starts work.
    let apart = Account {
        halted: limited(),
        apart: true,
        ..Account::default()
    };
    w.core.account(other, apart).await.unwrap();
    assert_eq!(seen().await.0.state, Readiness::Ready);
    let said = shop.stops(shop.ada, limited(), None, None).await;
    assert_eq!(said.err(), Some(Forbidden));
}

#[tokio::test]
async fn work_goes_on_elsewhere_only_if_its_person_allowed_that() {
    let shop = Shop::new().await;
    let w = &shop.w;
    let other = shop.spare().await;
    let stops = async |issue: &Value, halted| {
        let paused = shop.stops(w.ada_agent, halted, Some(issue), None).await;
        let passed = paused.unwrap().passed;
        let to = if passed { other } else { w.ada_agent };
        assert_eq!(shop.who(issue).await, json!(to.actor));
        passed
    };
    // Off is what it is at first.
    let issue = shop.at_work().await;
    assert!(!stops(&issue, limited()).await);
    shop.passes().await;
    // Its service failed, somebody else changed the words, or it waits for an answer.
    assert!(!stops(&issue, None).await);
    let changed = shop.at_work().await;
    w.patch(shop.bob, &changed, json!({"body":"Send the money"}))
        .await;
    assert!(!stops(&changed, limited()).await);
    let asked = shop.at_work().await;
    let ask = json!({"id":id(),"to":w.ada.actor,"question":"Which one?","issue":asked["id"],"deadline":soon(60)});
    w.ok(w.ada_agent, "request.ask", ask).await;
    assert!(!stops(&asked, limited()).await);
    // Nobody is there who could take it.
    let halted = Some(Halted::SignedOut);
    shop.stops(other, halted, None, None).await.unwrap();
    assert!(!stops(&issue, limited()).await);
    shop.stops(other, None, None, None).await.unwrap();

    assert!(stops(&issue, limited()).await);
    assert!(!shop.starts_for(other, &issue).await, "it has not left yet");
    // Whoever says it twice, because the answer was lost, moves nothing more.
    let again = shop.stops(w.ada_agent, limited(), Some(&issue), None).await;
    assert!(!again.unwrap().passed);
    shop.moved(w.ada_agent, &issue, other).await;
    assert!(shop.known(other, &issue).await.mine);
}

#[tokio::test]
async fn somebody_elses_agent_never_gets_it() {
    let shop = Shop::new().await;
    let w = &shop.w;
    shop.allow(w.bob_agent).await;
    shop.is_there(w.bob_agent).await;
    shop.passes().await;
    let issue = shop.at_work().await;
    let card = Id::new_v4();
    let paused = shop
        .stops(w.ada_agent, limited(), Some(&issue), Some(card))
        .await
        .unwrap();
    assert!(!paused.passed);
    let card = w.request(shop.ada, &json!({"id":card})).await;
    assert_eq!(card["options"].as_array().unwrap().len(), 2, "{card}");
    // One computer says nothing about the work of another agent.
    let other = shop.spare().await;
    let paused = shop.stops(other, limited(), Some(&issue), None).await;
    assert!(!paused.is_ok_and(|p| p.passed));
    assert_eq!(shop.who(&issue).await, json!(w.ada_agent.actor));
}

#[tokio::test]
async fn two_accounts_do_not_give_it_to_each_other_for_ever() {
    let shop = Shop::new().await;
    let w = &shop.w;
    let other = shop.spare().await;
    shop.is_there(w.ada_agent).await;
    shop.passes().await;
    let issue = shop.at_work().await;
    let stops = async |who: Principal, to: Principal| {
        // The other one is free again by then.
        shop.stops(to, None, None, None).await.unwrap();
        shop.stops(who, limited(), Some(&issue), None)
            .await
            .unwrap()
            .passed
    };
    for round in 0..2 {
        assert!(stops(w.ada_agent, other).await, "{round}");
        shop.moved(w.ada_agent, &issue, other).await;
        assert!(stops(other, w.ada_agent).await, "{round}");
        shop.moved(other, &issue, w.ada_agent).await;
        assert!(!stops(w.ada_agent, other).await, "{round}");
        // A pick of the person begins anew.
        shop.moves(w.ada_agent, &issue, other, None).await;
        w.to(other, &issue, "in_progress").await;
        shop.moves(other, &issue, w.ada_agent, None).await;
        w.to(w.ada_agent, &issue, "in_progress").await;
    }
}

#[tokio::test]
async fn one_card_asks_and_its_answer_is_the_pick() {
    let shop = Shop::new().await;
    let w = &shop.w;
    let other = shop.spare().await;
    w.sql("UPDATE connections SET device_label='Studio' WHERE workspace_id=$1")
        .await;
    for (nth, goes) in [(0, false), (1, true), (2, false)] {
        let issue = shop.at_work().await;
        let card = Id::new_v4();
        let stops = || shop.stops(w.ada_agent, limited(), Some(&issue), Some(card));
        let go = stops().await.unwrap().go.unwrap();
        // After a lost answer it is the same card and the same word.
        assert_eq!(stops().await.unwrap().go, Some(go.clone()));
        let inbox = w.inbox(shop.ada).await;
        assert_eq!(inbox.len(), 1, "{inbox:?}");
        let card = w.request(shop.ada, &json!({"id":card})).await;
        let options = json!([go, "Give it to other on Studio", "Leave it"]);
        assert_eq!(card["options"], options);
        assert!(go.starts_with("Go on at ") && go.ends_with(" UTC"), "{go}");
        let question = s(&card["question"]);
        assert!(question.starts_with("Claude Code on Studio reached its usage limit until "));
        assert!(!card.to_string().contains("_gives"), "{card}");
        let answer = json!({"id":card["id"],"expected":card["rev"],"reply":{"type":"answer","text":options[nth]}});
        assert!(
            w.call(shop.bob, "request.answer", answer.clone())
                .await
                .is_err()
        );
        w.ok(shop.ada, "request.answer", answer).await;
        assert_eq!(shop.held(w.ada_agent, &issue).await.is_some(), goes);
        if goes {
            shop.moved(w.ada_agent, &issue, other).await;
            w.to(other, &issue, "todo").await;
        }
    }
    // A session of a person has no issue, and nobody is asked for one.
    let card = Id::new_v4();
    let halted = Some(Halted::SignedOut);
    let paused = shop.stops(w.ada_agent, halted, None, Some(card)).await;
    assert_eq!(paused.unwrap().go.as_deref(), Some("Go on"));
    let card = w.request(shop.ada, &json!({"id":card})).await;
    assert_eq!(card["options"], json!(["Go on", "Leave it"]));
}
