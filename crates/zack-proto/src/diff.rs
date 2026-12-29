//! What two lists have in common, in order: the base of every difference that a person sees.

/// Pairs of equal entries in `a` and `b`, in order, as many as there are.
pub fn pairs<T: PartialEq>(a: &[T], b: &[T]) -> Vec<(usize, usize)> {
    let short = a.len().min(b.len());
    let head = (0..short).take_while(|n| a[*n] == b[*n]).count();
    let tail = (0..short - head)
        .take_while(|n| a[a.len() - 1 - n] == b[b.len() - 1 - n])
        .count();
    let mut out: Vec<_> = (0..head).map(|n| (n, n)).collect();
    let middle = common(&a[head..a.len() - tail], &b[head..b.len() - tail]);
    out.extend(middle.into_iter().map(|(y, x)| (head + y, head + x)));
    out.extend((0..tail).rev().map(|n| (a.len() - 1 - n, b.len() - 1 - n)));
    out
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
