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
}

#[tokio::test]
async fn an_agent_waiting_for_approval_can_attach_to_suggestions_and_comments() {
    let w = World::new().await;
    w.policy(w.ada_agent, json!({"commit":false})).await;
    let source = w.issue(w.ada, "Source").await;
    let issue = w.issue(w.ada, "Shared").await;
    let upload = w.ok(w.ada_agent, "file.add", small()).await;
    let get = json!({"id":upload["id"]});
    assert_eq!(w.err(w.ada_agent, "file.get", get.clone()).await, NotFound);
    let suggestion = w
        .ok(
            w.ada_agent,
            "issue.update",
            json!({"id":issue["id"],"expected":"1","patch":{"body":upload["markdown"]},
                "evidence":proof(s(&source["id"]))}),
        )
        .await;
    assert_eq!(suggestion["type"], "proposal");
    w.ok(w.ada_agent, "file.get", get.clone()).await;
    w.ok(w.ada, "file.get", get.clone()).await;
    // Even a comment from the same connection cannot publish the pending file.
    let second = w.ok(w.ada_agent, "file.add", small()).await;
    let body = format!("{} {}", s(&upload["markdown"]), s(&second["markdown"]));
    w.ok(
        w.ada_agent,
        "issue.comment",
        json!({"id":id(),"issue":issue["id"],"body":body}),
    )
    .await;
    w.ok(w.bob, "file.get", json!({"id":second["id"]})).await;
    assert_eq!(w.err(w.bob, "file.get", get.clone()).await, NotFound);
    w.ok(
        w.ada,
        "proposal.resolve",
        json!({"id":suggestion["value"]["id"],"expected":"1","decision":"approve"}),
    )
    .await;
    w.ok(w.bob, "file.get", get).await;
}

#[tokio::test]
async fn files_follow_comments_and_current_page_text() {
    let w = World::new().await;
    let issue = w.issue(w.ada, "Work").await;
    let upload = w.ok(w.ada, "file.add", small()).await;
    let get = json!({"id":upload["id"]});
    let comment = id();
    w.ok(
        w.ada,
        "issue.comment",
        json!({"id":comment,"issue":issue["id"],"body":upload["markdown"]}),
    )
    .await;
    w.ok(w.bob, "file.get", get.clone()).await;
    let replacement = w.ok(w.ada, "file.add", small()).await;
    w.ok(
        w.ada,
        "comment.edit",
        json!({"id":comment,"expected":"1","body":replacement["markdown"]}),
    )
    .await;
    assert_eq!(w.err(w.bob, "file.get", get).await, NotFound);
    let get = json!({"id":replacement["id"]});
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
    // The original connection also spent its right to attach on the first save.
    w.issue_with(
        w.ada,
        json!({"title":"Another copy","body":upload["markdown"]}),
    )
    .await;
    assert_eq!(w.err(w.bob, "file.get", get.clone()).await, NotFound);
    // Restore saves the old text on the same page with its current scope.
    let other = w.connect(w.ada.actor).await;
    let old = w
        .ok(other, "page.get", json!({"ref":"wiki:draft","version":"1"}))
        .await;
    assert_eq!(old["markdown"], upload["markdown"]);
    w.ok(
        other,
        "page.save",
        text(&page, "2", "draft", s(&old["markdown"]), "workspace"),
    )
    .await;
    w.ok(w.bob, "file.get", get).await;
}

#[tokio::test]
async fn undoing_an_issue_edit_brings_back_its_file() {
    let w = World::new().await;
    let upload = w.ok(w.ada, "file.add", small()).await;
    let get = json!({"id":upload["id"]});
    let issue = w
        .issue_with(w.ada, json!({"title":"Work","body":upload["markdown"]}))
        .await;
    w.ok(
        w.ada,
        "issue.update",
        json!({"id":issue["id"],"expected":"1","patch":{"body":"Oops"}}),
    )
    .await;
    assert_eq!(w.err(w.bob, "file.get", get.clone()).await, NotFound);
    w.undo(w.ada, &w.last_event(w.ada, "issue.update").await)
        .await
        .unwrap();
    w.ok(w.bob, "file.get", get).await;
}

#[tokio::test]
async fn undoing_a_page_edit_brings_back_its_file() {
    let w = World::new().await;
    let upload = w.ok(w.ada, "file.add", small()).await;
    let get = json!({"id":upload["id"]});
    let page = id();
    let save = |rev: &str, body: &str| text(&page, rev, "notes", body, "private");
    w.ok(w.ada, "page.save", save("0", s(&upload["markdown"])))
        .await;
    w.ok(w.ada, "page.save", save("1", "Oops")).await;
    assert_eq!(w.err(w.ada, "file.get", get.clone()).await, NotFound);
    w.undo(w.ada, &w.last_event(w.ada, "page.save").await)
        .await
        .unwrap();
    w.ok(w.ada, "file.get", get.clone()).await;
    assert_eq!(w.err(w.bob, "file.get", get).await, NotFound);
}

#[tokio::test]
async fn a_save_between_cut_and_paste_closes_the_file_only_until_paste() {
    let w = World::new().await;
    let upload = w.ok(w.ada, "file.add", small()).await;
    let get = json!({"id":upload["id"]});
    let page = id();
    let link = s(&upload["markdown"]);
    let save = |rev: &str, body: &str| text(&page, rev, "notes", body, "workspace");
    w.ok(w.ada, "page.save", save("0", &format!("{link}\nNotes")))
        .await;
    w.ok(w.ada, "page.save", save("1", "Notes")).await;
    assert_eq!(w.err(w.bob, "file.get", get.clone()).await, NotFound);
    w.ok(w.ada, "page.save", save("2", &format!("Notes\n{link}")))
        .await;
    w.ok(w.bob, "file.get", get).await;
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

#[tokio::test]
async fn the_documented_report_lists_only_completed_files_without_a_current_link() {
    let report = include_str!("../../../../docs/API_CONTRACT.md")
        .split_once("### Files without a current link")
        .unwrap()
        .1
        .split_once("```sql\n")
        .unwrap()
        .1
        .split_once("\n```")
        .unwrap()
        .0
        .trim_end_matches(';');
    let w = World::new().await;
    let unused = async || {
        sqlx::query_as::<_, (Id, i32, Time)>(&format!(
            "SELECT id,bytes,created_at FROM ({report}) report WHERE workspace_id=$1"
        ))
        .bind(w.ws)
        .fetch_all(&w.admin)
        .await
        .unwrap()
    };
    let part =
        json!({"name":"large","last":false,"data":STANDARD.encode(vec![7; FILE_PART as usize])});
    let first = w.ok(w.ada, "file.add", part).await;
    assert!(unused().await.is_empty());
    let file = w
        .ok(
            w.ada,
            "file.add",
            json!({"id":first["id"],"offset":first["offset"],"last":true,"data":"AQ=="}),
        )
        .await;
    let rows = unused().await;
    assert_eq!(rows.len(), 1);
    assert_eq!(json!(rows[0].0), file["id"]);
    assert_eq!(rows[0].1, FILE_PART as i32 + 1);
    let page = id();
    let save = |rev: &str, body: &str| text(&page, rev, "notes", body, "private");
    w.ok(w.ada, "page.save", save("0", s(&file["markdown"])))
        .await;
    let draft = w.ok(w.ada, "file.add", small()).await;
    let proposed = w
        .ok(
            w.ada,
            "issue.create",
            json!({"id":id(),"mode":"draft","fields":{"title":"Draft","body":draft["markdown"]}}),
        )
        .await;
    assert_eq!(proposed["type"], "proposal");
    assert!(unused().await.is_empty());
    w.ok(w.ada, "page.save", save("1", "Removed")).await;
    assert_eq!(unused().await, rows);
    w.ok(w.ada, "page.save", save("2", s(&file["markdown"])))
        .await;
    w.ok(
        w.ada,
        "proposal.resolve",
        json!({"id":proposed["value"]["id"],"expected":"1","decision":"reject"}),
    )
    .await;
    let rows = unused().await;
    assert_eq!(rows.len(), 1);
    assert_eq!(json!(rows[0].0), draft["id"]);
}
