//! Puts a new thing where an old one is. The new one is ready beside the place first. The old one
//! waits there until the new one works, and when anything fails it is back in its place.
use crate::{
    door::{Ours, is_there, shift, take, trash::Seen},
    error::{Context, Error, Result},
    receipt::{Placed, Receipt, State},
    tidy::{entries, is_dir, is_old, name},
};
use std::{
    fs,
    path::{Path, PathBuf},
};

const STAGING: &str = ".zack-new-";
/// An app that nobody needs any more has this name in a folder of `STAGING`. It was looked at
/// before it got the name, and it got it in one step. So whoever stops halfway leaves no half app
/// in its place, and the next run deletes the rest without asking whose it is.
pub const OVER: &str = "over.app";
/// What waits here was put in its place by Zack, so it is deleted in the end.
const OLD: &str = "old";
/// What waits here is on no list, so it goes to the trash.
const KEPT: &str = "kept";

/// A folder beside the place, so on the same disk, that is on the list before it is there.
pub fn staging(receipt: &Receipt, place: &Path) -> Result<PathBuf> {
    let unique = format!("{STAGING}{}", uuid::Uuid::new_v4().simple());
    let staging = place.with_file_name(unique);
    receipt.note(|list| list.unfinished.insert(staging.clone()))?;
    fs::create_dir(&staging).at(staging.display())?;
    Ok(staging)
}
struct Step {
    place: PathBuf,
    staging: PathBuf,
    /// What the place holds since then is new.
    free: bool,
    /// What the list said about the place.
    file: Option<Placed>,
    link: Option<PathBuf>,
}
pub struct Swap<'a> {
    receipt: &'a Receipt<'a>,
    steps: Vec<Step>,
}
impl<'a> Swap<'a> {
    pub fn new(receipt: &'a Receipt<'a>) -> Self {
        let steps = vec![];
        Self { receipt, steps }
    }
    /// Begins with a place. The new thing can be made ready in the folder.
    pub fn begin(&mut self, place: &Path) -> Result<PathBuf> {
        let staging = staging(self.receipt, place)?;
        let list = self.receipt.list();
        self.steps.push(Step {
            place: place.into(),
            staging: staging.clone(),
            free: !is_there(place),
            file: list.files.get(place).cloned(),
            link: list.links.get(place).cloned(),
        });
        Ok(staging)
    }
    /// Frees the place that began last. `old` is what somebody looked at before.
    pub fn aside(&mut self, old: &Seen) -> Result<()> {
        let Some(step) = self.steps.last_mut().filter(|step| !step.free) else {
            return Ok(());
        };
        let ours = self.receipt.state(&old.path) == State::Ours;
        if !ours && !is_old(&old.path) {
            return Err(Error::invalid("somebody changed it just now"));
        }
        let dir = step.staging.join(if ours { OLD } else { KEPT });
        fs::create_dir(&dir).at(dir.display())?;
        old.shift(&dir.join(name(&old.path)))
            .at("it cannot be moved")?;
        step.free = true;
        Ok(())
    }
    /// Everything is as it was before `begin`.
    pub fn undo(self) -> Result<()> {
        for step in self.steps.iter().rev() {
            let place = &step.place;
            if step.free && is_dir(place) {
                let ours = |now: &str| self.receipt.wrote(place, now);
                shift(place, &step.staging.join(OVER), &ours).at(place.display())?;
            } else if step.free {
                self.receipt.remove(place).at(place.display())?;
            }
        }
        finish(self.receipt, &mut |_, _| {})?;
        self.receipt.note(|list| {
            for Step {
                place, file, link, ..
            } in self.steps
            {
                list.files.remove(&place);
                list.links.remove(&place);
                list.files.extend(file.map(|file| (place.clone(), file)));
                list.links.extend(link.map(|link| (place, link)));
            }
        })
    }
}
/// Ends every swap on the list, also one that was stopped. Where the place is empty, the old thing
/// is there again. `trash` gets every other one that is not Zack's to delete, and its place. What it
/// does not take stays, and so does the folder on the list.
pub fn finish(receipt: &Receipt, trash: &mut dyn FnMut(&Seen, &Path)) -> Result<()> {
    let all = receipt.list().unfinished.clone();
    for staging in all.iter().filter(|p| name(p).starts_with(STAGING)) {
        let over = staging.join(OVER);
        for (path, ours) in waiting(staging) {
            let place = staging.with_file_name(name(&path));
            let Ok(old) = Seen::of(&path) else { continue };
            if !is_there(&place) {
                let _ = old.shift(&place);
            } else if !ours {
                trash(&old, &place);
            } else if is_dir(&path) {
                let _ = shift(&path, &over, &|now| receipt.wrote(&place, now));
            } else if let Ok(to) = fs::read_link(&path) {
                let _ = take(&path, Ours::Link(&to));
            } else {
                let _ = take(&path, Ours::File(&|_| true));
            }
        }
        let app = staging.join("Zack.app");
        // The new one never was in its place. Nobody but `ditto` wrote there.
        for rest in [&over, &app] {
            let _ = take(rest, Ours::Tree);
        }
        for dir in [OLD, KEPT] {
            let _ = take(&staging.join(dir), Ours::Empty);
        }
        if let Ok(true) = take(staging, Ours::Empty) {
            receipt.note(|list| list.unfinished.remove(staging))?;
        }
        receipt.settled(&staging.with_file_name("Zack.app"))?;
    }
    Ok(())
}
/// What waits in such a folder, and whether Zack may delete it.
fn waiting(staging: &Path) -> impl Iterator<Item = (PathBuf, bool)> {
    let all = [OLD, KEPT].map(|dir| (entries(&staging.join(dir)), dir == OLD));
    let all = all.into_iter();
    all.flat_map(|(paths, ours)| paths.into_iter().map(move |path| (path, ours)))
}
/// The trash did not take these, and now they are the person's.
pub fn let_go(receipt: &Receipt) -> Result<Vec<PathBuf>> {
    let all = receipt.list().unfinished.clone();
    let mut left = vec![];
    for staging in all.iter().filter(|p| name(p).starts_with(STAGING)) {
        let here: Vec<_> = waiting(staging).filter(|(_, ours)| !ours).collect();
        if !here.is_empty() && !is_there(&staging.join(OVER)) {
            receipt.note(|list| list.unfinished.remove(staging))?;
            left.extend(here.into_iter().map(|(path, _)| path));
        }
    }
    Ok(left)
}
