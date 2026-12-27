//! Provider notifications that commit together with their cause, and leaving the search index.

use crate::Tx;
use crate::access::db;
use zack_proto::{ErrorCode, Id, Issue, Ref, Scope};

/// Take a deleted or tombstoned record out of retrieval. Its history stays.
pub async fn forget(tx: &mut Tx<'_>, workspace: Id, kind: &str, id: Id) -> Result<(), ErrorCode> {
    sqlx::query(
        "WITH gone AS (UPDATE memory_entities SET archived_at=now(),updated_at=now()
           WHERE workspace_id=$1 AND kind=$2 AND object_id=$3 RETURNING id)
         DELETE FROM search_documents d USING gone WHERE d.workspace_id=$1 AND d.entity_id=gone.id",
    )
    .bind(workspace)
    .bind(kind)
    .bind(id)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}

/// Queue a project channel message. Private issues never leave the workspace.
pub async fn announce_issue(
    tx: &mut Tx<'_>,
    workspace: Id,
    event: Id,
    name: &str,
    issue: &Issue,
) -> Result<(), ErrorCode> {
    if issue.scope != Some(Scope::Workspace) {
        return Ok(());
    }
    sqlx::query(
        "INSERT INTO notification_outbox(workspace_id,event_id,connector_id,destination,template_args)
         SELECT workspace_id,$2,id,config->>'channel_id',$5 FROM connectors
         WHERE workspace_id=$1 AND provider='slack' AND enabled AND archived_at IS NULL
           AND config->'events' ? $3 AND (config->>'project')::uuid=$4 ON CONFLICT DO NOTHING",
    )
    .bind(workspace)
    .bind(event)
    .bind(name)
    .bind(issue.project)
    .bind(serde_json::json!({"event":name,"ref":Ref::Issue(issue.number),"title":issue.title,"status":issue.status}))
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}
/// Queue a direct message to one verified person. It carries a link, never the request text.
pub async fn announce_request(
    tx: &mut Tx<'_>,
    workspace: Id,
    event: Id,
    name: &str,
    request: Id,
    recipient: Id,
) -> Result<(), ErrorCode> {
    sqlx::query(
        "INSERT INTO notification_outbox(workspace_id,event_id,connector_id,destination,template_args)
         SELECT c.workspace_id,$2,c.id,a.slack_user_id,$5 FROM connectors c
         JOIN actors a ON a.workspace_id=c.workspace_id AND a.id=$4 AND a.enabled AND a.slack_user_id IS NOT NULL
         WHERE c.workspace_id=$1 AND c.provider='slack' AND c.enabled AND c.archived_at IS NULL
           AND c.config->'events' ? $3 ORDER BY c.id LIMIT 1 ON CONFLICT DO NOTHING",
    )
    .bind(workspace)
    .bind(event)
    .bind(name)
    .bind(recipient)
    .bind(serde_json::json!({"event":name,"request":request,"url":format!("/requests/{request}")}))
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}
