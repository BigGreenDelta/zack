use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};

#[tokio::test]
async fn downloads_require_the_parent_and_never_serve_active_content() {
    let lab = Lab::new().await;
    let (_, cookie) = lab.owner().await;
    let (_, email) = lab.human("jo", "member").await;
    let other = lab.sign_in(&email).await;
    for (text, kind, disposition) in [
        (
            "<svg onload='bad()'/>",
            "application/octet-stream",
            "attachment",
        ),
        ("GIF89a", "image/gif", "inline"),
    ] {
        let input = json!({"name":"photo.png","data":STANDARD.encode(text),"last":true});
        let file = lab
            .browser_op(&cookie, "file.add", &input)
            .await
            .is(200)
            .json()["data"]
            .clone();
        let url = format!("/api/v1/files/{}", file["id"].as_str().unwrap());
        lab.get(&url, &cookie).await.is(404);
        let issue = json!({"id":Id::new_v4(),"mode":"commit","fields":{
            "title":"Example","body":file["markdown"],"scope":"private"
        }});
        lab.browser_op(&cookie, "issue.create", &issue)
            .await
            .is(200);
        lab.get(&url, "").await.is(401);
        lab.get(&url, &other).await.is(404);
        let result = lab.get(&url, &cookie).await.is(200);
        assert_eq!(result.body, text);
        assert_eq!(result.header("content-type"), kind);
        assert!(
            result
                .header("content-disposition")
                .starts_with(disposition)
        );
        assert_eq!(result.header("x-content-type-options"), "nosniff");
        assert!(result.header("content-security-policy").contains("sandbox"));
        assert!(result.header("cache-control").contains("no-store"));
    }
}

#[tokio::test]
async fn phone_attaches_to_new_issues_and_comments_and_shows_wiki_pictures() {
    let lab = Lab::new().await;
    let (_, cookie) = lab.owner().await;
    let upload = async |data: &str| {
        let input = json!({"name":"sample","data":STANDARD.encode(data),"last":true});
        lab.browser_op(&cookie, "file.add", &input)
            .await
            .is(200)
            .json()["data"]
            .clone()
    };
    let new = lab.get("/issues/new", &cookie).await.is(200);
    check_page("new", &new);
    assert!(new.body.contains("data-attach"));
    let image = upload("GIF89a").await;
    let created = lab
        .submit(
            "/issues/new",
            &cookie,
            &[
                ("csrf", &new.hidden("csrf")),
                ("title", "Picture"),
                ("text", image["markdown"].as_str().unwrap()),
            ],
        )
        .await
        .is(303);
    let path = created.header("location");
    let issue = lab.get(path, &cookie).await.is(200);
    let url = format!("/api/v1/files/{}", image["id"].as_str().unwrap());
    assert!(issue.body.contains(&format!("src=\"{url}\"")));
    lab.get(&url, &cookie).await.is(200);
    assert!(issue.body.contains("data-attach"));
    let file = upload("sample text").await;
    lab.submit(
        path,
        &cookie,
        &[
            ("csrf", &issue.hidden("csrf")),
            ("action", "comment"),
            ("text", file["markdown"].as_str().unwrap()),
        ],
    )
    .await
    .is(303);
    let link = format!("/api/v1/files/{}", file["id"].as_str().unwrap());
    let issue = lab.get(path, &cookie).await.is(200);
    assert!(issue.body.contains(&format!("href=\"{link}\"")));
    assert_eq!(lab.get(&link, &cookie).await.is(200).body, "sample text");
    let wiki = upload("GIF89a").await;
    let markdown = format!(
        "{}\n![remote](https://images.example.test/x)",
        wiki["markdown"].as_str().unwrap()
    );
    let input = json!({"id":Id::new_v4(),"expected":"0","title":"Examples","slug":"examples","scope":"workspace","purpose":"knowledge","markdown":markdown});
    lab.browser_op(&cookie, "page.save", &input).await.is(200);
    let page = lab.get("/wiki/examples", &cookie).await.is(200);
    assert_eq!(page.body.matches("<img ").count(), 1);
    assert!(!page.body.contains("src=\"https:"));
}

#[tokio::test]
async fn mcp_files_stay_inline_and_require_the_right_tool() {
    let lab = Lab::new().await;
    let (_, cookie) = lab.owner().await;
    let device = lab.connect(&cookie, "Work", "zack-cli").await;
    let input = json!({"name":"sample","last":true,"data":STANDARD.encode([3;9000])});
    let args = json!({"op":"file.add","input":input,"idempotency_key":"file-add-0000001"});
    assert!(device.tool(&lab, "/mcp", "zack_read", args.clone()).await.1);
    let (added, failed) = device.tool(&lab, "/mcp", "zack_write", args).await;
    assert!(!failed, "{added}");
    let file = &added["data"];
    let issue = json!({"id":Id::new_v4(),"mode":"commit","fields":{"title":"Sample","body":file["markdown"]}});
    device
        .op(&lab, "issue.create", issue, "issue-for-file-0001")
        .await
        .is(200);
    let args = json!({"op":"file.get","input":{"id":file["id"],"limit":196608}});
    let (reply, failed) = device.tool(&lab, "/mcp", "zack_read", args).await;
    assert!(!failed, "{reply}");
    assert_eq!(reply["data"]["next"], 3072);
    assert_eq!(reply["data"]["data"], STANDARD.encode([3; 3072]));
    assert!(reply.get("file").is_none());
}

#[tokio::test]
async fn downloads_stop_when_the_parent_closes_between_parts() {
    use futures_util::StreamExt;

    let lab = Lab::new().await;
    let (_, cookie) = lab.owner().await;
    let (_, email) = lab.human("jo", "member").await;
    let other = lab.sign_in(&email).await;
    let n = zack_proto::FILE_PART;
    let first = json!({"name":"sample","last":false,"data":STANDARD.encode(vec![7; n as usize])});
    let added = lab
        .browser_op(&cookie, "file.add", &first)
        .await
        .is(200)
        .json();
    let id = added["data"]["id"].as_str().unwrap();
    let last = json!({"id":id,"offset":n,"last":true,"data":"AQ=="});
    let file = lab
        .browser_op(&cookie, "file.add", &last)
        .await
        .is(200)
        .json();
    let issue = Id::new_v4();
    let input = json!({"id":issue,"mode":"commit","fields":{"title":"Large","body":file["data"]["markdown"]}});
    lab.browser_op(&cookie, "issue.create", &input)
        .await
        .is(200);
    let request = Request::get(format!("/api/v1/files/{id}"))
        .header(header::COOKIE, other)
        .extension(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 4000))))
        .body(Body::empty())
        .unwrap();
    let reply = lab.router.clone().oneshot(request).await.unwrap();
    assert_eq!(reply.status(), StatusCode::OK);
    let mut stream = reply.into_body().into_data_stream();
    assert_eq!(stream.next().await.unwrap().unwrap().len(), n as usize);
    let hide = json!({"id":issue,"expected":"1","patch":{"scope":"private"}});
    lab.browser_op(&cookie, "issue.update", &hide).await.is(200);
    assert!(stream.next().await.unwrap().is_err());
}
