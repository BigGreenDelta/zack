//! Who may reach what. Everything runs as the runtime role, so row security and column grants are
//! part of every assertion.
use chrono::{Duration, Utc};
use sqlx::{PgPool, postgres::PgPoolOptions};
use std::{path::Path, str::FromStr};
use zack_core::{
    Tx, access,
    rights::{self, Give, Pass},
};
use zack_proto::{ErrorCode::*, *};

mod common;

struct World {
    admin: PgPool,
    runtime: PgPool,
    ws: Id,
    /// The owner, with an agent.
    ada: Id,
    ada_agent: Id,
    /// A member, with an agent.
    bob: Id,
    bob_agent: Id,
    /// An admin.
    cleo: Id,
}
impl World {
    async fn new() -> Self {
        let url = std::env::var("DATABASE_URL")
            .unwrap_or_else(|_| "postgres://zack:zack@127.0.0.1:54517/zack_v2".into());
        let admin = PgPoolOptions::new()
            .max_connections(2)
            .connect(&url)
            .await
            .expect("local Postgres");
        let migrations = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
        zack_core::run_migrations(&admin, &migrations)
            .await
            .unwrap();
        let runtime = PgPoolOptions::new()
            .max_connections(2)
            .connect_with(
                sqlx::postgres::PgConnectOptions::from_str(&url)
                    .unwrap()
                    .options([("role", "zack_runtime")]),
            )
            .await
            .unwrap();
        let ada = common::workspace(&admin).await;
        let mut world = Self {
            admin,
            runtime,
            ws: ada.workspace,
            ada: ada.actor,
            ada_agent: ada.actor,
            bob: ada.actor,
            bob_agent: ada.actor,
            cleo: ada.actor,
        };
        world.ada_agent = world.actor("ada-agent", Some(ada.actor), "member").await;
        world.bob = world.actor("bob", None, "member").await;
        world.bob_agent = world.actor("bob-agent", Some(world.bob), "member").await;
        world.cleo = world.actor("cleo", None, "admin").await;
        world
    }
    async fn actor(&self, handle: &str, owner: Option<Id>, role: &str) -> Id {
        sqlx::query_scalar(
            "INSERT INTO actors(workspace_id,name,handle,kind,owner_id,role)
             VALUES($1,$2,$2,CASE WHEN $3::uuid IS NULL THEN 'human' ELSE 'agent' END,$3,$4) RETURNING id",
        )
        .bind(self.ws)
        .bind(handle)
        .bind(owner)
        .bind(role)
        .fetch_one(&self.admin)
        .await
        .unwrap()
    }
    async fn tx(&self) -> Tx<'static> {
        let mut tx = self.runtime.begin().await.unwrap();
        access::scope_tx(&mut tx, self.ws, None).await.unwrap();
        tx
    }
    async fn give(
        &self,
        giver: Id,
        object: PassObject,
        to: PassTo,
        level: Level,
        until: Option<Time>,
    ) -> Result<Id, ErrorCode> {
        self.hand(
            giver,
            Give {
                until,
                ..give(object, to, level)
            },
        )
        .await
    }
    async fn hand(&self, giver: Id, give: Give<'_>) -> Result<Id, ErrorCode> {
        let mut tx = self.tx().await;
        let id = rights::give_pass(&mut tx, self.ws, giver, give).await?;
        tx.commit().await.unwrap();
        Ok(id)
    }
    async fn issue(&self) -> Id {
        sqlx::query_scalar(
            "INSERT INTO issues(workspace_id,number,title,body,scope,creator_id,status)
             SELECT $1,coalesce(max(number),0)+1,'I','','workspace',$2,'todo' FROM issues WHERE workspace_id=$1
             RETURNING id",
        )
        .bind(self.ws)
        .bind(self.ada)
        .fetch_one(&self.admin)
        .await
        .unwrap()
    }
    async fn ask(&self, actor: Id, object: PassObject, level: Level) -> Result<Pass, ErrorCode> {
        rights::pass(&mut self.tx().await, self.ws, actor, object, level).await
    }
    /// Who of Ada, her agent, Bob, his agent and Cleo gets through.
    async fn through(&self, object: PassObject) -> [bool; 5] {
        let mut open = [false; 5];
        for (open, actor) in open.iter_mut().zip([
            self.ada,
            self.ada_agent,
            self.bob,
            self.bob_agent,
            self.cleo,
        ]) {
            *open = match self.ask(actor, object, Level::Look).await {
                Ok(_) => true,
                Err(NotFound) => false,
                Err(other) => panic!("{other:?}"),
            };
        }
        open
    }
    async fn end(&self, person: Id, id: Id) -> Result<(), ErrorCode> {
        let mut tx = self.tx().await;
        rights::end_pass(&mut tx, self.ws, person, id).await?;
        tx.commit().await.unwrap();
        Ok(())
    }
}
fn give(object: PassObject, to: PassTo, level: Level) -> Give<'static> {
    Give {
        object,
        scope: None,
        to,
        level,
        until: None,
        issue: None,
        parent: None,
        decision: "Railway, only looking",
    }
}
fn service() -> PassObject {
    PassObject {
        kind: PassKind::Service,
        id: Id::new_v4(),
    }
}

#[tokio::test]
async fn a_pass_opens_for_whom_it_names_and_nobody_else() {
    let w = World::new().await;
    for (to, open) in [
        (PassTo::Everyone, [true; 5]),
        (PassTo::Role(Role::Member), [true; 5]),
        (PassTo::Role(Role::Admin), [true, true, false, false, true]),
        (PassTo::Role(Role::Owner), [true, true, false, false, false]),
        (PassTo::Person(w.bob), [false, false, true, true, false]),
        (
            PassTo::Agent(w.bob_agent),
            [false, false, false, true, false],
        ),
    ] {
        let object = service();
        assert_eq!(w.through(object).await, [false; 5], "nothing given yet");
        w.give(w.ada, object, to, Level::Look, None).await.unwrap();
        assert_eq!(w.through(object).await, open, "{to:?}");
        // The same id as another kind of thing is another thing.
        let machine = PassObject {
            kind: PassKind::Machine,
            ..object
        };
        assert_eq!(w.through(machine).await, [false; 5]);
    }
}

#[tokio::test]
async fn looking_is_not_working() {
    let w = World::new().await;
    let object = service();
    let look = w
        .give(w.ada, object, PassTo::Everyone, Level::Look, None)
        .await
        .unwrap();
    assert_eq!(w.ask(w.bob, object, Level::Work).await, Err(Forbidden));
    let soon = Utc::now() + Duration::minutes(5);
    let work = w
        .give(
            w.ada,
            object,
            PassTo::Person(w.bob),
            Level::Work,
            Some(soon),
        )
        .await
        .unwrap();
    // Whoever may work may look, and the furthest pass is the one that answers.
    for level in [Level::Look, Level::Work] {
        assert_eq!(w.ask(w.bob, object, level).await.unwrap().id, work);
    }
    assert_eq!(
        w.ask(w.cleo, object, Level::Look).await.unwrap(),
        Pass {
            id: look,
            object: object.id,
            scope: None,
            level: Level::Look,
            until: None,
            issue: None,
        }
    );
    let all = rights::passes(&mut w.tx().await, w.ws, w.bob_agent, PassKind::Service)
        .await
        .unwrap();
    assert_eq!(all.iter().map(|p| p.id).collect::<Vec<_>>(), [work]);
}

/// Somebody who may ask knows that it is there. Without any pass nobody learns that.
#[tokio::test]
async fn asking_opens_nothing_but_the_question() {
    let w = World::new().await;
    let object = service();
    w.give(w.ada, object, PassTo::Person(w.bob), Level::Ask, None)
        .await
        .unwrap();
    for level in [Level::Look, Level::Work] {
        assert_eq!(w.ask(w.bob_agent, object, level).await, Err(Forbidden));
        assert_eq!(w.ask(w.cleo, object, level).await, Err(NotFound));
    }
    let pass = w.ask(w.bob_agent, object, Level::Ask).await.unwrap();
    assert_eq!(pass.level, Level::Ask);
    // And nobody gives on what they may only ask for.
    let on = Give {
        parent: Some(pass.id),
        ..give(object, PassTo::Person(w.cleo), Level::Ask)
    };
    assert_eq!(w.hand(w.bob, on).await, Err(Forbidden));
}

#[tokio::test]
async fn what_is_given_on_only_gets_narrower() {
    let w = World::new().await;
    let object = service();
    let end = Utc::now() + Duration::hours(1);
    let root = w
        .give(w.ada, object, PassTo::Person(w.bob), Level::Look, Some(end))
        .await
        .unwrap();
    let on = |level, until| Give {
        until,
        parent: Some(root),
        ..give(object, PassTo::Person(w.cleo), level)
    };
    for wider in [
        on(Level::Work, Some(end)),
        on(Level::Look, None),
        on(Level::Look, Some(end + Duration::seconds(1))),
    ] {
        assert_eq!(w.hand(w.bob, wider).await, Err(Forbidden), "{wider:?}");
    }
    // Not his to give on, and not this object.
    let fine = on(Level::Look, Some(end));
    assert_eq!(w.hand(w.ada, fine).await, Err(NotFound));
    let other = Give {
        object: service(),
        ..fine
    };
    assert_eq!(w.hand(w.bob, other).await, Err(NotFound));
    let child = w.hand(w.bob, fine).await.unwrap();
    assert_eq!(w.through(object).await, [false, false, true, true, true]);
    // The first pass ends, and all that hang on it.
    let grandchild = Give {
        parent: Some(child),
        ..give(object, PassTo::Person(w.ada), Level::Look)
    };
    let grandchild = Give {
        until: Some(end),
        ..grandchild
    };
    w.hand(w.cleo, grandchild).await.unwrap();
    assert_eq!(w.through(object).await, [true; 5]);
    w.end(w.ada, root).await.unwrap();
    assert_eq!(w.through(object).await, [false; 5]);

    // Bob got it through his role. Without the role he has nothing left that he could have given.
    let object = service();
    let role = async |role: &str| {
        sqlx::query("UPDATE actors SET role=$2 WHERE id=$1")
            .bind(w.bob)
            .bind(role)
            .execute(&w.admin)
            .await
            .unwrap();
    };
    role("admin").await;
    let to = PassTo::Role(Role::Admin);
    let root = w.give(w.ada, object, to, Level::Look, None).await.unwrap();
    let on = Give {
        parent: Some(root),
        ..give(object, PassTo::Everyone, Level::Look)
    };
    w.hand(w.bob, on).await.unwrap();
    assert_eq!(w.through(object).await, [true; 5]);
    role("member").await;
    assert_eq!(w.through(object).await, [true, true, false, false, true]);
}

/// A pass for one file is not one for the folder, and nobody can take it for that.
#[tokio::test]
async fn a_pass_for_a_part_opens_only_that_part() {
    let w = World::new().await;
    let object = service();
    let part = Give {
        scope: Some("a"),
        ..give(object, PassTo::Person(w.bob), Level::Work)
    };
    let id = w.hand(w.ada, part).await.unwrap();
    let ask = async |scope| {
        rights::pass_in(
            &mut w.tx().await,
            w.ws,
            w.bob_agent,
            object,
            scope,
            Level::Look,
        )
        .await
        .map(|pass| pass.id)
    };
    assert_eq!(ask(Some("a")).await, Ok(id));
    assert_eq!(ask(Some("b")).await, Err(Forbidden));
    assert_eq!(ask(None).await, Err(Forbidden));
    // Given on, it stays that part.
    for scope in [None, Some("b")] {
        let on = Give {
            scope,
            parent: Some(id),
            ..give(object, PassTo::Person(w.cleo), Level::Look)
        };
        assert_eq!(w.hand(w.bob, on).await, Err(Forbidden), "{scope:?}");
    }
    let whole = w
        .give(w.ada, object, PassTo::Person(w.bob), Level::Look, None)
        .await
        .unwrap();
    assert_eq!(ask(None).await, Ok(whole));
    assert_eq!(ask(Some("b")).await, Ok(whole));
    assert_eq!(ask(Some("a")).await, Ok(id), "the furthest one");
    let all = rights::passes(&mut w.tx().await, w.ws, w.bob, PassKind::Service)
        .await
        .unwrap();
    assert_eq!(all.len(), 2);
}

#[tokio::test]
async fn a_pass_for_an_issue_ends_with_it() {
    let w = World::new().await;
    for ends in [
        "status='done'",
        "status='canceled'",
        "archived_at=clock_timestamp()",
    ] {
        let (object, issue) = (service(), w.issue().await);
        let run = async |sql: &str| {
            sqlx::query(&format!("UPDATE issues SET {sql} WHERE id=$1"))
                .bind(issue)
                .execute(&w.admin)
                .await
                .unwrap();
        };
        let to = PassTo::Person(w.bob);
        w.give(w.ada, object, to, Level::Look, None).await.unwrap();
        let work = Give {
            issue: Some(issue),
            ..give(object, to, Level::Work)
        };
        w.hand(w.ada, work).await.unwrap();
        run("status='in_progress'").await;
        let pass = w.ask(w.bob_agent, object, Level::Work).await.unwrap();
        assert_eq!(pass.issue, Some(issue));
        run(ends).await;
        // What he had before stays, and opening the issue again brings nothing back.
        assert_eq!(w.hand(w.ada, work).await, Err(NotFound), "{ends}");
        for then in ["title='Still over'", "status='todo',archived_at=NULL"] {
            let left = w.ask(w.bob_agent, object, Level::Work).await;
            assert_eq!(left, Err(Forbidden), "{ends}");
            assert!(w.through(object).await[2]);
            run(then).await;
        }
        let left = w.ask(w.bob_agent, object, Level::Work).await;
        assert_eq!(left, Err(Forbidden), "{ends}, opened again");
    }
}

#[tokio::test]
async fn a_pass_ends() {
    let w = World::new().await;
    // Its time is over.
    let object = service();
    let past = Utc::now() - Duration::seconds(1);
    assert_eq!(
        w.give(w.ada, object, PassTo::Everyone, Level::Look, Some(past))
            .await,
        Err(InvalidInput)
    );
    let moment = Utc::now() + Duration::milliseconds(1500);
    w.give(w.ada, object, PassTo::Everyone, Level::Look, Some(moment))
        .await
        .unwrap();
    assert_eq!(w.through(object).await, [true; 5]);
    tokio::time::sleep(std::time::Duration::from_millis(1600)).await;
    assert_eq!(w.through(object).await, [false; 5]);
    // Giving again after that is a new pass, and giving twice leaves one.
    for _ in 0..2 {
        w.give(w.ada, object, PassTo::Everyone, Level::Look, None)
            .await
            .unwrap();
    }
    let open = rights::given(&mut w.tx().await, w.ws, PassKind::Service, &[object.id])
        .await
        .unwrap();
    assert_eq!(open.len(), 1);
    assert_eq!((open[0].to, open[0].given_by), (PassTo::Everyone, w.ada));

    // Somebody ends it. A stranger cannot, and hears that it is not there.
    for (who, may) in [
        (w.ada_agent, false),
        (w.bob_agent, false),
        (w.bob, true),
        (w.cleo, true),
    ] {
        let object = service();
        let id = w
            .give(w.ada, object, PassTo::Person(w.bob), Level::Look, None)
            .await
            .unwrap();
        let ended = w.end(who, id).await;
        assert_eq!(ended, if may { Ok(()) } else { Err(NotFound) });
        assert_eq!(w.through(object).await[2], !may);
    }
    let cleos = w
        .give(w.ada, object, PassTo::Person(w.cleo), Level::Look, None)
        .await
        .unwrap();
    assert_eq!(w.end(w.bob, cleos).await, Err(NotFound));
    // The object is gone.
    let mut tx = w.tx().await;
    rights::end_passes(&mut tx, w.ws, object).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(w.through(object).await, [false; 5]);
}

#[tokio::test]
async fn only_a_person_who_is_here_gives_and_gets() {
    let w = World::new().await;
    let object = service();
    let hand = async |giver, to| w.give(giver, object, to, Level::Look, None).await;
    assert_eq!(hand(w.ada_agent, PassTo::Everyone).await, Err(Forbidden));
    for to in [
        PassTo::Person(Id::new_v4()),
        PassTo::Person(w.bob_agent),
        PassTo::Agent(w.bob),
    ] {
        assert_eq!(hand(w.ada, to).await, Err(NotFound), "{to:?}");
    }
    // The computer of somebody else is never open without an end.
    for kind in [PassKind::Visit, PassKind::Screen] {
        let object = PassObject {
            kind,
            id: Id::new_v4(),
        };
        let for_ever = w.give(w.ada, object, PassTo::Everyone, Level::Look, None);
        assert_eq!(for_ever.await, Err(InvalidInput), "{kind:?}");
    }
    // Switched off, the person and the agent are out, and so is what they gave.
    hand(w.cleo, PassTo::Person(w.bob)).await.unwrap();
    assert_eq!(w.through(object).await, [false, false, true, true, false]);
    let switch = async |who: Id, on: bool| {
        sqlx::query("UPDATE actors SET enabled=$2 WHERE id=$1")
            .bind(who)
            .bind(on)
            .execute(&w.admin)
            .await
            .unwrap();
    };
    for who in [w.bob, w.cleo] {
        switch(who, false).await;
        assert_eq!(w.through(object).await, [false; 5]);
        switch(who, true).await;
    }
    assert!(w.through(object).await[3]);
    // Whoever leaves takes along what they gave and what they got.
    let bobs = service();
    w.give(w.bob, bobs, PassTo::Everyone, Level::Look, None)
        .await
        .unwrap();
    let mut tx = w.tx().await;
    rights::leave(&mut tx, w.ws, &[w.bob, w.bob_agent])
        .await
        .unwrap();
    tx.commit().await.unwrap();
    for object in [object, bobs] {
        assert_eq!(w.through(object).await, [false; 5]);
    }
}

#[tokio::test]
async fn a_use_says_who_and_when_and_another_workspace_sees_nothing() {
    let w = World::new().await;
    let object = service();
    w.give(w.ada, object, PassTo::Everyone, Level::Look, None)
        .await
        .unwrap();
    let pass = w.ask(w.bob_agent, object, Level::Look).await.unwrap().id;
    let mut tx = w.tx().await;
    let used = rights::use_pass(&mut tx, w.ws, w.bob_agent, pass, "call")
        .await
        .unwrap();
    rights::used_pass(&mut tx, w.ws, used).await.unwrap();
    tx.commit().await.unwrap();
    let row: (Id, String, bool) =
        sqlx::query_as("SELECT actor_id,what,ended_at>=started_at FROM pass_uses WHERE id=$1")
            .bind(used)
            .fetch_one(&w.admin)
            .await
            .unwrap();
    assert_eq!(row, (w.bob_agent, "call".into(), true));

    let other = World::new().await;
    assert_eq!(
        rights::pass(&mut other.tx().await, w.ws, w.bob, object, Level::Look).await,
        Err(NotFound)
    );
    assert_eq!(other.through(object).await, [false; 5]);
}
