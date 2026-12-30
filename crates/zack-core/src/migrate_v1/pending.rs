//! Only the first review of an imported fact can replace it. Keep a fingerprint
//! of the version we wrote, separate from the receipt for the original v1 row.
use super::{Item, MigrationReport, Source, digest, fail, uuid};
use serde_json::{Value, json};
use std::collections::HashMap;
use zack_proto::Id;

pub(super) fn mark(row: &mut Value) {
    let contents = json!([
        row["rev"],
        row["text"],
        row["source"],
        row["quote"],
        row["source_ref"]
    ]);
    row["unconfirmed_digest"] = format!("\\x{}", hex::encode(digest(&contents))).into();
}

/// Preview and apply make the same choice. Removing a receipt from this local
/// comparison means that put(), cite() and find() will write the replacement.
pub(super) async fn changes(
    tx: &mut crate::Tx<'_>,
    report: &mut MigrationReport,
    source: &Source,
    items: &mut [Item],
    known: &mut HashMap<(String, String), Vec<u8>>,
) -> Result<Vec<Id>, String> {
    let previous: Vec<(Id, Id, i64, Vec<u8>, Value)> = sqlx::query_as(
        "SELECT id,page_id,rev,unconfirmed_digest,
                CASE WHEN archived_at IS NULL AND superseded_by IS NULL AND valid_until IS NULL
                          AND scope='private' THEN jsonb_build_array(rev,text,source,quote,source_ref)
                     ELSE 'null'::jsonb END
         FROM memory_facts WHERE workspace_id=$1 AND unconfirmed_digest IS NOT NULL",
    )
    .bind(report.workspace)
    .fetch_all(&mut **tx)
    .await
    .map_err(|e| fail("checking unconfirmed facts", &e))?;
    if previous.is_empty() {
        return Ok(vec![]);
    }
    let mut facts: HashMap<_, _> = items
        .iter_mut()
        .filter(|i| i.table == "memory_facts")
        .filter_map(|i| Some((uuid(&i.row, "id")?, i)))
        .collect();
    let entries: HashMap<_, _> = source
        .rows("doc_entry")
        .iter()
        .filter_map(|e| Some((uuid(e, "id")?, e)))
        .collect();
    let mut replace = Vec::new();
    for (id, page, rev, original, contents) in previous {
        let Some(&entry) = entries.get(&id) else {
            continue;
        };
        let receipt = ("doc_entry".to_owned(), id.to_string());
        let Some(old) = known.get_mut(&receipt) else {
            continue;
        };
        let current = digest(entry);
        if old[..] == current || uuid(entry, "doc_id") != Some(page) {
            continue;
        }
        if original[..] != digest(&contents) {
            // Count the retained row as unchanged, without changing the real receipt.
            *old = current.to_vec();
            report.note("unconfirmed facts changed in v2 left alone");
            continue;
        }
        if let Some(fact) = facts.get_mut(&id) {
            fact.row["rev"] = (rev + 1).into();
            if !fact.row["unconfirmed_digest"].is_null() {
                mark(&mut fact.row);
            }
            report.note("unconfirmed facts updated from v1");
        } else if matches!(
            entry["review_state"].as_str(),
            Some("rejected" | "reverted")
        ) {
            report.note("unconfirmed facts moved to the archive after review");
        } else {
            continue;
        }
        known.remove(&receipt);
        replace.push(id);
    }
    Ok(replace)
}

/// Called under the workspace lock. Deleting the old fact also drops its
/// private citation. Keep the graph node for any links made in v2.
pub(super) async fn clear(tx: &mut crate::Tx<'_>, workspace: Id, ids: &[Id]) -> Result<(), String> {
    if ids.is_empty() {
        return Ok(());
    }
    for sql in [
        "DELETE FROM search_documents d USING memory_entities e WHERE d.workspace_id=$1
          AND e.workspace_id=$1 AND d.entity_id=e.id AND e.kind='fact' AND e.object_id=ANY($2)",
        "UPDATE memory_entities SET display_name='' WHERE workspace_id=$1 AND kind='fact' AND object_id=ANY($2)",
        "DELETE FROM memory_facts WHERE workspace_id=$1 AND id=ANY($2) AND unconfirmed_digest IS NOT NULL",
        "DELETE FROM migration_map WHERE workspace_id=$1 AND source_instance=$1::uuid::text
          AND source_table='doc_entry' AND source_id IN (SELECT unnest($2::uuid[])::text)",
    ] {
        sqlx::query(sql)
            .bind(workspace)
            .bind(ids)
            .execute(&mut **tx)
            .await
            .map_err(|e| fail("replacing unconfirmed facts", &e))?;
    }
    Ok(())
}
