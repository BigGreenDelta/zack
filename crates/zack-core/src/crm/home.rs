//! The project of work with a customer.
use crate::access::db;
use crate::{Tx, human_of};
use std::collections::HashMap;
use zack_proto::*;

/// An issue that is new, as far as it matters here.
pub(crate) struct New<'a> {
    pub id: Id,
    pub about: &'a About,
    /// Everybody sees it, so it tells nothing of a private deal.
    pub shared: bool,
}
/// Where new issues go that name customers and no project: to the project of the deal they name, else of
/// the open deal of the company, of the person, or of the company of the person, the newest first.
/// `owner` is the person whose private deals count for a private issue.
pub(crate) async fn projects(
    tx: &mut Tx<'_>,
    workspace: Id,
    owner: Id,
    all: &[New<'_>],
) -> Result<HashMap<Id, Id>, ErrorCode> {
    let all: Vec<_> = all.iter().filter(|n| !n.about.is_empty()).collect();
    if all.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = all.iter().map(|n| {
        serde_json::json!({"id": n.id, "shared": n.shared, "contacts": n.about.contacts(),
            "companies": n.about.companies(), "deals": n.about.deals()})
    });
    // A deal that is named says it alone, also when it has no project.
    let rows: Vec<(Id, Id)> = sqlx::query_as(concat!(
        "WITH n AS (SELECT n.*,ARRAY(SELECT x FROM contacts k CROSS JOIN LATERAL unnest(k.companies) x
             WHERE k.workspace_id=$1 AND k.id=ANY(n.contacts)) AS theirs
           FROM jsonb_to_recordset($3) n(id uuid,shared boolean,contacts uuid[],companies uuid[],deals uuid[]))
         SELECT DISTINCT ON (n.id) n.id,p.id FROM n JOIN deals d ON d.workspace_id=$1 AND CASE WHEN n.deals<>'{}' THEN d.id=ANY(n.deals)
             ELSE d.state='open' AND (d.companies && n.companies OR d.contacts && n.contacts OR d.companies && n.theirs) END
           JOIN projects p ON p.workspace_id=$1 AND p.id=d.project_id AND p.archived_at IS NULL
         WHERE d.archived_at IS NULL AND (d.scope='workspace' OR NOT n.shared AND ",
        human_of!("d.workspace_id", "d.creator_id"),
        "=$2)
         ORDER BY n.id,array_position(n.deals,d.id),d.companies && n.companies DESC,d.contacts && n.contacts DESC,d.stage_since DESC,d.id"
    ))
    .bind(workspace)
    .bind(owner)
    .bind(serde_json::Value::Array(rows.collect()))
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    Ok(rows.into_iter().collect())
}
