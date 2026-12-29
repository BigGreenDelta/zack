//! Who is on this computer now, and what runs for them, in a file that the listener keeps. So a person here sees an
//! agent that works, and ends it also when the listener hangs.
use super::{host::End, trust::Own};
use crate::{
    dir::Dir,
    door::own,
    error::{Error, Result},
    os,
    profile::Store,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};
use zack_proto::Time;

pub const FILE: &str = "road-here.json";
/// How long a program that is told to end has for what it started itself.
const TOLD: Duration = Duration::from_millis(500);

/// One program with all that it started.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Group {
    pub pid: u32,
    /// Tells it apart from a later process of the same number.
    pub born: Option<String>,
    pub terminal: Option<PathBuf>,
}
impl Group {
    fn lives(&self) -> bool {
        self.born.is_some() && os::session_of(self.pid) == self.born
    }
    pub fn end(&self, hard: bool) {
        os::end_session(
            self.pid,
            self.born.as_deref(),
            self.terminal.as_deref(),
            hard,
        );
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Visitor {
    /// The computer it comes from.
    pub name: String,
    pub agent: bool,
    pub since: Time,
    groups: Vec<Group>,
}
#[derive(Default, Serialize, Deserialize)]
struct File {
    listener: Option<Group>,
    visitors: BTreeMap<u64, Visitor>,
}
fn read(dir: &Dir) -> File {
    let bytes = dir.read_private(FILE).ok();
    bytes
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// The list of the listener.
pub struct Here {
    dir: Dir,
    all: Mutex<BTreeMap<u64, Visitor>>,
}
impl Here {
    pub fn new(dir: Dir) -> Arc<Self> {
        let all = Mutex::default();
        let here = Self { dir, all };
        // What a listener left that was killed. Without its line everything of it ended.
        here.change(|_| ());
        Arc::new(here)
    }
    fn change(&self, change: impl FnOnce(&mut BTreeMap<u64, Visitor>)) {
        let mut all = self.all.lock().unwrap_or_else(PoisonError::into_inner);
        change(&mut all);
        let pid = std::process::id();
        let listener = Some(Group {
            pid,
            born: os::session_of(pid),
            terminal: None,
        });
        let file = File {
            listener,
            visitors: all.clone(),
        };
        let done = serde_json::to_vec(&file).map(|bytes| own::write(&self.dir, FILE, &bytes));
        if !matches!(done, Ok(Ok(_))) {
            eprintln!("Computers: {FILE} cannot be written.");
        }
    }
    pub fn came(self: &Arc<Self>, id: u64, name: String, agent: bool, since: Time) -> Guest {
        let visitor = Visitor {
            name,
            agent,
            since,
            groups: vec![],
        };
        self.change(|all| drop(all.insert(id, visitor)));
        Guest {
            here: self.clone(),
            id,
        }
    }
}
/// Hears all that runs for a visitor whenever more begins.
pub type Tell = Arc<dyn Fn(&[End]) + Send + Sync>;
/// One visitor, until this is dropped.
pub struct Guest {
    here: Arc<Here>,
    id: u64,
}
impl Guest {
    /// Takes down what runs for it.
    pub fn tell(&self) -> Tell {
        let (here, id) = (self.here.clone(), self.id);
        Arc::new(move |all| {
            here.change(|visitors| {
                if let Some(visitor) = visitors.get_mut(&id) {
                    visitor.groups = all.iter().map(End::group).collect();
                }
            });
        })
    }
}
impl Drop for Guest {
    fn drop(&mut self) {
        self.here.change(|all| drop(all.remove(&self.id)));
    }
}

/// Whoever is here, as long as the listener that wrote it lives.
pub fn visitors(dir: &Dir) -> Vec<Visitor> {
    let file = read(dir);
    match file.listener.is_some_and(|listener| listener.lives()) {
        true => file.visitors.into_values().collect(),
        false => vec![],
    }
}
/// The agents that work here now, by every profile of this user.
pub fn agents(store: &Store) -> Result<Value> {
    let mut all = vec![];
    for id in store.list()? {
        let here = store.profile_dir(&id).map(|dir| visitors(&dir));
        let agents = here.unwrap_or_default().into_iter().filter(|v| v.agent);
        all.extend(agents.map(|v| json!({"profile":id,"name":v.name,"since":v.since})));
    }
    Ok(json!(all))
}
/// Shuts this computer without its listener, which hangs: for good on the disk first, then the listener, then all that
/// runs for a visitor. `agents`: only they may not come any more. The listener is lost all the same, and with it every
/// visit.
pub async fn shut(dir: &Dir, agents: bool) -> Result<()> {
    let mut own = Own::load(dir)?.ok_or_else(|| Error::invalid("Nobody can come here."))?;
    match agents {
        true => (own.agents_allowed, own.agents_opened) = (false, false),
        false => (own.closed, own.opened) = (true, false),
    }
    own.save(dir)?;
    let File { listener, visitors } = read(dir);
    let listener = listener.filter(Group::lives);
    let hung = listener.is_some();
    if let Some(listener) = listener {
        os::end_one(listener.pid, listener.born.as_deref());
    }
    let groups = visitors.into_values().flat_map(|v| v.groups);
    // Without its listener the file may be from before a restart of the computer.
    let groups: Vec<Group> = groups.filter(|group| hung || group.lives()).collect();
    // `zack hands` ends what it started in sessions of their own.
    groups.iter().for_each(|group| group.end(false));
    tokio::time::sleep(TOLD).await;
    groups.iter().for_each(|group| group.end(true));
    Ok(())
}
/// Whether the disk says so already, and nobody is here whom that keeps out.
pub fn is_shut(dir: &Dir, agents: bool) -> bool {
    let own = Own::load(dir).ok().flatten();
    let said = own.is_some_and(|own| own.closed || agents && !own.agents_allowed);
    said && !visitors(dir).iter().any(|v| v.agent || !agents)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::road::trust::new_secret;
    use std::{os::unix::fs::PermissionsExt, process::Command};
    use zack_proto::Id;

    /// The listener answers nobody any more. A person here ends what runs for an agent all the same, and it stays out.
    #[tokio::test]
    async fn a_listener_that_hangs_is_ended_with_all_that_it_runs() {
        let at = std::env::temp_dir().join(format!("zack-here-{}", Id::new_v4()));
        std::fs::create_dir(&at).unwrap();
        std::fs::set_permissions(&at, PermissionsExt::from_mode(0o700)).unwrap();
        let store = Store::open(at.join("zack")).unwrap();
        let dir = store.home().clone();
        let mut own = Own::new(&new_secret(), Id::nil(), String::new());
        own.agents_allowed = true;
        own.save(&dir).unwrap();
        let sleeps = || {
            let child = os::own_session(Command::new("sleep").arg("60")).spawn();
            let child = child.unwrap();
            let (pid, terminal) = (child.id(), None);
            let born = os::session_of(pid);
            let group = Group {
                pid,
                born,
                terminal,
            };
            (child, group)
        };
        let [
            (mut listener, hung),
            (mut work, group),
            (mut other, foreign),
        ] = [(); 3].map(|()| sleeps());
        let visitor = Visitor {
            name: "web-1".into(),
            agent: true,
            since: crate::now(),
            // Somebody else has the number of the second one by now.
            groups: vec![
                group,
                Group {
                    born: Some("1 1".into()),
                    ..foreign
                },
            ],
        };
        let file = File {
            listener: Some(hung),
            visitors: [(1, visitor)].into(),
        };
        own::write(&dir, FILE, &serde_json::to_vec(&file).unwrap()).unwrap();
        assert!(!is_shut(&dir, true));
        shut(&dir, true).await.unwrap();
        for ended in [&mut listener, &mut work] {
            assert!(!ended.wait().unwrap().success());
        }
        assert!(other.try_wait().unwrap().is_none(), "another process");
        other.kill().unwrap();
        other.wait().unwrap();
        assert!(is_shut(&dir, true) && !is_shut(&dir, false));
        assert!(!Own::load(&dir).unwrap().unwrap().agents_allowed);
        std::fs::remove_dir_all(at).unwrap();
    }
}
