//! Keep the original ids and URLs. The source snapshot is the same for
//! every part, including the digest used to recognize a repeat import.
use super::*;
use crate::Tx;

pub(super) async fn copy(
    tx: &mut Tx<'_>,
    snapshot: &mut PgConnection,
    mut row: Value,
) -> Result<(), sqlx::Error> {
    let id = uuid(&row, "id").ok_or(sqlx::Error::RowNotFound)?;
    let ws = uuid(&row, "workspace_id").ok_or(sqlx::Error::RowNotFound)?;
    let total = row["size"].as_i64().ok_or(sqlx::Error::RowNotFound)?;
    let part = FILE_PART as i32;
    if let Some(fields) = row.as_object_mut() {
        fields.remove("sha");
    }
    row["received"] = json!(total);
    row["size"] = json!(total.min(i64::from(part)));
    let mut at = 0;
    loop {
        let bytes: Vec<u8> =
            sqlx::query_scalar("SELECT substring(data,$2+1,$3) FROM file WHERE id=$1")
                .bind(id)
                .bind(at)
                .bind(part)
                .fetch_one(&mut *snapshot)
                .await?;
        let end = at + bytes.len() as i32;
        if i64::from(end) != total.min(i64::from(at) + i64::from(part)) {
            return Err(sqlx::Error::RowNotFound);
        }
        if at == 0 {
            insert(tx, "files", &row, Some(bytes)).await?;
        } else {
            sqlx::query(
                "INSERT INTO file_parts(workspace_id,file_id,start_at,data) VALUES($1,$2,$3,$4)",
            )
            .bind(ws)
            .bind(id)
            .bind(at)
            .bind(bytes)
            .execute(&mut **tx)
            .await?;
        }
        at = end;
        if i64::from(at) >= total {
            return Ok(());
        }
    }
}

/// Only on first import. Repeating the import must never trust links added in v2.
pub(super) async fn attach(
    tx: &mut Tx<'_>,
    workspace: Id,
    items: &[Item],
) -> Result<(), sqlx::Error> {
    let files: Vec<_> = items
        .iter()
        .filter(|i| i.table == "files")
        .filter_map(|i| uuid(&i.row, "id"))
        .collect();
    if !files.is_empty() {
        sqlx::query(
            "UPDATE files SET parents=zack_imported_parents(workspace_id,id)
             WHERE workspace_id=$1 AND id=ANY($2) AND deleted_at IS NULL AND NOT owner_only",
        )
        .bind(workspace)
        .bind(files)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}
