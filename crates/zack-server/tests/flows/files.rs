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
