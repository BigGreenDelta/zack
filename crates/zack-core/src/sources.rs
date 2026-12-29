//! What was said about a project somewhere else. Slack, mail, recordings and documents write a line
//! with a date and a link, and the project shows it. A line is never searched, never copied into an
//! issue, and an agent reads it only when it asks for it.

use crate::Tx;
use crate::access::{Cursor, Get, db, total, wire};
use sqlx::Row;
use zack_proto::{ErrorCode, Id, Line, Lines, SourceKind, SourceOf, Time};

/// A line as its source writes it.
#[derive(Debug, Clone)]
pub struct Said<'a> {
    pub project: Id,
    pub source: SourceOf,
    pub kind: SourceKind,
    /// The name of the line at its source. Writing it again changes the line.
    pub external: &'a str,
    /// What somebody can turn off. [`end`] takes all its lines along.
    pub origin: Option<Id>,
    pub at: Time,
    pub author: Option<&'a str>,
    /// The first words are enough, longer ones are cut.
    pub title: &'a str,
    /// `https://` or a path in Zack, such as `wiki/kickoff`.
    pub link: Option<&'a str>,
}

/// One line without breaks and marks that hide or turn text, at most `most` characters.
pub fn short(text: &str, most: usize) -> String {
    let plain = zack_proto::card::spelled(text);
    let words: Vec<&str> = plain.split_whitespace().collect();
    let line = words.join(" ");
    if line.chars().count() <= most {
        return line;
    }
    let mut cut: String = line.chars().take(most - 1).collect();
    cut.truncate(cut.trim_end().len());
    cut + "…"
}
/// Only what opens as a web page or inside Zack. A source is foreign, and a link is pressed.
fn opens(link: &str) -> bool {
    let inside = !link.starts_with(['/', '\\']) && !link.contains([':', '\\']);
    (link.starts_with("https://") || inside)
        && (1..=2000).contains(&link.len())
        && !link.contains(|c: char| c.is_whitespace() || c.is_control())
}

/// Writes a line, or changes the one of the same name. Returns whether there is one now: a line
/// without words is none.
pub async fn put(tx: &mut Tx<'_>, workspace: Id, said: &Said<'_>) -> Result<bool, ErrorCode> {
    let title = short(said.title, 300);
    if title.is_empty() {
        return Ok(false);
    }
    sqlx::query(
        "INSERT INTO project_sources(workspace_id,project_id,source,kind,external,origin,at,author,title,link)
         VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)
         ON CONFLICT(workspace_id,project_id,source,external) DO UPDATE SET kind=excluded.kind,
           origin=excluded.origin,at=excluded.at,author=excluded.author,title=excluded.title,link=excluded.link",
    )
    .bind(workspace)
    .bind(said.project)
    .bind(wire(&said.source))
    .bind(wire(&said.kind))
    .bind(said.external)
    .bind(said.origin)
    .bind(said.at)
    .bind(said.author.map(|a| short(a, 160)).filter(|a| !a.is_empty()))
    .bind(title)
    .bind(said.link.filter(|l| opens(l)))
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(true)
}

/// Takes one line away in every project that has it, and what hangs below it: `a/1` and `a/1/file`.
pub async fn gone(
    tx: &mut Tx<'_>,
    workspace: Id,
    source: SourceOf,
    external: &str,
) -> Result<(), ErrorCode> {
    sqlx::query(
        "DELETE FROM project_sources WHERE workspace_id=$1 AND source=$2
         AND (external=$3 OR starts_with(external,$3||'/'))",
    )
    .bind(workspace)
    .bind(wire(&source))
    .bind(external)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}

/// Somebody turned the origin off. Nothing of it stays.
pub async fn end(tx: &mut Tx<'_>, workspace: Id, origin: Id) -> Result<u64, ErrorCode> {
    let done = sqlx::query("DELETE FROM project_sources WHERE workspace_id=$1 AND origin=$2")
        .bind(workspace)
        .bind(origin)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    Ok(done.rows_affected())
}

/// One page of the lines of a project, newest first.
pub(crate) async fn lines(
    tx: &mut Tx<'_>,
    workspace: Id,
    project: Id,
    cursors: &Cursor,
    cursor: Option<&str>,
    limit: i64,
) -> Result<Lines, ErrorCode> {
    let older: Option<(Time, Id)> = cursors.read(cursor)?;
    let rows = sqlx::query(
        "WITH found AS (SELECT *,count(*) OVER () AS total FROM project_sources WHERE workspace_id=$1 AND project_id=$2)
         SELECT * FROM found WHERE $3::timestamptz IS NULL OR (at,id)<($3,$4::uuid) ORDER BY at DESC,id DESC LIMIT $5",
    )
    .bind(workspace)
    .bind(project)
    .bind(older.map(|o| o.0))
    .bind(older.map(|o| o.1))
    .bind(limit + 1)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let items = rows
        .iter()
        .take(limit as usize)
        .map(|row| {
            Ok(Line {
                id: row.get("id"),
                source: row.code("source")?,
                kind: row.code("kind")?,
                at: row.get("at"),
                author: row.get("author"),
                title: row.get("title"),
                link: row.get("link"),
            })
        })
        .collect::<Result<Vec<_>, ErrorCode>>()?;
    Ok(Lines {
        warning: Lines::WARNING.into(),
        cursor: match items.last() {
            Some(last) if rows.len() > items.len() => Some(cursors.write(&(last.at, last.id))?),
            _ => None,
        },
        total_count: total(&rows)?,
        items,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_one_line() {
        assert_eq!(short("  two\n\nlines\there ", 300), "two lines here");
        assert_eq!(short(" \n ", 300), "");
        let long = short(&"wörd ".repeat(100), 300);
        assert!(long.chars().count() <= 300 && long.ends_with('…'));
    }
    #[test]
    fn only_a_page_opens() {
        for good in ["https://acme.slack.com/archives/C1/p1", "wiki/kickoff"] {
            assert!(opens(good), "{good}");
        }
        for bad in [
            "",
            "http://x.test",
            "javascript:alert(1)",
            "//x.test",
            "file:///etc",
            "\\\\host\\share",
            "https://x.test/a b",
            "/keys",
        ] {
            assert!(!opens(bad), "{bad}");
        }
    }
}
