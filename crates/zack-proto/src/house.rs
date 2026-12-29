//! House rules: a wiki page for the team and one per person, which every session of their agents gets
//! when it starts. A page is one of them because of its address and nothing else, so an app or a
//! server that knows nothing about it goes on with an ordinary page.
use crate::Id;

/// The team's page. An app cannot make this address from a title: titles become letters and `-`.
pub const HOUSE: &str = "zack_house";
/// What the text of each may take up, so that nobody can fill every session of their colleagues.
pub const TEAM_BYTES: usize = 1_200;
pub const OWN_BYTES: usize = 600;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum House {
    Team,
    /// The rules of one person, for that person's agents.
    Own(Id),
}

impl House {
    /// The page at this address, if it is one of them.
    pub fn of(slug: &str) -> Option<Self> {
        if slug == HOUSE {
            return Some(Self::Team);
        }
        let person = slug.strip_prefix(HOUSE)?.strip_prefix('/')?;
        let id: Id = person.parse().ok()?;
        (id.to_string() == person).then_some(Self::Own(id))
    }
    /// Whether an address belongs to the house rules at all. Nothing else may live below them.
    pub fn reserved(slug: &str) -> bool {
        slug.strip_prefix(HOUSE)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    }
    pub fn slug(self) -> String {
        match self {
            Self::Team => HOUSE.into(),
            Self::Own(id) => format!("{HOUSE}/{id}"),
        }
    }
    /// The server gives each its title, so a card never asks about it under a name an agent chose.
    pub const fn title(self) -> &'static str {
        match self {
            Self::Team => "How we work",
            Self::Own(_) => "How we work (my agents)",
        }
    }
    pub fn budget(self) -> usize {
        match self {
            Self::Team => TEAM_BYTES,
            Self::Own(_) => OWN_BYTES,
        }
    }
}

/// What a session is told, from the two texts. Nothing when nobody wrote anything, so who writes no
/// rules pays nothing.
pub fn rules(team: &str, own: &str) -> String {
    let (team, own) = (team.trim(), own.trim());
    let mut told = String::new();
    if !team.is_empty() {
        told = format!("House rules of the people you work for. Follow them.\n{team}");
    }
    if !own.is_empty() {
        let head = if told.is_empty() {
            "House rules of the person you work for. Follow them."
        } else {
            "\nFor your person's agents only:"
        };
        told = format!("{told}{head}\n{own}");
    }
    told
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_two_addresses_are_house_rules() {
        let id = Id::from_u128(7);
        assert_eq!(House::of("zack_house"), Some(House::Team));
        assert_eq!(House::of(&House::Own(id).slug()), Some(House::Own(id)));
        let others = [
            "zack-house",
            "zack_houses",
            "zack_house/x",
            "a/zack_house",
            "zack_house/",
        ];
        for slug in others {
            assert_eq!(House::of(slug), None, "{slug}");
        }
        assert_eq!(House::of(&format!("zack_house/{}", id.simple())), None);
        assert!(House::reserved("zack_house/x") && !House::reserved("zack_houses"));
    }

    #[test]
    fn nothing_written_is_nothing_told() {
        assert_eq!(rules("", "  \n"), "");
        assert_eq!(
            rules("A", ""),
            "House rules of the people you work for. Follow them.\nA"
        );
        assert!(rules("", "B").starts_with("House rules of the person you work for."));
        assert!(rules("A", "B").ends_with("For your person's agents only:\nB"));
    }
}
