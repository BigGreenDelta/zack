//! Which customers a record may name. A shared record never points at a private one, so whoever
//! sees a record sees everything it names, and nothing has to be hidden when it is read.
use crate::access::{Viewer, db, object, refuse, standing_sql, wrong};
use crate::sync::Audience;
use crate::{Tx, human_of};
use sqlx::Row;
use zack_proto::{ErrorCode::*, *};

/// The kinds that have an audience of their own, with their tables.
pub(crate) const KINDS: [(&str, &str); 3] = [
    ("contact", "contacts"),
    ("company", "companies"),
    ("deal", "deals"),
];

/// Everybody, or the human behind whoever created a private record.
pub(crate) async fn circle(
    tx: &mut Tx<'_>,
    workspace: Id,
    scope: Scope,
    creator: Id,
) -> Result<Audience, ErrorCode> {
    Ok(match scope {
        Scope::Workspace => Audience::workspace(),
        Scope::Private => {
            let owner = crate::access::accountable(tx, workspace, creator).await?;
            Audience::private(owner, owner)
        }
    })
}
/// Whoever sees all of these.
pub(crate) async fn audience(
    tx: &mut Tx<'_>,
    workspace: Id,
    about: &About,
) -> Result<Audience, ErrorCode> {
    let owners: Vec<Id> = sqlx::query_scalar(concat!(
        "SELECT ",
        human_of!("k.workspace_id", "k.creator_id"),
        " FROM contacts k WHERE k.workspace_id=$1 AND k.scope='private' AND k.id=ANY($2)
         UNION SELECT ",
        human_of!("c.workspace_id", "c.creator_id"),
        " FROM companies c WHERE c.workspace_id=$1 AND c.scope='private' AND c.id=ANY($3)
         UNION SELECT ",
        human_of!("d.workspace_id", "d.creator_id"),
        " FROM deals d WHERE d.workspace_id=$1 AND d.scope='private' AND d.id=ANY($4)"
    ))
    .bind(workspace)
    .bind(about.contacts())
    .bind(about.companies())
    .bind(about.deals())
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    Ok(match owners[..] {
        [] => Audience::workspace(),
        [owner] => Audience::private(owner, owner),
        _ => Audience::default(),
    })
}

/// Whether a record with this audience may name all of `about`. Call it when the links are new, when
/// a private record becomes a shared one, and when an archived one comes back.
///
/// Every id has to be there for the writer, `field` says where a wrong one was. With `None` as the
/// scope the record has no audience of its own, like a note, and takes the one of what it names.
pub(crate) async fn fits(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    scope: Option<Scope>,
    about: &About,
    field: &'static str,
) -> Result<(), ErrorCode> {
    let named = [about.contacts(), about.companies(), about.deals()];
    for ((kind, table), ids) in KINDS.into_iter().zip(named) {
        if ids.is_empty() {
            continue;
        }
        let open = standing_sql("r.kind", "r.id");
        let rows = sqlx::query(&format!(
            "SELECT k.name,k.scope='private' AS private FROM (SELECT $5::text AS kind,id FROM unnest($6::uuid[]) id) r
             JOIN {table} k ON k.workspace_id=$1 AND k.id=r.id WHERE {open}<2 ORDER BY k.name,k.id"
        ))
        .bind(viewer.workspace)
        .bind(viewer.actor)
        .bind(viewer.owner)
        .bind(viewer.delegated)
        .bind(kind)
        .bind(ids)
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
        if rows.len() != ids.len() {
            return Err(wrong(field));
        }
        let private = rows.iter().find(|r| r.get("private"));
        if let Some(row) = private.filter(|_| scope == Some(Scope::Workspace)) {
            return Err(refuse(
                InvalidTransition,
                format!(
                    "The {kind} {} is private, and a shared record cannot point at it.",
                    row.get::<&str, _>("name")
                ),
                "Share it first, or keep this record private as well.",
            ));
        }
    }
    Ok(())
}

/// Refuses to make a record private while shared ones point at it. Everybody sees those, so the
/// answer can name the first one.
pub(crate) async fn unnamed(
    tx: &mut Tx<'_>,
    workspace: Id,
    kind: &str,
    id: Id,
) -> Result<(), ErrorCode> {
    // An issue that was withdrawn is checked again when it comes back.
    let by: Option<(String, Id, String)> = sqlx::query_as(
        "SELECT 'contact',id,name FROM contacts WHERE $2='company' AND workspace_id=$1 AND scope='workspace' AND companies @> ARRAY[$3::uuid]
         UNION ALL SELECT 'company',id,name FROM companies WHERE $2='company' AND workspace_id=$1 AND scope='workspace' AND parent_id=$3
         UNION ALL SELECT 'deal',id,name FROM deals WHERE workspace_id=$1 AND scope='workspace'
           AND ($2='company' AND companies @> ARRAY[$3] OR $2='contact' AND contacts @> ARRAY[$3])
         UNION ALL SELECT 'issue',id,title FROM issues WHERE workspace_id=$1 AND scope='workspace' AND archived_at IS NULL
           AND ($2='company' AND about_companies @> ARRAY[$3] OR $2='contact' AND about_contacts @> ARRAY[$3]
             OR $2='deal' AND about_deals @> ARRAY[$3])
         LIMIT 1",
    )
    .bind(workspace)
    .bind(kind)
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    match by {
        None => Ok(()),
        Some((of, by, name)) => Err(refuse(
            InvalidTransition,
            format!(
                "This {kind} cannot be private, because the shared {of} {name} ({}) points at it.",
                object(&of, by)
            ),
            "Take the link away there first, or keep this record shared.",
        )),
    }
}
