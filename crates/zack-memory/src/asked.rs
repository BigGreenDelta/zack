//! The words of a query that a text has to contain to count as found by its words.
use crate::{Tx, index::FOLDED, scope::OBJECTS, wire::db};
use zack_proto::{ErrorCode, Id};

/// More words are a pasted text. Each has to be there as it is typed.
const MOST: usize = 32;
/// "Paid" and "not paid" are different answers. Any of these stands for the others, in both
/// languages. The dictionaries leave them out.
const NOT: [&str; 13] = [
    "not", "no", "never", "without", "nicht", "kein", "keine", "keinen", "keiner", "keinem",
    "keines", "nie", "ohne",
];

/// The words that matter, each with the terms that `search_postings` has for it: as it is typed,
/// its stems, and what is spelled almost like it. Empty when the query has operators or only
/// words like "the" and "is". Then Postgres reads it alone.
#[derive(Default)]
pub(crate) struct Asked {
    /// How many words.
    pub many: i64,
    /// The number of the word and a term for it.
    pub number: Vec<i32>,
    pub term: Vec<String>,
    /// One `tsquery` for each word, as it is typed.
    typed: Vec<String>,
    /// The same with everything spelled like it.
    pub alike: Vec<String>,
}
impl Asked {
    /// Terms may come from texts the reader cannot see. They only ever find what is open.
    pub async fn read(
        tx: &mut Tx<'_>,
        workspace: Id,
        query: &str,
        included: &str,
        excluded: &str,
    ) -> Result<Self, ErrorCode> {
        let or = |w: &str| w.eq_ignore_ascii_case("or");
        if query.contains('"') || !excluded.is_empty() || query.split_whitespace().any(or) {
            return Ok(Self::default());
        }
        let words: Vec<(String, Vec<String>)> = sqlx::query_as(
            "SELECT w,ARRAY(SELECT x FROM unnest(g||e) x) FROM (
                SELECT w,coalesce(ts_lexize('german_stem',w),ARRAY[w]) AS g,coalesce(ts_lexize('english_stem',w),ARRAY[w]) AS e
                FROM unnest(tsvector_to_array(to_tsvector('simple',$1))) w) t
             WHERE g<>'{}' AND e<>'{}' OR w=ANY($2)",
        )
        .bind(included)
        .bind(&NOT[..])
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
        let known = if words.len() > MOST {
            vec![]
        } else {
            let from = words.iter().flat_map(|(word, _)| beginnings(word));
            known(tx, workspace, from.collect()).await?
        };
        let end = included.trim_end_matches(|c: char| !c.is_alphanumeric());
        let end = end.to_lowercase();
        let mut asked = Self {
            many: words.len() as i64,
            ..Self::default()
        };
        for (number, (word, mut terms)) in words.into_iter().enumerate() {
            let last = end.ends_with(word.as_str());
            let mut alike = vec![];
            if NOT.contains(&word.as_str()) {
                terms = NOT.map(String::from).into();
            } else {
                let like = known.iter().filter(|k| alike_words(&word, k, last));
                alike = like.cloned().collect();
                terms.push(word);
            }
            terms.sort();
            terms.dedup();
            alike.retain(|term| !terms.contains(term));
            let any = |terms: &[String]| {
                let quote = |t: &String| t.replace('\\', "\\\\").replace('\'', "''");
                let quoted: Vec<_> = terms.iter().map(|t| format!("'{}'", quote(t))).collect();
                format!("({})", quoted.join("|"))
            };
            asked.typed.push(any(&terms));
            terms.append(&mut alike);
            asked.alike.push(any(&terms));
            for term in terms {
                asked.number.push(number as i32);
                asked.term.push(format!("w{term}"));
            }
        }
        Ok(asked)
    }
    /// All words, as typed and as spelled alike. `None` reads the query as it is.
    pub fn all(&self) -> [Option<String>; 2] {
        [&self.typed, &self.alike].map(|w| (self.many > 0).then(|| w.join("&")))
    }
}

/// Every word of the workspace with one of these beginnings, read from the index one by one, and
/// those of texts that have no document yet. Row security lets only bare columns into the index,
/// so both ends of a range are given.
async fn known(
    tx: &mut Tx<'_>,
    workspace: Id,
    mut from: Vec<String>,
) -> Result<Vec<String>, ErrorCode> {
    from.sort();
    from.dedup();
    let from: Vec<_> = from.iter().map(|b| format!("w{b}")).collect();
    let to: Vec<_> = from.iter().map(|b| format!("{b}\u{10ffff}")).collect();
    let next = |after: &str| {
        format!(
            "(SELECT s.term FROM search_postings s WHERE s.workspace_id=$1 AND s.term>{after} AND s.term<last
              ORDER BY s.term LIMIT 1)"
        )
    };
    sqlx::query_scalar(&format!(
        "WITH RECURSIVE known(term,last) AS (
            SELECT {},last FROM unnest($2::text[],$3::text[]) b(first,last)
            UNION ALL SELECT {},last FROM known k WHERE term IS NOT NULL
         ), {OBJECTS} SELECT substr(term,2) FROM known WHERE term IS NOT NULL
         UNION SELECT w FROM objects o CROSS JOIN LATERAL (SELECT {FOLDED}) f
            CROSS JOIN LATERAL unnest(tsvector_to_array(to_tsvector('simple',f.title||' '||left(f.body,100000)))) w
            WHERE o.id=ANY(ARRAY(SELECT object_id FROM search_sources WHERE workspace_id=$1 AND rev IS DISTINCT FROM document_rev))
            AND EXISTS (SELECT FROM unnest($2::text[],$3::text[]) b(first,last) WHERE 'w'||w>b.first COLLATE \"C\" AND 'w'||w<b.last COLLATE \"C\")",
        next("b.first"),
        next("k.term")
    ))
    .bind(workspace)
    .bind(from)
    .bind(to)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)
}

/// The first two letters of what may be meant: as typed, the second and third exchanged, one too
/// many, and with or without the dots of an umlaut.
fn beginnings(word: &str) -> Vec<String> {
    let c: Vec<char> = word.chars().collect();
    if c.len() < 4 || word.contains(|c: char| c.is_numeric()) {
        return vec![];
    }
    let dots = match c[1] {
        'a' => 'ä',
        'o' => 'ö',
        'u' => 'ü',
        'ä' => 'a',
        'ö' => 'o',
        'ü' => 'u',
        other => other,
    };
    [c[1], c[2], dots]
        .map(|second| format!("{}{second}", c[0]))
        .into()
}

/// Whether `known` is the word with a slip of the finger, or continues it. Numbers are exact,
/// and so is a short word, where another letter makes another word. The first letter decides:
/// "legal" and "illegal" are no slip.
fn alike_words(word: &str, known: &str, last: bool) -> bool {
    let plain = |w: &str| -> Vec<char> {
        let w = w.replace('ß', "ss").replace('ä', "ae");
        w.replace('ö', "oe").replace('ü', "ue").chars().collect()
    };
    let (a, b) = (plain(word), plain(known));
    if a == b {
        return true;
    }
    if a.first() != b.first() || a.iter().chain(&b).any(|c| c.is_numeric()) {
        return false;
    }
    // The last word may still be typed.
    if b.starts_with(&a) && (a.len() >= 5 || last && a.len() >= 4 && b.len() <= a.len() + 3) {
        return true;
    }
    let slips = match a.len() {
        5..=7 => 1,
        8..=64 => 2,
        _ => return false,
    };
    a.len().abs_diff(b.len()) <= slips && distance(&a, &b) <= slips
}

/// Letters added, left out, replaced or exchanged with their neighbour.
fn distance(a: &[char], b: &[char]) -> usize {
    let mut rows = vec![(0..=b.len()).collect::<Vec<_>>()];
    for i in 1..=a.len() {
        let mut row = vec![i];
        for j in 1..=b.len() {
            let same = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (rows[i - 1][j] + 1)
                .min(row[j - 1] + 1)
                .min(rows[i - 1][j - 1] + same);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(rows[i - 2][j - 2] + 1);
            }
            row.push(best);
        }
        rows.push(row);
    }
    rows[a.len()][b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slip_is_the_same_word_and_another_word_is_not() {
        for (word, known) in [
            ("cratse", "crates"),
            ("bergne", "bergen"),
            ("thermosat", "thermostat"),
            ("reisekostenabrechung", "reisekostenabrechnung"),
            ("kuche", "küche"),
            ("weiss", "weiß"),
            ("urlaub", "urlaubsantrag"),
        ] {
            assert!(alike_words(word, known, false), "{word} {known}");
            let two: String = known.chars().take(2).collect();
            assert!(beginnings(word).contains(&two), "{word} {known}");
        }
        assert!(alike_words("berg", "bergen", true));
        for (word, known) in [
            ("unpaid", "paid"),
            ("paid", "unpaid"),
            ("legal", "illegal"),
            ("5199", "3199"),
            ("51999", "5199"),
            ("cats", "cars"),
            ("berg", "bergen"),
            ("cost", "costumes"),
        ] {
            assert!(!alike_words(word, known, false), "{word} {known}");
        }
        assert!(!alike_words("cost", "costumes", true));
    }
}
