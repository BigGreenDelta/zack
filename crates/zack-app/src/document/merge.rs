//! Two people changed one page. Merged by block: what only one of them touched is taken as it is, and
//! where both touched the same place both versions come out, for a person to choose. A place that
//! could be one of two, such as the second of three equal lines, is shown instead of guessed.
use super::{Block, Doc};
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

/// Both sides changed the same place. The merged text has `mine` there, at `at`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clash {
    pub at: Range<usize>,
    pub theirs: String,
    /// Where `theirs` stands in their page.
    pub there: Range<usize>,
    /// What stood in that place before both of them.
    pub base: String,
}

/// What makes a block the same block. Blank lines behind it do not count, so a page that only got
/// longer keeps its last block. The line under a heading does.
fn face(b: &Block) -> String {
    let mut s = b.source();
    s.truncate(s.trim_end().len());
    s
}

/// Longest common subsequence of two lists. Rewriting thousands of blocks at once is one change.
fn common<T: PartialEq>(a: &[T], b: &[T]) -> Vec<(usize, usize)> {
    let (h, w) = (a.len(), b.len());
    let mut out = vec![];
    if h * w > 4_000_000 {
        return out;
    }
    let mut len = vec![0u32; (h + 1) * (w + 1)];
    for y in (0..h).rev() {
        for x in (0..w).rev() {
            len[y * (w + 1) + x] = if a[y] == b[x] {
                len[(y + 1) * (w + 1) + x + 1] + 1
            } else {
                len[(y + 1) * (w + 1) + x].max(len[y * (w + 1) + x + 1])
            };
        }
    }
    let (mut y, mut x) = (0, 0);
    while y < h && x < w {
        if a[y] == b[x] {
            out.push((y, x));
            (y, x) = (y + 1, x + 1);
        } else if len[(y + 1) * (w + 1) + x] >= len[y * (w + 1) + x + 1] {
            y += 1;
        } else {
            x += 1;
        }
    }
    out
}

/// Pairs of equal blocks in `a` and `b`, in order, as many as there are.
pub(super) fn matches(a: &[Block], b: &[Block]) -> Vec<(usize, usize)> {
    let [a, b] = [a, b].map(|x| x.iter().map(face).collect::<Vec<_>>());
    let same = |x: usize, y: usize| a[x] == b[y];
    let short = a.len().min(b.len());
    let head = (0..short).take_while(|n| same(*n, *n)).count();
    let tail = (0..short - head)
        .take_while(|n| same(a.len() - 1 - n, b.len() - 1 - n))
        .count();
    let mut out: Vec<_> = (0..head).map(|n| (n, n)).collect();
    let middle = common(&a[head..a.len() - tail], &b[head..b.len() - tail]);
    out.extend(middle.into_iter().map(|(y, x)| (head + y, head + x)));
    out.extend((0..tail).rev().map(|n| (a.len() - 1 - n, b.len() - 1 - n)));
    out
}

/// Pairs of blocks that are the same one without any doubt: nothing else on either side looks like
/// them, or everything around them is as it was, or as many of them are left as there were.
fn certain(a: &[Block], b: &[Block]) -> Vec<(usize, usize)> {
    // Numbers instead of text, or long pages would be compared letter by letter again and again.
    let mut names = HashMap::new();
    let mut name = |x: &Block| {
        let next = names.len();
        *names.entry(face(x)).or_insert(next)
    };
    let a: Vec<usize> = a.iter().map(&mut name).collect();
    let b: Vec<usize> = b.iter().map(&mut name).collect();
    let count = |of: &[usize]| {
        let mut n: HashMap<usize, usize> = HashMap::new();
        of.iter().for_each(|x| *n.entry(*x).or_default() += 1);
        n
    };
    let (all_a, all_b) = (count(&a), count(&b));
    let once = |of: &HashMap<usize, usize>, x: &usize| of.get(x) == Some(&1);
    let place: HashMap<usize, usize> = b.iter().enumerate().map(|(n, x)| (*x, n)).collect();
    let single: Vec<(usize, usize)> = a
        .iter()
        .enumerate()
        .filter(|(_, x)| once(&all_a, x) && once(&all_b, x))
        .map(|(n, x)| (n, place[x]))
        .collect();
    let mut out = vec![];
    let (mut x, mut y) = (0, 0);
    for (p, q) in rising(&single).into_iter().chain([(a.len(), b.len())]) {
        let (l, r) = (&a[x..p], &b[y..q]);
        let mut pairs: Vec<(usize, usize)> = vec![];
        if l == r {
            pairs.extend((0..l.len()).map(|n| (n, n)));
        } else {
            let (in_l, in_r) = (count(l), count(r));
            let even = |of: &[usize]| -> Vec<(usize, usize)> {
                let list = of.iter().copied().enumerate();
                list.filter(|(_, x)| in_l.get(x) == in_r.get(x)).collect()
            };
            let (el, er) = (even(l), even(r));
            let names = |of: &[(usize, usize)]| -> Vec<usize> { of.iter().map(|x| x.1).collect() };
            let found = common(&names(&el), &names(&er));
            let kept = count(&found.iter().map(|(n, _)| el[*n].1).collect::<Vec<_>>());
            // One of them went somewhere else, and nobody can say which.
            let sure = |x: &usize| kept.get(x) == in_l.get(x);
            pairs.extend(
                found
                    .into_iter()
                    .filter(|(n, _)| sure(&el[*n].1))
                    .map(|(n, m)| (el[n].0, er[m].0)),
            );
            // As many blocks as before: each stands where it stood, edited or not.
            let (mut n, mut m) = (0, 0);
            let mut more = vec![];
            for (i, j) in pairs.iter().copied().chain([(l.len(), r.len())]) {
                if i - n == j - m {
                    let still = (0..i - n).filter(|k| l[n + k] == r[m + k]);
                    more.extend(still.map(|k| (n + k, m + k)));
                }
                (n, m) = (i + 1, j + 1);
            }
            pairs.extend(more);
            pairs.sort_unstable();
        }
        out.extend(pairs.into_iter().map(|(n, m)| (x + n, y + m)));
        if p < a.len() || q < b.len() {
            out.push((p, q));
        }
        (x, y) = (p + 1, q + 1);
    }
    out
}
/// The longest run of pairs whose second place rises like the first.
fn rising(pairs: &[(usize, usize)]) -> Vec<(usize, usize)> {
    // `ends[n]` is the pair with the lowest second place that ends a run of `n + 1`.
    let mut ends: Vec<usize> = vec![];
    let mut before = vec![None; pairs.len()];
    for (n, p) in pairs.iter().enumerate() {
        let at = ends.partition_point(|e| pairs[*e].1 < p.1);
        before[n] = at.checked_sub(1).map(|i| ends[i]);
        if at == ends.len() {
            ends.push(n);
        } else {
            ends[at] = n;
        }
    }
    let mut out = vec![];
    let mut next = ends.last().copied();
    while let Some(n) = next {
        out.push(pairs[n]);
        next = before[n];
    }
    out.reverse();
    out
}

/// One field of the page that is not cut into blocks, such as its title. `None` when both changed it.
pub fn field<T: PartialEq + Clone>(base: &T, mine: &T, theirs: &T) -> Option<T> {
    if mine == base || mine == theirs {
        Some(theirs.clone())
    } else {
        (theirs == base).then(|| mine.clone())
    }
}

/// A block on its way into the merged page, and where it stands in the old page, mine and theirs.
struct Out<'a> {
    block: &'a Block,
    tail: String,
    side: [Option<usize>; 3],
    clash: Option<usize>,
}

/// What one side did to a stretch of the old page: blocks `old` became blocks `new`.
struct Change {
    side: usize,
    old: Range<usize>,
    new: Range<usize>,
}
/// The blocks a side took somewhere else, by what they say: the change they left and the one they came
/// with. Lines that stand more than once could be any of them.
fn moves<'a>(
    all: &[Change],
    side: usize,
    old: &'a [Block],
    new: &'a [Block],
) -> BTreeMap<&'a str, (usize, usize)> {
    let mut found: BTreeMap<&str, [Vec<usize>; 2]> = BTreeMap::new();
    for (n, c) in all.iter().enumerate().filter(|x| x.1.side == side) {
        for (at, blocks) in [&old[c.old.clone()], &new[c.new.clone()]]
            .iter()
            .enumerate()
        {
            for b in blocks.iter().filter(|b| !b.text.trim().is_empty()) {
                found.entry(b.text.trim()).or_default()[at].push(n);
            }
        }
    }
    let both = found.into_iter().filter_map(|(word, [from, to])| {
        // A block changed in its own place is still there.
        let (from, to) = (*from.first()?, *to.last()?);
        (from != to).then_some((word, (from, to)))
    });
    both.collect()
}
/// The changes of a side, as small as they get. An insertion has an empty `old`.
fn changes(side: usize, pairs: &[(usize, usize)], old: usize, new: usize) -> Vec<Change> {
    let mut out = vec![];
    let (mut x, mut y) = (0, 0);
    for (a, b) in pairs.iter().copied().chain([(old, new)]) {
        if a - x == b - y {
            // As many blocks as before: each was edited in its place.
            out.extend((0..a - x).map(|n| Change {
                side,
                old: x + n..x + n + 1,
                new: y + n..y + n + 1,
            }));
        } else {
            out.push(Change {
                side,
                old: x..a,
                new: y..b,
            });
        }
        (x, y) = (a + 1, b + 1);
    }
    out
}

/// The page with what both sides changed since `base`.
pub fn merge(base: &str, mine: &str, theirs: &str) -> (String, Vec<Clash>) {
    let (mut md, mut open) = once(base, mine, theirs);
    // Next to a place that waits for a choice everything is settled, and that can tell more about the
    // place itself. Go on until nothing changes, or it would look different the next time.
    for _ in 0..8 {
        if open.is_empty() {
            break;
        }
        let from = resolved(theirs, open.iter().map(|c| (&c.there, &*c.base)));
        let (again, more) = once(&from, &md, theirs);
        let places = |c: &[Clash]| c.iter().map(|c| c.there.clone()).collect::<Vec<_>>();
        let still = again == md && places(&more) == places(&open);
        (md, open) = (again, more);
        if still {
            break;
        }
    }
    (md, open)
}
fn once(base: &str, mine: &str, theirs: &str) -> (String, Vec<Clash>) {
    if let Some(same) = field(&base, &mine, &theirs) {
        return (same.into(), vec![]);
    }
    let [b, m, t] = [base, mine, theirs].map(|s| Doc::parse(s).blocks);
    let sides = [&m, &t];
    let pairs = sides.map(|x| certain(&b, x));
    let find = |side: usize, n: usize| {
        let p = &pairs[side];
        p.binary_search_by_key(&n, |p| p.0).ok().map(|i| p[i].1)
    };
    let mut all: Vec<Change> = (0..2)
        .flat_map(|s| changes(s, &pairs[s], b.len(), sides[s].len()))
        .collect();
    all.sort_by_key(|c| (c.old.start, c.old.end, 1 - c.side));
    // Both wrote the same block in the same place. Taking it twice would be wrong, and so would
    // dropping one when only a part of what they wrote is the same.
    let twin = |a: &Change, b: &Change| {
        let words = |c: &Change| -> Vec<String> {
            let new = sides[c.side][c.new.clone()].iter();
            new.map(|b| b.text.trim().to_string())
                .filter(|t| !t.is_empty())
                .collect()
        };
        let other = words(b);
        a.side != b.side && words(a).iter().any(|w| other.contains(w))
    };

    // Everything that overlaps belongs together, and so does what stands next to its twin.
    let mut groups: Vec<Range<usize>> = vec![];
    let mut next = 0;
    while next < all.len() {
        let from = next;
        let mut end = all[from].old.end;
        while let Some(c) = all.get(next) {
            let near = c.old.start == end && all[from..next].iter().any(|x| twin(x, c));
            if next > from && c.old.start >= end && !near {
                break;
            }
            end = end.max(c.old.end);
            next += 1;
        }
        groups.push(from..next);
    }
    // The stretch of the old page a group is about.
    let span = |g: &Range<usize>| {
        let end = all[g.clone()].iter().map(|c| c.old.end).max();
        all[g.start].old.start..end.unwrap_or_default()
    };
    // What a side has in the stretch `over`, or nothing when it left it alone.
    let part = |g: &Range<usize>, side: usize| {
        let over = span(g);
        let mut of = all[g.clone()].iter().filter(|c| c.side == side);
        let first = of.next()?;
        let last = of.next_back().unwrap_or(first);
        let start = first.new.start - (first.old.start - over.start);
        Some(start..last.new.end + (over.end - last.old.end))
    };
    let text = |x: &[Block]| x.iter().map(Block::source).collect::<String>();
    let open = |g: &Range<usize>| match (part(g, 0), part(g, 1)) {
        (Some(y), Some(z)) => text(&m[y]).trim_end() != text(&t[z]).trim_end(),
        _ => false,
    };
    // A block that went from one place to another is in two changes of its side. When both sides took
    // it somewhere, or when it went into a place that has to be decided, everything between its places
    // is one question. Two answers could leave it twice on the page, or not at all.
    let moves = [0, 1].map(|s| moves(&all, s, &b, sides[s]));
    loop {
        let at = |c: usize| groups.partition_point(|g| g.end <= c);
        let twice = moves[0].iter().filter_map(|(word, (_, to))| {
            let (_, other) = moves[1].get(word)?;
            Some((at(*to), at(*other)))
        });
        let into = moves
            .iter()
            .flat_map(|m| m.values())
            .filter_map(|(from, to)| {
                let (from, to) = (at(*from), at(*to));
                (from != to && open(&groups[to])).then_some((from, to))
            });
        let far = twice.chain(into).find(|(x, y)| x != y);
        let Some((x, y)) = far.map(|(x, y)| (x.min(y), x.max(y))) else {
            break;
        };
        let whole = groups[x].start..groups[y].end;
        groups.splice(x..=y, [whole]);
    }

    let mut out: Vec<Out> = vec![];
    let mut clashes: Vec<Clash> = vec![];
    // Where a clash has nothing of mine to stand on.
    let mut bare: Vec<(usize, usize)> = vec![];
    let mut starts = vec![0];
    for x in &t {
        starts.push(starts[starts.len() - 1] + x.source().len());
    }
    let mut at = 0;
    for group in groups.iter().map(Some).chain([None]) {
        let over = group.map_or(b.len()..b.len(), span);
        for (n, both) in b.iter().enumerate().take(over.start).skip(at) {
            let (Some(y), Some(z)) = (find(0, n), find(1, n)) else {
                continue;
            };
            let tail = field(&both.tail, &m[y].tail, &t[z].tail);
            out.push(Out {
                block: &m[y],
                tail: tail.unwrap_or_else(|| m[y].tail.clone()),
                side: [Some(n), Some(y), Some(z)],
                clash: None,
            });
        }
        at = over.end;
        let mut add = |side: usize, part: Range<usize>, clash: Option<usize>| {
            let edited = part.len() == over.len();
            for (i, n) in part.enumerate() {
                let block: &Block = &sides[side][n];
                let mut at = [edited.then_some(over.start + i), None, None];
                at[side + 1] = Some(n);
                out.push(Out {
                    block,
                    tail: block.tail.clone(),
                    side: at,
                    clash,
                });
            }
        };
        let part = |side| group.and_then(|g| part(g, side));
        match (part(0), part(1)) {
            (None, None) => {}
            (Some(p), None) => add(0, p, None),
            (None, Some(p)) => add(1, p, None),
            (Some(my), Some(their)) => {
                let theirs = text(&t[their.clone()]);
                if text(&m[my.clone()]).trim_end() == theirs.trim_end() {
                    add(1, their, None);
                } else {
                    let n = clashes.len();
                    clashes.push(Clash {
                        at: 0..0,
                        theirs,
                        there: starts[their.start]..starts[their.end],
                        base: text(&b[over.clone()]),
                    });
                    let none = my.is_empty();
                    add(0, my, Some(n));
                    if none {
                        bare.push((out.len(), n));
                    }
                }
            }
        }
    }
    let end = if theirs.contains("\r\n") {
        "\r\n\r\n"
    } else {
        "\n\n"
    };
    let mut text = String::new();
    let mut started = vec![false; clashes.len()];
    for n in 0..=out.len() {
        for (_, c) in bare.iter().filter(|x| x.0 == n) {
            clashes[*c].at = text.len()..text.len();
        }
        let Some(o) = out.get(n) else { break };
        if let Some(c) = o.clash
            && !std::mem::replace(&mut started[c], true)
        {
            clashes[c].at.start = text.len();
        }
        text += &o.block.lead;
        text += &o.block.text;
        if let Some(c) = o.clash {
            clashes[c].at.end = text.len();
        }
        text += &o.tail;
        // Neighbours that never were neighbours need a blank line, or they become one paragraph.
        if let Some(next) = out.get(n + 1) {
            let pages = [&b, &m, &t];
            let known = (0..3).any(|s| {
                let (Some(x), Some(y)) = (o.side[s], next.side[s]) else {
                    return false;
                };
                x + 1 == y && pages[s][x].tail == o.tail
            });
            let list = |b: &Block| b.kind.is_item();
            let lines = o.tail.matches('\n').count();
            let enough = lines > 1 || lines == 1 && list(o.block) && list(next.block);
            if !known && !enough {
                text.truncate(text.trim_end_matches(['\n', '\r']).len());
                text += end;
            }
        }
    }
    (text, clashes)
}

/// What mine stands against once everything but `open` is settled: their page, with what stood there
/// before in the places that still wait for a choice. Merging from it shows the same choices again
/// and nothing twice.
pub fn resolved<'a>(
    theirs: &str,
    open: impl DoubleEndedIterator<Item = (&'a Range<usize>, &'a str)>,
) -> String {
    let mut out = theirs.to_string();
    for (there, base) in open.rev() {
        let (before, after) = (&theirs[..there.start], &theirs[there.end..]);
        let mut part = base.to_string();
        // A piece from the end of a page has no line end of its own.
        if !part.is_empty() && !after.is_empty() && !part.ends_with('\n') {
            part.push_str("\n\n");
        }
        if !part.is_empty() && !before.is_empty() && !before.ends_with('\n') {
            part.insert_str(0, "\n\n");
        }
        out.replace_range(there.clone(), &part);
    }
    out
}

/// The words somebody added to `base`, and only those. Nothing that stood there before comes along,
/// because who reads this may no longer be allowed to see it.
pub fn own_words(base: &str, mine: &str) -> String {
    let [b, m] = [base, mine].map(|s| Doc::parse(s).blocks);
    let pairs = matches(&b, &m);
    let old: Vec<&str> = b.iter().map(|b| b.text.trim()).collect();
    let mut out = vec![];
    for c in changes(0, &pairs, b.len(), m.len()) {
        // The old words of the place, wherever in it they stood.
        let was: Vec<&str> = b[c.old.clone()]
            .iter()
            .flat_map(|b| b.text.split_whitespace())
            .collect();
        for x in &m[c.new] {
            if x.text.trim().is_empty() || old.contains(&x.text.trim()) {
                continue;
            }
            let now: Vec<&str> = x.text.split_whitespace().collect();
            let mut kept = vec![false; now.len()];
            if was.len() * now.len() <= 4_000_000 {
                common(&was, &now).iter().for_each(|p| kept[p.1] = true);
            } else {
                let known: std::collections::HashSet<&&str> = was.iter().collect();
                now.iter()
                    .zip(&mut kept)
                    .for_each(|(w, k)| *k = known.contains(w));
            }
            if !kept.contains(&true) {
                out.push(x.source().trim_matches(['\n', '\r']).trim_end().to_string());
                continue;
            }
            let mut runs: Vec<String> = vec![];
            let mut open = false;
            for (w, kept) in now.iter().zip(kept) {
                match runs.last_mut() {
                    _ if kept => {}
                    Some(r) if open => {
                        r.push(' ');
                        r.push_str(w);
                    }
                    _ => runs.push((*w).into()),
                }
                open = !kept;
            }
            if !runs.is_empty() {
                out.push(runs.join(" … "));
            }
        }
    }
    out.join("\n\n")
}
