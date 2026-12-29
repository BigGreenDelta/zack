//! What a person says to a quiet session of their agent, and who may say and hear it.
use super::*;

async fn signed(lab: &Lab, who: &Device, path: &str, body: &str) -> Res {
    let bearer = who.bearer();
    let extra = [("authorization", bearer.as_str())];
    let (kind, token) = ("application/json", who.text("access_token"));
    let body = body.to_owned();
    lab.proven(&who.key, "POST", path, kind, body, token, &extra)
        .await
}

#[tokio::test]
async fn only_its_person_nudges_a_session_and_only_its_computer_hears_it() {
    let lab = Lab::new().await;
    let (_, cookie) = lab.owner().await;
    let app = lab.connect(&cookie, "Zack for Mac", "zack-app").await;
    let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
    let other = lab.connect(&cookie, "Claude Code", "zack-cli").await;
    let (_, email) = lab.human("noor", "admin").await;
    let noor = lab.sign_in(&email).await;
    let hers = lab.connect(&noor, "Zack for Mac", "zack-app").await;

    let session = Id::new_v4();
    let beat = async |listener: bool| {
        let input = json!({"session_id":session,"state":"working","listener":listener});
        let key = format!("nudge-{}", Id::new_v4());
        let reply = agent.op(&lab, "session.beat", input, &key).await.is(200);
        reply.json()["data"]["id"].as_str().unwrap().to_owned()
    };
    let path = format!("/api/v1/sessions/{}/nudge", beat(true).await);
    let heard = async |who: &Device| {
        let reply = signed(&lab, who, "/api/v1/nudges", "{}").await;
        reply.is(200).json()["nudges"].clone()
    };
    assert_eq!(heard(&agent).await, json!([]));

    // Not a colleague, and no agent, also not the one it is about.
    signed(&lab, &hers, &path, r#"{"nudge":"stop"}"#)
        .await
        .is(404);
    for agent in [&agent, &other] {
        signed(&lab, agent, &path, r#"{"nudge":"stop"}"#)
            .await
            .is(403);
    }
    signed(&lab, &app, &path, r#"{"nudge":"dance"}"#)
        .await
        .is(400);
    // The app is no computer of an agent.
    signed(&lab, &app, "/api/v1/nudges", "{}").await.is(403);
    assert_eq!(heard(&agent).await, json!([]));

    // The last word counts, once, and only on that computer.
    for nudge in ["ask", "stop"] {
        let said = signed(&lab, &app, &path, &format!(r#"{{"nudge":"{nudge}"}}"#)).await;
        assert_eq!(said.is(200).json(), json!({"reached":true}));
    }
    assert_eq!(heard(&other).await, json!([]));
    let stop = json!([{"session":session,"nudge":"stop","issue":null}]);
    assert_eq!(heard(&agent).await, stop);
    assert_eq!(heard(&agent).await, json!([]));

    // Without a listener nobody would take it, and the person hears that.
    beat(false).await;
    let said = signed(&lab, &app, &path, r#"{"nudge":"ask"}"#).await;
    assert_eq!(said.is(200).json(), json!({"reached":false}));
    assert_eq!(heard(&agent).await, json!([]));
}
