//! A check applies to the exact revision the person read. It never travels with
//! a suggested edit, and nobody can supply the name or time of the checker.
use super::*;
use sqlx::types::Json;

pub async fn review(
    tx: &mut Tx<'_>,
    auth: AuthContext,
    input: PageReviewInput,
) -> Result<PageReviewOutput, ErrorCode> {
    let viewer = &Viewer::load(tx, auth).await?;
    if scope::caller(tx, viewer).await?.kind != ActorKind::Human {
        return Err(ErrorCode::Forbidden);
    }
    let page = lock(tx, viewer, input.id)
        .await?
        .filter(|p| !p.archived)
        .ok_or(ErrorCode::NotFound)?;
    if page.rev != input.expected.get() {
        return Err(ErrorCode::StaleRevision);
    }
    let prior: Option<Json<PageReview>> =
        sqlx::query_scalar("SELECT review FROM pages WHERE workspace_id=$1 AND id=$2")
            .bind(viewer.workspace)
            .bind(input.id)
            .fetch_one(&mut **tx)
            .await
            .map_err(db)?;
    let mut review = prior.map(|r| r.0).unwrap_or(PageReview {
        fixed: false,
        due: false,
        checked_by: None,
        checked_at: None,
    });
    match input.action {
        PageAction::Check => {
            review.checked_at = Some(crate::wire::instant(None));
            review.checked_by = Some(viewer.actor);
            review.due = false;
        }
        PageAction::Due => review.due = true,
        PageAction::Fix => review.fixed = true,
        PageAction::Unfix => review.fixed = false,
    }
    let number = sqlx::query_scalar(
        "UPDATE pages SET review=$3,author_id=$4,rev=rev+1,updated_at=now()
         WHERE workspace_id=$1 AND id=$2 RETURNING rev",
    )
    .bind(viewer.workspace)
    .bind(input.id)
    .bind(Json(&review))
    .bind(viewer.actor)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    snapshot(tx, viewer, input.id, None).await?;
    index::refresh(tx, viewer.workspace, EntityKind::Page, input.id).await?;
    Ok(PageReviewOutput {
        id: input.id,
        rev: rev(number)?,
        review,
    })
}
