//! A report about Zack itself, for whoever looks after this server.
//!
//! It is a card in that person's Inbox and nothing else, so only they, whoever sent it and the
//! people behind those agents can read it. It holds nobody up. The answer comes back as one more
//! card for the person who sent it, and as one line in `prime` for their agent.
use super::*;
use crate::{Output, Principal, access::refuse};
use std::{
    collections::{HashMap, VecDeque},
    sync::{Mutex, PoisonError},
};
use zack_proto::feedback::{EACH_DAY, STEPS, details, scrub};

/// A fix can take a while, and the answer comes after it.
const OPEN_FOR: chrono::TimeDelta = chrono::TimeDelta::days(180);
/// So many days a card about an answer waits to be read.
const TOLD_FOR: chrono::TimeDelta = chrono::TimeDelta::days(30);
/// What the line of `prime` begins with. Released clients pass on lines that they do not know.
const LINE: &str = "ANSWERED feedback ";

/// The last operations of every installation by name, with what became of them. Only in memory, and
/// nothing of what was in them.
#[derive(Default)]
pub struct Recent(Mutex<HashMap<Id, VecDeque<FeedbackStep>>>);
impl Recent {
    /// How many installations it remembers.
    const MOST: usize = 2_000;

    /// What goes on by itself says nothing about a problem as long as it works.
    pub fn note(&self, connection: Id, op: &str, outcome: Result<(), ErrorCode>, at: Time) {
        let by_itself = matches!(op, "session.beat" | "request.wait") && outcome.is_ok();
        if by_itself || op == "feedback.send" || callable(op).is_none() {
            return;
        }
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if all.len() >= Self::MOST && !all.contains_key(&connection) {
            let last = |steps: &VecDeque<FeedbackStep>| steps.back().map(|s| s.at);
            let oldest = all.iter().min_by_key(|(_, steps)| last(steps));
            if let Some(oldest) = oldest.map(|(id, _)| *id) {
                all.remove(&oldest);
            }
        }
        let steps = all.entry(connection).or_default();
        steps.push_back(FeedbackStep {
            op: op.into(),
            outcome: outcome.map_or_else(|code| wire(&code), |()| "ok".into()),
            at,
        });
        while steps.len() > STEPS {
            steps.pop_front();
        }
    }
    /// The newest first.
    pub fn of(&self, connection: Id) -> Vec<FeedbackStep> {
        let all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let steps = all.get(&connection).into_iter().flatten();
        steps.rev().cloned().collect()
    }
}
fn server(core: &Core) -> FeedbackServer {
    FeedbackServer {
        version: env!("CARGO_PKG_VERSION").into(),
        commit: core.commit.clone(),
    }
}

/// Who looks after this server: its first owner. Of several it is one who did not write the report.
async fn keeper(tx: &mut Tx<'_>, viewer: &Viewer) -> Result<(Id, String), ErrorCode> {
    sqlx::query_as(
        "SELECT id,name FROM actors WHERE workspace_id=$1 AND kind='human' AND role IN ('owner','admin')
           AND enabled AND archived_at IS NULL ORDER BY role<>'owner',id=$2,created_at,id LIMIT 1",
    )
    .bind(viewer.workspace)
    .bind(viewer.owner)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .ok_or(Unavailable)
}
/// What somebody sees before they send something.
pub async fn info(core: &Core, tx: &mut Tx<'_>, p: Principal) -> Result<FeedbackInfo, ErrorCode> {
    let viewer = Viewer::load(tx, p).await?;
    let (id, to) = keeper(tx, &viewer).await?;
    Ok(FeedbackInfo {
        to,
        you: id == viewer.owner,
        server: server(core),
        recent: core.recent.of(p.connection),
    })
}

pub(crate) async fn send(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    input: FeedbackSendInput,
) -> Result<FeedbackSendOutput, ErrorCode> {
    let viewer = Viewer::load(tx, call.auth).await?;
    if !viewer.human && !input.agreed {
        return Err(refuse(
            InvalidInput,
            "Your person has to agree to this text first.".into(),
            "Show them the text. Send it with agreed true once they say yes.",
        ));
    }
    let text = scrub(&input.text);
    if !text.chars().any(char::is_alphanumeric) {
        return Err(refuse(
            InvalidInput,
            "This report says nothing.".into(),
            "Write what happened and what should have happened.",
        ));
    }
    let now = now(tx).await?;
    let sent: i64 = sqlx::query_scalar(concat!(
        "SELECT count(*) FROM requests r WHERE r.workspace_id=$1 AND r.created_at>$2
           AND r.body->>'feedback' IN ('bug','idea','other') AND ",
        human_of!("r.workspace_id", "r.requester_id"),
        "=$3"
    ))
    .bind(viewer.workspace)
    .bind(now - chrono::TimeDelta::days(1))
    .bind(viewer.owner)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    if sent >= EACH_DAY {
        return Err(refuse(
            RateLimited,
            format!("One person and their agents can send {EACH_DAY} reports a day."),
            "Send the next one tomorrow, or put more into one report.",
        ));
    }
    let (to, _) = keeper(tx, &viewer).await?;
    let ctx = machine::Ctx {
        target_human: true,
        ..context(viewer.context(now, true, Rev::ZERO, Rev::ZERO))
    };
    let event = machine::Event::Open {
        kind: RequestKind::Ask,
        target: Some(to),
        deadline: Some(now + OPEN_FOR),
        fallback: false,
        form: None,
    };
    let (next, _) = machine::step(None, event, ctx)?;
    let recent = call.core.recent.of(call.auth.connection);
    let detail = details(input.about.as_ref(), &server(call.core), recent);
    let new = New {
        id: input.id,
        kind: next.kind,
        target: next.target,
        issue: None,
        body: json(&body(text, detail, input.kind.into()))?,
        deadline: next.deadline,
    };
    let r = insert(tx, &viewer, new, next.state).await?;
    opened(tx, call, "feedback.send", &r, to).await?;
    project(tx, &viewer, &r).await
}
/// A program that does not know feedback shows it as a notice.
fn body(question: String, detail: String, told: Told) -> RequestBody {
    RequestBody::Ask {
        question,
        detail: Some(detail),
        options: None,
        recommended: None,
        fallback: None,
        notice: true,
        several: false,
        open: vec![],
        call: None,
        mention: None,
        at_least: None,
        at_most: None,
        feedback: Some(told),
    }
}

impl Record {
    fn told(&self) -> Option<Told> {
        unjson(self.body["feedback"].clone()).ok()
    }
    /// It says something and takes an answer all the same.
    pub(super) fn is_report(&self) -> bool {
        self.told().is_some_and(|told| told != Told::Answer)
    }
    /// Whoever wrote it need not hear that it was read.
    pub(super) fn read_quietly(&self) -> bool {
        self.text("mention").is_some() || self.told() == Some(Told::Answer)
    }
}
/// Puts the answer before the person who sent the report, or whose agent did.
pub(super) async fn answer_back(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    frame: &mut Frame,
    r: &Record,
    text: &str,
) -> Result<(), ErrorCode> {
    let to = r.requester_owner;
    let there: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM actors WHERE workspace_id=$1 AND id=$2 AND enabled AND archived_at IS NULL)",
    )
    .bind(viewer.workspace)
    .bind(to)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    if to == viewer.actor || !there {
        return Ok(());
    }
    let report = r.text("question").unwrap_or_default().to_owned();
    let new = New {
        id: Id::now_v7(),
        kind: RequestKind::Ask,
        target: Some(to),
        issue: None,
        body: json(&body(text.into(), report, Told::Answer))?,
        deadline: Some(now(tx).await? + TOLD_FOR),
    };
    let card = insert(tx, viewer, new, RequestState::Pending).await?;
    announced(frame, "request.answer", &card, to)
}

/// The answers for this installation that it has not heard yet, as lines for `prime`.
pub(crate) async fn lines(tx: &mut Tx<'_>, viewer: &Viewer) -> Result<Vec<String>, ErrorCode> {
    let found: Vec<(Id, String)> = sqlx::query_as(
        "SELECT id,outcome->>'text' FROM requests WHERE workspace_id=$1 AND requester_connection_id=$2
           AND requester_id=$3 AND state='answered' AND read_at IS NULL AND archived_at IS NULL
           AND body->>'feedback' IN ('bug','idea','other') AND outcome->>'text' IS NOT NULL
         ORDER BY updated_at,id LIMIT 2",
    )
    .bind(viewer.workspace)
    .bind(viewer.connection)
    .bind(viewer.actor)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let line = |(id, text): (Id, String)| format!("{LINE}{id} {}", crate::sync::title(&text));
    Ok(found.into_iter().map(line).collect())
}
/// This installation has heard of these answers now, so `prime` does not say them again. If that
/// cannot be noted, it hears of them once more.
pub(crate) async fn told(core: &Core, p: Principal, brief: &Output) {
    let Output::Public(brief) = brief else { return };
    let lines = brief["lines"].as_array().into_iter().flatten();
    let ids: Vec<Id> = lines
        .filter_map(|line| line.as_str()?.strip_prefix(LINE)?.split(' ').next())
        .filter_map(|id| id.parse().ok())
        .collect();
    if ids.is_empty() {
        return;
    }
    let noted = async {
        let mut tx = core.pool.begin().await.map_err(db)?;
        crate::access::scope_tx(&mut tx, p.workspace, Some(p.actor)).await?;
        sqlx::query(
            "UPDATE requests SET read_at=clock_timestamp() WHERE workspace_id=$1 AND id=ANY($2)
               AND requester_connection_id=$3 AND read_at IS NULL",
        )
        .bind(p.workspace)
        .bind(&ids)
        .bind(p.connection)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
        tx.commit().await.map_err(db)
    };
    if let Err(code) = noted.await {
        tracing::warn!(?code, "an answer to feedback is told once more");
    }
}
