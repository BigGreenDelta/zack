//! Search by meaning: short passages, their vectors, and the nearest ones a reader may see.
//! The model itself lives elsewhere. Without one, or without pgvector, nothing here runs
//! and search stays a word search.
use crate::{
    Tx,
    index::FOLDED,
    scope::{HIDDEN, OBJECTS, Viewer},
    search::{split_query, vector_literal},
    wire::db,
};
use zack_proto::*;

/// Turns text into a vector. Equal text gives equal vectors.
pub trait Model: Send + Sync {
    /// Stored beside every vector. Another name means every document is read again.
    fn name(&self) -> &str;
    /// The cosine similarity below which a passage does not answer a question.
    fn floor(&self) -> f32;
    /// `None` when the text has no words or the model cannot answer now.
    fn embed(&self, text: &str) -> Option<Vec<f32>>;
}

/// A query in the space of the model.
#[derive(Clone, Debug)]
pub struct Question {
    pub(crate) model: String,
    pub(crate) unit: Vec<f32>,
    pub(crate) floor: f32,
}
impl Question {
    /// Quotes ask for exact words, and a query without a word has no meaning to compare.
    pub fn new(model: &dyn Model, input: &SearchInput) -> Option<Self> {
        let (words, _) = split_query(&input.query);
        let word = |w: &str| w.chars().filter(|c| c.is_alphabetic()).count() > 2;
        if input.query.contains(['"', '\0']) || !words.split_whitespace().any(word) {
            return None;
        }
        Some(Self {
            model: model.name().into(),
            unit: unit(model.embed(&words)?)?,
            floor: model.floor(),
        })
    }
}
fn unit(mut values: Vec<f32>) -> Option<Vec<f32>> {
    let norm = values.iter().map(|v| v * v).sum::<f32>().sqrt();
    if !norm.is_normal() {
        return None;
    }
    values.iter_mut().for_each(|v| *v /= norm);
    Some(values)
}

/// A document whose passages are missing or come from another model.
pub struct Source {
    pub document: Id,
    pub title: String,
    pub body: String,
}
/// What is shown, and its vector. No vector marks a document without words.
pub type Ready = Vec<(String, Option<Vec<f32>>)>;

/// The table is absent when the extension was missing at migration time.
pub async fn available(tx: &mut Tx<'_>) -> Result<bool, ErrorCode> {
    sqlx::query_scalar("SELECT to_regclass('search_passages') IS NOT NULL")
        .fetch_one(&mut **tx)
        .await
        .map_err(db)
}

/// Knowledge first, then the newest text. Names of people are left to the word search.
pub async fn pending(
    tx: &mut Tx<'_>,
    workspace: Id,
    model: &str,
    limit: i64,
) -> Result<Vec<Source>, ErrorCode> {
    let waiting: Vec<Id> = sqlx::query_scalar(
        "SELECT d.id FROM search_documents d JOIN memory_entities e ON e.workspace_id=$1 AND e.id=d.entity_id
         WHERE d.workspace_id=$1 AND e.kind IN ('page','fact','issue','comment','project')
         AND NOT EXISTS (SELECT FROM search_passages p
            WHERE p.workspace_id=$1 AND p.document_id=d.id AND p.model=$2)
         ORDER BY e.kind NOT IN ('page','fact'),d.created_at DESC,d.id LIMIT $3",
    )
    .bind(workspace)
    .bind(model)
    .bind(limit)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    if waiting.is_empty() {
        return Ok(vec![]);
    }
    // A record that is gone or ahead of its document has no text here and gets a marker.
    // Its next document is a new one.
    let rows: Vec<(Id, String, String)> = sqlx::query_as(&format!(
        "WITH {OBJECTS} SELECT d.id,coalesce(o.title,''),coalesce(o.body,'') FROM search_documents d
         JOIN memory_entities e ON e.workspace_id=$1 AND e.id=d.entity_id
         LEFT JOIN objects o ON o.kind=e.kind AND o.id=e.object_id AND o.rev=d.source_rev
         WHERE d.workspace_id=$1 AND d.id=ANY($2) ORDER BY array_position($2,d.id)"
    ))
    .bind(workspace)
    .bind(waiting)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let source = |(document, title, body)| Source {
        document,
        title,
        body,
    };
    Ok(rows.into_iter().map(source).collect())
}

/// What is stored for a document that cannot be read. It is not tried again before its
/// text changes, or one bad document would keep the server busy for good.
pub fn unreadable() -> Ready {
    vec![(String::new(), None)]
}

/// Reads a document with the model. Runs outside any transaction. `None` means the model
/// failed.
pub fn prepare(model: &dyn Model, source: &Source) -> Option<Ready> {
    let passages = passages(&source.body);
    if passages.is_empty() {
        let title = source.title.trim();
        if !title.chars().any(char::is_alphanumeric) {
            return Some(unreadable());
        }
        let vector = unit(model.embed(title)?)?;
        return Some(vec![(String::new(), Some(vector))]);
    }
    let read = |p: Passage| {
        let context = [source.title.as_str(), &p.heading, &p.text];
        let context: Vec<_> = context.into_iter().filter(|s| !s.is_empty()).collect();
        let vector = unit(model.embed(&context.join("\n"))?)?;
        Some((p.text, Some(vector)))
    };
    passages.into_iter().map(read).collect()
}

/// Replaces the passages of a document that still exists. Its text cannot have changed:
/// new text is a new document.
pub async fn store(
    tx: &mut Tx<'_>,
    workspace: Id,
    model: &str,
    source: &Source,
    ready: &Ready,
) -> Result<bool, ErrorCode> {
    let alive: Option<Id> = sqlx::query_scalar(
        "SELECT id FROM search_documents WHERE workspace_id=$1 AND id=$2 FOR KEY SHARE",
    )
    .bind(workspace)
    .bind(source.document)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    if alive.is_none() {
        return Ok(false);
    }
    sqlx::query("DELETE FROM search_passages WHERE workspace_id=$1 AND document_id=$2")
        .bind(workspace)
        .bind(source.document)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    let texts: Vec<&str> = ready.iter().map(|(text, _)| text.as_str()).collect();
    let literal = |(_, v): &(String, Option<Vec<f32>>)| v.as_deref().map(vector_literal);
    let vectors: Vec<Option<String>> = ready.iter().map(literal).collect();
    sqlx::query(
        "INSERT INTO search_passages(workspace_id,document_id,ordinal,model,content,embedding)
         SELECT $1,$2,(n-1)::int,$3,content,embedding::vector
         FROM unnest($4::text[],$5::text[]) WITH ORDINALITY t(content,embedding,n)",
    )
    .bind(workspace)
    .bind(source.document)
    .bind(model)
    .bind(texts)
    .bind(vectors)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(true)
}

pub(crate) type Row = (String, Id, i64, String, Time, Option<String>, Vec<i64>);

/// An object without ranks, its rank by exact words and its rank by meaning.
pub(crate) type Found = (Row, Option<i64>, Option<i64>);

/// The 100 best objects by exact words and the 100 best by meaning. A rank is given only
/// after everything hidden is gone, so what is hidden can neither take a place nor push
/// another object out of the list.
///
/// `(SELECT $8::vector)` reads the vector once. A bare cast is read again for every passage
/// when Postgres keeps the plan.
///
/// Row security keeps Postgres from using a text index here. `search_postings` finds the
/// words, and only what matched is looked up. A page stands before a fact with the same text.
pub(crate) async fn found(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    question: &Question,
    input: &SearchInput,
    kinds: &Option<Vec<String>>,
    at: Time,
) -> Result<Vec<Found>, ErrorCode> {
    // The nearest few hundred are enough, unless the reader may not see most of them. A filter
    // drops some as well.
    let filtered = kinds.is_some() || input.project.is_some();
    let most = if filtered { 1000 } else { 300 };
    match found_among(tx, viewer, question, input, kinds, at, most).await? {
        Some(found) => Ok(found),
        None => {
            let all = found_among(tx, viewer, question, input, kinds, at, i64::MAX).await?;
            all.ok_or(ErrorCode::Unavailable)
        }
    }
}

/// Looks up only the `most` nearest texts. `None` when the list could differ from the one
/// among all texts: a rank up to 100 is missing, or its score is not above the cut.
async fn found_among(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    question: &Question,
    input: &SearchInput,
    kinds: &Option<Vec<String>>,
    at: Time,
    most: i64,
) -> Result<Option<Vec<Found>>, ErrorCode> {
    let (_, excluded) = split_query(&input.query);
    // A match has all words of the query as one of the dictionaries reads them. So it has the
    // longest, which few texts share. With an operator a text can match without it.
    let operator = |w: &str| w.eq_ignore_ascii_case("or");
    let known = |c: char| c.is_alphanumeric() || c.is_whitespace() || "?!.,:;".contains(c);
    let plain = input.query.chars().all(known)
        && !input
            .query
            .split(|c: char| !c.is_alphanumeric())
            .any(operator);
    let sharing = if plain {
        "d.id=ANY(ARRAY(SELECT document_id FROM search_postings WHERE workspace_id=$1 AND term=ANY(ARRAY(
            SELECT DISTINCT ON (n) 'w'||word FROM (VALUES (1,to_tsvector('german',$6)),(2,to_tsvector('english',$6)),(3,to_tsvector('simple',$6))) t(n,ts),
                unnest(tsvector_to_array(ts)) word ORDER BY n,length(word) DESC,word)))) AND"
    } else {
        ""
    };
    // One row without an object says that nothing was found.
    type Columns = (
        bool,
        Option<i64>,
        Option<i64>,
        Option<String>,
        Option<Id>,
        Option<i64>,
        Option<String>,
        Option<Time>,
        Option<String>,
    );
    let rows: Vec<Columns> = sqlx::query_as(&format!(
        "WITH RECURSIVE {HIDDEN}, {OBJECTS}, q AS MATERIALIZED (
            SELECT websearch_to_tsquery('german',$6)||websearch_to_tsquery('english',$6)||websearch_to_tsquery('simple',$6) AS multi,
                websearch_to_tsquery('simple',$6) AS plain,
                websearch_to_tsquery('german',$10)||websearch_to_tsquery('english',$10)||websearch_to_tsquery('simple',$10) AS excluded
         ), nearest AS MATERIALIZED (
            SELECT document_id AS doc,max(near) AS near FROM (SELECT document_id,-(embedding <#> (SELECT $8::vector)) AS near
                FROM search_passages WHERE workspace_id=$1 AND model=$7 AND embedding IS NOT NULL) p
                WHERE near>=$9 GROUP BY document_id ORDER BY near DESC LIMIT $11
         ), texts AS MATERIALIZED (
            SELECT doc,max(words) AS words,max(near) AS near FROM (
                SELECT d.id AS doc,ts_rank_cd(d.ts_multi,q.multi)+ts_rank_cd(d.search,q.plain) AS words,NULL::float8 AS near
                    FROM q,search_documents d WHERE d.workspace_id=$1 AND {sharing} d.ts_multi @@ q.multi
                UNION ALL
                SELECT doc,NULL,near FROM nearest
            ) x GROUP BY doc
         ), known AS MATERIALIZED (
            SELECT e.kind,e.object_id AS id,d.source_rev AS rev,t.words,t.near FROM q,texts t
                JOIN LATERAL (SELECT * FROM search_documents WHERE workspace_id=$1 AND id=t.doc LIMIT 1) d ON true
                JOIN memory_entities e ON e.workspace_id=$1 AND e.id=d.entity_id
                WHERE $10='' OR NOT d.ts_multi @@ q.excluded
            UNION ALL
            SELECT kind,object_id,NULL,NULL,NULL FROM search_sources
                WHERE workspace_id=$1 AND rev IS DISTINCT FROM document_rev
         ), visible AS MATERIALIZED (
            SELECT o.kind,o.id,o.rev,o.title,o.at,o.source_ref,coalesce(k.words,unread.words) AS words,k.near
            FROM q,known k JOIN objects o ON o.kind=k.kind AND o.id=k.id AND (k.rev IS NULL OR o.rev=k.rev)
            LEFT JOIN LATERAL (
                SELECT ts_rank_cd(ts,q.multi) AS words FROM (SELECT to_tsvector('german',f.title||' '||f.body)
                    ||to_tsvector('english',f.title||' '||f.body)||to_tsvector('simple',f.title||' '||f.body) AS ts
                    FROM (SELECT title,left(body,100000) AS body FROM (SELECT {FOLDED}) x) f) t
                WHERE k.rev IS NULL AND ts @@ q.multi
            ) unread ON true
            WHERE o.id=ANY(ARRAY(SELECT id FROM known)) AND (k.rev IS NOT NULL OR unread.words IS NOT NULL)
            AND NOT o.archived AND ($3::uuid IS NULL OR o.project_id=$3) AND ($4::text[] IS NULL OR o.kind=ANY($4))
            AND (o.valid_from IS NULL OR o.valid_from<=$5) AND (o.valid_until IS NULL OR o.valid_until>$5)
            AND (o.kind,o.id) NOT IN (SELECT kind,id FROM hidden)
         ), ranked AS (
            SELECT kind,id,rev,title,at,source_ref,
                CASE WHEN words IS NOT NULL THEN row_number() OVER (ORDER BY words DESC NULLS LAST,kind='fact',kind,id) END AS words,
                CASE WHEN near IS NOT NULL THEN row_number() OVER (ORDER BY near DESC NULLS LAST,kind='fact',kind,id) END AS near
            FROM visible
         ) SELECT (SELECT count(*) FROM nearest)<$11
                OR (SELECT count(*) FROM visible WHERE near>(SELECT min(near) FROM nearest))>=100 AS complete,
                CASE WHEN words<=100 THEN words END AS words,CASE WHEN near<=100 THEN near END AS near,
                kind,id,rev,title,at,source_ref
            FROM (SELECT) one LEFT JOIN ranked ON words<=100 OR near<=100"
    ))
    .bind(viewer.workspace)
    .bind(viewer.reader)
    .bind(input.project)
    .bind(kinds)
    .bind(at)
    .bind(&input.query)
    .bind(&question.model)
    .bind(vector_literal(&question.unit))
    .bind(f64::from(question.floor))
    .bind(&excluded)
    .bind(most)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    if rows.iter().any(|row| !row.0) {
        return Ok(None);
    }
    let object = |(_, words, near, kind, id, rev, title, at, source): Columns| {
        let row = (kind?, id?, rev?, title?, at?, source, vec![]);
        Some((row, words, near))
    };
    Ok(Some(rows.into_iter().filter_map(object).collect()))
}

#[derive(Debug, PartialEq)]
struct Passage {
    heading: String,
    text: String,
}
/// Shorter pieces are joined, longer ones are cut between sentences. A passage fits into
/// an excerpt as a whole.
const SHORT: usize = 160;
const LONG: usize = 420;
/// Bounds the work for one document. The text behind it is still found by its words.
const MOST: usize = 600;

/// Cuts Markdown into passages of one to three sentences under their heading. Rows of a
/// table keep the names of their columns.
fn passages(body: &str) -> Vec<Passage> {
    let mut out = Splitter::default();
    let mut lines = without_front_matter(body).lines().peekable();
    let mut columns: Option<String> = None;
    let mut fenced = false;
    while let Some(line) = lines.next() {
        let line = line.trim();
        if line.starts_with("```") || line.starts_with("~~~") {
            fenced = !fenced;
            out.flush();
            continue;
        }
        let level = line.chars().take_while(|c| *c == '#').count();
        if !fenced && (1..=6).contains(&level) && line[level..].starts_with(' ') {
            out.heading(line[level..].trim_matches([' ', '#']));
            columns = None;
            continue;
        }
        if !fenced && line.starts_with('|') {
            if is_rule(line) {
                continue;
            }
            if lines.peek().is_some_and(|next| is_rule(next.trim())) {
                out.flush();
                columns = Some(cells(line).join(" | "));
                continue;
            }
            let row = cells(line);
            let row = match &columns {
                Some(names) => {
                    let named = names.split(" | ").zip(&row);
                    named
                        .filter(|(_, cell)| !cell.is_empty())
                        .map(|(name, cell)| match name {
                            "" => cell.clone(),
                            name => format!("{name}: {cell}"),
                        })
                        .collect::<Vec<_>>()
                        .join(", ")
                }
                None => row.join(", "),
            };
            out.flush();
            out.add(&row);
            out.flush();
            continue;
        }
        columns = None;
        if line.is_empty() {
            if out.text.chars().count() >= SHORT {
                out.flush();
            }
        } else if !line.chars().any(char::is_alphanumeric) {
            out.flush();
        } else {
            for sentence in sentences(line) {
                out.add(sentence);
            }
        }
    }
    out.flush();
    out.unused();
    out.done.truncate(MOST);
    out.done
}

#[derive(Default)]
struct Splitter {
    heading: String,
    /// The heading has no passage of its own yet.
    bare: bool,
    text: String,
    done: Vec<Passage>,
}
impl Splitter {
    fn add(&mut self, piece: &str) {
        for piece in cut(piece) {
            let long = self.text.chars().count() + piece.chars().count() >= LONG;
            if long {
                self.flush();
            }
            if !self.text.is_empty() {
                self.text.push(' ');
            }
            self.text.push_str(piece);
        }
    }
    fn flush(&mut self) {
        if !self.text.is_empty() {
            self.bare = false;
            self.done.push(Passage {
                heading: self.heading.clone(),
                text: std::mem::take(&mut self.text),
            });
        }
    }
    fn unused(&mut self) {
        if std::mem::take(&mut self.bare) && !self.heading.is_empty() {
            self.done.push(Passage {
                heading: String::new(),
                text: cut(&self.heading).next().unwrap_or_default().to_owned(),
            });
        }
    }
    fn heading(&mut self, text: &str) {
        self.flush();
        self.unused();
        self.heading = text.to_owned();
        self.bare = true;
    }
}

fn without_front_matter(body: &str) -> &str {
    let rest = body.strip_prefix("---\n");
    rest.and_then(|r| r.split_once("\n---\n"))
        .map_or(body, |(_, rest)| rest)
}
fn cells(line: &str) -> Vec<String> {
    let inner = line.trim_matches('|');
    inner.split('|').map(|c| c.trim().to_owned()).collect()
}
fn is_rule(line: &str) -> bool {
    line.starts_with('|') && line.contains("--") && line.chars().all(|c| "|-: ".contains(c))
}
/// Ends of sentences: punctuation, a space, and something that can begin a sentence.
/// "z. B." and "14. Januar" stay whole because what comes before is short or a number.
fn sentences(line: &str) -> Vec<&str> {
    let (mut out, mut start) = (vec![], 0);
    let chars: Vec<(usize, char)> = line.char_indices().collect();
    for n in 1..chars.len().saturating_sub(1) {
        let end = matches!(chars[n].1, '.' | '!' | '?') && chars[n + 1].1 == ' ';
        let word = chars[..n].iter().rev().take_while(|(_, c)| *c != ' ');
        let word: Vec<char> = word.map(|(_, c)| *c).collect();
        if end && word.len() > 2 && !word.iter().all(char::is_ascii_digit) {
            out.push(line[start..chars[n + 1].0].trim());
            start = chars[n + 1].0;
        }
    }
    out.push(line[start..].trim());
    out.retain(|s| !s.is_empty());
    out
}
/// Pieces below the limit, cut between words where there are any.
fn cut(mut text: &str) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        text = text.trim_start();
        if text.is_empty() {
            return None;
        }
        let Some((end, _)) = text.char_indices().nth(LONG - 1) else {
            return Some(std::mem::take(&mut text));
        };
        let end = text[..end].rfind(' ').filter(|n| *n > 0).unwrap_or(end);
        let piece = &text[..end];
        text = &text[end..];
        Some(piece)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn split(body: &str) -> Vec<(String, String)> {
        let pair = |p: Passage| (p.heading, p.text);
        passages(body).into_iter().map(pair).collect()
    }
    fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
        let pair = |(a, b): &(&str, &str)| ((*a).to_owned(), (*b).to_owned());
        expected.iter().map(pair).collect()
    }

    #[test]
    fn passages_follow_headings_and_tables() {
        assert_eq!(split(""), []);
        assert_eq!(split("Kurz."), pairs(&[("", "Kurz.")]));
        assert_eq!(
            split(
                "---\nportable: true\n---\n# Reisen\n\nBahn vor Flug.\n\n## Sätze\n| Land | Satz |\n|---|---|\n| AT | 40 Euro |\n| FR | 53 Euro |\n## Offen"
            ),
            pairs(&[
                ("Reisen", "Bahn vor Flug."),
                ("Sätze", "Land: AT, Satz: 40 Euro"),
                ("Sätze", "Land: FR, Satz: 53 Euro"),
                ("", "Offen"),
            ])
        );
        // A comment in code is no heading.
        assert_eq!(
            split("```\n# build\nmake\n```"),
            pairs(&[("", "# build make")])
        );
    }
    #[test]
    fn long_text_is_cut_and_nothing_is_lost() {
        let sentence = "Der Vertrag gilt z. B. ab dem 14. Januar für alle Standorte. ";
        let word = "ä".repeat(3000);
        for body in [sentence.repeat(40), word.clone(), format!("a {word} b")] {
            let parts = split(&body);
            assert!(parts.len() > 1);
            assert!(parts.iter().all(|(_, t)| t.chars().count() < 600));
            let letters = |s: &str| s.chars().filter(|c| !c.is_whitespace()).count();
            let kept: usize = parts.iter().map(|(_, t)| letters(t)).sum();
            assert_eq!(kept, letters(&body));
        }
        assert_eq!(
            sentences("Gilt z. B. ab dem 14. Januar. Danach nicht."),
            ["Gilt z. B. ab dem 14. Januar.", "Danach nicht."]
        );
        assert_eq!(split(&"Ein Satz. ".repeat(100_000)).len(), MOST);
    }
}
