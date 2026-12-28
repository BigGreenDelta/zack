//! What a blocked issue and finished work look like from outside.
use super::*;

async fn op(lab: &Lab, who: &Device, name: &str, input: Value) -> Res {
    who.op(lab, name, input, &format!("ready-{}", Id::new_v4()))
        .await
}
async fn issue(lab: &Lab, who: &Device, fields: Value) -> Value {
    let input = json!({ "id": Id::new_v4(), "mode": "commit", "fields": fields });
    op(lab, who, "issue.create", input).await.is(200).json()["data"]["value"].clone()
}

#[tokio::test]
async fn a_refused_start_never_names_the_hidden_blocker() {
    let lab = Lab::new().await;
    let (_, cookie) = lab.owner().await;
    let owner = lab.connect(&cookie, "Zack for Mac", "zack-app").await;
    let (_, email) = lab.human("noor", "member").await;
    let cookie = lab.sign_in(&email).await;
    let noor = lab.connect(&cookie, "Zack for Mac", "zack-app").await;
    let secret = json!({ "title": "Quiet acquisition", "scope": "private" });
    let secret = issue(&lab, &owner, secret).await;
    let task = issue(&lab, &owner, json!({ "title": "Task" })).await;
    let edge = json!({ "id": secret["id"], "expected": secret["rev"], "to": task["id"], "relation": "blocks", "remove": false });
    op(&lab, &owner, "issue.relate", edge).await.is(200);

    let start = json!({ "id": task["id"], "expected": task["rev"], "status": "in_progress" });
    let refused = op(&lab, &noor, "issue.transition", start).await;
    let error = refused.is(409).json()["error"].clone();
    assert_eq!(error["message"], "Another open issue blocks this one.");
    let text = error.to_string();
    assert!(!text.contains("Quiet") && !text.contains(secret["id"].as_str().unwrap()));
}

#[tokio::test]
async fn the_front_page_lists_finished_work_for_its_person() {
    let lab = Lab::new().await;
    let (_, cookie) = lab.owner().await;
    let owner = lab.connect(&cookie, "Zack for Mac", "zack-app").await;
    let (_, email) = lab.human("noor", "member").await;
    let other = lab.sign_in(&email).await;
    let task = issue(&lab, &owner, json!({ "title": "Refund flow" })).await;
    let shown = async |cookie: &str| {
        let page = lab.get("/", cookie).await.is(200).body;
        page.contains("Finished work") && page.contains("Refund flow")
    };
    assert!(!shown(&cookie).await);
    let done = json!({ "id": task["id"], "expected": task["rev"], "status": "in_review" });
    op(&lab, &owner, "issue.transition", done).await.is(200);
    assert!(shown(&cookie).await);
    assert!(!shown(&other).await, "it waits for somebody else");
}

#[tokio::test]
async fn an_answer_from_the_page_becomes_a_comment_only_if_the_page_said_so() {
    let lab = Lab::new().await;
    let (id, cookie) = lab.owner().await;
    let owner = lab.connect(&cookie, "Zack for Mac", "zack-app").await;
    let page = async |on: Option<&Value>| {
        let ask = Id::new_v4();
        let mut input = json!({ "id": ask, "to": id, "question": "Ship it?", "options": ["Yes", "No"], "deadline": Utc::now() + TimeDelta::minutes(30) });
        if let Some(on) = on {
            input["issue"] = on["id"].clone();
        }
        op(&lab, &owner, "request.ask", input).await.is(200);
        let path = format!("/approve/{ask}");
        let page = lab.get(&path, &cookie).await.is(200);
        (path, page)
    };
    let shared = issue(&lab, &owner, json!({ "title": "Shared" })).await;
    let line = format!("Everyone who can see Z-{} can read this.", shared["number"]);
    let comments = async || {
        let input = json!({ "ref": format!("issue:{}", shared["id"].as_str().unwrap()) });
        let detail = op(&lab, &owner, "issue.get", input).await.is(200).json();
        detail["data"]["comments"]["items"]
            .as_array()
            .unwrap()
            .len()
    };
    // A button says as much as typed words. A page from before the update sends no `told`.
    let mut expected = 0;
    for told in [false, true] {
        for (action, answer) in [("option:0", ""), ("answer", "Tomorrow")] {
            let (path, page) = page(Some(&shared)).await;
            let line_at = page.body.find(&line).unwrap();
            assert!(line_at < page.body.find("value=\"option:0\"").unwrap());
            assert_eq!(page.body.matches("name=\"told\"").count(), 2);
            let (csrf, rev) = (page.hidden("csrf"), page.hidden("rev"));
            let mut fields = vec![
                ("csrf", csrf.as_str()),
                ("rev", rev.as_str()),
                ("action", action),
                ("answer", answer),
            ];
            if told {
                fields.push(("told", "1"));
                expected += 1;
            }
            let sent = lab.submit(&path, &cookie, &fields).await;
            assert!(sent.status.is_success() || sent.status.is_redirection());
            let after = lab.get(&path, &cookie).await.is(200).body;
            assert!(!after.contains("value=\"option:0\""), "it is answered");
            assert_eq!(comments().await, expected, "{action} {told}");
        }
    }
    // A private issue has no other readers, and without an issue there is no comment.
    let secret = json!({ "title": "Quiet", "scope": "private" });
    let secret = issue(&lab, &owner, secret).await;
    for on in [Some(&secret), None] {
        let (_, page) = page(on).await;
        assert!(!page.body.contains("can read this") && !page.body.contains("told"));
    }
}
