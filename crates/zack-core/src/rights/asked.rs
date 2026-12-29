//! What somebody asks a person to open for them, all of it on one card.
use super::{Give, give_pass, pass};
use crate::access::{Viewer, Why, because, db};
use crate::{Tx, services};
use chrono::{TimeDelta, Utc};
use zack_proto::{ErrorCode::*, *};

/// How long access lasts that an agent asked for without an issue.
pub const WEEK: TimeDelta = TimeDelta::days(7);
/// When access ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ends {
    /// When a person ends it.
    Never,
    After(TimeDelta),
    /// When the issue with this number is closed.
    Issue(i64),
}
/// What a person reads before they say yes. It is kept with what they gave.
pub fn says(who: &str, name: &str, level: Level, ends: Ends) -> String {
    let what = match level {
        Level::Ask => format!("{who} may ask for {name}"),
        Level::Look => format!("{who} may look at everything in {name}, and change nothing"),
        Level::Work => format!(
            "{who} may change things in {name}. Whatever could delete something asks a person first, each time"
        ),
    };
    match ends {
        Ends::Never => format!("{what}. It stays until a person ends it."),
        Ends::After(time) if time.num_hours() < 48 => {
            format!("{what}. It ends after {} hours.", time.num_hours())
        }
        Ends::After(time) => format!("{what}. It ends after {} days.", time.num_days()),
        Ends::Issue(number) => format!("{what}. It ends when Z-{number} is closed."),
    }
}
/// The sentences for a card.
pub async fn sentences(
    tx: &mut Tx<'_>,
    workspace: Id,
    requester: Id,
    issue: Option<Id>,
    open: &[Opens],
) -> Result<Vec<String>, ErrorCode> {
    if open.is_empty() {
        return Ok(vec![]);
    }
    let (name, human, number): (String, bool, Option<i64>) = sqlx::query_as(
        "SELECT name,kind='human',(SELECT number FROM issues WHERE workspace_id=$1 AND id=$3)
         FROM actors WHERE workspace_id=$1 AND id=$2",
    )
    .bind(workspace)
    .bind(requester)
    .bind(issue)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    let who = if human {
        format!("{name} and their agents")
    } else {
        name
    };
    let ends = number.map_or(Ends::After(WEEK), Ends::Issue);
    let all = open.iter();
    Ok(all
        .map(|one| says(&who, &one.name, one.level, ends))
        .collect())
}

/// Only what the caller may ask for has a name here, and `to` has to be somebody who can give it.
pub(crate) async fn asked(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    to: Id,
    wants: &[Want],
) -> Result<Vec<Opens>, ErrorCode> {
    let mut open: Vec<Opens> = vec![];
    for want in wants {
        // Only services so far. The other kinds follow with their modules.
        if want.kind != PassKind::Service || want.level == Level::Ask {
            return Err(InvalidInput);
        }
        let (id, name, changes) = services::named(tx, viewer.workspace, viewer.actor, &want.name)
            .await?
            .ok_or(NotFound)?;
        if open.iter().all(|one| one.id != id) {
            open.push(Opens {
                kind: want.kind,
                id,
                name,
                // Nobody has to agree to more than there is.
                level: if changes { want.level } else { Level::Look },
            });
        }
    }
    if !open.is_empty() && !gives(tx, viewer.workspace, to).await? {
        because(Why::Giver);
        return Err(Forbidden);
    }
    Ok(open)
}
/// Services belong to everybody here, so owners and admins decide about them.
async fn gives(tx: &mut Tx<'_>, workspace: Id, person: Id) -> Result<bool, ErrorCode> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM actors WHERE workspace_id=$1 AND id=$2 AND kind='human'
           AND role IN ('owner','admin') AND enabled AND archived_at IS NULL)",
    )
    .bind(workspace)
    .bind(person)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)
}

/// The person said yes in the browser. All of it opens, or nothing does. This is what the requester reads.
pub(crate) async fn opened(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    requester: Id,
    issue: Option<Id>,
    open: &[Opens],
) -> Result<String, ErrorCode> {
    if open.is_empty() {
        return Err(InvalidTransition);
    }
    if !gives(tx, viewer.workspace, viewer.actor).await? {
        return Err(Forbidden);
    }
    let human: bool =
        sqlx::query_scalar("SELECT kind='human' FROM actors WHERE workspace_id=$1 AND id=$2")
            .bind(viewer.workspace)
            .bind(requester)
            .fetch_one(&mut **tx)
            .await
            .map_err(db)?;
    let to = if human {
        PassTo::Person(requester)
    } else {
        PassTo::Agent(requester)
    };
    let told = sentences(tx, viewer.workspace, requester, issue, open).await?;
    for (one, decision) in open.iter().zip(&told) {
        let object = PassObject {
            kind: one.kind,
            id: one.id,
        };
        // It may be gone since they asked, and with it the right to ask for it.
        pass(tx, viewer.workspace, requester, object, Level::Ask).await?;
        let give = Give {
            object,
            scope: None,
            to,
            level: one.level,
            until: issue.is_none().then(|| Utc::now() + WEEK),
            issue,
            parent: None,
            decision,
        };
        give_pass(tx, viewer.workspace, viewer.actor, give).await?;
    }
    let names: Vec<_> = open.iter().map(|one| one.name.as_str()).collect();
    Ok(format!("Yes, open to you now: {}.", names.join(", ")))
}
