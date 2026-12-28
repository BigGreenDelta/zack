//! Rows that can tell what a change did to them, so an undo step keeps those rows and not the whole
//! workspace.
use std::ops::{Deref, DerefMut};

/// What a row is called. Never what it shows.
pub trait Row: Clone {
    fn id(&self) -> &str;
}

/// Reads like a `Vec`. [`Table::row`], `push`, `insert`, `remove`, `retain` and `extend` note the rows
/// they touch while somebody watches. Every other way to write keeps a copy of all rows of this table.
#[derive(Debug)]
pub struct Table<T> {
    rows: Vec<T>,
    watch: Option<Past<T>>,
}
/// The rows a change touched, as they were before.
#[derive(Debug)]
pub struct Past<T> {
    pub marks: Marks,
    pub rows: Vec<T>,
}
/// Where the old rows stood.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Marks {
    list: Vec<Mark>,
    /// Nobody noted what changed, so these are all the rows there were.
    whole: bool,
}
#[derive(Clone, Debug, PartialEq)]
enum Mark {
    /// Stood at this place, changed or gone since.
    Was(String, usize),
    New(String),
}

impl<T: Row> Table<T> {
    /// Note from here on what changes.
    pub fn watch(&mut self) {
        self.watch = Some(Past::default());
    }
    /// What has changed since [`Table::watch`].
    pub fn past(&mut self) -> Past<T> {
        self.watch.take().unwrap_or_default()
    }
    /// Put the touched rows back. Everything else stays as it is now.
    pub fn rewind(&mut self, past: Past<T>) {
        if past.marks.whole {
            self.rows = past.rows;
            return;
        }
        for mark in past.marks.list.iter().rev() {
            let (Mark::Was(id, _) | Mark::New(id)) = mark;
            if let Some(now) = self.rows.iter().position(|r| r.id() == id) {
                self.rows.remove(now);
            }
            // An old row that is gone from the past was taken back for good.
            if let Mark::Was(_, at) = mark
                && let Some(old) = past.rows.iter().find(|r| r.id() == id)
            {
                self.rows.insert((*at).min(self.rows.len()), old.clone());
            }
        }
    }

    fn was(&mut self, at: usize) {
        let Some(w) = self.watch.as_mut().filter(|w| !w.marks.whole) else {
            return;
        };
        let row = &self.rows[at];
        // Only the first look counts, that is how it was before the change.
        if !w.rows.iter().any(|r| r.id() == row.id()) {
            w.rows.push(row.clone());
        }
        w.marks.list.push(Mark::Was(row.id().into(), at));
    }
    fn added(&mut self, id: &str) {
        if let Some(w) = self.watch.as_mut().filter(|w| !w.marks.whole) {
            w.marks.list.push(Mark::New(id.into()));
        }
    }

    /// Take all rows out.
    pub fn take(&mut self) -> Vec<T> {
        std::mem::take(&mut **self)
    }
    /// The row with this id, to change it.
    pub fn row(&mut self, id: &str) -> Option<&mut T> {
        let at = self.rows.iter().position(|r| r.id() == id)?;
        self.was(at);
        self.rows.get_mut(at)
    }
    pub fn push(&mut self, row: T) {
        self.insert(self.rows.len(), row);
    }
    pub fn insert(&mut self, at: usize, row: T) {
        self.added(row.id());
        self.rows.insert(at, row);
    }
    pub fn remove(&mut self, at: usize) -> T {
        self.was(at);
        self.rows.remove(at)
    }
    pub fn retain(&mut self, keep: impl Fn(&T) -> bool) {
        // From the end, so each place is the one the row goes back to.
        for at in (0..self.rows.len()).rev() {
            if !keep(&self.rows[at]) {
                self.was(at);
                self.rows.remove(at);
            }
        }
    }
    pub fn extend(&mut self, rows: impl IntoIterator<Item = T>) {
        rows.into_iter().for_each(|r| self.push(r));
    }
}

impl<T> Default for Past<T> {
    fn default() -> Self {
        Self {
            marks: Marks::default(),
            rows: vec![],
        }
    }
}
impl<T> Default for Table<T> {
    fn default() -> Self {
        Self::from(vec![])
    }
}
impl<T> From<Vec<T>> for Table<T> {
    fn from(rows: Vec<T>) -> Self {
        Self { rows, watch: None }
    }
}
impl<T> FromIterator<T> for Table<T> {
    fn from_iter<I: IntoIterator<Item = T>>(rows: I) -> Self {
        Self::from(Vec::from_iter(rows))
    }
}
impl<'a, T> IntoIterator for &'a Table<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.rows.iter()
    }
}
impl<'a, T: Row> IntoIterator for &'a mut Table<T> {
    type Item = &'a mut T;
    type IntoIter = std::slice::IterMut<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        (**self).iter_mut()
    }
}
impl<T: Clone> Clone for Table<T> {
    fn clone(&self) -> Self {
        Self::from(self.rows.clone())
    }
}
impl<T: PartialEq> PartialEq for Table<T> {
    fn eq(&self, other: &Self) -> bool {
        self.rows == other.rows
    }
}
impl<T> Deref for Table<T> {
    type Target = Vec<T>;
    fn deref(&self) -> &Vec<T> {
        &self.rows
    }
}
impl<T: Row> DerefMut for Table<T> {
    fn deref_mut(&mut self) -> &mut Vec<T> {
        if let Some(past) = self.watch.take_if(|w| !w.marks.whole) {
            let mut all = Self::from(self.rows.clone());
            all.rewind(past);
            self.watch = Some(Past {
                marks: Marks {
                    list: vec![],
                    whole: true,
                },
                rows: all.rows,
            });
        }
        &mut self.rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Debug, PartialEq)]
    struct R(String, u32);
    impl Row for R {
        fn id(&self) -> &str {
            &self.0
        }
    }
    fn table(n: u32) -> Table<R> {
        (0..n).map(|n| R(format!("r{n}"), n)).collect()
    }

    #[test]
    fn every_way_to_write_can_be_taken_back() {
        type Step = fn(&mut Table<R>);
        let steps: [(&str, Step, usize); 9] = [
            ("change", |t| t.row("r3").unwrap().1 = 9, 1),
            (
                "change twice",
                |t| {
                    t.row("r3").unwrap().1 = 9;
                    t.row("r3").unwrap().1 = 10;
                },
                1,
            ),
            ("push", |t| t.push(R("new".into(), 0)), 0),
            ("insert", |t| t.insert(2, R("new".into(), 0)), 0),
            ("remove", |t| drop(t.remove(4)), 1),
            ("retain", |t| t.retain(|r| r.1 % 3 > 0), 34),
            (
                "add and take away",
                |t| {
                    t.insert(0, R("new".into(), 0));
                    t.row("new").unwrap().1 = 5;
                    t.remove(5);
                    t.remove(0);
                },
                2,
            ),
            (
                "away and back in",
                |t| {
                    let r = t.remove(7);
                    t.push(r);
                    t.row("r7").unwrap().1 = 1;
                },
                1,
            ),
            (
                "any other way",
                |t| {
                    t.remove(1);
                    t.sort_by_key(|r| 100 - r.1);
                },
                100,
            ),
        ];
        for (what, step, kept) in steps {
            let mut t = table(100);
            t.watch();
            step(&mut t);
            assert_ne!(t, table(100), "{what}");
            let past = t.past();
            assert_eq!(past.rows.len(), kept, "{what}");
            t.rewind(past);
            assert_eq!(t, table(100), "{what}");
        }
    }

    #[test]
    fn what_came_in_since_stays() {
        let mut t = table(5);
        t.watch();
        t.row("r1").unwrap().1 = 9;
        t.remove(3);
        let mut past = t.past();
        t.push(R("later".into(), 7));
        t.row("r4").unwrap().1 = 8;
        // Taken back for good, also from the past.
        past.rows.retain(|r| r.0 != "r3");
        t.rewind(past);
        let ids: Vec<_> = t.iter().map(|r| (r.0.as_str(), r.1)).collect();
        assert_eq!(
            ids,
            [("r0", 0), ("r1", 1), ("r2", 2), ("r4", 8), ("later", 7)]
        );
    }
}
