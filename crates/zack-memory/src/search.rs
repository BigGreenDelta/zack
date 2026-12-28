//! Hybrid retrieval over authorized objects: full text, trigrams and optional vectors,
//! fused by reciprocal rank behind an exact name. No model is called here.
use crate::{
    Tx,
    asked::Asked,
    index::{self, FOLDED},
    meaning::{self, Question, READ},
    scope::{self, OBJECTS, Viewer, object_ref, open},
    wire::{Cursor, count, db, from_micros, instant, nonblank, page_size, rev, word},
};
use std::cmp::Ordering;
use zack_proto::*;

/// A sum of `1 / (60 + rank)` kept as an exact fraction, because the rounded sum depends
/// on the order of its terms. Four ranks up to 100 give a denominator below 2^30.
#[derive(Clone, Copy, Debug)]
struct Rrf {
    top: i128,
    bottom: i128,
}
impl Rrf {
    fn new(ranks: &[i64]) -> Self {
        let zero = Self { top: 0, bottom: 1 };
        ranks.iter().fold(zero, |sum, rank| {
            let k = 60 + i128::from(*rank);
            Self {
                top: sum.top * k + sum.bottom,
                bottom: sum.bottom * k,
            }
        })
    }
    /// Reads a cursor. Bounded parts keep the comparison below from overflowing.
    fn parse(top: &str, bottom: &str) -> Result<Self, ErrorCode> {
        let part = |s: &str| s.parse::<u32>().ok().map(i128::from);
        let bottom = part(bottom).filter(|n| *n > 0);
        let (top, bottom) = part(top).zip(bottom).ok_or(ErrorCode::InvalidInput)?;
        Ok(Self { top, bottom })
    }
    /// Rounded once, so equal sums give equal numbers.
    fn wire(self) -> f64 {
        self.top as f64 / self.bottom as f64
    }
}
impl Ord for Rrf {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.top * other.bottom).cmp(&(other.top * self.bottom))
    }
}
impl PartialOrd for Rrf {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl PartialEq for Rrf {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}
impl Eq for Rrf {}

/// For a plain query a lexical match shares a lexeme with at least one of
/// the three dictionaries. A trigram match must share at least 30% of the
/// query's distinct grams, even if the best extent contains no other grams.
/// Combining title and body can only add candidates. All are rechecked below.
const CANDIDATES: &str = r#"terms AS MATERIALIZED (
    SELECT tsvector_to_array(to_tsvector('german',$6)||to_tsvector('english',$6)||to_tsvector('simple',$6)) AS words,
           show_trgm(fuzzy) AS grams FROM q
), candidates AS (
    SELECT $9::uuid AS object_id
    UNION ALL
    SELECT object_id FROM search_sources WHERE workspace_id=$1 AND rev IS DISTINCT FROM document_rev
    UNION ALL
    SELECT e.object_id FROM (
        SELECT p.document_id FROM search_postings p
        WHERE p.workspace_id=$1 AND p.term=ANY(ARRAY(
            SELECT 'w'||unnest(words) FROM terms UNION ALL SELECT 't'||unnest(grams) FROM terms UNION ALL SELECT unnest($10::text[])
        ))
        GROUP BY p.document_id
        HAVING bool_or(left(p.term,1)='w') OR count(*)*10 >= 3*(SELECT cardinality(grams) FROM terms)
    ) matches
    JOIN search_documents d ON d.workspace_id=$1 AND d.id=matches.document_id
    JOIN memory_entities e ON e.workspace_id=$1 AND e.id=d.entity_id
), "#;

/// The query as both ways through the search read it: with every word that matters as `multi`, with
/// close spellings of them as `alike`. `$7` has its words without operators, `$8` what it excludes.
/// The two parameters are [`Asked::all`].
pub(crate) fn query(typed: u8, alike: u8) -> String {
    let web = |config: &str, n: u8| format!("websearch_to_tsquery('{config}',${n})");
    let all = |n: u8| {
        ["german", "english", "simple"]
            .map(|c| web(c, n))
            .join("||")
    };
    format!(
        r"q AS MATERIALIZED (
    SELECT coalesce(${typed}::tsquery,{asked}) AS multi,coalesce(${alike}::tsquery,{asked}) AS alike,
        {plain} AS plain,{excluded} AS excluded,
        btrim(lower(regexp_replace(normalize($7),'\s+',' ','g'))) AS fuzzy
)",
        asked = all(6),
        plain = web("simple", 6),
        excluded = all(8),
    )
}
/// How well document `d` has the words.
pub(crate) const SCORE: &str = "ts_rank_cd(d.ts_multi,CASE WHEN d.ts_multi @@ q.multi THEN q.multi ELSE q.alike END)+ts_rank_cd(d.search,q.plain)";
/// Whether the query is the whole name of object `o`. Case, spaces and marks at the ends do
/// not matter. A fact or a comment has no name of its own.
pub(crate) fn named() -> String {
    let name = |text: &str| format!("btrim({text},' ?!.,:;')");
    let title = "lower(regexp_replace(normalize(o.title),'\\s+',' ','g'))";
    format!(
        "(o.kind NOT IN ('fact','comment') AND {asked}<>'' AND {own}={asked})",
        own = name(title),
        asked = name("q.fuzzy")
    )
}
/// From this share of equal letters on a text comes first when none has all the words.
const CLOSE: f64 = 0.5;

/// `document`: the search form of every eligible object. Objects written without a
/// refresh have no current document and are folded on the fly, so nothing visible is missing.
const DOCUMENTS: &str = r#"CANDIDATE_CTE
eligible AS MATERIALIZED (
    SELECT o.*,o.kind||':'||o.id AS ref,d.id AS doc FROM objects o
    LEFT JOIN (memory_entities e JOIN search_documents d ON d.workspace_id=$1 AND d.entity_id=e.id)
        ON e.workspace_id=$1 AND e.kind=o.kind AND e.object_id=o.id AND d.source_rev=o.rev
    WHERE CANDIDATE_FILTER NOT o.archived AND ($3::uuid IS NULL OR o.project_id=$3) AND ($4::text[] IS NULL OR o.kind=ANY($4))
    AND (o.valid_from IS NULL OR o.valid_from<=$5) AND (o.valid_until IS NULL OR o.valid_until>$5)
    AND ELIGIBLE_OPEN
), loose AS MATERIALIZED (
    SELECT o.ref,f.title,f.body,setweight(to_tsvector('simple',f.title),'A')||setweight(to_tsvector('simple',f.body),'B') AS search,
        to_tsvector('german',f.title||' '||f.body)||to_tsvector('english',f.title||' '||f.body)||to_tsvector('simple',f.title||' '||f.body) AS ts_multi
    FROM eligible o CROSS JOIN LATERAL (SELECT title,left(body,100000) AS body FROM (SELECT ELIGIBLE_FOLDED) x) f WHERE o.doc IS NULL
), matches AS (
    SELECT d.ref,DOCUMENT_SCORE AS score,d.ts_multi @@ q.multi OR d.search @@ q.plain AS exact
        FROM loose d,q WHERE d.ts_multi @@ q.alike OR d.search @@ q.plain
    UNION ALL
    SELECT o.ref,DOCUMENT_SCORE,d.ts_multi @@ q.multi OR d.search @@ q.plain FROM q
        JOIN search_documents d ON d.workspace_id=$1 AND (d.ts_multi @@ q.alike OR d.search @@ q.plain)
        JOIN eligible o ON o.doc=d.id
), fts AS MATERIALIZED (
    SELECT ref,score FROM (SELECT *,bool_or(exact) OVER () AS typed FROM matches) m WHERE exact OR NOT typed
), similarities AS MATERIALIZED (
    SELECT ref,similarity(lower(title),q.fuzzy) AS whole,word_similarity(q.fuzzy,lower(title)) AS heading,
           word_similarity(q.fuzzy,body) AS passage
        FROM loose,q WHERE NOT ts_multi @@ q.excluded
    UNION ALL
    SELECT o.ref,similarity(lower(d.title),q.fuzzy),word_similarity(q.fuzzy,lower(d.title)),
           word_similarity(q.fuzzy,d.normalized_text)
        FROM eligible o JOIN search_documents d ON d.workspace_id=$1 AND d.id=o.doc,q
        WHERE NOT d.ts_multi @@ q.excluded
), trigram AS (
    SELECT ref,greatest(whole,heading,passage) AS score FROM similarities
        WHERE whole>=0.3::float8 OR heading>=0.35::float8 OR passage>=0.35::float8
), named AS (
    SELECT ref,0::float8 AS score FROM eligible o,q WHERE IS_NAMED OR o.kind='issue' AND o.id=$9
)"#;
/// Model and dimension are filtered before any distance is computed.
const NEAREST: &str = r#", comparable AS MATERIALIZED (
    SELECT o.ref,d.embedding FROM eligible o JOIN search_documents d ON d.workspace_id=$1 AND d.id=o.doc,q
    WHERE d.model=$13 AND d.embedding IS NOT NULL AND vector_dims(d.embedding)=$14 AND NOT d.ts_multi @@ q.excluded
), nearest AS (SELECT ref,embedding <=> (SELECT $15::vector) AS score FROM comparable)"#;

/// An object with its places in the lists that name it.
pub(crate) struct Found {
    pub kind: String,
    pub id: Id,
    pub rev: i64,
    pub title: String,
    pub at: Time,
    pub source_ref: Option<String>,
    /// The query is its whole title, name or number.
    pub named: bool,
    /// It contains every word that matters, or, when no text does, every one but for a slip.
    pub said: bool,
    pub words: Option<i64>,
    pub letters: Option<i64>,
    /// How many letters are equal, from 0 to 1.
    pub alike: Option<f64>,
    pub near: Option<i64>,
}
impl Found {
    fn found_by(&self) -> FoundBy {
        if self.named || self.said {
            FoundBy::Words
        } else {
            FoundBy::Similarity
        }
    }
}
/// Best first: the issue with this number, what is named exactly, the text that has the words best
/// or, when none has them, the closest spelling, then the sum of the ranks. The first three do not
/// need the model, so it cannot take the first place from what the words alone put there.
type Place = (u8, Rrf);

pub async fn search(
    tx: &mut Tx<'_>,
    auth: AuthContext,
    pgvector_enabled: bool,
    input: SearchInput,
) -> Result<SearchOutput, ErrorCode> {
    search_with(tx, auth, pgvector_enabled, input, None).await
}

/// `question` is the query as the server's own model reads it. Without one the words decide.
pub async fn search_with(
    tx: &mut Tx<'_>,
    auth: AuthContext,
    pgvector_enabled: bool,
    input: SearchInput,
    question: Option<&Question>,
) -> Result<SearchOutput, ErrorCode> {
    let size = page_size(input.limit)?;
    if input.query.contains('\0') {
        return Err(ErrorCode::InvalidInput);
    }
    let unit = input.vector.as_ref().map(unit_vector).transpose()?;
    let nearest = match unit {
        Some(unit) if pgvector_enabled && has_embeddings(tx).await? => Some(unit),
        _ => None,
    };
    let model = input.vector.as_ref().map(|v| v.model.as_str());
    let kinds = input.kinds.as_ref().filter(|k| !k.is_empty());
    let kinds: Option<Vec<String>> = kinds.map(|k| k.iter().map(word).collect());

    let filter = (
        &input.query,
        input.project,
        &kinds,
        input.as_of,
        &nearest,
        model,
    );
    let viewer = &Viewer::load(tx, auth).await?;
    let cursor = Cursor::new(viewer, "search", filter);
    let (mut at, mut after) = (instant(input.as_of), None);
    if let Some([pinned, lead, top, bottom, reference]) =
        cursor.decode::<5>(input.cursor.as_deref())?
    {
        at = from_micros(&pinned)?;
        let lead: u8 = lead.parse().map_err(|_| ErrorCode::InvalidInput)?;
        after = Some(((lead, Rrf::parse(&top, &bottom)?), reference));
    }

    let question = match question {
        // An agent that brings its own vector has chosen its model.
        Some(q) if nearest.is_none() && pgvector_enabled && meaning::available(tx).await? => {
            Some(q)
        }
        _ => None,
    };
    let vector = nearest.as_deref().zip(model);
    let (included, excluded) = split_query(&input.query);
    let asked = &Asked::read(tx, viewer.workspace, &input.query, &included, &excluded).await?;
    let number = numbered(tx, viewer, &input.query).await?;
    let found = match question {
        None => words(tx, viewer, asked, &input, &kinds, at, number, vector).await?,
        Some(question) => {
            let found = meaning::found(tx, viewer, question, asked, &input, &kinds, at).await?;
            // A misspelled word or two can stand anywhere in a long text, so all are compared.
            if !found.iter().any(|f| f.said) && input.query.split_whitespace().count() <= 3 {
                join(
                    words(tx, viewer, asked, &input, &kinds, at, number, vector).await?,
                    found,
                )
            } else {
                found
            }
        }
    };
    let said = found.iter().any(|f| f.said);
    let only_related = found.iter().all(|f| f.found_by() == FoundBy::Similarity);
    let place = |f: &Found| -> Place {
        let best = f.words == Some(1);
        let closest = !said && f.letters == Some(1) && f.alike.is_some_and(|a| a >= CLOSE);
        let lead = if f.kind == "issue" && number == Some(f.id) {
            3
        } else if f.named {
            2
        } else {
            // An agent that brings its own vector weighs it itself.
            u8::from(vector.is_none() && (best || closest))
        };
        // Beside the server's model an exact word counts twice, so it keeps its lead over a page
        // that only means something similar.
        let twice = f.words.filter(|_| question.is_some());
        let ranks: Vec<i64> = [f.words, twice, f.letters, f.near]
            .into_iter()
            .flatten()
            .collect();
        (lead, Rrf::new(&ranks))
    };
    let mut hits: Vec<(String, Place, Found)> = found
        .into_iter()
        .map(|f| (format!("{}:{}", f.kind, f.id), place(&f), f))
        .collect();
    hits.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let total = hits.len() as i64;
    if let Some((last, reference)) = after {
        hits.retain(|(r, place, _)| *place < last || *place == last && *r > reference);
    }
    let more = hits.len() > size;
    hits.truncate(size);
    let next = hits.last().filter(|_| more).map(|(reference, place, _)| {
        cursor.encode(&[
            at.timestamp_micros().to_string(),
            place.0.to_string(),
            place.1.top.to_string(),
            place.1.bottom.to_string(),
            reference.clone(),
        ])
    });
    let mut excerpts = excerpts(tx, viewer, &hits, &input.query, question, asked).await?;
    let items = hits
        .into_iter()
        .map(|(reference, (_, rrf), hit)| {
            Ok(Hit {
                source: VersionedRef {
                    r#ref: object_ref(&hit.kind, hit.id),
                    rev: rev(hit.rev)?,
                },
                found_by: hit.found_by(),
                title: hit.title,
                excerpt: excerpts.remove(&reference).unwrap_or_default(),
                source_ref: hit
                    .source_ref
                    .map(|r| r.parse().map_err(|_| ErrorCode::Unavailable))
                    .transpose()?,
                rrf: rrf.wire(),
                at: hit.at,
            })
        })
        .collect::<Result<Vec<_>, ErrorCode>>()?;
    let hint = "Nothing contains all of these words. These are related.";
    Ok(SearchOutput {
        items,
        cursor: next,
        total_count: count(total),
        hint: (only_related && total > 0).then(|| hint.into()),
    })
}

/// The issue that is asked for by its number.
async fn numbered(tx: &mut Tx<'_>, viewer: &Viewer, query: &str) -> Result<Option<Id>, ErrorCode> {
    let Some(number) = Ref::typed_issue(query) else {
        return Ok(None);
    };
    sqlx::query_scalar("SELECT id FROM issues WHERE workspace_id=$1 AND number=$2")
        .bind(viewer.workspace)
        .bind(i64::from(number))
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)
}

/// The search by words and letters, with the vector of an agent that brings one.
#[allow(clippy::too_many_arguments)]
async fn words(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    asked: &Asked,
    input: &SearchInput,
    kinds: &Option<Vec<String>>,
    at: Time,
    number: Option<Id>,
    nearest: Option<(&[f32], &str)>,
) -> Result<Vec<Found>, ErrorCode> {
    let (included, excluded) = split_query(&input.query);
    let [typed, alike] = asked.all();
    // Score each body once. Evaluating the trigram operators and then the
    // scores for all survivors would parse the same large text twice.
    // Operators, phrases, negations and vectors can match without a shared
    // input word. Keep the general retrieval path for those queries.
    let plain = nearest.is_none()
        && input
            .query
            .chars()
            .all(|c| c.is_alphanumeric() || c.is_whitespace());
    let documents = DOCUMENTS
        .replace("ELIGIBLE_FOLDED", FOLDED)
        .replace("ELIGIBLE_OPEN", &open("o.kind", "o.id"))
        .replace("DOCUMENT_SCORE", SCORE)
        .replace("IS_NAMED", &named())
        .replace("CANDIDATE_CTE", if plain { CANDIDATES } else { "" })
        .replace(
            "CANDIDATE_FILTER",
            if plain {
                "o.id=ANY(ARRAY(SELECT object_id FROM candidates)) AND"
            } else {
                ""
            },
        );
    let channel = |number: u8, table: &str, order: &str| {
        format!(
            "(SELECT ref,{number} AS channel,score::float8 AS score,row_number() OVER (ORDER BY score {order},ref LIKE 'fact:%',ref COLLATE \"C\") AS rank FROM {table} ORDER BY rank LIMIT 100)"
        )
    };
    let mut channels = vec![
        channel(0, "named", "DESC"),
        channel(1, "fts", "DESC"),
        channel(2, "trigram", "DESC"),
    ];
    let mut extra = "";
    if nearest.is_some() {
        extra = NEAREST;
        channels.push(channel(3, "nearest", "ASC"));
    }
    let sql = format!(
        "WITH {OBJECTS}, {}, {documents}{extra}, ranked AS ({})
         SELECT o.kind,o.id,o.rev,o.title,o.at,o.source_ref,r.named,o.ref IN (SELECT ref FROM fts),r.words,r.letters,r.alike,r.near FROM
            (SELECT ref,bool_or(channel=0) AS named,min(rank) FILTER (WHERE channel=1) AS words,min(rank) FILTER (WHERE channel=2) AS letters,
                max(score) FILTER (WHERE channel=2) AS alike,min(rank) FILTER (WHERE channel=3) AS near
             FROM ranked GROUP BY ref) r JOIN eligible o USING (ref)",
        query(11, 12),
        channels.join(" UNION ALL ")
    );
    type Columns = (
        String,
        Id,
        i64,
        String,
        Time,
        Option<String>,
        bool,
        bool,
        Option<i64>,
        Option<i64>,
        Option<f64>,
        Option<i64>,
    );
    let mut rows = sqlx::query_as::<_, Columns>(&sql)
        .bind(viewer.workspace)
        .bind(viewer.reader)
        .bind(input.project)
        .bind(kinds)
        .bind(at)
        .bind(&input.query)
        .bind(included)
        .bind(&excluded)
        .bind(number)
        .bind(&asked.term)
        .bind(typed)
        .bind(alike);
    if let Some((unit, model)) = nearest {
        rows = rows
            .bind(model)
            .bind(unit.len() as i32)
            .bind(vector_literal(unit));
    }
    let rows = rows.fetch_all(&mut **tx).await.map_err(db)?;
    let found = |row: Columns| Found {
        kind: row.0,
        id: row.1,
        rev: row.2,
        title: row.3,
        at: row.4,
        source_ref: row.5,
        named: row.6,
        said: row.7,
        words: row.8,
        letters: row.9,
        alike: row.10,
        near: row.11,
    };
    Ok(rows.into_iter().map(found).collect())
}

/// Every text was compared with the query, so those letters count. The model only adds.
fn join(mut rows: Vec<Found>, found: Vec<Found>) -> Vec<Found> {
    let place = |(n, row): (usize, &Found)| ((row.kind.clone(), row.id), n);
    let places: std::collections::HashMap<_, _> = rows.iter().enumerate().map(place).collect();
    for mut more in found {
        match places.get(&(more.kind.clone(), more.id)) {
            Some(n) => rows[*n].near = more.near,
            None if more.near.is_some() => {
                (more.letters, more.alike) = (None, None);
                rows.push(more);
            }
            None => {}
        }
    }
    rows
}

/// Short passages around the matches, marked with `**`. With a question it is the passage that
/// answers it best. What was found by its words or letters shows them: of the three nearest
/// passages the one with all of those the text has, or else the place in the text itself, which
/// may be a heading or lie where the model does not read. A passage of another text than the
/// current one is never shown. Without any match it is the start.
async fn excerpts(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    hits: &[(String, Place, Found)],
    query: &str,
    question: Option<&Question>,
    asked: &Asked,
) -> Result<std::collections::HashMap<String, String>, ErrorCode> {
    let kinds: Vec<_> = hits.iter().map(|(_, _, h)| h.kind.clone()).collect();
    let ids: Vec<_> = hits.iter().map(|(_, _, h)| h.id).collect();
    let shows = |(_, place, h): &(String, Place, Found)| place.0 > 0 || h.said || h.near.is_none();
    let shows: Vec<bool> = hits.iter().map(shows).collect();
    let web = "websearch_to_tsquery('german',$5)||websearch_to_tsquery('english',$5)||websearch_to_tsquery('simple',$5)";
    let read = |text: &str| {
        ["german", "english", "simple"]
            .map(|c| format!("to_tsvector('{c}',{text})"))
            .join("||")
    };
    let body = "left(coalesce(o.body,''),60000)";
    let place = |config: &str| {
        format!(
            "ts_headline('{config}',{body},coalesce(w.here,w.every),
                'StartSel=**,StopSel=**,MaxFragments=2,MinWords=10,MaxWords=30,FragmentDelimiter=\" … \"')"
        )
    };
    let (passage, best) = match question {
        Some(_) => (
            "b.content",
            format!(
                "LEFT JOIN LATERAL (SELECT p.content FROM (SELECT p.* FROM (SELECT {READ} AS digest OFFSET 0) r CROSS JOIN memory_entities e
                    JOIN search_documents d ON d.workspace_id=$1 AND d.entity_id=e.id AND d.source_rev=o.rev
                    JOIN search_passages p ON p.workspace_id=$1 AND p.document_id=d.id AND p.model=$8 AND p.embedding IS NOT NULL AND p.digest=r.digest
                    WHERE e.workspace_id=$1 AND e.kind=o.kind AND e.object_id=o.id AND p.content<>''
                    ORDER BY p.embedding <=> (SELECT $9::vector),p.ordinal LIMIT 3) p
                    WHERE w.here IS NULL OR ({}) @@ w.here
                    ORDER BY p.embedding <=> (SELECT $9::vector),p.ordinal LIMIT 1) b ON true",
                read("p.content")
            ),
        ),
        None => ("NULL::text", String::new()),
    };
    let sql = format!(
        "WITH {OBJECTS}, words AS MATERIALIZED (
            SELECT word::tsquery AS word FROM unnest($7::text[]) word UNION ALL SELECT {web} WHERE cardinality($7::text[])=0 AND numnode({web})>0
         )
         SELECT o.kind||':'||o.id,CASE WHEN {passage} IS NOT NULL
            THEN ts_headline('german',{passage},w.every,'StartSel=**,StopSel=**,HighlightAll=true')
            WHEN w.here IS NULL OR strpos(h.text,'**')>0 THEN h.text ELSE {} END
         FROM objects o JOIN unnest($3::text[],$4::uuid[],$6::bool[]) t(kind,id,shows) ON o.kind=t.kind AND o.id=t.id
         CROSS JOIN LATERAL (
            SELECT (string_agg('('||word::text||')','&') FILTER (WHERE x.ts @@ word))::tsquery AS here,
                coalesce(string_agg('('||word::text||')','|'),'')::tsquery AS every
            FROM words CROSS JOIN (SELECT CASE WHEN t.shows THEN {} END AS ts OFFSET 0) x
         ) w {best}
         LEFT JOIN LATERAL (SELECT {} AS text OFFSET 0) h ON {passage} IS NULL
         WHERE o.id=ANY($4) AND {}",
        place("english"),
        read(body),
        place("german"),
        open("o.kind", "o.id")
    );
    let mut rows = sqlx::query_as::<_, (String, String)>(&sql)
        .bind(viewer.workspace)
        .bind(viewer.reader)
        .bind(kinds)
        .bind(ids)
        .bind(query)
        .bind(shows)
        .bind(&asked.alike);
    if let Some(question) = question {
        rows = rows
            .bind(&question.model)
            .bind(vector_literal(&question.unit));
    }
    let rows = rows.fetch_all(&mut **tx).await.map_err(db)?;
    Ok(rows
        .into_iter()
        .map(|(reference, text)| {
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            let short = match text.char_indices().nth(600) {
                Some((end, _)) => format!("{}…", &text[..end]),
                None => text,
            };
            (reference, short)
        })
        .collect())
}

/// Splits a web-style query into the words to match loosely and the `-excluded` terms,
/// the latter as a query of their own. Quotes and `OR` carry no meaning for trigrams.
pub(crate) fn split_query(query: &str) -> (String, String) {
    let (mut included, mut excluded) = (Vec::new(), Vec::new());
    let mut rest = query.trim_start();
    while !rest.is_empty() {
        let negated = rest.starts_with('-');
        let term = rest.trim_start_matches('-');
        let (term, tail) = match term.strip_prefix('"') {
            Some(quoted) => quoted.split_once('"').unwrap_or((quoted, "")),
            None => {
                let end = term.find(char::is_whitespace).unwrap_or(term.len());
                term.split_at(end)
            }
        };
        rest = tail.trim_start();
        let term = term.trim();
        if term.is_empty() {
            continue;
        }
        if negated {
            excluded.push(format!("\"{term}\""));
        } else if term != "OR" && term != "or" {
            included.push(term);
        }
    }
    (included.join(" "), excluded.join(" OR "))
}

/// Cosine ignores length, and pgvector computes in f32. Unit length avoids overflow
/// and underflow for every finite nonzero input.
fn unit_vector(vector: &Vector) -> Result<Vec<f32>, ErrorCode> {
    nonblank(&vector.model)?;
    let largest = vector.values.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
    if !(1..=4096).contains(&vector.values.len())
        || vector.values.iter().any(|v| !v.is_finite())
        || largest == 0.0
    {
        return Err(ErrorCode::InvalidInput);
    }
    let scaled = vector.values.iter().map(|v| v / largest);
    let norm = scaled.clone().map(|v| v * v).sum::<f64>().sqrt();
    Ok(scaled.map(|v| (v / norm) as f32).collect())
}
pub(crate) fn vector_literal(unit: &[f32]) -> String {
    let values: Vec<_> = unit.iter().map(|v| format!("{v:e}")).collect();
    format!("[{}]", values.join(","))
}

/// The column is absent when the extension was missing at migration time.
async fn has_embeddings(tx: &mut Tx<'_>) -> Result<bool, ErrorCode> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM pg_attribute WHERE attrelid='search_documents'::regclass AND attname='embedding' AND NOT attisdropped)",
    )
    .fetch_one(&mut **tx)
    .await
    .map_err(db)
}

pub async fn embed(
    tx: &mut Tx<'_>,
    auth: AuthContext,
    pgvector_enabled: bool,
    input: MemoryEmbedInput,
) -> Result<MemoryEmbedOutput, ErrorCode> {
    let unit = unit_vector(&input.vector)?;
    let viewer = &Viewer::load(tx, auth).await?;
    scope::caller(tx, viewer).await?;
    let source = scope::resolve(tx, viewer, &input.source.r#ref).await?;
    if source.rev != input.source.rev.get() {
        return Err(ErrorCode::StaleRevision);
    }
    if !pgvector_enabled || !has_embeddings(tx).await? {
        return Err(ErrorCode::Unavailable);
    }
    let entity = index::refresh(tx, viewer.workspace, source.kind, source.id).await?;
    // A model has one dimension within an audience. Everyone gets the same answer about a
    // shared object, and only the owner of private vectors is held to them. The object's own
    // vector counts too, so its replacement cannot redefine the model.
    let private = scope::is_private(tx, viewer.workspace, &source).await?;
    let audience = if private { viewer.reader } else { Id::nil() };
    let conflict: bool = sqlx::query_scalar(&format!(
        "WITH known AS (
            SELECT vector_dims(d.embedding) AS dimensions FROM search_documents d
            JOIN memory_entities e ON e.workspace_id=$1 AND e.id=d.entity_id
            WHERE d.workspace_id=$1 AND d.model=$3 AND d.embedding IS NOT NULL
            AND {}
         ) SELECT EXISTS (SELECT FROM known) AND NOT EXISTS (SELECT FROM known WHERE dimensions=$4)",
        open("e.kind", "e.object_id")
    ))
    .bind(viewer.workspace)
    .bind(audience)
    .bind(&input.vector.model)
    .bind(unit.len() as i32)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    if conflict {
        return Err(ErrorCode::InvalidInput);
    }
    sqlx::query(
        "UPDATE search_documents SET model=$3,embedding=$4::vector WHERE workspace_id=$1 AND entity_id=$2",
    )
    .bind(viewer.workspace)
    .bind(entity)
    .bind(&input.vector.model)
    .bind(vector_literal(&unit))
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(EmbeddingReceipt {
        source: input.source,
        dimensions: unit.len() as u32,
        model: input.vector.model,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_terms_split_by_polarity() {
        let split = |q| split_query(q);
        assert_eq!(
            split("Rechnung OR \"zwei Worte\""),
            ("Rechnung zwei Worte".into(), String::new())
        );
        assert_eq!(
            split("a -b -\"c d\" e-f"),
            ("a e-f".into(), "\"b\" OR \"c d\"".into())
        );
        assert_eq!(split(" - \"open"), ("open".into(), String::new()));
    }

    #[test]
    fn equal_rank_sums_tie_in_any_order() {
        let ranks = [[1, 2, 8], [2, 8, 1], [8, 1, 2], [2, 1, 8]];
        let float = |r: [i64; 3]| r.iter().map(|r| 1.0 / (60 + r) as f64).sum::<f64>();
        assert_ne!(float(ranks[0]), float(ranks[1]), "the case being guarded");
        for other in ranks {
            let (a, b) = (Rrf::new(&ranks[0]), Rrf::new(&other));
            assert_eq!(a, b);
            assert_eq!(a.wire().to_bits(), b.wire().to_bits());
        }
        // Different ranks can add up to the same value: 1/120 + 1/120 = 1/100 + 1/150.
        assert_eq!(Rrf::new(&[60, 60]), Rrf::new(&[40, 90]));
        assert!(Rrf::new(&[1, 2]) > Rrf::new(&[1, 3]));
        assert!(Rrf::new(&[100, 100, 100]) > Rrf::new(&[1]));
        assert_eq!(Rrf::new(&[1]).wire(), 1.0 / 61.0);
        let worst = Rrf::new(&[100, 100, 100]);
        let (top, bottom) = (worst.top.to_string(), worst.bottom.to_string());
        assert_eq!(Rrf::parse(&top, &bottom), Ok(worst));
        // Found by its number alone.
        assert_eq!(Rrf::parse("0", "1"), Ok(Rrf::new(&[])));
        for bad in [("1", "0"), ("-1", "2"), ("1", "4294967296")] {
            assert_eq!(Rrf::parse(bad.0, bad.1), Err(ErrorCode::InvalidInput));
        }
    }

    #[test]
    fn vectors_are_checked_and_scaled() {
        let unit = |values: Vec<f64>| {
            unit_vector(&Vector {
                model: "m".into(),
                values,
            })
        };
        assert_eq!(unit(vec![3.0, 4.0]).unwrap(), [0.6, 0.8]);
        assert_eq!(unit(vec![1e300, 0.0]).unwrap(), [1.0, 0.0]);
        assert_eq!(unit(vec![0.0, 5e-324]).unwrap(), [0.0, 1.0]);
        for bad in [
            vec![],
            vec![0.0],
            vec![f64::NAN],
            vec![f64::INFINITY],
            vec![1.0; 4097],
        ] {
            assert_eq!(unit(bad), Err(ErrorCode::InvalidInput));
        }
    }
}
