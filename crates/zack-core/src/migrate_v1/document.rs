//! The text of a page in blocks and the merge of two changes to it. These are the two files the app
//! has for its pages, so there is one merge and not a second one that decides differently.
#![allow(dead_code)] // The editor uses more of them than the import.

#[path = "../../../zack-app/src/document/blocks.rs"]
mod blocks;
#[path = "../../../zack-app/src/document/merge.rs"]
mod merge;
pub use blocks::{Block, Doc, Kind};
pub use merge::{added, field, merge};

/// Both changes in one text, or `None` where somebody has to choose. New text of both in the same
/// place is no such choice here: the later one stands below the earlier one, and nothing is lost.
pub fn both(base: &str, mine: &str, theirs: &str) -> Option<String> {
    let blocks = |text: &str| Doc::parse(text).blocks;
    let (mut text, open) = merge(base, mine, theirs);
    for clash in open.iter().rev() {
        if !clash.base.trim().is_empty() {
            return None;
        }
        let new = blocks(&clash.theirs);
        if added(&blocks(&text[clash.at.clone()]), &new).is_empty() {
            continue;
        }
        let mut wanted = blocks(&text);
        wanted.extend(new);
        let below = clash.theirs.trim_start_matches(['\r', '\n']).trim_end();
        text.insert_str(clash.at.end, &format!("\n\n{below}"));
        // Next to other words a line can be something else.
        if !added(&blocks(&text), &wanted).is_empty() {
            return None;
        }
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::both;

    #[test]
    fn additions_follow_each_other_and_a_choice_stays_a_choice() {
        let base = "One\n\nTwo\n";
        let first = both(base, base, "One\n\nTwo\n\n- a\n").unwrap();
        let second = both(base, &first, "One\n\nTwo\n\n## B\n\nb\n").unwrap();
        assert_eq!(second.trim_end(), "One\n\nTwo\n\n- a\n\n## B\n\nb");
        // The same once more adds nothing, a line in between keeps its place.
        assert_eq!(both(base, &second, "One\n\nTwo\n\n- a\n").unwrap(), second);
        let third = both(base, &second, "1\n\nTwo\n").unwrap();
        assert_eq!(third.trim_end(), "1\n\nTwo\n\n- a\n\n## B\n\nb");
        assert_eq!(both(base, &third, "Eins\n\nTwo\n"), None);
        assert_eq!(both(base, &third, "Two\n"), None);
    }
}
