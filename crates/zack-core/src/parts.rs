//! Which parts of Zack this company does not use.
use crate::Tx;
use crate::access::{Get, db};
use sqlx::Row;
use zack_proto::{ErrorCode, Id, WorkspaceParts, parts::Part};

pub(crate) async fn rows(
    tx: &mut Tx<'_>,
    workspace: Id,
    ids: &[Id],
) -> Result<Vec<WorkspaceParts>, ErrorCode> {
    sqlx::query("SELECT id,rev,off FROM workspace_parts WHERE workspace_id=$1 AND id=ANY($2)")
        .bind(workspace)
        .bind(ids)
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?
        .iter()
        .map(|row| {
            Ok(WorkspaceParts {
                id: row.get("id"),
                rev: row.rev_of("rev")?,
                off: row.get("off"),
            })
        })
        .collect()
}
pub async fn off(tx: &mut Tx<'_>, workspace: Id) -> Result<Vec<Part>, ErrorCode> {
    let rows = rows(tx, workspace, &[workspace]).await?;
    let off = rows.first().map(|row| zack_proto::parts::known(&row.off));
    Ok(off.unwrap_or_default())
}
/// Switches one part and answers with the new revision, or `None` if it was like that already. The
/// caller holds the workspace lock and has asked who may do this.
pub async fn switch(
    tx: &mut Tx<'_>,
    workspace: Id,
    part: Part,
    on: bool,
) -> Result<Option<i64>, ErrorCode> {
    sqlx::query_scalar(
        "INSERT INTO workspace_parts AS p(workspace_id,id,off)
         SELECT $1,$1,ARRAY[$2] WHERE NOT $3 OR EXISTS(SELECT FROM workspace_parts WHERE workspace_id=$1)
         ON CONFLICT (workspace_id,id) DO UPDATE SET rev=p.rev+1,updated_at=clock_timestamp(),
           off=CASE WHEN $3 THEN array_remove(p.off,$2) ELSE array_append(p.off,$2) END
         WHERE ($2=ANY(p.off))=$3 RETURNING rev",
    )
    .bind(workspace)
    .bind(part.name())
    .bind(on)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)
}
