//! Which words of two texts differ.
use std::ops::Range;

/// Above this many comparisons everything between the first and the last difference counts as changed.
/// Two texts of 2000 words that share nothing stay below it.
const MOST: usize = 4_000_000;

fn words(s: &str) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = vec![];
    let mut inside = false;
    for (n, c) in s.char_indices() {
        let end = n + c.len_utf8();
        match (c.is_whitespace(), inside) {
            (true, _) => {}
            (false, true) => out.last_mut().unwrap().end = end,
            (false, false) => out.push(n..end),
        }
        inside = !c.is_whitespace();
    }
    out
}

/// Bytes in `a` and in `b` that the other one does not have, whole words only.
pub fn changed(a: &str, b: &str) -> [Vec<Range<usize>>; 2] {
    let (x, y) = (words(a), words(b));
    let same = |i: usize, j: usize| a[x[i].clone()] == b[y[j].clone()];
    let short = x.len().min(y.len());
    let head = (0..short).take_while(|&n| same(n, n)).count();
    let tail = (0..short - head)
        .take_while(|&n| same(x.len() - 1 - n, y.len() - 1 - n))
        .count();
    let (n, m) = (x.len() - head - tail, y.len() - head - tail);
    let mut mine = vec![true; n];
    let mut other = vec![true; m];
    if n * m <= MOST {
        // The longest run of words both have in this order.
        let mut best = vec![0u32; (n + 1) * (m + 1)];
        let at = |i: usize, j: usize| i * (m + 1) + j;
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                best[at(i, j)] = if same(head + i, head + j) {
                    best[at(i + 1, j + 1)] + 1
                } else {
                    best[at(i + 1, j)].max(best[at(i, j + 1)])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < n && j < m {
            if same(head + i, head + j) {
                (mine[i], other[j]) = (false, false);
                (i, j) = (i + 1, j + 1);
            } else if best[at(i + 1, j)] >= best[at(i, j + 1)] {
                i += 1;
            } else {
                j += 1;
            }
        }
    }
    // Neighbors become one mark, the space between them included.
    let join = |all: &[Range<usize>], new: &[bool]| {
        let mut out: Vec<Range<usize>> = vec![];
        let mut last = None;
        for (n, w) in all[head..].iter().zip(new).enumerate() {
            let (w, new) = w;
            if !new {
                continue;
            }
            if n > 0 && last == Some(n - 1) {
                out.last_mut().unwrap().end = w.end;
            } else {
                out.push(w.clone());
            }
            last = Some(n);
        }
        out
    };
    [join(&x, &mine), join(&y, &other)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marked(a: &str, b: &str) -> [Vec<String>; 2] {
        let [x, y] = changed(a, b);
        let cut = |s: &str, r: Vec<Range<usize>>| r.into_iter().map(|r| s[r].to_string()).collect();
        [cut(a, x), cut(b, y)]
    }

    #[test]
    fn only_the_words_that_differ_are_marked() {
        for (a, b, x, y) in [
            ("", "", vec![], vec![]),
            ("Same words", "Same  words\n", vec![], vec![]),
            (
                "Fix the import",
                "Fix the export",
                vec!["import"],
                vec!["export"],
            ),
            (
                "Größe der Karte prüfen",
                "Größe jeder neuen Karte prüfen",
                vec!["der"],
                vec!["jeder neuen"],
            ),
            (
                "a b c d e",
                "x b c y e z",
                vec!["a", "d"],
                vec!["x", "y", "z"],
            ),
            ("", "All new", vec![], vec!["All new"]),
            ("one one", "one", vec!["one"], vec![]),
        ] {
            let (x, y): (Vec<&str>, Vec<&str>) = (x, y);
            assert_eq!(
                marked(a, b).map(|v| v.join("|")),
                [x, y].map(|v| v.join("|")),
                "{a} / {b}"
            );
        }
        // Too much to compare word by word still comes out right at both ends.
        let long = |w: &str| format!("start {} end", format!("{w} ").repeat(5000));
        let [x, y] = changed(&long("old"), &long("new"));
        assert_eq!((x.len(), y.len()), (1, 1));
        assert_eq!((x[0].start, long("old").len() - x[0].end), (6, 5));
    }
}
