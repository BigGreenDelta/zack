//! The parts of Zack that a company can switch off. Everything asks here what belongs to which part,
//! so the window, Cmd K, the search and what agents are told never disagree.
use crate::{EntityKind, OpsInput, SearchInput};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Part {
    Contacts,
    Time,
    Wiki,
    Cycles,
    Services,
}
impl Part {
    pub const ALL: [Self; 5] = [
        Self::Contacts,
        Self::Time,
        Self::Wiki,
        Self::Cycles,
        Self::Services,
    ];
    /// Its name on the wire and in the database.
    pub fn name(self) -> &'static str {
        match self {
            Self::Contacts => "contacts",
            Self::Time => "time",
            Self::Wiki => "wiki",
            Self::Cycles => "cycles",
            Self::Services => "services",
        }
    }
    /// `None` for a part of a newer server.
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|part| part.name() == name)
    }
    /// The part an operation belongs to. Everything else is always there.
    pub fn of(op: &str) -> Option<Self> {
        Some(match op.split_once('.')?.0 {
            "contact" | "note" => Self::Contacts,
            "time" => Self::Time,
            "page" | "fact" => Self::Wiki,
            "cycle" => Self::Cycles,
            "tool" => Self::Services,
            _ => return None,
        })
    }
    fn holds(self, kind: EntityKind) -> bool {
        match self {
            Self::Contacts => kind == EntityKind::Contact,
            Self::Wiki => matches!(kind, EntityKind::Page | EntityKind::Fact),
            Self::Time | Self::Cycles | Self::Services => false,
        }
    }
}
pub fn known(names: &[String]) -> Vec<Part> {
    names.iter().filter_map(|name| Part::parse(name)).collect()
}

/// Leaves out what belongs to a hidden part. `false`: nothing is left to look for.
pub fn narrow(search: &mut SearchInput, off: &[Part]) -> bool {
    use EntityKind::*;
    let hidden = |kind: &EntityKind| off.iter().any(|part| part.holds(*kind));
    let asked = search.kinds.clone().filter(|kinds| !kinds.is_empty());
    let all = || vec![Issue, Project, Page, Fact, Actor, Comment, Contact];
    let mut kinds = asked.unwrap_or_else(all);
    if !kinds.iter().any(hidden) {
        return true;
    }
    kinds.retain(|kind| !hidden(kind));
    let left = !kinds.is_empty();
    search.kinds = Some(kinds);
    left
}
/// Whether the list of operations names this one. Who asks for one by its name still gets it.
pub fn lists(input: &OpsInput, op: &str, off: &[Part]) -> bool {
    input.name.is_some() || Part::of(op).is_none_or(|part| !off.contains(&part))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_leads_back_to_its_part() {
        for part in Part::ALL {
            assert_eq!(Part::parse(part.name()), Some(part));
        }
        assert_eq!(known(&["wiki".into(), "later".into()]), [Part::Wiki]);
    }

    #[test]
    fn a_hidden_part_is_not_searched() {
        let mut all: SearchInput = serde_json::from_str(r#"{"query":"x"}"#).unwrap();
        assert!(narrow(&mut all, &[]) && all.kinds.is_none());
        assert!(narrow(&mut all, &[Part::Time]) && all.kinds.is_none());
        assert!(narrow(&mut all, &[Part::Wiki]));
        let kinds = all.kinds.clone().unwrap();
        assert!(kinds.contains(&EntityKind::Issue) && !kinds.contains(&EntityKind::Page));
        let mut pages: SearchInput =
            serde_json::from_str(r#"{"query":"x","kinds":["page"]}"#).unwrap();
        assert!(!narrow(&mut pages, &[Part::Wiki]));
    }

    #[test]
    fn a_hidden_part_is_not_named_to_agents() {
        let names: OpsInput = serde_json::from_str("{}").unwrap();
        let told = crate::ops_for_agents(&names, false, &[Part::Contacts]).unwrap();
        let has = |op: &str| told["names"].as_array().unwrap().iter().any(|n| n == op);
        assert!(!has("contact.save") && !has("note.save") && has("issue.create"));
        let one: OpsInput = serde_json::from_str(r#"{"name":"contact.save"}"#).unwrap();
        assert!(crate::ops_for_agents(&one, false, &[Part::Contacts]).is_some());
    }
}
