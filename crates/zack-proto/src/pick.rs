//! How many options of a question can be the answer. The app, the page in the browser and Slack ask
//! here, so they all say and take the same.

/// At least and at most how many of the options, for a question with several answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pick {
    pub least: usize,
    pub most: usize,
    pub of: usize,
}
/// One or more.
impl Default for Pick {
    fn default() -> Self {
        Self::new(None, None, usize::MAX)
    }
}
impl Pick {
    pub fn new(least: Option<u64>, most: Option<u64>, of: usize) -> Self {
        let number = |n: Option<u64>, or| n.and_then(|n| n.try_into().ok()).unwrap_or(or);
        Self {
            least: number(least, 1),
            most: number(most, of),
            of,
        }
    }
    /// From the body of a request.
    pub fn of(body: &serde_json::Value) -> Self {
        let options = body["options"].as_array().map_or(0, Vec::len);
        Self::new(body["at_least"].as_u64(), body["at_most"].as_u64(), options)
    }
    pub fn takes(self, picked: usize) -> bool {
        (self.least..=self.most).contains(&picked)
    }
    /// What the person has to do.
    pub fn says(self) -> String {
        match (self.least, self.most) {
            (a, b) if a == b => format!("Pick {a}"),
            (1, b) if b >= self.of => "Pick at least one".into(),
            (a, b) if b >= self.of => format!("Pick at least {a}"),
            (1, b) => format!("Pick up to {b}"),
            (a, b) => format!("Pick {a} to {b}"),
        }
    }
}

#[cfg(test)]
#[test]
fn the_words_say_what_is_taken() {
    let says = |least, most| Pick::new(least, most, 4).says();
    assert_eq!(says(None, None), "Pick at least one");
    assert_eq!(says(Some(2), None), "Pick at least 2");
    assert_eq!(says(None, Some(3)), "Pick up to 3");
    assert_eq!(says(Some(2), Some(3)), "Pick 2 to 3");
    assert_eq!(says(Some(2), Some(2)), "Pick 2");
    let two = Pick::new(Some(2), Some(3), 4);
    assert_eq!(
        [1, 2, 3, 4].map(|n| two.takes(n)),
        [false, true, true, false]
    );
}
