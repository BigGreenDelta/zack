//! A transfer is private staging. Saving the link publishes it with the ordinary
//! parent mutation. No bytes go into events, receipts, search or the replica.
use crate::{
    Call, Output, Principal, Tx,
    access::{Viewer, db, open_sql},
    human_of,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use sqlx::Row;
use zack_proto::{ErrorCode::*, *};

const PATH: &str = "/api/v1/files/";

/// Never trust a supplied type, including on an imported file. Only raster
/// formats are offered inline. Everything else is a download.
fn mime(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        "image/jpeg"
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        "image/gif"
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        "image/webp"
    } else {
        "application/octet-stream"
    }
}

pub(crate) async fn add(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    input: FileAddInput,
) -> Result<FileAddOutput, ErrorCode> {
    let p = call.auth;
    let bytes = STANDARD.decode(input.data).map_err(|_| InvalidInput)?;
    let length = bytes.len() as u32;
    let start = input.offset.unwrap_or_default();
    let offset = start.checked_add(length).ok_or(TooLarge)?;
    if offset > call.core.file_limit || length > FILE_PART {
        return Err(TooLarge);
    }
    if length == 0 || (!input.last && length != FILE_PART) {
        return Err(InvalidInput);
    }
    let (id, name, kind) = if let Some(id) = input.id {
        let row = sqlx::query(
            "UPDATE files SET received=$5,complete=$6
             WHERE workspace_id=$1 AND id=$2 AND created_by=$3 AND upload_connection=$4
             AND NOT complete AND deleted_at IS NULL AND received=$7 RETURNING name,mime",
        )
        .bind(p.workspace)
        .bind(id)
        .bind(p.actor)
        .bind(p.connection)
        .bind(offset as i32)
        .bind(input.last)
        .bind(start as i32)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?
        .ok_or(NotFound)?;
        sqlx::query(
            "INSERT INTO file_parts(workspace_id,file_id,start_at,data) VALUES($1,$2,$3,$4)",
        )
        .bind(p.workspace)
        .bind(id)
        .bind(start as i32)
        .bind(bytes)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        (id, row.get("name"), row.get("mime"))
    } else {
        let name = input.name.ok_or(InvalidInput)?;
        let kind = mime(&bytes);
        let id = sqlx::query_scalar(
            "INSERT INTO files(workspace_id,created_by,upload_connection,name,mime,data,size,received,complete)
             VALUES($1,$2,$3,$4,$5,$6,$7,$7,$8) RETURNING id",
        )
        .bind(p.workspace)
        .bind(p.actor)
        .bind(p.connection)
        .bind(&name)
        .bind(kind)
        .bind(bytes)
        .bind(length as i32)
        .bind(input.last)
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?;
        (id, name, kind.to_owned())
    };
    let markdown = input.last.then(|| {
        let mark = if kind.starts_with("image/") { "!" } else { "" };
        let label = name.replace(['[', ']', '`', '*', '<', '>'], "_");
        format!("{mark}[{label}]({PATH}{id})")
    });
    Ok(FileAddOutput {
        id,
        offset,
        markdown,
    })
}

pub(crate) struct Links {
    parent: String,
    files: Vec<Id>,
}

/// Only links submitted in this write can publish a pending file. In particular
/// an edit of the title must not adopt somebody else's text.
pub(crate) fn links(input: &Input) -> Option<Links> {
    let (kind, id, body) = match input {
        Input::IssueCreate(v) => ("issue", v.id, v.fields.body.as_deref()?),
        Input::IssueUpdate(v) => ("issue", v.id, v.patch.body.as_ref()?.as_deref()?),
        Input::IssueComment(v) => ("comment", v.id, v.body.as_str()),
        Input::CommentEdit(v) => ("comment", v.id, v.body.as_str()),
        Input::PageSave(v) if v.archived.is_none() => ("page", v.id, v.markdown.as_str()),
        _ => return None,
    };
    let files: Vec<Id> = body
        .split("](/api/v1/files/")
        .skip(1)
        .filter_map(|s| s.get(..37)?.strip_suffix(')')?.parse().ok())
        .collect();
    (!files.is_empty()).then(|| Links {
        parent: format!("{kind}:{id}"),
        files,
    })
}

pub(crate) async fn attach(
    tx: &mut Tx<'_>,
    p: Principal,
    mut links: Links,
    output: &Output,
) -> Result<(), ErrorCode> {
    if let Output::Public(value) = output
        && value["type"] == "proposal"
    {
        let id: Id = crate::access::unjson(value["value"]["id"].clone())?;
        links.parent = format!("proposal:{id}");
    }
    sqlx::query(
        "UPDATE files SET parents=ARRAY[$4::text],upload_connection=NULL
         WHERE workspace_id=$1 AND created_by=$2 AND upload_connection=$3
         AND id=ANY($5) AND complete AND deleted_at IS NULL AND parents='{}'",
    )
    .bind(p.workspace)
    .bind(p.actor)
    .bind(p.connection)
    .bind(links.parent)
    .bind(links.files)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}

/// The same transaction that accepts a draft makes its links follow the saved text.
pub(crate) async fn approved(
    tx: &mut Tx<'_>,
    workspace: Id,
    proposal: Id,
    parent: &Ref,
) -> Result<(), ErrorCode> {
    sqlx::query(
        "UPDATE files SET parents=array_replace(parents,$2,$3)
                 WHERE workspace_id=$1 AND $2=ANY(parents)",
    )
    .bind(workspace)
    .bind(format!("proposal:{proposal}"))
    .bind(parent.to_string())
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}

pub(crate) async fn get(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    input: FileGetInput,
) -> Result<FileGetOutput, ErrorCode> {
    let viewer = Viewer::load(tx, call.auth).await?;
    let offset = input.offset.unwrap_or_default();
    let start = offset / FILE_PART * FILE_PART;
    let limit = input.limit.unwrap_or(FILE_PART);
    let row = sqlx::query(&format!(
        "SELECT f.name,coalesce(f.received,f.size) AS total,substring(f.data,1,12) AS signature,
            CASE WHEN f.received IS NULL OR $6=0 THEN substring(f.data,$7+1,$8)
                 ELSE (SELECT substring(b.data,$7-$6+1,$8) FROM file_parts b
                       WHERE b.workspace_id=$1 AND b.file_id=$5 AND b.start_at=$6) END AS part
         FROM files f WHERE f.workspace_id=$1 AND f.id=$5 AND f.deleted_at IS NULL
         AND f.complete AND NOT f.owner_only AND EXISTS (
            SELECT FROM unnest(f.parents) parent
            CROSS JOIN LATERAL (SELECT split_part(parent,':',1) AS kind, split_part(parent,':',2)::uuid AS id) r
            WHERE {open} AND CASE WHEN r.kind='proposal' THEN EXISTS(
                SELECT FROM proposals p WHERE p.workspace_id=$1 AND p.id=r.id
                AND p.state='pending' AND (p.expires_at IS NULL OR p.expires_at>now()) AND {participant}
                AND strpos(CASE p.op
                    WHEN 'issue.create' THEN p.frozen_input#>>'{{fields,body}}'
                    WHEN 'issue.update' THEN p.frozen_input#>>'{{patch,body}}'
                    WHEN 'page.save' THEN p.frozen_input->>'markdown'
                END,'/api/v1/files/'||f.id)>0)
            ELSE strpos(CASE r.kind
                WHEN 'issue' THEN (SELECT body FROM issues WHERE workspace_id=$1 AND id=r.id)
                WHEN 'comment' THEN (SELECT body FROM comments WHERE workspace_id=$1 AND id=r.id)
                WHEN 'page' THEN (SELECT markdown FROM pages WHERE workspace_id=$1 AND id=r.id)
            END,'/api/v1/files/'||f.id)>0 END)",
        open = open_sql("r.kind", "r.id"),
        participant = crate::issues::proposal_visible!(),
    ))
    .bind(viewer.workspace)
    .bind(viewer.actor)
    .bind(viewer.owner)
    .bind(viewer.delegated)
    .bind(input.id)
    .bind(i32::try_from(start).map_err(|_| InvalidInput)?)
    .bind(i32::try_from(offset).map_err(|_| InvalidInput)?)
    .bind(limit as i32)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .ok_or(NotFound)?;
    let size = row.get::<i32, _>("total") as u32;
    if size > call.core.file_limit {
        return Err(TooLarge);
    }
    if offset >= size && offset != 0 {
        return Err(InvalidInput);
    }
    let bytes = row.get::<Option<Vec<u8>>, _>("part").ok_or(Unavailable)?;
    let end = offset + bytes.len() as u32;
    let name: String = row.get("name");
    Ok(FileGetOutput {
        name: name.chars().filter(|c| !c.is_control()).take(255).collect(),
        mime: mime(row.get("signature")).into(),
        size,
        data: STANDARD.encode(bytes),
        next: (end < size).then_some(end),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_raster_signatures_open_inline() {
        for text in [
            "<svg onload='f()'>",
            "<script>",
            "%PDF",
            "GIF",
            "RIFF1234text",
        ] {
            assert_eq!(mime(text.as_bytes()), "application/octet-stream");
        }
        assert_eq!(mime(b"\x89PNG\r\n\x1a\n"), "image/png");
        assert_eq!(mime(b"GIF89a"), "image/gif");
        assert_eq!(mime(b"\xff\xd8\xff"), "image/jpeg");
        assert_eq!(mime(b"RIFF0000WEBP"), "image/webp");
    }
}
