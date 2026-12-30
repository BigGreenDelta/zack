//! The page tree belongs to the workspace. Each page has its own editor.
use super::*;
use std::path::PathBuf;

#[derive(Default)]
pub(crate) struct Tree {
    file: Option<PathBuf>,
    open: HashSet<String>,
    way: Vec<String>,
}

impl Tree {
    // Beside the replica, whose name already includes server, workspace and person.
    pub fn read(file: Option<PathBuf>) -> Self {
        let open = file
            .as_ref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            file,
            open,
            way: vec![],
        }
    }

    fn save(&self) {
        if let Some(file) = &self.file
            && let Ok(bytes) = serde_json::to_vec(&self.open)
        {
            let _ = std::fs::write(file, bytes);
        }
    }

    pub fn retain(&mut self, db: &Db) {
        let keys: HashSet<_> = db.pages.iter().map(|p| p.key()).collect();
        let n = self.open.len();
        self.open.retain(|key| keys.contains(key.as_str()));
        if self.open.len() != n {
            self.save();
        }
    }

    pub fn rename(&mut self, from: &str, to: &str) {
        if self.open.remove(from) {
            self.open.insert(to.into());
        }
    }

    pub fn expanded(&self, page: &Page) -> bool {
        self.open.contains(page.key())
    }

    pub fn set(&mut self, key: &str, open: bool) {
        let changed = if open {
            self.open.insert(key.to_owned())
        } else {
            self.open.remove(key)
        };
        if changed {
            self.save();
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
            let n = self.open.len();
            let branch = db.pages.iter().any(|p| p.parent.as_deref() == Some(page));
            self.open
                .extend(way.iter().skip(usize::from(!branch)).cloned());
            if self.open.len() != n {
                self.save();
            }
            self.way = way;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_branches_still_here_return_on_restart() {
        let file = std::env::temp_dir().join(format!("zack-tree-{}", uuid::Uuid::new_v4()));
        let mut tree = Tree::read(Some(file.clone()));
        tree.set("payments", true);
        tree.set("gone", true);
        let mut tree = Tree::read(Some(file.clone()));
        tree.retain(&demo::db());
        let tree = Tree::read(Some(file.clone()));
        assert_eq!(tree.open, HashSet::from(["payments".into()]));
        std::fs::remove_file(file).unwrap();
    }
}
