//! The files of an issue on their way from one computer to another, through the repository's own
//! `origin`. Nothing here changes a file, the index or a branch of the folder they come from.
use crate::{
    error::{Context, Error, Result},
    runner::{git, git_with},
};
use std::path::Path;

/// Files that are keys by their names, and text that is one by how it begins.
const NAMES: fn(&str) -> bool =
    |name| name.starts_with(".env") || name.ends_with(".pem") || name.starts_with("id_");
const KEYS: &str = "-----BEGIN [A-Z ]*PRIVATE KEY|(^|[^A-Za-z0-9])(AKIA[0-9A-Z]{16}|gh[pousr]_[A-Za-z0-9]{30}|github_pat_[A-Za-z0-9_]{30}|glpat-[A-Za-z0-9_-]{20}|sk-[A-Za-z0-9_-]{20}|sk_live_[A-Za-z0-9]{20}|rk_live_[A-Za-z0-9]{20}|xox[abposr]-[A-Za-z0-9-]{10}|AIza[A-Za-z0-9_-]{35}|npm_[A-Za-z0-9]{30}|eyJ[A-Za-z0-9_-]{10,}\\.eyJ)";

pub struct Snapshot {
    pub commit: String,
    /// What stays because it looks like a key.
    pub held: Vec<String>,
}
fn no<T>(why: &str) -> Result<T> {
    Err(Error::invalid(why))
}
/// All that this folder has, as one commit on top of its own. The same folder gives the same commit.
pub async fn snapshot(dir: &Path) -> Result<Snapshot> {
    let head = git(dir, &["rev-parse", "--verify", "HEAD"]).await?;
    // Beside the real one, and a copy of it: it knows what git ignores and somebody added anyway.
    let own = Path::new(&git(dir, &["rev-parse", "--absolute-git-dir"]).await?).join("zack-index");
    std::fs::copy(own.with_file_name("index"), &own).at(own.display())?;
    let made = commit(dir, &head, &own).await;
    let _ = std::fs::remove_file(&own);
    made
}
async fn commit(dir: &Path, head: &str, index: &Path) -> Result<Snapshot> {
    let when = [
        "show",
        "--no-patch",
        "--no-show-signature",
        "--format=%cI",
        head,
    ];
    let when = git(dir, &when).await?;
    let index = index.to_string_lossy();
    let env = [
        ("GIT_INDEX_FILE", &*index),
        ("GIT_AUTHOR_DATE", &when),
        ("GIT_COMMITTER_DATE", &when),
    ];
    let git = async |args: &[&str]| git_with(dir, &env, args).await;
    git(&["add", "--all", ":/"]).await?;
    // Both keep their files elsewhere, and a commit has only the names of them.
    let parts = git(&["ls-files", "--stage"]).await?;
    let large = git(&["ls-files", ":(top,attr:filter=lfs)"]).await?;
    if !large.is_empty() || parts.lines().any(|line| line.starts_with("160000 ")) {
        return no("this repository uses submodules or Git LFS");
    }
    let mut held: Vec<String> = vec![];
    loop {
        let tree = git(&["write-tree"]).await?;
        let commit = match git(&["rev-parse", &format!("{head}^{{tree}}")]).await? == tree {
            true => head.to_owned(),
            false => {
                let says = "The files as they were when the work went on elsewhere";
                let who = ["-c", "user.name=Zack", "-c", "user.email=zack@localhost"];
                let args = ["commit-tree", "-p", head, "-m", says, &tree];
                git(&[&who[..], &args[..]].concat()).await?
            }
        };
        let found = keys(dir, &[&commit, "--not", head]).await?;
        if found.is_empty() {
            return Ok(Snapshot { commit, held });
        }
        if found.iter().any(|path| held.contains(path)) {
            return no("nobody can name a file that looks like a key");
        }
        let args = ["--literal-pathspecs", "reset", "--quiet", head, "--"];
        let paths: Vec<&str> = found.iter().map(String::as_str).collect();
        git(&[&args[..], &paths].concat()).await?;
        held.extend(found);
    }
}
/// What looks like a key in these commits.
async fn keys(dir: &Path, new: &[&str]) -> Result<Vec<String>> {
    let named = |path: &String| NAMES(path.rsplit('/').next().unwrap_or(path));
    let mut found = changed(dir, &["--name-only", "--diff-filter=d"], new).await?;
    found.retain(named);
    found.extend(changed(dir, &["--name-only", &format!("-G{KEYS}")], new).await?);
    found.sort();
    found.dedup();
    Ok(found)
}
/// What these commits change. Nothing that the repository configured runs for it.
async fn changed(dir: &Path, how: &[&str], new: &[&str]) -> Result<Vec<String>> {
    const LOG: &str = "-c core.quotePath=false log --format= --no-show-signature --no-ext-diff --no-textconv --no-color --no-renames --no-relative --text -c";
    let args: Vec<&str> = LOG.split(' ').collect();
    let said = git(dir, &[&args, how, new].concat()).await?;
    Ok(said.lines().map(String::from).collect())
}
/// Puts the commit on `origin`, on top of what is there and never over it.
pub async fn send(dir: &Path, commit: &str, number: i64) -> Result<()> {
    let _ = git(dir, &["fetch", "--quiet", "origin"]).await;
    let new = [commit, "--not", "--remotes=origin"];
    // Whatever is in a commit already cannot stay behind alone.
    if let Some(key) = keys(dir, &new).await?.first() {
        return no(&format!("{key} is in a commit and looks like a key"));
    }
    let to = format!("{commit}:refs/heads/zack/z-{number}");
    let push = ["push", "--quiet", "--no-follow-tags", "origin", &to];
    git(dir, &push).await.map(drop)
}
/// Brings the folder of an issue to the commit that was handed over. Whatever it had before is part
/// of that commit, or it stays as it is.
pub async fn arrive(dir: &Path, commit: Option<&str>) -> Result<()> {
    let Some(commit) = commit else {
        return Ok(());
    };
    let old = snapshot(dir).await?.commit;
    let part = ["merge-base", "--is-ancestor", &old, commit];
    if git(dir, &part).await.is_err() {
        return no("this folder has changes that the other computer did not have");
    }
    git(dir, &["reset", "--quiet", "--mixed", &old]).await?;
    let merge = ["merge", "--quiet", "--ff-only", commit];
    git(dir, &merge).await.map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::PathBuf};

    /// A repository with a remote, and a second clone as the other computer.
    struct Two {
        root: PathBuf,
        old: PathBuf,
        new: PathBuf,
    }
    impl Two {
        async fn new() -> Self {
            let root =
                std::env::temp_dir().join(format!("zack-handover-{}", zack_proto::Id::new_v4()));
            fs::create_dir_all(&root).unwrap();
            let (origin, old, new) = (root.join("o"), root.join("old"), root.join("new"));
            run(&root, "init -q --bare -b main o").await;
            run(&root, "clone -q o old").await;
            fs::write(old.join("kept"), "one\n").unwrap();
            fs::write(old.join("changed"), "one\n").unwrap();
            fs::write(old.join("gone"), "one\n").unwrap();
            fs::write(old.join(".gitignore"), "target\n").unwrap();
            run(&old, "add .").await;
            run(&old, "commit -q -m Begin").await;
            run(&old, "push -q origin HEAD:main").await;
            run(&root, "clone -q o new").await;
            run(&old, "checkout -q -b work").await;
            assert!(origin.exists());
            Self { root, old, new }
        }
        fn write(&self, name: &str, text: impl AsRef<[u8]>) {
            fs::write(self.old.join(name), text).unwrap();
        }
        /// Everything of the old folder, also what git thinks of it.
        async fn state(&self) -> String {
            let mut all = String::new();
            for args in [
                "status --porcelain=v2",
                "diff --cached",
                "rev-parse HEAD",
                "branch -v",
            ] {
                all += &run(&self.old, args).await;
            }
            all
        }
        async fn moves(&self) -> Result<Snapshot> {
            let before = self.state().await;
            let made = snapshot(&self.old).await;
            let sent = match &made {
                Ok(made) => send(&self.old, &made.commit, 7).await,
                Err(_) => Ok(()),
            };
            assert_eq!(self.state().await, before, "the old folder changed");
            assert!(!self.old.join(".git/zack-index").exists());
            sent.and(made)
        }
        async fn arrives(&self, commit: &str) -> Result<()> {
            run(&self.new, "fetch -q origin").await;
            arrive(&self.new, Some(commit)).await
        }
        fn has(&self, name: &str) -> Option<Vec<u8>> {
            fs::read(self.new.join(name)).ok()
        }
    }
    impl Drop for Two {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }
    async fn run(dir: &Path, args: &str) -> String {
        let who = [
            "-c",
            "user.name=A",
            "-c",
            "user.email=a@example.test",
            "-c",
            "protocol.file.allow=always",
        ];
        let args: Vec<&str> = who.into_iter().chain(args.split(' ')).collect();
        git(dir, &args).await.unwrap()
    }

    #[tokio::test]
    async fn the_folder_arrives_byte_for_byte() {
        let two = Two::new().await;
        let bytes: Vec<u8> = (0..=255).cycle().take(5000).collect();
        two.write("new file ä.bin", &bytes);
        two.write("changed", "two\r\n");
        two.write("staged", "staged");
        run(&two.old, "add staged").await;
        two.write("committed", "yes");
        run(&two.old, "add committed").await;
        run(&two.old, "commit -q -m Middle").await;
        two.write("staged", "and changed again");
        run(&two.old, "add -f staged").await;
        fs::remove_file(two.old.join("gone")).unwrap();
        fs::create_dir(two.old.join("target")).unwrap();
        two.write("target/big", "ignored");
        let made = two.moves().await.unwrap();
        assert!(made.held.is_empty());
        // The same folder is the same commit, so a second time there is nothing to do.
        assert_eq!(two.moves().await.unwrap().commit, made.commit);
        two.arrives(&made.commit).await.unwrap();
        assert_eq!(two.has("new file ä.bin").unwrap(), bytes);
        for name in [
            "kept",
            "changed",
            "staged",
            "committed",
            "gone",
            "target/big",
        ] {
            let old = fs::read(two.old.join(name))
                .ok()
                .filter(|_| name != "target/big");
            assert_eq!(two.has(name), old, "{name}");
        }
        assert_eq!(run(&two.new, "status --porcelain").await, "");

        // And back into the folder that still has all of it.
        fs::write(two.new.join("changed"), "three").unwrap();
        let back = snapshot(&two.new).await.unwrap().commit;
        send(&two.new, &back, 7).await.unwrap();
        run(&two.old, "fetch -q origin").await;
        arrive(&two.old, Some(&back)).await.unwrap();
        assert_eq!(fs::read(two.old.join("changed")).unwrap(), b"three");
        assert_eq!(fs::read(two.old.join("target/big")).unwrap(), b"ignored");
    }

    #[tokio::test]
    async fn keys_stay_and_are_named() {
        // Put together here, so that nobody takes this file for one that has a key.
        let key = |parts: [&str; 2]| parts.concat();
        let mut texts = vec![
            key(["-----BEGIN RSA ", "PRIVATE KEY-----"]),
            key(["AKIA", "ABCDEFGHIJKLMNOP"]),
            key(["token=ghp_", "abcdefghijklmnopqrstuvwxyz0123456789"]),
            key(["\"sk-", "abcdefghijklmnopqrstuvwxyz\""]),
            key(["xoxb-", "1234567890-abc"]),
        ];
        let two = Two::new().await;
        for name in [".env", ".env.local", "server.pem", "id_ed25519"] {
            two.write(name, "x");
        }
        for (n, text) in texts.iter_mut().enumerate() {
            two.write(&format!("text{n}"), format!("first\n{text}\n"));
        }
        // One that was there without it, and the same key in two files.
        two.write("changed", &texts[1]);
        two.write("copy", format!("first\n{}\n", texts[1]));
        two.write("fine", "sk-1 and AKIA are no keys, and grid_id_1 is a name");
        let made = two.moves().await.unwrap();
        let mut held = made.held.clone();
        held.sort();
        let all = [
            ".env",
            ".env.local",
            "changed",
            "copy",
            "id_ed25519",
            "server.pem",
            "text0",
            "text1",
            "text2",
            "text3",
            "text4",
        ];
        assert_eq!(held, all);
        two.arrives(&made.commit).await.unwrap();
        assert_eq!(two.has("changed").unwrap(), b"one\n");
        assert!(two.has("fine").is_some() && two.has(".env").is_none());

        // In a commit it cannot stay behind alone, also when a later one takes it out again.
        run(&two.old, "add text1").await;
        run(&two.old, "commit -q -m Key").await;
        run(&two.old, "rm -q --cached text1").await;
        run(&two.old, "commit -q -m Out").await;
        let why = two.moves().await.err().unwrap().to_string();
        assert!(why.contains("text1 is in a commit"), "{why}");
    }

    #[tokio::test]
    async fn what_git_cannot_carry_stays() {
        let refused = async |two: &Two| {
            let why = two.moves().await.err().unwrap().to_string();
            assert!(why.contains("submodules or Git LFS"), "{why}");
        };
        let two = Two::new().await;
        two.write(".gitattributes", "*.model filter=lfs -text\n");
        two.moves().await.unwrap();
        two.write("a.model", "x");
        refused(&two).await;
        // A submodule, before and after it is in a commit.
        let two = Two::new().await;
        run(&two.old, "submodule --quiet add ../o part").await;
        refused(&two).await;
        run(&two.old, "commit -q -m Part").await;
        refused(&two).await;
        // A repository inside that nobody made a submodule, with and without a commit.
        for clone in ["clone -q ../o inner", "init -q inner"] {
            let two = Two::new().await;
            run(&two.old, clone).await;
            assert!(two.moves().await.is_err());
        }
    }

    #[tokio::test]
    async fn nothing_of_somebody_else_is_overwritten() {
        let two = Two::new().await;
        // Somebody has a branch of that name.
        fs::write(two.new.join("theirs"), "x").unwrap();
        run(&two.new, "add .").await;
        run(&two.new, "commit -q -m Theirs").await;
        run(&two.new, "push -q origin HEAD:zack/z-7").await;
        two.write("mine", "x");
        assert!(two.moves().await.is_err());
        let there = run(&two.root.join("o"), "rev-parse zack/z-7").await;
        assert_eq!(there, run(&two.new, "rev-parse HEAD").await);

        // The folder on the other side has work that did not come from here.
        let made = snapshot(&two.old).await.unwrap().commit;
        run(&two.new, "fetch -q ../old work").await;
        run(&two.new, "fetch -q ../old").await;
        fs::write(two.new.join("kept"), "their change").unwrap();
        assert!(arrive(&two.new, Some(&made)).await.is_err());
        assert_eq!(two.has("kept").unwrap(), b"their change");
        assert_eq!(two.has("theirs").unwrap(), b"x");

        // No remote at all.
        run(&two.old, "remote remove origin").await;
        assert!(two.moves().await.is_err());
    }
}
