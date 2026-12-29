//! A question is taken back by whoever asked it, and takes files only while it is open.
use super::*;
use zack_core::attachments::{self, New, Subject};

fn question(w: &World) -> Value {
    json!({"id":id(),"to":w.ada.actor,"question":"Ship it?","options":["Yes","No"],"deadline":soon(30)})
}

#[tokio::test]
async fn an_agent_that_needs_approval_takes_its_own_question_back() {
    let w = World::new().await;
    w.policy(w.ada_agent, json!({"commit":false})).await;
    let q = w.ok(w.ada_agent, "request.ask", question(&w)).await;
    let stop = json!({"id":q["id"],"expected":q["rev"],"reason":"Answered in the window."});
    // Its colleague cannot do that for it.
    w.policy(w.bob_agent, json!({"commit":false})).await;
    w.err(w.bob_agent, "request.stop", stop.clone()).await;
    let stopped = w.ok(w.ada_agent, "request.stop", stop).await;
    assert_eq!(stopped["state"], "withdrawn");
}

#[tokio::test]
async fn a_file_comes_before_the_answer_or_not_at_all() {
    let w = World::new().await;
    let q = w.ok(w.ada_agent, "request.ask", question(&w)).await;
    let on: Id = s(&q["id"]).parse().unwrap();
    let add = |file: Id| {
        let new = New {
            id: file,
            on: Subject::Request(on),
            name: "a.png",
            data: b"x",
        };
        attachments::add(&w.core, w.ada, new)
    };
    let first = Id::new_v4();
    add(first).await.unwrap();
    let q = w.request(w.ada, &q).await;
    let answer = json!({"id":q["id"],"expected":q["rev"],"reply":{"type":"answer","text":"Yes"}});
    w.ok(w.ada, "request.answer", answer).await;
    assert_eq!(add(Id::new_v4()).await.unwrap_err(), InvalidTransition);
    // The same one again is the answer to a reply that got lost.
    assert_eq!(add(first).await.unwrap().id, first);
}
