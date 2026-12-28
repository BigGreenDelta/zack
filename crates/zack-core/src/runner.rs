//! Which work may start by itself on one computer.
//!
//! The server never starts anything. It says what a person gave to the calling agent. `ready` decides whether an issue could be started at all, and this adds only
//! who said so. See docs/RUNNER.md.
use crate::access::{Viewer, db};
use crate::{Call, Core, Tx, issue_ready, issue_visible, sync};
use sqlx::Row;
use zack_proto::{
    ErrorCode, Id,
    runner::{Files, Handed, Known, Leaving, Left, Talk, Task, Work},
};

/// More than this waits its turn.
const MOST: i64 = 50;
/// The event of an issue that one computer gave away.
pub(crate) const LEFT: &str = "runner.left";

/// Whether the event with this alias is the word of a person that counts for agent $2 of person $3.
/// An API token and a connected service write in the name of a person too, but no person is there.
macro_rules! persons_word {
    ($e:literal) => {
        concat!(
            "EXISTS(SELECT FROM actors h JOIN connections hc ON hc.workspace_id=h.workspace_id AND hc.actor_id=h.id
               WHERE h.workspace_id=$1 AND h.id=", $e, ".actor_id AND hc.id=", $e, ".connection_id
                 AND h.kind='human' AND h.enabled AND hc.client_id IN ('zack-app','zack-web','slack-action')
                 AND (h.id=$3 OR (SELECT g.policy->>'work_from' FROM actors g WHERE g.workspace_id=$1 AND g.id=$2)='anyone'))"
        )
    };
}
/// The newest event that set this field of issue alias `i`.
macro_rules! last_change {
    ($field:literal) => {
        concat!(
            "LATERAL (SELECT e.actor_id,e.connection_id,e.sync_seq,e.op,e.created_at FROM audit_events e
               WHERE e.workspace_id=$1 AND e.subjects[1]='issue:'||i.id
                 AND e.safe_changes @> '[{\"field\":\"",
            $field,
            "\"}]'::jsonb
               ORDER BY e.sync_seq DESC LIMIT 1)"
        )
    };
}
/// Whether agent $2 waits for an answer about issue alias `i`.
macro_rules! asks {
    () => {
        "EXISTS(SELECT FROM requests r WHERE r.workspace_id=$1 AND r.issue_id=i.id AND r.requester_id=$2
           AND r.body->>'notice' IS DISTINCT FROM 'true' AND r.state IN ('pending','open','pending_release','released')
           AND NOT EXISTS(SELECT FROM talk_shares s WHERE s.workspace_id=$1 AND s.request_id=r.id))"
    };
}

/// The last time anybody began issue alias `i`.
macro_rules! begun {
    () => {
        "LATERAL (SELECT e.actor_id,e.connection_id,e.sync_seq FROM audit_events e
           WHERE e.workspace_id=$1 AND e.subjects[1]='issue:'||i.id
             AND e.safe_changes @> '[{\"field\":\"status\",\"after\":\"in_progress\"}]'::jsonb
           ORDER BY e.sync_seq DESC LIMIT 1)"
    };
}
/// The last time agent $2 began issue alias `i`.
macro_rules! began {
    () => {
        "LATERAL (SELECT e.connection_id,e.sync_seq FROM audit_events e
           WHERE e.workspace_id=$1 AND e.subjects[1]='issue:'||i.id AND e.actor_id=$2
             AND e.safe_changes @> '[{\"field\":\"status\",\"after\":\"in_progress\"}]'::jsonb
           ORDER BY e.sync_seq DESC LIMIT 1) began ON true"
    };
}
/// Whether anybody but a person whose word counts changed what is to be done since this event.
macro_rules! changed {
    ($since:literal) => {
        concat!(
            "EXISTS(SELECT FROM audit_events e WHERE e.workspace_id=$1 AND e.subjects[1]='issue:'||i.id
               AND e.sync_seq>", $since, "
               AND e.safe_changes @? '$[*].field ? (@==\"title\" || @==\"body\" || @==\"project\" || @==\"scope\")'
               AND NOT ", persons_word!("e"), ")"
        )
    };
}

/// Whether issue alias `i` is at work with another agent whose computer gives no sign. One that is
/// there says so while it hands over, and even then nobody waits for ever.
macro_rules! orphan {
    () => {
        "i.status='in_progress' AND i.archived_at IS NULL AND begun.actor_id<>$2 AND given.sync_seq>begun.sync_seq
           AND given.created_at<now()-interval '1 minute'
           AND (given.created_at<now()-interval '15 minutes' OR NOT EXISTS(SELECT FROM agent_sessions s
                 WHERE s.workspace_id=$1 AND s.connection_id=begun.connection_id AND s.listener
                   AND s.last_seen>now()-interval '90 seconds'))"
    };
}
/// The five values that every question here begins with.
macro_rules! asked {
    ($viewer:ident, $($sql:tt)+) => {
        sqlx::query(concat!($($sql)+)).bind($viewer.workspace).bind($viewer.actor)
            .bind($viewer.owner).bind($viewer.delegated).bind($viewer.connection)
    };
}

pub(crate) mod talk;

/// What connection $5 of the viewer may start, how the issue in `known` stands, and which of `held`
/// it has to give away.
pub async fn work(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    known: Option<Id>,
    held: &[Id],
) -> Result<Work, ErrorCode> {
    if viewer.human {
        return Err(ErrorCode::Forbidden);
    }
    let on: bool =
        sqlx::query_scalar("SELECT starts_work FROM connections WHERE workspace_id=$1 AND id=$2")
            .bind(viewer.workspace)
            .bind(viewer.connection)
            .fetch_one(&mut **tx)
            .await
            .map_err(db)?;
    let issues = if on { tasks(tx, viewer).await? } else { vec![] };
    let known = stand(tx, viewer, known, on).await?;
    let leaving = leaving(tx, viewer, held, on).await?;
    Ok(Work {
        on,
        issues,
        known,
        leaving,
    })
}

/// A person changed who works on it after this very computer began it. Only the word of the agent's
/// own person lets files go, or their proposal to which the other side said yes.
async fn leaving(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    held: &[Id],
    on: bool,
) -> Result<Vec<Leaving>, ErrorCode> {
    let rows = asked!(viewer,
        "SELECT i.id,i.number,began.sync_seq,i.status<>'in_progress' OR begun.sync_seq>began.sync_seq AS gone,CASE WHEN $7 AND (",
        persons_word!("given"),
        " OR EXISTS(SELECT FROM audit_events r JOIN proposals p ON p.workspace_id=$1 AND 'proposal:'||p.id=r.subjects[1]
               WHERE r.workspace_id=$1 AND r.sync_seq=given.sync_seq AND r.op='proposal.resolve' AND p.author_id=$3)) THEN
             (SELECT f.folder FROM work_folders f JOIN projects q ON q.workspace_id=$1 AND q.id=f.project_id
               WHERE f.workspace_id=$1 AND f.connection_id=$5 AND f.project_id=i.project_id AND q.starts_work) END AS folder,
             CASE WHEN t.kind='human' THEN t.name END AS person
         FROM issues i JOIN actors t ON t.workspace_id=$1 AND t.id=i.assignee_id LEFT JOIN ",
        began!(),
        " JOIN ",
        begun!(),
        " begun ON true JOIN ",
        last_change!("assignee"),
        " given ON given.sync_seq>began.sync_seq JOIN actors g ON g.workspace_id=$1 AND g.id=given.actor_id AND g.kind='human'
         WHERE i.workspace_id=$1 AND i.id=ANY($6) AND i.assignee_id<>$2 AND i.archived_at IS NULL
           AND i.status IN ('todo','in_progress') AND began.connection_id=$5 AND ",
        issue_visible!()
    )
    .bind(held)
    .bind(on)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let leaving = |row: &sqlx::postgres::PgRow| Leaving {
        id: row.get("id"),
        run: row.get::<i64, _>("sync_seq").to_string(),
        number: row.get("number"),
        folder: row.get("folder"),
        gone: row.get("gone"),
        person: row.get("person"),
    };
    Ok(rows.iter().map(leaving).collect())
}
impl Core {
    /// The computer whose run it is gives it away: this very run, once. The issue goes back to `todo`,
    /// where everything that starts work begins.
    pub async fn leave(&self, who: crate::Principal, input: Left) -> Result<(), ErrorCode> {
        let hex = |c: &String| c.len() >= 40 && c.bytes().all(|b| b.is_ascii_hexdigit());
        if !input.commit.as_ref().is_none_or(hex) {
            return Err(ErrorCode::InvalidInput);
        }
        let (mut tx, _) = self.write(who).await?;
        let viewer = Viewer::load(&mut tx, who).await?;
        let found = leaving(&mut tx, &viewer, &[input.issue], true).await?;
        // No folder, no files.
        let fits = |l: &Leaving| input.commit.is_none() || l.folder.is_some();
        if viewer.human
            || !found
                .iter()
                .any(|l| !l.gone && l.run == input.run && fits(l))
        {
            return Err(ErrorCode::InvalidTransition);
        }
        let call = Call {
            core: self,
            auth: who,
            idempotency_key: None,
            waits: false,
        };
        crate::issues::hand_over(&mut tx, call, &input).await?;
        talk::ask_to_share(&mut tx, call, input.issue).await?;
        let key = format!("left:{}", input.run);
        let (_, hint) = sync::publish(&mut tx, who, &key).await?;
        tx.commit().await.map_err(db)?;
        self.publish_hint(hint);
        Ok(())
    }
}
/// Whether this agent starts by itself on this computer. Then a person accepts all it finishes there.
pub(crate) async fn starts(tx: &mut Tx<'_>, viewer: &Viewer) -> Result<bool, ErrorCode> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM work_folders WHERE workspace_id=$1 AND connection_id=$2)",
    )
    .bind(viewer.workspace)
    .bind(viewer.connection)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)
}

pub(crate) async fn tasks(tx: &mut Tx<'_>, viewer: &Viewer) -> Result<Vec<Task>, ErrorCode> {
    let rows = asked!(viewer,
        "SELECT i.id,i.number,i.rev,i.project_id,f.folder,files.after AS files,files.created_at AS files_at,
           (SELECT a.name FROM actors a WHERE a.workspace_id=$1 AND a.id=begun.actor_id AND a.id<>$2) AS before,
           talk.steps AS talk_steps,talk.keys AS talk_keys,talk.open AS talk_open FROM issues i
         JOIN projects q ON q.workspace_id=$1 AND q.id=i.project_id AND q.starts_work
         JOIN work_folders f ON f.workspace_id=$1 AND f.connection_id=$5 AND f.project_id=i.project_id
         JOIN ",
        last_change!("status"),
        " moved ON true JOIN ",
        last_change!("assignee"),
        " given ON true LEFT JOIN ",
        began!(),
        " LEFT JOIN LATERAL (SELECT c->>'after' AS after,e.created_at FROM audit_events e,jsonb_array_elements(e.safe_changes) c
             WHERE e.workspace_id=$1 AND e.subjects[1]='issue:'||i.id AND e.op='runner.left' AND c->>'field'='handover'
             ORDER BY e.sync_seq DESC LIMIT 1) files ON true LEFT JOIN ",
        begun!(),
        " begun ON true LEFT JOIN ",
        talk::last_talk!(),
        " talk ON true WHERE i.workspace_id=$1 AND i.assignee_id=$2 AND ",
        issue_visible!(),
        " AND ",
        persons_word!("given"),
        " AND (",
        issue_ready!(),
        " AND (moved.op='runner.left' AND given.sync_seq<moved.sync_seq OR ",
        persons_word!("moved"),
        ") OR ",
        orphan!(),
        ") AND NOT ",
        // Whoever gave work in progress to another agent saw its text at that moment.
        changed!("CASE WHEN moved.op='runner.left' OR i.status='in_progress' THEN given.sync_seq ELSE GREATEST(moved.sync_seq,given.sync_seq) END"),
        " AND NOT ",
        asks!(),
        // Its files are on the computer that began it, as long as that one starts work.
        " AND NOT EXISTS(SELECT FROM connections o JOIN work_folders x ON x.workspace_id=$1 AND x.connection_id=o.id
              WHERE o.workspace_id=$1 AND o.id=began.connection_id AND o.id<>$5 AND o.revoked_at IS NULL
                AND o.starts_work AND x.project_id=i.project_id)
         ORDER BY array_position(ARRAY['urgent','high','medium','low','none'],i.priority),i.number LIMIT $6"
    )
    .bind(MOST)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let task = |row: &sqlx::postgres::PgRow| {
        let commit = row.get::<Option<String>, _>("files");
        let files = commit.map(|commit| Files {
            commit,
            at: row.get("files_at"),
        });
        let steps: Option<i32> = row.get("talk_steps");
        let talk = steps.map(|steps| Talk {
            steps: steps.into(),
            keys: row.get("talk_keys"),
            open: row.get("talk_open"),
        });
        let from: Option<String> = row.get("before");
        Task {
            id: row.get("id"),
            number: row.get("number"),
            rev: row.get::<i64, _>("rev").to_string(),
            project: row.get("project_id"),
            folder: row.get("folder"),
            handed: from.map(|from| Handed { from, files, talk }),
        }
    };
    Ok(rows.iter().map(task).collect())
}

async fn stand(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    known: Option<Id>,
    on: bool,
) -> Result<Option<Known>, ErrorCode> {
    let row = asked!(viewer,
        "SELECT i.status,i.archived_at IS NULL AND i.assignee_id IS NOT DISTINCT FROM $2
             AND began.connection_id IS NOT DISTINCT FROM $5 AS mine,
           (SELECT f.folder FROM work_folders f JOIN projects q ON q.workspace_id=$1 AND q.id=f.project_id
             WHERE f.workspace_id=$1 AND f.connection_id=$5 AND f.project_id=i.project_id
               AND q.starts_work AND q.archived_at IS NULL) AS folder,",
        changed!("began.sync_seq"),
        " AS changed,",
        asks!(),
        " AS asks FROM issues i LEFT JOIN ",
        began!(),
        " WHERE i.workspace_id=$1 AND i.id=$6 AND ",
        issue_visible!()
    )
    .bind(known)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    Ok(row.map(|row| Known {
        status: row.get("status"),
        mine: row.get("mine"),
        folder: row.get::<Option<_>, _>("folder").filter(|_| on),
        changed: row.get("changed"),
        asked: row.get("asks"),
    }))
}
