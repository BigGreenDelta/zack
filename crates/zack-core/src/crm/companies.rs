//! The companies behind the people.
use super::links::circle;
use crate::access::{Get, Viewer, db, rows_by_id};
use crate::contacts::{maybe, some, values};
use crate::sync::Audience;
use crate::{Call, Tx, company_visible};
use sqlx::{Row, postgres::PgRow};
use zack_proto::{ErrorCode::*, *};

fn company(row: &PgRow) -> Result<Company, ErrorCode> {
    Ok(Company {
        id: row.get("id"),
        rev: row.rev_of("rev")?,
        name: row.get("name"),
        domain: row.get("domain"),
        domains: some(row.get("domains")),
        phone: row.get("phone"),
        website: row.get("website"),
        linkedin: row.get("linkedin"),
        industry: row.get("industry"),
        size: row.get::<Option<i32>, _>("size").map(|n| n as u32),
        address: row.get("address"),
        zip: row.get("zip"),
        city: row.get("city"),
        country: row.get("country"),
        about: row.get("about"),
        parent: row.get("parent_id"),
        owner: row.get("owner_id"),
        lifecycle: maybe(row, "lifecycle")?,
        lead: maybe(row, "lead")?,
        labels: some(row.get("labels")),
        fields: values(row)?,
        source: row.get("source"),
        last: row.get("last_at"),
        contacted: row.get("contacted_at"),
        scope: row.code("scope")?,
        creator: row.get("creator_id"),
        created: row.get("created_at"),
        archived: row.get::<Option<Time>, _>("archived_at").is_some(),
    })
}

/// Those of the companies that this viewer sees, archived ones as well.
pub(crate) async fn companies(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    ids: &[Id],
) -> Result<Vec<Company>, ErrorCode> {
    sqlx::query(concat!(
        "SELECT c.* FROM companies c WHERE c.workspace_id=$1 AND c.id=ANY($5) AND ",
        company_visible!(),
        " ORDER BY c.id"
    ))
    .bind(viewer.workspace)
    .bind(viewer.actor)
    .bind(viewer.owner)
    .bind(viewer.delegated)
    .bind(ids)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?
    .iter()
    .map(company)
    .collect()
}
/// Whoever they belong to, for the frame of the running commit.
pub(crate) async fn stored(
    tx: &mut Tx<'_>,
    workspace: Id,
    ids: &[Id],
) -> Result<Vec<Company>, ErrorCode> {
    let sql = "SELECT * FROM companies WHERE workspace_id=$1 AND id=ANY($2)";
    let rows = rows_by_id(tx, workspace, ids, sql).await?;
    rows.iter().map(company).collect()
}
pub(crate) async fn audience(
    tx: &mut Tx<'_>,
    workspace: Id,
    id: Id,
) -> Result<Audience, ErrorCode> {
    match stored(tx, workspace, &[id]).await?.pop() {
        Some(c) => circle(tx, workspace, c.scope, c.creator).await,
        None => Ok(Audience::default()),
    }
}

pub async fn company_list(tx: &mut Tx<'_>, call: Call<'_>, input: CompanyListInput) -> Result<CompanyListOutput, ErrorCode> {
    let _ = (tx, call, input);
    Err(Unavailable)
}

pub async fn company_save(tx: &mut Tx<'_>, call: Call<'_>, input: CompanySaveInput) -> Result<CompanySaveOutput, ErrorCode> {
    let _ = (tx, call, input);
    Err(Unavailable)
}
