//! The page tree belongs to the workspace. Each page has its own editor.
use super::*;

#[derive(Default)]
pub(crate) struct Tree {
    open: HashSet<String>,
    way: Vec<String>,
}

impl Tree {
    pub fn expanded(&self, page: &Page) -> bool {
        self.open.contains(page.key())
    }

    pub fn set(&mut self, key: &str, open: bool) {
        if open {
            self.open.insert(key.to_owned());
        } else {
            self.open.remove(key);
        }
    }

    /// Follow a move as well as a link. Receiving the same path again must
    /// leave a branch folded if the person closed it while reading.
    pub fn follow(&mut self, db: &Db, page: &str) {
        let mut way = vec![];
        let mut next = db.page(page);
        while let Some(p) = next {
            if way.iter().any(|key| key == p.key()) {
                break;
            }
            way.push(p.key().to_owned());
            next = p.parent.as_deref().and_then(|id| db.page(id));
        }
        if self.way != way {
            self.open.extend(way.iter().cloned());
            self.way = way;
        }
    }
}
