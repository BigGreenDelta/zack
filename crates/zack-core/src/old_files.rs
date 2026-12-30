//! Files that came with the import from v1. Their bytes lie in `files`, and texts of then still link
//! to them by the address they had. A later copy of the address cannot open the file.

use crate::access::{Viewer, db, standing_sql};
use crate::{Core, human_of};
use zack_proto::{ErrorCode::*, *};

/// Name, media type and bytes, for whoever may open a page, an issue or a comment that links to the
/// file, or whom the archive names as its reader. Everybody else hears that there is none.
///
/// The archive says who could read it on the day of the import. A text that links to the file and has
/// turned private since closes that way. What only owners could fetch in v1 stays with them.
pub async fn read(
    core: &Core,
    who: AuthContext,
    id: Id,
) -> Result<(String, String, Vec<u8>), ErrorCode> {
    let mut tx = core.read(who).await?;
    let viewer = Viewer::load(&mut tx, who).await?;
    // A private draft must still be readable even if another row already copied its URL.
    // A historical address is bound to both the original revision and the same human owner.
    // The row security of `legacy_records` is what it says about its readers.
    sqlx::query_as(&format!(
        "WITH _links AS MATERIALIZED (
            SELECT 'page' AS kind,id FROM pages WHERE workspace_id=$1 AND strpos(lower(markdown),$6)>0
            UNION ALL SELECT 'issue',id FROM issues WHERE workspace_id=$1 AND strpos(lower(concat_ws(' ',body,stand::text)),$6)>0
            UNION ALL SELECT 'comment',id FROM comments WHERE workspace_id=$1 AND strpos(lower(body),$6)>0),
         _levels AS MATERIALIZED (SELECT kind||':'||id AS parent,{} AS level FROM _links),
         _parents AS MATERIALIZED (
            SELECT unnest(import_links) AS link FROM files WHERE workspace_id=$1 AND id=$5),
         _original AS MATERIALIZED (
            SELECT * FROM _levels
            UNION ALL SELECT a.link, CASE WHEN p.archived_at IS NULL AND {}
                AND strpos(lower(p.frozen_input#>>'{{fields,body}}'),$6)>0 THEN 0 ELSE 2 END
                FROM _parents a LEFT JOIN proposals p ON p.workspace_id=$1 AND p.kind='draft' AND a.link='proposal:'||p.id
                WHERE starts_with(a.link,'proposal:')
            UNION ALL SELECT 'version:'||v.id||':'||p.owner_id,0
                FROM _parents a JOIN page_versions v ON a.link='version:'||v.id||':'||$2::uuid
                JOIN pages p ON p.workspace_id=v.workspace_id AND p.id=v.page_id
                WHERE v.workspace_id=$1 AND p.archived_at IS NULL AND p.owner_id=$2 AND $4
                AND (v.scope='workspace' OR v.owner_id=$2) AND strpos(lower(v.markdown),$6)>0)
         SELECT f.name,f.mime,f.data FROM files f WHERE f.workspace_id=$1 AND f.id=$5 AND f.deleted_at IS NULL
           AND EXISTS(SELECT FROM migration_map m WHERE m.workspace_id=$1 AND m.source_table='file' AND m.source_id=$5::text)
           AND (NOT f.owner_only OR EXISTS(SELECT FROM actors a WHERE a.workspace_id=$1 AND a.id=$2 AND a.kind='human' AND a.role='owner'))
           AND CASE WHEN f.import_links IS NOT NULL THEN
               EXISTS(SELECT FROM _original WHERE parent=ANY(f.import_links) AND level=0)
               AND NOT EXISTS(SELECT FROM _original WHERE parent=ANY(f.import_links) AND level=2)
               AND NOT EXISTS(SELECT FROM unnest(f.import_links) link WHERE starts_with(link,'private:')
                 AND (NOT $4 OR link <> 'private:'||$3::uuid))
             WHEN EXISTS(SELECT FROM _levels WHERE level=0) THEN true
             WHEN EXISTS(SELECT FROM _levels WHERE level=2) THEN false
             ELSE EXISTS(SELECT FROM legacy_records l WHERE l.workspace_id=$1
               AND (l.subject='file:'||$5::text OR strpos(l.data::text,$5::text)>0)
               AND CASE WHEN l.subject ~ '^(page|issue|comment|fact|contact|request):[0-9a-f-]{{36}}$' THEN {}<2 ELSE true END) END",
        standing_sql("_links.kind", "_links.id"),
        crate::issues::proposal_visible!(),
        standing_sql("split_part(l.subject,':',1)", "split_part(l.subject,':',2)::uuid"),
    ))
    .bind(viewer.workspace)
    .bind(viewer.actor)
    .bind(viewer.owner)
    .bind(viewer.delegated)
    .bind(id)
    .bind(original::old_path(id))
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?
    .ok_or(NotFound)
}
