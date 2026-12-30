//! What a computer says about the account of its agent, and what becomes of the work that stopped
//! with it. See "When an account is at its limit" in docs/RUNNER.md.
use crate::access::{Get, Viewer, db, object};
use crate::sync::{self, Audience, Frame};
use crate::{Call, Core, Principal, Tx, requests, runner};
use sqlx::Row;
use zack_proto::{
    ErrorCode, Id, RequestAskInput, Time,
    runner::{Account, Halted, Paused, Readiness},
};

/// The event of an issue that went to another agent because its person had allowed that.
pub(crate) const PASSED: &str = "runner.passed";
/// Two accounts at their limit do not give it to each other for ever.
const PASSES: i64 = 2;
const LEAVE: &str = "Leave it";

pub(crate) fn halted(until: Option<Time>, signed_out: bool) -> Option<Halted> {
    match signed_out {
        true => Some(Halted::SignedOut),
        false => until.map(Halted::LimitedUntil),
    }
}
/// A time on the clock of this person, with the day if it is another one.
pub async fn clock(
    tx: &mut Tx<'_>,
    workspace: Id,
    person: Id,
    at: Time,
) -> Result<String, ErrorCode> {
    sqlx::query_scalar(
        "SELECT to_char($3 AT TIME ZONE slack_zone,CASE WHEN ($3 AT TIME ZONE slack_zone)::date=(now() AT TIME ZONE slack_zone)::date
             THEN 'HH24:MI' ELSE 'Dy HH24:MI' END)||CASE slack_zone WHEN 'UTC' THEN ' UTC' ELSE '' END
         FROM actors WHERE workspace_id=$1 AND id=$2",
    )
    .bind(workspace)
    .bind(person)
    .bind(at)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)
}

/// An agent of the same person that may and can take this issue at this moment.
async fn other(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    issue: Id,
) -> Result<Option<(Id, String)>, ErrorCode> {
    let places = runner::places(tx, viewer, Some(issue), None).await?;
    let ready = places
        .iter()
        .filter(|p| p.state == Readiness::Ready && p.agent != viewer.actor);
    let ready: Vec<_> = ready.collect();
    let ids: Vec<Id> = ready.iter().map(|p| p.agent).collect();
    let found = sqlx::query(
        "SELECT id,name FROM actors WHERE workspace_id=$1 AND owner_id=$2 AND id=ANY($3) ORDER BY name,id LIMIT 1",
    )
    .bind(viewer.workspace)
    .bind(viewer.owner)
    .bind(&ids)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    Ok(found.map(|row| {
        let id: Id = row.get("id");
        let place = ready.iter().find(|p| p.agent == id);
        let computer = place.and_then(|p| p.computers.first());
        let name: String = row.get("name");
        let name = match computer.filter(|c| !name.contains(*c)) {
            Some(computer) => format!("{name} on {computer}"),
            None => name,
        };
        (id, name)
    }))
}
/// Whether its person allowed that this work goes on elsewhere without a question. What somebody else
/// wrote into the issue since it began was seen by nobody, so then a person decides.
async fn may_pass(tx: &mut Tx<'_>, viewer: &Viewer, issue: Id) -> Result<bool, ErrorCode> {
    let known = runner::stand(tx, viewer, Some(issue)).await?;
    if !known.is_some_and(|k| k.mine && k.status == "in_progress" && !k.changed && !k.asked) {
        return Ok(false);
    }
    sqlx::query_scalar(
        "SELECT c.passes_on AND c.starts_work AND $4>(SELECT count(*) FROM audit_events e WHERE e.workspace_id=$1
             AND e.subjects[1]='issue:'||$3::text AND e.op='runner.passed'
             AND e.sync_seq>COALESCE((SELECT max(p.sync_seq) FROM audit_events p WHERE p.workspace_id=$1
               AND p.subjects[1]='issue:'||$3::text AND p.op<>'runner.passed'
               AND p.safe_changes @> '[{\"field\":\"assignee\"}]'::jsonb),0))
         FROM connections c WHERE c.workspace_id=$1 AND c.id=$2",
    )
    .bind(viewer.workspace)
    .bind(viewer.connection)
    .bind(issue)
    .bind(PASSES)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)
}

impl Core {
    /// A computer says how its account is. Only that computer can, and only about itself.
    pub async fn account(&self, who: Principal, input: Account) -> Result<Paused, ErrorCode> {
        let (mut tx, _) = self.write(who).await?;
        let viewer = Viewer::load(&mut tx, who).await?;
        if viewer.human {
            return Err(ErrorCode::Forbidden);
        }
        let start = sync::progress(&mut tx, who.workspace).await?;
        if !input.apart {
            note(&mut tx, who, input.halted).await?;
        }
        let call = Call {
            core: self,
            auth: who,
            idempotency_key: None,
            waits: false,
            crm: true,
        };
        let mut paused = Paused::default();
        let other = match input.issue {
            Some(issue) => other(&mut tx, &viewer, issue).await?,
            None => None,
        };
        if let (Some(issue), Some((to, _)), Some(_)) = (input.issue, &other, input.halted)
            && may_pass(&mut tx, &viewer, issue).await?
        {
            crate::issues::pass(&mut tx, call, issue, *to).await?;
            paused.passed = true;
        }
        if let Some(id) = input.ask.filter(|_| !paused.passed) {
            paused.go = Some(card(&mut tx, call, &viewer, id, &input, other).await?);
        }
        // The same once more, for example after a lost answer, is no news.
        if sync::progress(&mut tx, who.workspace).await? == start {
            tx.commit().await.map_err(db)?;
            return Ok(paused);
        }
        let key = format!("account:{}", Id::new_v4());
        let (_, hint) = sync::publish(&mut tx, who, &key).await?;
        tx.commit().await.map_err(db)?;
        self.publish_hint(hint);
        Ok(paused)
    }
}
/// Everybody who sees the agent sees this too. It is state and no history.
async fn note(tx: &mut Tx<'_>, who: Principal, halted: Option<Halted>) -> Result<(), ErrorCode> {
    let (until, out) = match halted {
        Some(Halted::LimitedUntil(at)) => (Some(at), false),
        Some(Halted::SignedOut) => (None, true),
        None => (None, false),
    };
    let row = sqlx::query(
        "WITH told AS (UPDATE connections SET limited_until=$4,signed_out=$5 WHERE workspace_id=$1 AND id=$3
             AND (limited_until IS DISTINCT FROM $4 OR signed_out<>$5) RETURNING actor_id)
         UPDATE actors SET rev=rev+1,updated_at=now() WHERE workspace_id=$1 AND id=$2 AND id IN (SELECT actor_id FROM told) RETURNING rev",
    )
    .bind(who.workspace)
    .bind(who.actor)
    .bind(who.connection)
    .bind(until)
    .bind(out)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let Some(row) = row else {
        return Ok(());
    };
    let mut frame = Frame::default();
    frame.event(
        "agent.account",
        vec![object("actor", who.actor)],
        vec![],
        false,
        Audience::actors([who.actor]),
    );
    frame.upsert("actor", who.actor, row.rev_of("rev")?);
    frame.stage(tx, who).await
}
/// Asks the person once what becomes of the session. Returns the answer with which it goes on.
async fn card(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    viewer: &Viewer,
    id: Id,
    input: &Account,
    other: Option<(Id, String)>,
) -> Result<String, ErrorCode> {
    let old: Option<String> = sqlx::query_scalar(
        "SELECT body->'options'->>0 FROM requests WHERE workspace_id=$1 AND id=$2 AND requester_id=$3",
    )
    .bind(viewer.workspace)
    .bind(id)
    .bind(viewer.actor)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    if let Some(go) = old {
        return Ok(go);
    }
    let device: String = sqlx::query_scalar(
        "SELECT coalesce(host,device_label) FROM connections WHERE workspace_id=$1 AND id=$2",
    )
    .bind(viewer.workspace)
    .bind(viewer.connection)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    let client = input.client.as_deref().unwrap_or("The agent");
    let client: String = client
        .chars()
        .filter(|c| !c.is_control())
        .take(40)
        .collect();
    let (question, go) = match input.halted {
        Some(Halted::LimitedUntil(at)) => {
            let at = clock(tx, viewer.workspace, viewer.owner, at).await?;
            let question = format!("{client} on {device} reached its usage limit until {at}.");
            (question, format!("Go on at {at}"))
        }
        Some(Halted::SignedOut) => {
            let question =
                format!("{client} on {device} is signed out. Sign in there, then let it go on.");
            (question, "Go on".into())
        }
        None => {
            let question = format!(
                "{client} on {device} stopped again and again: its service does not answer."
            );
            (question, "Go on".into())
        }
    };
    let give = other.map(|(to, name)| (to, format!("Give it to {name}")));
    let mut options = vec![go.clone()];
    options.extend(give.iter().map(|(_, text)| text.clone()));
    options.push(LEAVE.into());
    let ask = RequestAskInput {
        id,
        to: viewer.owner,
        issue: input.issue,
        question,
        detail: None,
        options: Some(options),
        recommended: None,
        fallback: None,
        deadline: crate::access::now(tx).await? + chrono::Duration::days(7),
        notice: false,
        several: false,
        at_least: None,
        at_most: None,
        open: vec![],
        call: None,
    };
    requests::request_ask(tx, call, ask).await?;
    if let Some((to, text)) = give {
        requests::gives_to(tx, viewer.workspace, id, &text, to).await?;
    }
    Ok(go)
}
