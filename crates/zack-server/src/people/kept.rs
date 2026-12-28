//! What a removed person kept to themselves. A link proves that somebody was invited, never who they
//! were before, and an owner can open the link they made. So an invitation after a removal puts the
//! private things aside first. They come back with a proof that no owner can give: a code mailed to
//! the address of before, or a link from the machine of the server.
//!
//! Put aside means: another actor, that nobody can be, holds them. Nothing that reads has to know.
use super::*;

/// What moves with its person: table, column, and which rows. Their agents move as a whole, and
/// with them what those keep. A question or a handoff is between those who take part in it.
const PRIVATE: [(&str, &str, &str); 18] = [
    ("actors", "owner_id", "kind='agent'"),
    // All of them ended with the removal. What they asked for names them.
    ("connections", "actor_id", "true"),
    ("contacts", "creator_id", "scope='private'"),
    ("issues", "creator_id", "scope='private'"),
    ("key_batches", "target_actor_id", "true"),
    // Whatever others are in went to them at the removal.
    ("key_collections", "owner_id", "true"),
    ("key_leases", "target_actor_id", "true"),
    ("memory_edges", "owner_id", "scope='private'"),
    ("memory_facts", "owner_id", "scope='private'"),
    ("page_aliases", "owner_id", "scope='private'"),
    ("page_versions", "owner_id", "scope='private'"),
    ("pages", "owner_id", "scope='private'"),
    ("proposals", "author_id", "true"),
    ("proposals", "reviewer_id", "true"),
    ("requests", "claimed_by", "true"),
    ("requests", "requester_id", "true"),
    ("requests", "target_id", "true"),
    ("saved_views", "owner_id", "visibility='private'"),
];
const LISTS: [&str; 3] = ["visible_to", "writers", "approvers"];

/// Everything of `from` belongs to `to`.
async fn hand(
    tx: &mut Tx<'_>,
    workspace: Id,
    from: Id,
    to: Id,
    all: bool,
) -> Result<(), ErrorCode> {
    agree(tx, "DEFERRED").await?;
    for (table, column, which) in PRIVATE {
        let which = if all { "true" } else { which };
        sqlx::query(&format!(
            "UPDATE {table} SET {column}=$3 WHERE workspace_id=$1 AND {column}=$2 AND {which}"
        ))
        .bind(workspace)
        .bind(from)
        .bind(to)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    }
    for list in LISTS {
        sqlx::query(&format!(
            "UPDATE key_collections SET {list}=array_replace({list},$2,$3) WHERE workspace_id=$1 AND $2=ANY({list})"
        ))
        .bind(workspace)
        .bind(from)
        .bind(to)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    }
    agree(tx, "IMMEDIATE").await?;
    // Others see a different world now, and so does whoever comes back.
    zack_core::sync::bump_epoch(tx, workspace).await
}

/// When a request and its connection have to name the same person.
async fn agree(tx: &mut Tx<'_>, when: &str) -> Result<(), ErrorCode> {
    sqlx::query(&format!(
        "SET CONSTRAINTS requests_workspace_id_requester_connection_id_requester_id_fkey,
           requests_workspace_id_claimant_connection_id_claimed_by_fkey,
           key_batches_workspace_id_target_connection_id_target_actor_fkey,
           key_leases_workspace_id_target_connection_id_target_actor__fkey {when}"
    ))
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}

/// Puts everything aside, until `open`. `email` is the address that signed them in.
pub(super) async fn close(
    tx: &mut Tx<'_>,
    workspace: Id,
    who: &Person,
    email: &str,
) -> Result<(), ErrorCode> {
    let holder = Id::new_v4();
    // Others still read who wrote to them, and whose agent did something.
    sqlx::query(
        "INSERT INTO actors(workspace_id,id,name,handle,kind,role,enabled)
         VALUES($1,$2,left($3,160)||' (before)','before-'||$2::uuid::text,'human','member',false)",
    )
    .bind(workspace)
    .bind(holder)
    .bind(&who.name)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    sqlx::query("INSERT INTO kept(workspace_id,id,actor_id,email) VALUES($1,$2,$3,lower($4))")
        .bind(workspace)
        .bind(holder)
        .bind(who.id)
        .bind(email)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    hand(tx, workspace, who.id, holder, false).await
}

/// Gives back what waits for this address, or everything without one, and returns the connections
/// that end with it. Somebody else may have used the link, so whoever is signed in as this person
/// has to do it again. Without anything to open nothing ends.
pub(crate) async fn open(
    tx: &mut Tx<'_>,
    workspace: Id,
    who: Id,
    email: Option<&str>,
) -> Result<Option<Vec<Id>>, ErrorCode> {
    let holders: Vec<Id> = sqlx::query_scalar(
        "UPDATE kept SET opened_at=clock_timestamp() WHERE workspace_id=$1 AND actor_id=$2
           AND opened_at IS NULL AND ($3::text IS NULL OR email=$3) RETURNING id",
    )
    .bind(workspace)
    .bind(who)
    .bind(email)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    if holders.is_empty() {
        return Ok(None);
    }
    let agents: Vec<Id> =
        sqlx::query_scalar("SELECT id FROM actors WHERE workspace_id=$1 AND owner_id=$2")
            .bind(workspace)
            .bind(who)
            .fetch_all(&mut **tx)
            .await
            .map_err(db)?;
    let ended = end_access(tx, workspace, &[agents, vec![who]].concat()).await?;
    for holder in holders {
        make_room(tx, workspace, who, holder).await?;
        hand(tx, workspace, holder, who, true).await?;
        sqlx::query(
            "UPDATE actors SET archived_at=clock_timestamp(),rev=rev+1,updated_at=clock_timestamp()
             WHERE workspace_id=$1 AND id=$2",
        )
        .bind(workspace)
        .bind(holder)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    }
    Ok(Some(ended))
}

/// A private name belongs to one page of a person. Where a new page took it, the older one gets
/// another, and a link that both times drew exists once.
async fn make_room(tx: &mut Tx<'_>, workspace: Id, who: Id, holder: Id) -> Result<(), ErrorCode> {
    let double: Vec<(Id, Id, String)> = sqlx::query_as(
        "SELECT o.id,o.page_id,o.slug FROM page_aliases o WHERE o.workspace_id=$1 AND o.owner_id=$2 AND o.scope='private'
           AND EXISTS(SELECT FROM page_aliases n WHERE n.workspace_id=$1 AND n.owner_id=$3 AND n.scope='private' AND n.slug=o.slug)
         ORDER BY o.slug",
    )
    .bind(workspace)
    .bind(holder)
    .bind(who)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    for (alias, page, slug) in double {
        // As unique as the page itself.
        let name = format!(
            "{}-before-{}",
            &slug[..slug.len().min(100)],
            &page.simple().to_string()[..8]
        );
        for sql in [
            "UPDATE page_aliases SET slug=$4 WHERE workspace_id=$1 AND id=$2 AND slug=$3",
            "UPDATE pages SET slug=$4 WHERE workspace_id=$1
               AND id=(SELECT page_id FROM page_aliases WHERE workspace_id=$1 AND id=$2) AND slug=$3",
        ] {
            sqlx::query(sql)
                .bind(workspace)
                .bind(alias)
                .bind(&slug)
                .bind(&name)
                .execute(&mut **tx)
                .await
                .map_err(db)?;
        }
    }
    sqlx::query(
        "DELETE FROM memory_edges o USING memory_edges n WHERE o.workspace_id=$1 AND o.owner_id=$2
           AND n.workspace_id=$1 AND n.owner_id=$3 AND (n.from_id,n.to_id,n.predicate)=(o.from_id,o.to_id,o.predicate)
           AND n.source_ref IS NOT DISTINCT FROM o.source_ref",
    )
    .bind(workspace)
    .bind(holder)
    .bind(who)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What names somebody without being theirs alone.
    const SHARED: [&str; 25] = [
        "actor_public_keys.actor_id",
        "actor_public_keys.verified_by",
        "api_tokens.actor_id",
        "audit_events.actor_id",
        "auth_challenges.actor_id",
        "comments.author_id",
        "contact_notes.author_id",
        "contacts.owner_id",
        "files.created_by",
        "invites.actor_id",
        "invites.created_by",
        "issues.assignee_id",
        "kept.actor_id",
        "kept.id",
        "key_collections.approvers",
        "key_collections.visible_to",
        "key_collections.writers",
        "legacy_records.actor_id",
        // Its policy asks `kept` itself, because nobody but the import writes there.
        "legacy_records.private_to",
        "memory_facts.author_id",
        "notification_outbox.recipient",
        "page_versions.author_id",
        "pages.author_id",
        "projects.lead_id",
        "request_messages.author_id",
    ];

    /// A new column that says whose something is has to be decided on here.
    #[tokio::test]
    async fn every_column_that_names_a_person_is_decided_on() {
        let url = std::env::var("DATABASE_URL").expect("live DATABASE_URL");
        let pool = PgPool::connect(&url).await.unwrap();
        let mut found: Vec<String> = sqlx::query_scalar(
            "SELECT c.conrelid::regclass||'.'||a.attname FROM pg_constraint c
               JOIN pg_attribute a ON a.attrelid=c.conrelid AND a.attnum=ANY(c.conkey) AND a.attname<>'workspace_id'
               WHERE c.contype='f' AND c.confrelid='actors'::regclass
             UNION SELECT table_name||'.'||column_name FROM information_schema.columns
               WHERE table_schema='public' AND (column_name LIKE '%actor_id'
                 OR udt_name='_uuid' AND table_name='key_collections')",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        found.sort();
        let moved = PRIVATE
            .iter()
            .map(|(table, column, _)| format!("{table}.{column}"));
        let mut known: Vec<String> = moved.chain(SHARED.map(str::to_owned)).collect();
        known.sort();
        assert_eq!(found, known);
    }
}
