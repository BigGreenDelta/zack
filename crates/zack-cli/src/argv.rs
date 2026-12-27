//! Edits a list of strings inside a config file and keeps the comments between its items.
use serde_json::Value;
use std::ops::Range;

pub struct Item {
    pub span: Range<usize>,
    pub value: String,
}

/// Rewrites only the items that differ. `open` is the offset after the opening bracket, and
/// `skip` moves an offset past blanks and comments. Items are written as JSON strings, which
/// TOML reads the same way.
pub fn splice(
    text: &str,
    open: usize,
    items: &[Item],
    new: &[String],
    skip: impl Fn(usize) -> usize,
) -> String {
    let quote = |s: &String| Value::from(s.as_str()).to_string();
    let comma = |k: usize| Some(skip(items[k].span.end)).filter(|c| text[*c..].starts_with(','));
    let mut edits: Vec<(Range<usize>, String)> = vec![];
    let mut kept = vec![true; items.len()];
    let (mut i, mut j) = (0, 0);
    let end = (items.len(), new.len());
    for (a, b) in matches(items, new).into_iter().chain([end]) {
        // Between two equal items, old ones turn into new ones as far as both reach.
        let changed = (a - i).min(b - j);
        for k in 0..changed {
            edits.push((items[i + k].span.clone(), quote(&new[j + k])));
        }
        kept[i + changed..a].fill(false);
        let added = &new[j + changed..b];
        if let Some(next) = items.get(a) {
            let before = &text[..next.span.start];
            let blank = &before[before.trim_end().len()..];
            let gap = blank.rfind('\n').map_or(" ", |n| &blank[n..]);
            let added: String = added
                .iter()
                .map(|s| format!("{},{gap}", quote(s)))
                .collect();
            edits.push((next.span.start..next.span.start, added));
        } else if let Some(last) = items.last() {
            let added: String = added.iter().map(|s| format!(", {}", quote(s))).collect();
            edits.push((last.span.end..last.span.end, added));
        } else {
            let added: Vec<String> = added.iter().map(quote).collect();
            edits.push((open..open, added.join(", ")));
        }
        (i, j) = (a + 1, b + 1);
    }
    for k in (0..items.len()).filter(|k| !kept[*k]) {
        let start = items[k].span.start;
        let from = match k {
            0 => open,
            _ => comma(k - 1).map_or(start, |c| c + 1),
        };
        // A comment in front needs a line break behind it, or it would swallow what follows.
        let after = comma(k).map_or(items[k].span.end, |c| c + 1);
        let breaks = text[after..].trim_start_matches([' ', '\t', '\r']);
        let clear = text[from..start].trim().is_empty() || breaks.starts_with('\n');
        let blanks: &[char] = if clear {
            &[' ', '\t', '\r', '\n']
        } else {
            &[' ', '\t']
        };
        let start = from + text[from..start].trim_end_matches(blanks).len();
        edits.push((start..items[k].span.end, String::new()));
        if let Some(c) = comma(k) {
            edits.push((c..c + 1, String::new()));
        }
    }
    // JSON allows no comma after the last item.
    if let (Some(last), Some(false)) = (kept.iter().rposition(|k| *k), kept.last())
        && comma(items.len() - 1).is_none()
        && let Some(c) = comma(last)
    {
        edits.push((c..c + 1, String::new()));
    }
    edits.sort_by_key(|(range, _)| (range.start, range.end));
    let mut text = text.to_owned();
    for (range, value) in edits.into_iter().rev() {
        text.replace_range(range, &value);
    }
    text
}

/// Index pairs of a longest common subsequence.
fn matches(old: &[Item], new: &[String]) -> Vec<(usize, usize)> {
    let mut best = vec![vec![0; new.len() + 1]; old.len() + 1];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            best[i][j] = if old[i].value == new[j] {
                best[i + 1][j + 1] + 1
            } else {
                best[i + 1][j].max(best[i][j + 1])
            };
        }
    }
    let (mut i, mut j, mut pairs) = (0, 0, vec![]);
    while i < old.len() && j < new.len() {
        if old[i].value == new[j] {
            pairs.push((i, j));
            (i, j) = (i + 1, j + 1);
        } else if best[i + 1][j] >= best[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    pairs
}

#[cfg(test)]
mod tests {
    use crate::{jsonc, toml_section};
    use serde_json::json;

    #[test]
    fn comments_stay_beside_their_items() {
        for (list, new, after) in [
            (
                "[\n  \"mcp\", // sub\n  \"--profile\", // flag\n  \"a\" // id\n]",
                vec!["mcp", "--code", "--profile", "b"],
                "[\n  \"mcp\", // sub\n  \"--code\",\n  \"--profile\", // flag\n  \"b\" // id\n]",
            ),
            (
                "[\n  \"mcp\", // sub\n  \"--code\", // two tools\n  \"--profile\",\n  \"a\"\n]",
                vec!["mcp", "--profile", "a"],
                "[\n  \"mcp\", // sub\n // two tools\n  \"--profile\",\n  \"a\"\n]",
            ),
            (
                "[\"mcp\", \"--code\", /* p */ \"--profile\", \"a\"]",
                vec!["mcp", "--profile", "a"],
                "[\"mcp\", /* p */ \"--profile\", \"a\"]",
            ),
            ("[\"a\", \"b\", \"c\"]", vec!["a"], "[\"a\"]"),
            ("[\"a\", \"b\",]", vec!["b"], "[ \"b\",]"),
            ("[\"a\"]", vec!["a", "b", "c"], "[\"a\", \"b\", \"c\"]"),
            ("[]", vec!["a", "b"], "[\"a\", \"b\"]"),
            ("[\"a\"]", vec![], "[]"),
        ] {
            let text = |list: &str| format!("{{\"x\": {list}, \"y\": 1}}");
            let edited = jsonc::set(&text(list), &["x"], &json!(new)).unwrap();
            assert_eq!(edited, text(after));
            let value = jsonc::parse(&edited).unwrap().to_value();
            assert_eq!(value, json!({"x":new,"y":1}));
        }
    }
    #[test]
    fn toml_lists_keep_comments_too() {
        let before = "[m.z]\ncommand = \"/z\"\nargs = [\n  'mcp', # sub, first\n  \"--profile\",\n  # which one\n  \"a\", # id\n]\n";
        let args: Vec<String> = ["mcp", "--code", "--profile", "b"].map(String::from).into();
        let edited = toml_section::write(before, &["m", "z"], "/z", &args).unwrap();
        assert_eq!(
            edited,
            before
                .replace("  \"--profile\"", "  \"--code\",\n  \"--profile\"")
                .replace("\"a\"", "\"b\"")
        );
        let back: Vec<String> = ["mcp", "--profile", "a"].map(String::from).into();
        assert_eq!(
            toml_section::write(&edited, &["m", "z"], "/z", &back).unwrap(),
            before
        );
    }
}
