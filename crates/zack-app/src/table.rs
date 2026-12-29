//! Rows that can tell what a change did to them, so an undo step keeps those rows and not the whole
//! workspace.
use std::collections::HashMap;
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

/// What a row is called. Never what it shows.
pub trait Row: Clone {
    fn id(&self) -> &str;
    /// Another ID that names it as well, see [`Table::by_id`].
    fn alias(&self) -> Option<String> {
        None
    }
}
impl<T: Row> Row for Arc<T> {
    fn id(&self) -> &str {
        (**self).id()
    }
    fn alias(&self) -> Option<String> {
        (**self).alias()
    }
}

/// Reads like a `Vec`. [`Table::row`], `push`, `insert`, `remove`, `retain` and `extend` note the rows
/// they touch while somebody watches. Every other way to write keeps a copy of all rows of this table.
#[derive(Clone, Debug)]
pub struct Table<T> {
    rows: Vec<T>,
    watch: Option<Past<T>>,
    turn: u64,
    /// Where each row stands. Made when somebody asks, gone with the next change.
    places: OnceLock<Arc<HashMap<String, usize>>>,
}
impl<T: PartialEq> PartialEq for Table<T> {
    fn eq(&self, other: &Self) -> bool {
        (&self.rows, &self.watch) == (&other.rows, &other.watch)
    }
}
/// Something that was worked out from tables, kept until one of them is another one.
#[derive(Debug)]
pub struct Memo<T>(Mutex<Option<(Vec<u64>, Arc<T>)>>);
impl<T> Memo<T> {
    /// What `make` says about tables with these [`Table::turn`]s.
    pub fn get<const N: usize>(&self, of: [u64; N], make: impl FnOnce() -> T) -> Arc<T> {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((from, made)) = &*kept
            && *from == of
        {
            return made.clone();
        }
        let made = Arc::new(make());
        *kept = Some((of.into(), made.clone()));
        made
    }
}
impl<T> Default for Memo<T> {
    fn default() -> Self {
        Self(Mutex::new(None))
    }
}
impl<T> Clone for Memo<T> {
    fn clone(&self) -> Self {
        let kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        Self(Mutex::new(kept.clone()))
    }
}
/// A number that no table had before.
fn turn() -> u64 {
    static TURN: AtomicU64 = AtomicU64::new(1);
    TURN.fetch_add(1, Ordering::Relaxed)
}
impl<T> Table<T> {
    /// The same number means the same rows. It is another one after every change, so whoever sorts or
    /// filters a long table does it once for each number.
    pub fn turn(&self) -> u64 {
        self.turn
    }
    fn touched(&mut self) {
        self.turn = turn();
        self.places.take();
    }
}
impl<T: Row> Table<T> {
    /// The row with this ID, or with this alias. As fast in a long table as in a short one.
    pub fn by_id(&self, id: &str) -> Option<&T> {
        let places = self.places.get_or_init(|| {
            let mut places = HashMap::with_capacity(self.rows.len());
            // The first of two rows with one ID counts, as in every other look at a table.
            for (n, row) in self.rows.iter().enumerate().rev() {
                places.extend(row.alias().map(|id| (id, n)));
                places.insert(row.id().to_owned(), n);
            }
            places.into()
        });
        self.rows.get(*places.get(id)?)
    }
}
impl<T> Table<Arc<T>> {
    /// Keeps the number of a table that holds the very same rows.
    pub fn follow(&mut self, old: &Self) {
        let same = |(a, b): (&Arc<T>, &Arc<T>)| Arc::ptr_eq(a, b);
        if self.rows.len() == old.rows.len() && self.rows.iter().zip(&old.rows).all(same) {
            (self.turn, self.places) = (old.turn, old.places.clone());
        }
    }
}
/// The rows a change touched, as they were before.
#[derive(Clone, Debug, PartialEq)]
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
impl Marks {
    /// This change and the one right after it, taken back as one. `rows` holds the old rows of this
    /// change, and gets those of the other.
    pub fn then<T: Row>(&mut self, rows: &mut Table<T>, later: &mut Table<T>, next: Marks) {
        if self.whole {
            return;
        }
        if next.whole {
            // Its rows are all there were between the two. What was before the first is worked out.
            later.rewind(Past {
                marks: std::mem::take(self),
                rows: std::mem::take(&mut **rows),
            });
            std::mem::swap(rows, later);
            self.whole = true;
            return;
        }
        for row in later.iter() {
            if !rows.iter().any(|r| r.id() == row.id()) {
                rows.push(row.clone());
            }
        }
        self.list.extend(next.list);
    }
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
        if past.marks.whole || !past.marks.list.is_empty() {
            self.touched();
        }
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

    /// The first row that `is` it, to change it.
    pub fn row(&mut self, is: impl Fn(&T) -> bool) -> Option<&mut T> {
        let at = self.rows.iter().position(is)?;
        self.was(at);
        self.touched();
        self.rows.get_mut(at)
    }
    pub fn push(&mut self, row: T) {
        self.insert(self.rows.len(), row);
    }
    pub fn insert(&mut self, at: usize, row: T) {
        self.added(row.id());
        self.touched();
        self.rows.insert(at, row);
    }
    pub fn remove(&mut self, at: usize) -> T {
        self.was(at);
        self.touched();
        self.rows.remove(at)
    }
    pub fn retain(&mut self, keep: impl Fn(&T) -> bool) {
        self.touched();
        if self.watch.is_none() {
            return self.rows.retain(keep);
        }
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
impl<T> FromIterator<T> for Table<T> {
    fn from_iter<I: IntoIterator<Item = T>>(rows: I) -> Self {
        Vec::from_iter(rows).into()
    }
}
impl<T> From<Vec<T>> for Table<T> {
    fn from(rows: Vec<T>) -> Self {
        Self {
            rows,
            watch: None,
            turn: turn(),
            places: OnceLock::new(),
        }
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
        self.touched();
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
            ("change", |t| t.row(|r| r.0 == "r3").unwrap().1 = 9, 1),
            (
                "change twice",
                |t| {
                    t.row(|r| r.0 == "r3").unwrap().1 = 9;
                    t.row(|r| r.0 == "r3").unwrap().1 = 10;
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
                    t.row(|r| r.0 == "new").unwrap().1 = 5;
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
                    t.row(|r| r.0 == "r7").unwrap().1 = 1;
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
    fn a_row_is_found_by_its_id_after_every_change() {
        let mut t = table(100);
        let first = t.turn();
        assert_eq!(t.by_id("r42").map(|r| r.1), Some(42));
        assert_eq!((t.by_id("nobody"), t.turn()), (None, first));
        t.remove(3);
        assert_eq!(t.by_id("r42").map(|r| r.1), Some(42));
        assert_ne!(t.turn(), first);
        t.insert(0, R("new".into(), 7));
        t.row(|r| r.0 == "r42").unwrap().1 = 9;
        assert_eq!(t.by_id("r42").map(|r| r.1), Some(9));
        assert_eq!(t.by_id("new").map(|r| r.1), Some(7));
        t.sort_by_key(|r| r.1);
        t.retain(|r| r.0 != "new");
        assert_eq!(
            (t.by_id("new"), t.by_id("r5").map(|r| r.1)),
            (None, Some(5))
        );

        let rows: Vec<_> = (0..3).map(|n| Arc::new(R(format!("r{n}"), n))).collect();
        let old = Table::from(rows.clone());
        let mut same = Table::from(rows.clone());
        same.follow(&old);
        assert_eq!(same.turn(), old.turn());
        let mut other = Table::from(rows[1..].to_vec());
        other.follow(&old);
        assert_ne!(other.turn(), old.turn());
    }

    #[test]
    fn what_came_in_since_stays() {
        let mut t = table(5);
        t.watch();
        t.row(|r| r.0 == "r1").unwrap().1 = 9;
        t.remove(3);
        let mut past = t.past();
        t.push(R("later".into(), 7));
        t.row(|r| r.0 == "r4").unwrap().1 = 8;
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
