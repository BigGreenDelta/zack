//! What a computer asks beside its sign-in, on the page where a person approves it: which places
//! of the agent clients there get Zack. Only names come from the computer. The page has the words.
use serde::{Deserialize, Serialize};

/// More than this many are not asked about.
pub const MOST: usize = 30;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offers {
    /// T3 Code is there. Whether its line is ticked from the start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub t3: Option<bool>,
    /// The further accounts of agent clients.
    #[serde(default)]
    pub accounts: Vec<String>,
    /// Which of them the person left out before. Their lines are not ticked from the start.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left_out: Vec<usize>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chosen {
    pub t3: bool,
    /// Which of the accounts, by their place in the list.
    pub accounts: Vec<usize>,
}
impl Offers {
    pub fn is_empty(&self) -> bool {
        self.t3.is_none() && self.accounts.is_empty()
    }
    /// What these ticks mean. The first box is T3 Code, also when the page does not show it.
    pub fn pick(&self, ticks: &[usize]) -> Chosen {
        let accounts = 0..self.accounts.len();
        Chosen {
            t3: self.t3.is_some() && ticks.contains(&0),
            accounts: accounts.filter(|n| ticks.contains(&(n + 1))).collect(),
        }
    }
}
#[test]
fn a_tick_means_the_line_it_stands_at() {
    let mut offers = Offers {
        t3: Some(true),
        accounts: ["One", "Two"].map(String::from).into(),
        left_out: vec![],
    };
    let chosen = |t3, accounts: &[usize]| Chosen {
        t3,
        accounts: accounts.into(),
    };
    assert_eq!(offers.pick(&[0, 2, 9]), chosen(true, &[1]));
    assert_eq!(offers.pick(&[]), chosen(false, &[]));
    offers.t3 = None;
    assert_eq!(offers.pick(&[0, 1]), chosen(false, &[0]));
}
