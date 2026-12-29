//! "@Name" in a comment reaches that person, once, and nobody who may not read the issue.
use super::*;

async fn op(lab: &Lab, who: &Device, name: &str, input: Value) -> Res {
    let key = format!("mention-{}", Id::new_v4());
    who.op(lab, name, input, &key).await
}
async fn issue(lab: &Lab, who: &Device, fields: Value) -> Value {
    let input = json!({ "id": Id::new_v4(), "mode": "commit", "fields": fields });
    op(lab, who, "issue.create", input).await.is(200).json()["data"]["value"].clone()
}
/// The mentions that wait for somebody: request, question, issue.
async fn told(lab: &Lab, person: Id) -> Vec<(Id, String)> {
    sqlx::query_as(
        "SELECT id,body->>'question' FROM requests WHERE workspace_id=$1 AND target_id=$2
           AND body->>'mention' IS NOT NULL AND state='pending' ORDER BY created_at",
    )
    .bind(lab.ws)
    .bind(person)
    .fetch_all(&lab.pool)
    .await
    .unwrap()
}
/// The version of a request that a device has.
async fn rev_of(lab: &Lab, request: Id) -> String {
    sqlx::query_scalar("SELECT rev::text FROM requests WHERE workspace_id=$1 AND id=$2")
        .bind(lab.ws)
        .bind(request)
        .fetch_one(&lab.pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_mention_reaches_the_person_it_names() {
    let lab = Lab::new().await;
    let (mara, mara_cookie) = lab.owner().await;
    let owner = lab.connect(&mara_cookie, "Zack for Mac", "zack-app").await;
    let (noor, email) = lab.human("noor", "member").await;
    let noor_cookie = lab.sign_in(&email).await;
    let member = lab.connect(&noor_cookie, "Zack for Mac", "zack-app").await;
    let task = issue(&lab, &owner, json!({ "title": "Refund flow" })).await;

    // Twice in one comment is one card, and nobody is told of their own words.
    let text = "@mara can you look? @Mara, it is about @noor's part.";
    let comment = json!({ "id": Id::new_v4(), "issue": task["id"], "body": text });
    let sent = member
        .op(&lab, "issue.comment", comment.clone(), "mention-only-once")
        .await;
    let event = sent.is(200).json()["event_id"].clone();
    // The same write again, as after a lost reply.
    member
        .op(&lab, "issue.comment", comment, "mention-only-once")
        .await
        .is(200);
    let cards = told(&lab, mara).await;
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].1, text);
    assert!(told(&lab, noor).await.is_empty());

    // It is in the Inbox and holds nothing up.
    let inbox = op(&lab, &owner, "inbox.list", json!({}))
        .await
        .is(200)
        .json();
    let card = &inbox["data"]["items"][0];
    assert_eq!(card["summary"], text);
    assert!(card["waiting"].is_null(), "{card}");

    // On the phone as well, with one button that puts it away.
    let front = lab.get("/", &mara_cookie).await.is(200).body;
    assert!(front.contains("Mention") && front.contains("can you look?"));
    let path = format!("/approve/{}", cards[0].0);
    let page = lab.get(&path, &mara_cookie).await.is(200);
    assert!(page.body.contains("mentioned you") && page.body.contains("Done"));
    let (csrf, seen) = (page.hidden("csrf"), page.hidden("rev"));
    let fields = [("csrf", &*csrf), ("rev", &*seen), ("action", "seen")];
    let done = lab.submit(&path, &mara_cookie, &fields).await;
    assert!(done.status.is_redirection(), "{}", done.body);
    assert!(told(&lab, mara).await.is_empty());
    let front = lab.get("/", &mara_cookie).await.is(200).body;
    assert!(!front.contains("can you look?"));
    let page = lab.get(&path, &mara_cookie).await.is(200).body;
    assert!(page.contains("You have read this."), "{page}");
    // Whoever wrote it is not told that it was read.
    let heard = lab
        .count(&format!(
            "SELECT count(*) FROM sync_log WHERE workspace_id=$1 AND signals @> '[{{\"kind\":\"outcome\",\"to\":[\"{noor}\"]}}]'"
        ))
        .await;
    assert_eq!(heard, 0);
    assert!(event.is_string());

    // The app puts it away with the same right, and only the one who is named has it.
    let input = json!({ "id": Id::new_v4(), "issue": task["id"], "body": "@mara and one more" });
    op(&lab, &member, "issue.comment", input).await.is(200);
    let one = told(&lab, mara).await[0].0;
    let (ines, email) = lab.human("ines", "member").await;
    let ines_cookie = lab.sign_in(&email).await;
    let other = lab.connect(&ines_cookie, "Zack for Mac", "zack-app").await;
    let end = json!({ "id": one, "expected": rev_of(&lab, one).await, "reason": "Seen" });
    let refused = op(&lab, &other, "request.stop", end.clone()).await;
    assert!(refused.status.is_client_error(), "{}", refused.body);
    assert_eq!(told(&lab, mara).await.len(), 1);
    // Not even the one who wrote it: it stays unread until the other one read it.
    let refused = op(&lab, &member, "request.stop", end.clone()).await;
    assert!(refused.is(403).body.contains("forbidden"));
    assert_eq!(told(&lab, mara).await.len(), 1);
    assert_eq!(rev_of(&lab, one).await, end["expected"]);
    op(&lab, &owner, "request.stop", end).await.is(200);
    assert!(told(&lab, mara).await.is_empty());

    // A notice is put away like that too. A question still needs its answer.
    for notice in [true, false] {
        let id = Id::new_v4();
        let soon = chrono::Utc::now() + chrono::Duration::hours(1);
        let ask = json!({ "id": id, "to": mara, "question": "Look at your laptop", "notice": notice, "deadline": soon });
        op(&lab, &member, "request.ask", ask).await.is(200);
        // The page has the same button for it, and none for a question.
        let path = format!("/approve/{id}");
        let page = lab.get(&path, &mara_cookie).await.is(200);
        assert_eq!(
            page.body.contains("value=\"seen\""),
            notice,
            "{}",
            page.body
        );
        if notice {
            let (csrf, rev) = (page.hidden("csrf"), page.hidden("rev"));
            let fields = [("csrf", &*csrf), ("rev", &*rev), ("action", "seen")];
            let done = lab.submit(&path, &mara_cookie, &fields).await;
            assert!(done.status.is_redirection(), "{}", done.body);
            let page = lab.get(&path, &mara_cookie).await.is(200).body;
            assert!(page.contains("You have read this."), "{page}");
            continue;
        }
        let end = json!({ "id": id, "expected": rev_of(&lab, id).await, "reason": "Seen" });
        let ended = op(&lab, &owner, "request.stop", end).await;
        assert!(ended.body.contains("forbidden"), "{}", ended.body);
    }
    assert_ne!(ines, noor);

    // Words in a quote or in code name nobody.
    for body in ["> @mara said so\n\nDone.", "run `@mara`"] {
        let input = json!({ "id": Id::new_v4(), "issue": task["id"], "body": body });
        op(&lab, &member, "issue.comment", input).await.is(200);
    }
    assert!(told(&lab, mara).await.is_empty());

    // Taking the comment back takes the card with it.
    let input = json!({ "id": Id::new_v4(), "issue": task["id"], "body": "@mara never mind" });
    let sent = op(&lab, &member, "issue.comment", input)
        .await
        .is(200)
        .json();
    assert_eq!(told(&lab, mara).await.len(), 1);
    let undo = json!({ "event_id": sent["event_id"] });
    op(&lab, &member, "event.undo", undo).await.is(200);
    assert!(told(&lab, mara).await.is_empty());
}

#[tokio::test]
async fn a_mention_stays_with_those_who_read_the_issue() {
    let lab = Lab::new().await;
    let (_, cookie) = lab.owner().await;
    let owner = lab.connect(&cookie, "Zack for Mac", "zack-app").await;
    let (noor, _) = lab.human("noor", "member").await;
    let (gone, _) = lab.human("ines", "member").await;
    lab.exec("UPDATE actors SET enabled=false WHERE handle='ines'")
        .await;
    for (scope, reached) in [("private", 0), ("workspace", 1)] {
        let on = issue(&lab, &owner, json!({ "title": "Quiet", "scope": scope })).await;
        let input = json!({ "id": Id::new_v4(), "issue": on["id"], "body": "@noor @ines look" });
        op(&lab, &owner, "issue.comment", input).await.is(200);
        assert_eq!(told(&lab, noor).await.len(), reached, "{scope}");
        assert!(told(&lab, gone).await.is_empty());
    }
}
