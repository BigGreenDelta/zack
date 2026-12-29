//! Folders that lie elsewhere: in Google Drive, behind a shared link or on a computer. A shelf is the
//! name that its owner wrote and the place, never what is in it. Whoever may ask learns the name and
//! nothing else, also not whether a file exists. Reading is the business of the server.
use crate::Tx;
use crate::access::{Viewer, db};
use crate::rights::{self, Give, Pass, pass_in, passes};
use sqlx::{Row, postgres::PgRow};
use zack_proto::{ErrorCode::*, *};

/// Where a folder lies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// In the Google Drive of its owner, with this id.
    Drive(String),
    /// Behind a link that anybody can open, with this id.
    Link(String),
    /// On the computer with this installation.
    Computer { connection: Id, path: String },
}
/// Where the meetings go that appear in a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Meetings {
    Me,
    Project(Id),
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shelf {
    pub id: Id,
    pub owner: Id,
    /// The name of its owner.
    pub of: String,
    pub name: String,
    pub place: Place,
    /// And since when.
    pub meetings: Option<(Meetings, Time)>,
}
impl Shelf {
    pub fn object(&self) -> PassObject {
        object(self.id)
    }
}
pub fn object(id: Id) -> PassObject {
    PassObject {
        kind: PassKind::Shelf,
        id,
    }
}
fn shelf(row: &PgRow) -> Result<Shelf, ErrorCode> {
    let place = row.get("place");
    let meetings = match (row.get("meetings"), row.get("project_id")) {
        (Some("me"), _) => Some(Meetings::Me),
        (Some(_), Some(project)) => Some(Meetings::Project(project)),
        _ => None,
    };
    Ok(Shelf {
        id: row.get("id"),
        owner: row.get("owner_id"),
        of: row.get("of"),
        name: row.get("name"),
        place: match row.get("kind") {
            "drive" => Place::Drive(place),
            "link" => Place::Link(place),
            _ => Place::Computer {
                connection: row
                    .get::<Option<_>, _>("connection_id")
                    .ok_or(Unavailable)?,
                path: place,
            },
        },
        meetings: meetings.zip(row.get("meetings_since")),
    })
}
/// The binds are workspace, ids and owner. Without ids or owner it is all of them.
const OPEN: &str = "SELECT s.*,o.name AS of FROM shelves s
     JOIN actors o ON o.workspace_id=s.workspace_id AND o.id=s.owner_id AND o.enabled AND o.archived_at IS NULL
     WHERE s.workspace_id=$1 AND s.closed_at IS NULL AND ($2::uuid[] IS NULL OR s.id=ANY($2))
       AND ($3::uuid IS NULL OR s.owner_id=$3) ORDER BY lower(s.name),s.id";
async fn open(
    tx: &mut Tx<'_>,
    workspace: Id,
    ids: Option<&[Id]>,
    owner: Option<Id>,
) -> Result<Vec<Shelf>, ErrorCode> {
    let rows = sqlx::query(OPEN)
        .bind(workspace)
        .bind(ids)
        .bind(owner)
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
    rows.iter().map(shelf).collect()
}
/// The folders of one person.
pub async fn of(tx: &mut Tx<'_>, workspace: Id, owner: Id) -> Result<Vec<Shelf>, ErrorCode> {
    open(tx, workspace, None, Some(owner)).await
}
/// The paths that are shared from this computer.
pub async fn on_computer(
    tx: &mut Tx<'_>,
    workspace: Id,
    connection: Id,
) -> Result<Vec<String>, ErrorCode> {
    sqlx::query_scalar(
        "SELECT place FROM shelves WHERE workspace_id=$1 AND connection_id=$2 AND kind='computer'
           AND closed_at IS NULL ORDER BY place",
    )
    .bind(workspace)
    .bind(connection)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)
}
pub async fn one(tx: &mut Tx<'_>, workspace: Id, id: Id) -> Result<Option<Shelf>, ErrorCode> {
    Ok(open(tx, workspace, Some(&[id]), None).await?.pop())
}
/// Every folder that takes meetings.
pub async fn with_meetings(tx: &mut Tx<'_>, workspace: Id) -> Result<Vec<Shelf>, ErrorCode> {
    let mut all = open(tx, workspace, None, None).await?;
    all.retain(|shelf| shelf.meetings.is_some());
    Ok(all)
}

/// A new folder, open to its owner alone. Another one of theirs may not have the same name.
pub async fn add(
    tx: &mut Tx<'_>,
    workspace: Id,
    owner: Id,
    name: &str,
    place: &Place,
) -> Result<Id, ErrorCode> {
    let name = name.trim();
    let long = |text: &str, most| text.is_empty() || text.chars().count() > most;
    let (kind, at, connection) = match place {
        Place::Drive(id) => ("drive", id, None),
        Place::Link(id) => ("link", id, None),
        Place::Computer { connection, path } => ("computer", path, Some(*connection)),
    };
    if long(name, 80) || long(at, 1024) || name.chars().any(char::is_control) {
        return Err(InvalidInput);
    }
    let id: Option<Id> = sqlx::query_scalar(
        "INSERT INTO shelves(workspace_id,owner_id,name,kind,place,connection_id) VALUES($1,$2,$3,$4,$5,$6)
         ON CONFLICT DO NOTHING RETURNING id",
    )
    .bind(workspace)
    .bind(owner)
    .bind(name)
    .bind(kind)
    .bind(at)
    .bind(connection)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let id = id.ok_or(IdempotencyConflict)?;
    let own = Give {
        object: object(id),
        scope: None,
        to: PassTo::Person(owner),
        level: Level::Look,
        until: None,
        issue: None,
        parent: None,
        decision: &format!("You and your agents may read everything in the folder {name}."),
    };
    rights::give_pass(tx, workspace, owner, own).await?;
    Ok(id)
}
/// Where meetings go from now on. Those of the last week come along.
pub async fn send_meetings(
    tx: &mut Tx<'_>,
    workspace: Id,
    id: Id,
    to: Option<Meetings>,
) -> Result<(), ErrorCode> {
    let (kind, project) = match to {
        None => (None, None),
        Some(Meetings::Me) => (Some("me"), None),
        Some(Meetings::Project(project)) => (Some("project"), Some(project)),
    };
    sqlx::query(
        "UPDATE shelves SET meetings=$3,project_id=$4,
           meetings_since=CASE WHEN $3::text IS NULL THEN NULL ELSE clock_timestamp()-interval '7 days' END
         WHERE workspace_id=$1 AND id=$2 AND closed_at IS NULL",
    )
    .bind(workspace)
    .bind(id)
    .bind(kind)
    .bind(project)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}

/// A folder that somebody has a pass for.
#[derive(Debug, Clone)]
pub struct Held {
    pub shelf: Shelf,
    /// They may read all of it.
    pub whole: bool,
    /// They may read these files and folders in it.
    pub parts: Vec<String>,
}
impl Held {
    pub fn level(&self) -> Level {
        match self.whole || !self.parts.is_empty() {
            true => Level::Look,
            false => Level::Ask,
        }
    }
}
/// What this actor knows of.
pub async fn held(tx: &mut Tx<'_>, workspace: Id, actor: Id) -> Result<Vec<Held>, ErrorCode> {
    let passes = passes(tx, workspace, actor, PassKind::Shelf).await?;
    if passes.is_empty() {
        return Ok(vec![]);
    }
    let ids: Vec<Id> = passes.iter().map(|pass| pass.object).collect();
    let shelves = open(tx, workspace, Some(&ids), None).await?;
    let held = |shelf: Shelf| {
        let mine = passes.iter().filter(|pass| pass.object == shelf.id);
        let look = mine.filter(|pass| pass.level >= Level::Look);
        let (mut whole, mut parts) = (false, vec![]);
        for pass in look {
            match &pass.scope {
                None => whole = true,
                Some(part) => parts.push(part.clone()),
            }
        }
        Held {
            shelf,
            whole,
            parts,
        }
    };
    Ok(shelves.into_iter().map(held).collect())
}
/// The one with this id, or the only one with this name. Two with the same name have to be told
/// apart by their ids.
pub fn named<'a>(held: &'a [Held], name: &str) -> Option<&'a Held> {
    let name = name.trim();
    if let Ok(id) = name.parse::<Id>() {
        return held.iter().find(|held| held.shelf.id == id);
    }
    let lower = name.to_lowercase();
    let mut fits = held
        .iter()
        .filter(|held| held.shelf.name.to_lowercase() == lower);
    fits.next().filter(|_| fits.next().is_none())
}

/// The pass for one file. `way` is the file and every folder above it, up to the shelf and without
/// it: a pass for a folder counts for all that lies in it now.
pub async fn may_read(
    tx: &mut Tx<'_>,
    workspace: Id,
    actor: Id,
    shelf: Id,
    way: &[String],
) -> Result<Pass, ErrorCode> {
    let mut refused = NotFound;
    for part in way {
        match pass_in(tx, workspace, actor, object(shelf), Some(part), Level::Look).await {
            Err(code @ (NotFound | Forbidden)) => refused = code,
            done => return done,
        }
    }
    Err(refused)
}
/// Notes that somebody reads a file, before it is fetched.
pub async fn note(
    tx: &mut Tx<'_>,
    workspace: Id,
    actor: Id,
    pass: &Pass,
    (file, name): (&str, &str),
) -> Result<Id, ErrorCode> {
    let used = rights::use_pass(tx, workspace, actor, pass.id, "read").await?;
    let name: String = name.chars().take(300).collect();
    sqlx::query(
        "INSERT INTO file_reads(workspace_id,use_id,shelf_id,file,name) VALUES($1,$2,$3,$4,$5)",
    )
    .bind(workspace)
    .bind(used)
    .bind(pass.object)
    .bind(file)
    .bind(name)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(used)
}
/// One look into a file, for its owner.
#[derive(Debug, Clone)]
pub struct Read {
    pub who: String,
    /// The person an agent works for.
    pub of: Option<String>,
    pub file: String,
    pub at: Time,
}
/// The newest first.
pub async fn reads(tx: &mut Tx<'_>, workspace: Id, shelf: Id) -> Result<Vec<Read>, ErrorCode> {
    let rows = sqlx::query(
        "SELECT a.name AS who,o.name AS of,r.name AS file,u.started_at FROM file_reads r
         JOIN pass_uses u ON u.workspace_id=r.workspace_id AND u.id=r.use_id
         JOIN actors a ON a.workspace_id=u.workspace_id AND a.id=u.actor_id
         LEFT JOIN actors o ON o.workspace_id=a.workspace_id AND o.id=a.owner_id
         WHERE r.workspace_id=$1 AND r.shelf_id=$2 ORDER BY u.started_at DESC,u.id LIMIT 50",
    )
    .bind(workspace)
    .bind(shelf)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let read = |row: &PgRow| Read {
        who: row.get("who"),
        of: row.get("of"),
        file: row.get("file"),
        at: row.get("started_at"),
    };
    Ok(rows.iter().map(read).collect())
}

/// Nobody can read it any more, and its name is gone.
pub async fn close(tx: &mut Tx<'_>, workspace: Id, id: Id) -> Result<(), ErrorCode> {
    rights::end_passes(tx, workspace, object(id)).await?;
    sqlx::query(
        "UPDATE shelves SET closed_at=clock_timestamp() WHERE workspace_id=$1 AND id=$2 AND closed_at IS NULL",
    )
    .bind(workspace)
    .bind(id)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}
/// The folders on a computer end with its sign-in.
pub async fn close_computer(
    tx: &mut Tx<'_>,
    workspace: Id,
    connection: Id,
) -> Result<(), ErrorCode> {
    let there: Vec<Id> = sqlx::query_scalar(
        "SELECT id FROM shelves WHERE workspace_id=$1 AND connection_id=$2 AND closed_at IS NULL",
    )
    .bind(workspace)
    .bind(connection)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    for id in there {
        close(tx, workspace, id).await?;
    }
    Ok(())
}
/// The folders of people who leave go with them.
pub async fn leave(tx: &mut Tx<'_>, workspace: Id, actors: &[Id]) -> Result<(), ErrorCode> {
    let theirs: Vec<Id> = sqlx::query_scalar(
        "SELECT id FROM shelves WHERE workspace_id=$1 AND owner_id=ANY($2) AND closed_at IS NULL",
    )
    .bind(workspace)
    .bind(actors)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    for id in theirs {
        close(tx, workspace, id).await?;
    }
    Ok(())
}

/// One line for `prime`, or nothing.
pub(crate) async fn line(tx: &mut Tx<'_>, viewer: &Viewer) -> Result<Option<String>, ErrorCode> {
    const NAMES: usize = 6;
    const LONG: usize = 32;
    let held = held(tx, viewer.workspace, viewer.actor).await?;
    let mut names: Vec<String> = held
        .iter()
        .map(|held| {
            let name = &held.shelf.name;
            match name.chars().count() > LONG {
                true => name.chars().take(LONG - 1).chain(['…']).collect(),
                false => name.clone(),
            }
        })
        .collect();
    if names.is_empty() {
        return Ok(None);
    }
    if names.len() > NAMES {
        names.truncate(NAMES);
        names.push("…".into());
    }
    Ok(Some(format!("Folders: {} (file.find)", names.join(", "))))
}
