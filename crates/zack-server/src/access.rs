//! Who may use what, until when, and the one press that ends it. The page Access and the app read
//! this. Nothing is opened here: that is a question for the page of each thing.
//!
//! A new kind of thing adds one function to [`all`] that names what the reader knows of it. The
//! passes for it come from [`ways`], and [`end`] ends them. Whatever ends in another way has a line
//! there too.
use crate::{
    App, AppRef, Problem,
    auth::Caller,
    db, help, hub, oauth,
    road::{self, Asker, signed},
};
use axum::{
    Router,
    extract::{Request, State},
    response::Response,
    routing,
};
use sqlx::Row;
use std::{collections::HashMap, sync::Arc};
use zack_core::{
    Tx,
    access::{Get, wire},
    rights,
};
use zack_proto::{
    ErrorCode, Id, Level, PassKind,
    access::{Access, End, Receiver, Stands, Thing, Way},
    road::Stop,
};

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/api/v1/access", routing::get(list))
        .route("/api/v1/access/end", routing::post(stop))
}
/// The app of a person, never an agent.
async fn person(app: &App, request: Request) -> Result<(Caller, axum::body::Bytes), Problem> {
    let (caller, body) = signed(app, request).await?;
    if !caller.human {
        return Err(ErrorCode::Forbidden.into());
    }
    Ok((caller, body))
}
async fn list(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (caller, _) = person(&app, request).await?;
    let access = all(&app, &caller).await?;
    let body = serde_json::to_vec(&access).map_err(|_| ErrorCode::Unavailable)?;
    Ok(crate::json(200, body))
}
async fn stop(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let (caller, body) = person(&app, request).await?;
    let what: End = serde_json::from_slice(&body).map_err(|_| ErrorCode::InvalidInput)?;
    end(&app, &caller, what).await?;
    Ok(crate::json(200, b"{}".to_vec()))
}

/// Everything this person has, gave or may decide about.
pub(crate) async fn all(app: &App, caller: &Caller) -> Result<Access, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let me = |agents| Receiver::Person {
        id: p.actor,
        name: caller.name.clone(),
        agents,
        me: true,
    };
    let mut things = computers(app, &mut tx, caller, &me(true)).await?;
    things.extend(services(&mut tx, caller).await?);
    things.extend(visitors(app, caller, me));
    Ok(Access { things })
}

/// Their own computers, which let in whoever works for them.
async fn computers(
    app: &App,
    tx: &mut Tx<'_>,
    caller: &Caller,
    me: &Receiver,
) -> Result<Vec<Thing>, ErrorCode> {
    let p = caller.principal;
    let asker = Asker::of(tx, p, true).await?;
    let found = road::computers(app, tx, &asker).await?.computers;
    let ids: Vec<Id> = found.iter().map(|c| c.id).collect();
    let rows = sqlx::query(
        "SELECT m.id,m.created_at,c.device_label FROM machines m
         JOIN connections c ON c.workspace_id=m.workspace_id AND c.id=m.connection_id
         WHERE m.workspace_id=$1 AND m.id=ANY($2)",
    )
    .bind(p.workspace)
    .bind(&ids)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let rows: HashMap<Id, _> = rows.iter().map(|row| (row.get("id"), row)).collect();
    let mut given = ways(tx, caller, PassKind::Machine).await?;
    let mut all = vec![];
    for c in found {
        let state = match (c.stop, c.removed) {
            // One that is gone and knows it is of no interest any more.
            (Stop::No | Stop::Done, true) => continue,
            (Stop::Asked, true) => Stands::Leaving,
            (Stop::Asked, false) => Stands::Closing,
            _ if c.closed => Stands::Closed,
            _ if c.online => Stands::On,
            _ => Stands::Off,
        };
        let row = rows.get(&c.id).ok_or(ErrorCode::Unavailable)?;
        let mut ways = given.remove(&c.id).unwrap_or_default();
        if matches!(state, Stands::On | Stands::Off | Stands::Closing) {
            let own = Way {
                id: c.id,
                to: me.clone(),
                level: Level::Work,
                part: None,
                since: row.get("created_at"),
                until: None,
                issue: None,
                used: None,
                ends: state != Stands::Closing,
            };
            ways.insert(0, own);
        }
        all.push(Thing {
            kind: PassKind::Machine,
            id: c.id,
            name: c.name,
            about: match c.root {
                true => format!("{}, as administrator", c.system),
                false => c.system,
            },
            at: row.get("device_label"),
            state,
            page: None,
            removable: !c.removed,
            ways,
        });
    }
    Ok(all)
}
/// Whoever connects services sees all that are connected, everybody else what is open to them.
async fn services(tx: &mut Tx<'_>, caller: &Caller) -> Result<Vec<Thing>, ErrorCode> {
    let p = caller.principal;
    let servers = hub::servers(tx, p.workspace).await?;
    let accounts: Vec<Id> = sqlx::query_scalar(
        "SELECT server_id FROM hub_accounts WHERE workspace_id=$1 AND NOT refused",
    )
    .bind(p.workspace)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    // Everybody signs in there for themselves.
    let own: Vec<String> = sqlx::query_scalar(
        "SELECT purpose FROM google_accounts WHERE workspace_id=$1 AND actor_id=$2 AND NOT refused",
    )
    .bind(p.workspace)
    .bind(p.actor)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let mut given = ways(tx, caller, PassKind::Service).await?;
    let connected = servers.into_iter().filter(|s| s.listed_at.is_some());
    let all = connected.filter_map(|server| {
        let ways = given.remove(&server.id).unwrap_or_default();
        let known = server.known();
        let signed_in = match known.signs_in {
            hub::SignsIn::Nobody => true,
            hub::SignsIn::Each(purpose) => own.iter().any(|one| one == purpose.slug()),
            _ => accounts.contains(&server.id),
        };
        (caller.admin || !ways.is_empty()).then(|| Thing {
            kind: PassKind::Service,
            id: server.id,
            name: server.name,
            about: known.about.into_owned(),
            at: None,
            state: match signed_in {
                true => Stands::On,
                false => Stands::SignIn,
            },
            page: Some(format!("/tools/{}", server.slug)),
            removable: false,
            ways,
        })
    });
    Ok(all.collect())
}
/// Whoever shows this person their screen, or was asked to.
fn visitors(app: &App, caller: &Caller, me: impl Fn(bool) -> Receiver) -> Vec<Thing> {
    let open = app.help.of(caller.principal).into_iter();
    let open = open.filter_map(|visit| {
        let now = visit.state();
        let state = match now.stage {
            help::Stage::Invited => Stands::Waiting,
            help::Stage::Live => Stands::On,
            help::Stage::Ended(_) => return None,
        };
        let way = Way {
            id: visit.id,
            to: me(now.agents),
            level: Level::Look,
            part: None,
            since: now.since.unwrap_or(now.until - help::INVITED),
            until: Some(now.until),
            issue: None,
            used: None,
            ends: true,
        };
        Some(Thing {
            kind: PassKind::Visit,
            id: visit.id,
            // Without a contact nobody here knows who it is.
            name: visit
                .contact
                .as_ref()
                .map_or_else(String::new, |c| c.1.clone()),
            about: visit.code.clone(),
            at: None,
            state,
            page: Some(format!("/help/{}", visit.id)),
            removable: false,
            ways: vec![way],
        })
    });
    open.collect()
}

/// The open passes of one kind that this person has, gave or may end, by their object. The oldest
/// comes first. A pass for others that does not concern them is not there.
async fn ways(
    tx: &mut Tx<'_>,
    caller: &Caller,
    kind: PassKind,
) -> Result<HashMap<Id, Vec<Way>>, ErrorCode> {
    let p = caller.principal;
    let rows = sqlx::query(
        "SELECT p.*,a.name,o.name AS of,i.number,u.used,
                p.given_by=$2 OR $4 OR coalesce(a.owner_id,a.id)=$2 AS ends
         FROM passes p
         LEFT JOIN actors a ON a.workspace_id=p.workspace_id AND a.id=p.to_actor
         LEFT JOIN actors o ON o.workspace_id=a.workspace_id AND o.id=a.owner_id
         LEFT JOIN issues i ON i.workspace_id=p.workspace_id AND i.id=p.issue_id
         LEFT JOIN LATERAL (SELECT max(started_at) AS used FROM pass_uses
           WHERE workspace_id=p.workspace_id AND pass_id=p.id) u ON true
         WHERE p.workspace_id=$1 AND p.object_kind=$3 AND p.ended_at IS NULL
           AND (p.until IS NULL OR p.until>clock_timestamp())
           AND (p.given_by=$2 OR $4 OR a.owner_id=$2 OR zack_pass_opens(p,$2))
         ORDER BY p.created_at,p.id",
    )
    .bind(p.workspace)
    .bind(p.actor)
    .bind(wire(&kind))
    .bind(caller.admin)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let mut all: HashMap<Id, Vec<Way>> = HashMap::new();
    for row in &rows {
        let text = |column| row.get::<Option<String>, _>(column).unwrap_or_default();
        let actor = || {
            row.get::<Option<Id>, _>("to_actor")
                .ok_or(ErrorCode::Unavailable)
        };
        let to = match (row.get("to_kind"), row.get("to_role")) {
            ("everyone", _) => Receiver::Everyone,
            (_, Some("owner")) => Receiver::Owners,
            (_, Some("admin")) => Receiver::Admins,
            (_, Some(_)) => Receiver::Members,
            ("person", _) => Receiver::Person {
                id: actor()?,
                name: text("name"),
                agents: true,
                me: row.get::<Option<Id>, _>("to_actor") == Some(p.actor),
            },
            _ => Receiver::Agent {
                id: actor()?,
                name: text("name"),
                of: text("of"),
            },
        };
        let way = Way {
            id: row.get("id"),
            to,
            level: row.code("level")?,
            part: row.get("scope_ref"),
            since: row.get("created_at"),
            until: row.get("until"),
            issue: row.get("number"),
            used: row.get("used"),
            ends: row.get::<Option<bool>, _>("ends") == Some(true),
        };
        all.entry(row.get("object_id")).or_default().push(way);
    }
    Ok(all)
}

/// Ends one way, or takes the whole thing out. Twice is as good as once only where nobody can tell
/// the difference: an unknown one answers `NotFound`.
pub(crate) async fn end(app: &App, caller: &Caller, what: End) -> Result<(), ErrorCode> {
    let p = caller.principal;
    match (what.kind, what.way) {
        (PassKind::Machine, way) if way.is_none_or(|way| way == what.thing) => {
            let mut tx = app.scoped(p.workspace, p.actor).await?;
            let asker = Asker::of(&mut tx, p, true).await?;
            drop(tx);
            match way {
                Some(_) => road::ask_to_close(app, &asker, what.thing).await,
                None => road::take_out(app, &asker, what.thing).await,
            }
        }
        (PassKind::Visit, Some(way)) if way == what.thing => {
            let visit = app.help.one(p, way).ok_or(ErrorCode::NotFound)?;
            visit.end(help::By::Helper);
            app.access_changed();
            Ok(())
        }
        (_, Some(way)) => {
            let mut tx = app.scoped(p.workspace, p.actor).await?;
            oauth::lock_workspace(&mut tx, p.workspace).await?;
            rights::end_pass(&mut tx, p.workspace, p.actor, way).await?;
            let subjects = [("pass", way)];
            let by = Some(p.connection);
            let hint =
                oauth::record(&mut tx, p.workspace, p.actor, by, "access.end", &subjects).await?;
            tx.commit().await.map_err(db)?;
            app.core.publish_hint(hint);
            Ok(())
        }
        (_, None) => Err(ErrorCode::InvalidInput),
    }
}
