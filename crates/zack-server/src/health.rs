use crate::{App, AppRef, VERSION, json};
use axum::{Router, extract::State, response::Response, routing};
use std::{sync::Arc, time::Duration};

pub fn routes() -> Router<Arc<App>> {
    Router::new().route("/api/health", routing::get(health))
}

/// One table that requests need from each migration that adds some.
const TABLES: [&str; 13] = [
    "actors",
    "connections",
    "auth_challenges",
    "token_families",
    "operation_receipts",
    "sync_log",
    "issues",
    "pages",
    "requests",
    "secret_versions",
    "api_tokens",
    "removed_logins",
    "connector_deliveries",
];
/// Asks for the schema and the rights of the login that serves requests. That login
/// may not read the migration table, so 0006 and 0007 are known by the constraints
/// they left behind. Name a later one here when requests depend on it.
const READY: &str = "SELECT (SELECT count(*) FROM workspaces WHERE false)=0
    AND (SELECT bool_and(coalesce(has_table_privilege(to_regclass(t)::oid,'SELECT')
        AND has_table_privilege(to_regclass(t)::oid,'INSERT'),false)) FROM unnest($1::text[]) t)
    AND (SELECT count(audience_verified) FROM page_versions WHERE false)=0
    AND EXISTS(SELECT FROM pg_constraint WHERE conrelid=to_regclass('memory_facts')
        AND conname='memory_facts_source_check')
    AND EXISTS(SELECT FROM pg_constraint WHERE conrelid=to_regclass('connectors')
        AND conname='connectors_type_check')";

async fn health(State(app): AppRef) -> Response {
    let probe = sqlx::query_scalar::<_, bool>(READY)
        .bind(TABLES.as_slice())
        .fetch_one(&app.health_pool);
    let ready = !app.core.pool.is_closed()
        && matches!(
            tokio::time::timeout(Duration::from_secs(3), probe).await,
            Ok(Ok(true))
        );
    let body = serde_json::json!({
        "status": if ready { "ok" } else { "unavailable" },
        "meta": {
            "version": VERSION,
            "commit": app.config.commit.as_deref().unwrap_or("unknown"),
            "pgvector": app.core.pgvector_enabled,
        }
    });
    json(if ready { 200 } else { 503 }, body.to_string())
}
