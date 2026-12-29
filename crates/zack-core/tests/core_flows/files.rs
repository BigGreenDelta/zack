use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};

fn small() -> Value {
    json!({"name":"example.png","last":true,"data":STANDARD.encode("<script>")})
}

#[tokio::test]
async fn files_follow_the_original_parent_even_if_someone_copies_the_link() {
    let w = World::new().await;
    let upload = w.ok(w.ada, "file.add", small()).await;
    let get = json!({"id":upload["id"]});
    // No parent yet, even for another connection of the same person.
    let other = w.connect(w.ada.actor).await;
    assert_eq!(w.err(other, "file.get", get.clone()).await, NotFound);
    let link = &upload["markdown"];
    w.issue_with(w.bob, json!({"title":"Copied","body":link}))
        .await;
    assert_eq!(w.err(w.bob, "file.get", get.clone()).await, NotFound);
    let issue = w
        .issue_with(
            w.ada,
            json!({"title":"Original","body":link,"scope":"private"}),
        )
        .await;
    let read = w.ok(other, "file.get", get.clone()).await;
    assert_eq!(read["mime"], "application/octet-stream");
    assert_eq!(read["data"], small()["data"]);
    for who in [w.bob, w.ada_agent, w.bob_agent] {
        assert_eq!(w.err(who, "file.get", get.clone()).await, NotFound);
    }
    w.trust(w.ada_agent, true).await;
    w.ok(w.ada_agent, "file.get", get.clone()).await;
    w.trust(w.ada_agent, false).await;
    assert_eq!(w.err(w.ada_agent, "file.get", get.clone()).await, NotFound);
    w.narrow(&issue, "workspace").await;
    w.ok(w.bob, "file.get", get.clone()).await;
    w.narrow(&issue, "private").await;
    assert_eq!(w.err(w.bob, "file.get", get.clone()).await, NotFound);
    w.policy(w.bob_agent, json!({"commit":false})).await;
    assert_eq!(w.err(w.bob_agent, "file.add", small()).await, Forbidden);
}

#[tokio::test]
async fn files_follow_comments_and_current_page_text() {
    let w = World::new().await;
    let issue = w.issue(w.ada, "Work").await;
    let upload = w.ok(w.ada, "file.add", small()).await;
    let get = json!({"id":upload["id"]});
    w.ok(
        w.ada,
        "issue.comment",
        json!({"id":id(),"issue":issue["id"],"body":upload["markdown"]}),
    )
    .await;
    w.ok(w.bob, "file.get", get.clone()).await;
    w.narrow(&issue, "private").await;
    assert_eq!(w.err(w.bob, "file.get", get).await, NotFound);
    let upload = w.ok(w.ada, "file.add", small()).await;
    let get = json!({"id":upload["id"]});
    let page = id();
    w.ok(
        w.ada,
        "page.save",
        text(&page, "0", "draft", s(&upload["markdown"]), "private"),
    )
    .await;
    w.ok(w.ada, "file.get", get.clone()).await;
    assert_eq!(w.err(w.bob, "file.get", get.clone()).await, NotFound);
    w.ok(
        w.ada,
        "page.save",
        text(
            &page,
            "1",
            "draft",
            "Published without the file",
            "workspace",
        ),
    )
    .await;
    assert_eq!(w.err(w.bob, "file.get", get.clone()).await, NotFound);
    assert_eq!(w.err(w.ada, "file.get", get.clone()).await, NotFound);
    // Copying the old URL into the same page cannot revive a withdrawn grant.
    let other = w.connect(w.ada.actor).await;
    w.ok(
        other,
        "page.save",
        text(&page, "2", "draft", s(&upload["markdown"]), "workspace"),
    )
    .await;
    assert_eq!(w.err(w.bob, "file.get", get.clone()).await, NotFound);
    // The original connection also spent its right to attach on the first save.
    w.issue_with(
        w.ada,
        json!({"title":"Another copy","body":upload["markdown"]}),
    )
    .await;
    assert_eq!(w.err(w.bob, "file.get", get).await, NotFound);
}

#[tokio::test]
async fn files_enforce_part_order_owner_and_total_size() {
    let mut w = World::new().await;
    assert_eq!(w.core.file_limit, 50 * 1024 * 1024);
    Arc::get_mut(&mut w.core).unwrap().file_limit = FILE_PART + 1;
    let bytes = vec![7u8; FILE_PART as usize];
    let part = json!({"name":"part.bin","last":false,"data":STANDARD.encode(&bytes)});
    let first = w.ok(w.ada, "file.add", part).await;
    assert!(first.get("markdown").is_none());
    let get = json!({"id":first["id"]});
    assert_eq!(w.err(w.ada, "file.get", get.clone()).await, NotFound);
    let mut last = json!({"id":first["id"],"offset":first["offset"],"last":true,"data":"AQI="});
    assert_eq!(w.err(w.ada, "file.add", last.clone()).await, TooLarge);
    last["data"] = json!("AQ==");
    for who in [w.bob, w.connect(w.ada.actor).await] {
        assert_eq!(w.err(who, "file.add", last.clone()).await, NotFound);
    }
    let end = w.ok(w.ada, "file.add", last.clone()).await;
    assert_eq!(w.err(w.ada, "file.add", last).await, NotFound);
    w.issue_with(w.ada, json!({"title":"Binary","body":end["markdown"]}))
        .await;
    let read = w.ok(w.bob, "file.get", get.clone()).await;
    assert_eq!(read["data"], STANDARD.encode(bytes));
    assert_eq!(read["next"], FILE_PART);
    let read = w
        .ok(
            w.bob,
            "file.get",
            json!({"id":first["id"],"offset":read["next"]}),
        )
        .await;
    assert_eq!(read["data"], "AQ==");
    assert!(read.get("next").is_none());
    Arc::get_mut(&mut w.core).unwrap().file_limit = FILE_PART;
    assert_eq!(w.err(w.bob, "file.get", get).await, TooLarge);
}

#[tokio::test]
async fn files_in_a_draft_wait_for_the_reviewer() {
    let w = World::new().await;
    let source = w.issue(w.ada, "Source").await;
    let upload = w.ok(w.ada_agent, "file.add", small()).await;
    let get = json!({"id":upload["id"]});
    let draft = json!({"id":id(),"mode":"draft","fields":{"title":"Maybe","body":upload["markdown"]},
        "evidence":proof(s(&source["id"]))});
    let proposal = w.ok(w.ada_agent, "issue.create", draft).await["value"].clone();
    w.ok(w.ada, "file.get", get.clone()).await;
    w.ok(w.ada_agent, "file.get", get.clone()).await;
    assert_eq!(w.err(w.bob, "file.get", get.clone()).await, NotFound);
    w.ok(
        w.ada,
        "proposal.resolve",
        json!({"id":proposal["id"],"expected":"1","decision":"approve"}),
    )
    .await;
    w.ok(w.bob, "file.get", get).await;
}
