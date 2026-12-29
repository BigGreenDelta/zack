//! Pictures and films of an issue in the message that already shows it. Slack keeps a copy that only the
//! bot can open until a message names it. The copy is deleted when the file or the right to see it ends.
use super::delivery::Job;
use super::{Failure::*, *};
use zack_core::attachments::{Subject, of};
use zack_proto::Attachment;

/// A message has room for fifty blocks, and nobody looks through that many.
const PICTURES: usize = 8;
const FILMS: usize = 3;
/// After this many tries the message goes without them.
const TRIES: i32 = 4;

#[derive(Clone)]
pub(super) struct Shown {
    slack: String,
    name: String,
    picture: bool,
}
/// Slack draws these three kinds in a block. Everything else that moves is attached.
fn picture(file: &Attachment) -> bool {
    matches!(file.mime.as_str(), "image/png" | "image/jpeg" | "image/gif")
}
fn wanted(files: Vec<Attachment>) -> Vec<Attachment> {
    let (pictures, films): (Vec<_>, Vec<_>) = files
        .into_iter()
        .filter(|f| picture(f) || f.mime.starts_with("video/"))
        .partition(picture);
    // The newest ones show what was handed in.
    let last = |list: Vec<Attachment>, most: usize| {
        let skip = list.len().saturating_sub(most);
        list.into_iter().skip(skip)
    };
    last(pictures, PICTURES).chain(last(films, FILMS)).collect()
}
fn issue(j: &Job) -> Option<Id> {
    j.item.strip_prefix("issue:")?.parse().ok()
}
/// What the message may show now: files of an issue that is handed in or done, and open to everybody.
async fn files(tx: &mut Tx<'_>, j: &Job) -> Result<Vec<Attachment>, Failure> {
    let Some(id) = issue(j) else {
        return Ok(vec![]);
    };
    let open: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM issues WHERE workspace_id=$1 AND id=$2 AND archived_at IS NULL
           AND scope='workspace' AND status IN ('in_review','done'))",
    )
    .bind(j.ws)
    .bind(id)
    .fetch_one(&mut **tx)
    .await?;
    if !open {
        return Ok(vec![]);
    }
    Ok(wanted(of(tx, j.ws, Subject::Issue(id)).await?))
}

/// Gives Slack what it does not have yet. A failure that does not pass leaves a picture out, the
/// message itself never waits for it for long.
pub(super) async fn ready(app: &App, j: &Job, bot: &Secret) -> Result<(), Failure> {
    let mut tx = app.scoped(j.ws, j.person).await?;
    let mut missing = files(&mut tx, j).await?;
    let known = known(&mut tx, j).await?;
    drop(tx);
    missing.retain(|f| !known.iter().any(|k| k.0 == f.id));
    for file in missing {
        match upload(app, j, bot, &file).await {
            Ok(()) => {}
            Err(Permanent(reason)) => {
                tracing::warn!(reason, "Slack did not take a picture");
            }
            Err(Retry(..)) if j.attempt >= TRIES => {}
            Err(failure) => return Err(failure),
        }
    }
    Ok(())
}
async fn known(tx: &mut Tx<'_>, j: &Job) -> Result<Vec<(Id, String)>, Failure> {
    Ok(sqlx::query_as(
        "SELECT file_id,slack_file FROM slack_files WHERE workspace_id=$1 AND connector_id=$2 AND item=$3",
    )
    .bind(j.ws)
    .bind(j.connector)
    .bind(&j.item)
    .fetch_all(&mut **tx)
    .await?)
}
/// The three steps Slack documents since files.upload is gone.
async fn upload(app: &App, j: &Job, bot: &Secret, file: &Attachment) -> Result<(), Failure> {
    let mut tx = app.scoped(j.ws, j.person).await?;
    let data: Option<Vec<u8>> = sqlx::query_scalar(
        "SELECT data FROM files WHERE workspace_id=$1 AND id=$2 AND deleted_at IS NULL",
    )
    .bind(j.ws)
    .bind(file.id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(data) = data else { return Ok(()) };
    // 25 MB can take longer than a message has.
    let held = sqlx::query(
        "UPDATE notification_outbox SET claim_until=now()+interval '3 minutes' WHERE workspace_id=$1 AND id=$2
         AND lease=$3 AND status='claimed'",
    )
    .bind(j.ws)
    .bind(j.id)
    .bind(j.lease)
    .execute(&mut *tx)
    .await?;
    if held.rows_affected() != 1 {
        return Err(Retry("lease_changed", 0));
    }
    tx.commit().await?;
    let args = json!({"filename":file.name,"length":data.len()});
    let place = app
        .slack
        .call(bot, "files.getUploadURLExternal", args)
        .await?;
    let (url, id) = (place["upload_url"].as_str(), place["file_id"].as_str());
    let (Some(url), Some(id)) = (url, id) else {
        return Err(Retry("malformed_response", 0));
    };
    // The address is the permission. The token stays out of it.
    let sent = app
        .slack
        .out(url, "https://files.slack.com/")?
        .timeout(Duration::from_secs(120))
        .header("content-type", "application/octet-stream")
        .body(data)
        .send()
        .await
        .map_err(|_| Retry("network", 0))?;
    if !sent.status().is_success() {
        return Err(Retry("provider_error", 0));
    }
    // Written down first, so that a copy nobody finishes can be deleted as well.
    let mut tx = app.scoped(j.ws, j.person).await?;
    sqlx::query(
        "INSERT INTO slack_files(workspace_id,connector_id,file_id,item,slack_file) VALUES($1,$2,$3,$4,$5)
         ON CONFLICT(workspace_id,connector_id,file_id) DO NOTHING",
    )
    .bind(j.ws)
    .bind(j.connector)
    .bind(file.id)
    .bind(&j.item)
    .bind(id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    let args = json!({"files":[{"id":id,"title":file.name}]});
    let done = app
        .slack
        .call(bot, "files.completeUploadExternal", args)
        .await;
    if done.is_err() {
        forget(app, j, file.id).await?;
    }
    done.map(drop)
}
async fn forget(app: &App, j: &Job, file: Id) -> Result<(), Failure> {
    let mut tx = app.scoped(j.ws, j.person).await?;
    sqlx::query("DELETE FROM slack_files WHERE workspace_id=$1 AND connector_id=$2 AND file_id=$3")
        .bind(j.ws)
        .bind(j.connector)
        .bind(file)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// Read again in the transaction that decides what the message says.
pub(super) async fn shown(tx: &mut Tx<'_>, j: &Job) -> Result<Vec<Shown>, Failure> {
    let files = files(tx, j).await?;
    let known = known(tx, j).await?;
    let mut shown = vec![];
    for file in files {
        if let Some((_, slack)) = known.iter().find(|k| k.0 == file.id) {
            shown.push(Shown {
                slack: slack.clone(),
                picture: picture(&file),
                name: file.name,
            });
        }
    }
    Ok(shown)
}
/// The message with its pictures, and with its films if Slack takes them.
fn dressed(message: &Value, shown: &[Shown], films: bool) -> Value {
    let mut message = message.clone();
    let Some(blocks) = message["blocks"].as_array_mut() else {
        return message;
    };
    // Above the buttons.
    let mut at = blocks.len().saturating_sub(1);
    for file in shown.iter().filter(|f| f.picture) {
        blocks.insert(
            at,
            json!({"type":"image","slack_file":{"id":file.slack},"alt_text":crate::spelled(&file.name)}),
        );
        at += 1;
    }
    let rest: Vec<&Shown> = shown.iter().filter(|f| !f.picture).collect();
    if !rest.is_empty() && films {
        message["file_ids"] = rest.iter().map(|f| f.slack.as_str()).collect();
    } else if !rest.is_empty() {
        let names: Vec<_> = rest.iter().map(|f| crate::spelled(&f.name)).collect();
        blocks.insert(
            at,
            json!({"type":"context","elements":[{"type":"plain_text","text":words::also(&names.join(", "))}]}),
        );
    }
    message
}
/// Changes the message in place. Slack looks through a new file before it shows it, and does not say
/// when. So a refusal is tried again a few times, and then the words go alone.
pub(super) async fn update(
    app: &App,
    j: &Job,
    bot: &Secret,
    message: Value,
    shown: &[Shown],
) -> Result<Value, Failure> {
    if shown.is_empty() {
        return app.slack.call(bot, "chat.update", message).await;
    }
    let has_films = shown.iter().any(|f| !f.picture);
    let mut last = Err(Permanent("slack_rejected"));
    for films in [true, false].into_iter().filter(|with| has_films || !with) {
        last = app
            .slack
            .call(bot, "chat.update", dressed(&message, shown, films))
            .await;
        if !matches!(last, Err(Permanent("slack_rejected" | "no_file"))) {
            return last;
        }
        // The refusal does not say which file it means, so nothing is left out before the last try.
        if j.attempt < TRIES {
            return Err(Retry("picture_not_ready", 2));
        }
    }
    tracing::warn!("Slack refuses the pictures of a message, so it goes without them");
    let bare = app.slack.call(bot, "chat.update", message).await;
    bare.or(last)
}

/// A new message goes out in words. Its pictures follow into the same one.
pub(super) async fn follow(tx: &mut Tx<'_>, j: &Job) -> Result<(), ErrorCode> {
    let has = files(tx, j).await.map_err(|_| Unavailable)?;
    if has.is_empty() {
        return Ok(());
    }
    sqlx::query(
        "INSERT INTO notification_outbox(workspace_id,event_id,connector_id,destination,template_args,recipient,item,commit_seq)
         SELECT workspace_id,event_id,connector_id,'pictures:'||id::text,'{\"event\":\"edit\"}',recipient,item,commit_seq
         FROM notification_outbox WHERE workspace_id=$1 AND id=$2 ON CONFLICT DO NOTHING",
    )
    .bind(j.ws)
    .bind(j.id)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}

/// Deletes the copies that no message may show any more, or all of them.
pub(super) async fn clear(app: &App, j: &Job, bot: &Secret, all: bool) -> Result<(), Failure> {
    let Some(id) = issue(j) else { return Ok(()) };
    let mut tx = app.scoped(j.ws, j.person).await?;
    let old: Vec<(Id, String)> = sqlx::query_as(
        "SELECT s.file_id,s.slack_file FROM slack_files s WHERE s.workspace_id=$1 AND s.connector_id=$2 AND s.item=$3
         AND ($4 OR NOT EXISTS(SELECT FROM attachments a JOIN issues i ON i.workspace_id=a.workspace_id AND i.id=a.issue_id
           AND i.scope='workspace' WHERE a.workspace_id=$1 AND a.file_id=s.file_id AND a.issue_id=$5))",
    )
    .bind(j.ws)
    .bind(j.connector)
    .bind(&j.item)
    .bind(all)
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    drop(tx);
    for (file, slack) in old {
        match app
            .slack
            .call(bot, "files.delete", json!({"file":slack}))
            .await
        {
            Ok(_) | Err(Permanent("no_file")) => forget(app, j, file).await?,
            Err(failure) => return Err(failure),
        }
    }
    Ok(())
}
