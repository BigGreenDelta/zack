use super::*;

#[tokio::test]
async fn only_the_signed_in_owner_can_allow_page_changes() {
    let desk = Desk::new().await;
    let me = desk.agent.id("actor_id");
    let (_, other, ..) = desk.colleague().await;
    let policy = async || -> Value {
        sqlx::query_scalar("SELECT policy FROM actors WHERE id=$1")
            .bind(me)
            .fetch_one(&desk.lab.pool)
            .await
            .unwrap()
    };
    let form_page = desk.lab.get("/agents", &desk.cookie).await.is(200);
    assert!(form_page.body.contains(">Allow changing wiki pages<"));
    desk.switch(&other, me, "pages").await;
    let csrf = form_page.hidden("csrf");
    let id = me.to_string();
    let fields = [("csrf", csrf.as_str()), ("agent", &id), ("action", "pages")];
    for device in [&desk.agent, &desk.person] {
        let request = Request::post("/agents")
            .header(header::CONTENT_TYPE, FORM)
            .header(header::AUTHORIZATION, device.bearer())
            .header(header::ORIGIN, ORIGIN)
            .header("sec-fetch-site", "same-origin");
        let reply = desk.lab.send(request.body(Body::from(form(&fields))).unwrap()).await;
        assert!(!reply.status.is_success() && !reply.status.is_redirection());
    }
    assert_eq!(policy().await, json!({}));
    desk.switch(&desk.cookie, me, "ask").await.is(303);
    desk.switch(&desk.cookie, me, "pages").await.is(303);
    assert_eq!(policy().await, json!({"commit":false, "pages":true}));
    let page = desk.lab.get("/agents", &desk.cookie).await.is(200);
    assert!(page.body.contains(">Require review for wiki pages<"));
    desk.switch(&desk.cookie, me, "alone").await.is(303);
    assert_eq!(policy().await, json!({"pages":true}));
    desk.switch(&desk.cookie, me, "suggest").await.is(303);
    assert_eq!(policy().await, json!({}));
}
