//! Pictures and files on the open issue: added by dropping, pasting or choosing them, shown small in
//! the panel and large in a window. One that goes with a comment stands in it as a line of Markdown.
use super::*;
use crate::sync::files::{Ask, File, Picture, Source, Told};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use zack_proto::Id;

const PLACE: &str = "/attachments/";

/// A file under an issue.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub file: File,
    /// The server does not have it yet.
    pub sending: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Local {
    /// The issue at the version somebody asked about its files.
    of: Option<Remote>,
    /// By the lasting id of the issue. What was not opened yet has no entry.
    all: HashMap<String, Vec<Item>>,
    /// Go with the comment that is being written, by issue.
    with: HashMap<String, Vec<Id>>,
    /// None while a picture is on its way or when it cannot be shown.
    pictures: HashMap<Id, Option<Picture>>,
    pub failed: bool,
    /// Something is held over the panel.
    pub over: bool,
    /// Asked once whether this one really goes.
    pub sure: Option<Id>,
}

#[derive(Clone, Debug)]
pub enum Do {
    /// `true` when they go with the comment.
    Add(Vec<(String, Source)>, bool),
    Over(bool),
    /// Take it off the comment. It stays on the issue.
    Without(Id),
    Show(Id),
    /// The next picture, or the one before.
    Step(i32),
    Remove(Id),
}

/// A name the server takes: no path and nothing that a disk refuses.
pub fn tidy(name: &str) -> String {
    let bad = |c: char| c.is_control() || r#"/\:*?"<>|"#.contains(c);
    let name: String = name.chars().map(|c| if bad(c) { '-' } else { c }).collect();
    let name = name.trim_start_matches('.');
    // The ending says what it is, so a long name gets shorter before it.
    let (stem, end) = name.rsplit_once('.').unwrap_or((name, ""));
    let stem = &stem[..stem.floor_char_boundary(150)];
    match end {
        "" => stem.into(),
        end => format!("{stem}.{end}"),
    }
}
pub fn on_disk(paths: &[PathBuf]) -> Vec<(String, Source)> {
    let one = |p: &PathBuf| {
        let name = p.file_name()?.to_string_lossy();
        Some((tidy(&name), Source::Disk(p.clone())))
    };
    paths.iter().filter_map(one).collect()
}
/// What a paste holds besides text. A copied file is that file, and not the icon that came with it.
pub fn pasted(c: &rune::ClipboardContent) -> Vec<(String, Source)> {
    if !c.files().is_empty() {
        return on_disk(c.files());
    }
    // Text that was copied from a page may bring a picture of itself.
    let Some(image) = c.image().filter(|_| c.text().trim().is_empty()) else {
        return vec![];
    };
    let name = chrono::Local::now().format("picture-%Y-%m-%d-%H%M%S.png");
    let png: Arc<[u8]> = image.png().into();
    vec![(name.to_string(), Source::Bytes(png))]
}
/// The files that a comment names, and its words without them.
pub fn in_text(text: &str) -> (String, Vec<Id>) {
    let mut ids = vec![];
    let words = text.lines().filter(|l| {
        let id: Option<Id> = l.trim().strip_prefix("![").and_then(|l| {
            let (_, place) = l.strip_suffix(')')?.rsplit_once("](")?;
            place.strip_prefix(PLACE)?.parse().ok()
        });
        ids.extend(id);
        id.is_none()
    });
    let words = words.collect::<Vec<_>>().join("\n");
    (words.trim().into(), ids)
}
/// "1.5" with the point of this language.
pub fn decimal(n: String) -> String {
    n.replace('.', t!("voice.decimal_point"))
}
pub fn size(bytes: u64) -> String {
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => t!("linear-edit.kb", a = bytes / 1_000),
        _ => t!(
            "linear-edit.mb",
            n = decimal(format!("{:.1}", bytes as f64 / 1e6))
        ),
    }
}

impl State {
    fn files_on(&self) -> Option<&Issue> {
        self.db.issue(self.open.as_ref()?)
    }
    /// The files of the open issue, oldest first.
    pub fn files(&self) -> &[Item] {
        let on = self.files_on();
        let all = on.and_then(|i| self.files.all.get(i.lasting()));
        all.map_or(&[], |l| l)
    }
    /// Whether the server has said which files the open issue has.
    pub fn files_known(&self) -> bool {
        let on = self.files_on();
        on.is_some_and(|i| self.files.all.contains_key(i.lasting()))
    }
    /// After news: a picture stays open only while its file is there.
    pub(super) fn files_tidy(&mut self) {
        if matches!(self.ov, Some(Overlay::File(id)) if self.file(id).is_none()) {
            self.ov = None;
        }
    }
    /// What goes with the comment being written.
    pub fn files_with(&self) -> Vec<&Item> {
        let on = self.files_on();
        let with = on.and_then(|i| self.files.with.get(i.lasting()));
        let with = with.into_iter().flatten();
        with.filter_map(|id| self.files().iter().find(|x| x.file.id == *id))
            .collect()
    }
    pub fn file(&self, id: Id) -> Option<&Item> {
        self.files().iter().find(|x| x.file.id == id)
    }
    pub fn picture(&self, id: Id) -> Option<&Picture> {
        self.files.pictures.get(&id)?.as_ref()
    }
    /// Whoever added a file may take it away, and a person also what an agent added.
    pub fn removes(&self, x: &Item) -> bool {
        // In the sample everything is yours.
        if self.live.is_none() {
            return true;
        }
        let by = x.file.by.to_string();
        let who = self.db.who.iter();
        let mut who = who.filter(|w| w.remote.as_ref().is_some_and(|r| r.id == by));
        who.any(|w| w.id == self.db.me || !w.boss.is_empty())
    }

    /// Asks which files the open issue has, once for each of its versions.
    pub(super) fn ask_files(&mut self) {
        let want = self.files_on().filter(|i| !i.draft);
        let want = want.and_then(|i| i.remote.clone());
        let want = want.filter(|r| r.rev != "0");
        if self.files.of == want {
            return;
        }
        let same = |a: &Option<Remote>| a.as_ref().map(|r| r.id.clone());
        if same(&self.files.of) != same(&want) {
            self.files.failed = false;
            self.files.sure = None;
        }
        self.files.of = want;
        self.ask_files_now();
    }
    fn ask_files_now(&mut self) {
        if let (Some(live), Some(r)) = (&self.live, &self.files.of) {
            let issue = r.id.clone();
            live.file(Ask::List { issue });
        }
    }
    /// Something about these issues changed on the server. A file under one gives it no new version.
    pub(super) fn files_changed(&mut self, issues: &[String]) {
        if self
            .files
            .of
            .as_ref()
            .is_some_and(|r| issues.contains(&r.id))
        {
            self.ask_files_now();
        }
    }
    pub(super) fn ask_files_again(&mut self) {
        if self.files.failed {
            self.files.failed = false;
            self.ask_files_now();
        }
    }
    /// The issue with this id on the server, by its lasting id.
    fn filed_under(&self, remote: &str) -> Option<String> {
        let is = |i: &&Arc<Issue>| i.remote.as_ref().is_some_and(|r| r.id == remote);
        Some(self.db.issues.iter().find(is)?.lasting().to_string())
    }
    fn want_pictures(&mut self, of: &str) {
        let Some(live) = &self.live else { return };
        for x in self.files.all.get(of).into_iter().flatten() {
            let id = x.file.id;
            if x.file.is_picture() && !x.sending && !self.files.pictures.contains_key(&id) {
                self.files.pictures.insert(id, None);
                live.file(Ask::Picture { file: id });
            }
        }
    }

    pub(super) fn file_told(&mut self, told: Told) {
        match told {
            Told::List(issue, found) => {
                let here = self.files.of.as_ref().is_some_and(|r| r.id == issue);
                let Some(on) = self.filed_under(&issue) else {
                    return;
                };
                let Some(found) = found else {
                    self.files.failed |= here;
                    return;
                };
                let sent = |file| Item {
                    file,
                    sending: false,
                };
                let mut list: Vec<Item> = found.into_iter().map(sent).collect();
                // What is still on its way stands at the end.
                let old = self.files.all.remove(&on).unwrap_or_default();
                let known: HashSet<Id> = list.iter().map(|x| x.file.id).collect();
                let on_its_way = |x: &Item| x.sending && !known.contains(&x.file.id);
                list.extend(old.into_iter().filter(on_its_way));
                self.files.all.insert(on.clone(), list);
                self.files.failed &= !here;
                self.want_pictures(&on);
            }
            Told::Added(issue, id, sent) => {
                let on = self.filed_under(&issue).unwrap_or_default();
                let kept = self.pad_told(id, sent.is_ok());
                let list = self.files.all.get_mut(&on);
                let at = list.and_then(|l| l.iter_mut().find(|x| x.file.id == id));
                match (sent, at) {
                    (Ok(file), Some(x)) => {
                        *x = Item {
                            file,
                            sending: false,
                        };
                        self.want_pictures(&on);
                    }
                    (Ok(_), None) => {}
                    (Err(why), at) => {
                        let name =
                            at.map_or(t!("linear-edit.the_file").into(), |x| x.file.name.clone());
                        self.forget_file(&on, id);
                        let words = match kept {
                            true => t!("linear-edit.drawing_not_added", why = why),
                            false => t!("linear-edit.was_not_added", name = name, why = why),
                        };
                        self.warn(words, ToastAct::None);
                    }
                }
            }
            Told::Picture(id, found) => {
                self.files.pictures.insert(id, found);
            }
            Told::Saved(Ok(to)) => {
                let name = to.file_name().map(|n| n.to_string_lossy().into_owned());
                self.say(
                    t!("linear-edit.saved", a = name.unwrap_or_default()),
                    ToastAct::None,
                );
            }
            Told::Saved(Err(why)) => self.warn(t!("wiki.not_saved_3", why = why), ToastAct::None),
            Told::Removed(issue, id, gone) => match gone {
                Ok(()) => {
                    let on = self.filed_under(&issue).unwrap_or_default();
                    self.forget_file(&on, id);
                }
                Err(why) => self.warn(t!("linear-edit.not_removed", why = why), ToastAct::None),
            },
        }
    }
    fn forget_file(&mut self, on: &str, id: Id) {
        if let Some(l) = self.files.all.get_mut(on) {
            l.retain(|x| x.file.id != id);
        }
        if let Some(l) = self.files.with.get_mut(on) {
            l.retain(|x| *x != id);
        }
        self.files.pictures.remove(&id);
        if matches!(self.ov, Some(Overlay::File(x)) if x == id) {
            self.ov = None;
        }
    }

    fn add_files(&mut self, new: Vec<(String, Source)>, comment: bool) {
        self.files.over = false;
        let Some(i) = self.files_on() else { return };
        let (on, remote) = (i.lasting().to_string(), i.remote.clone());
        let known = remote.filter(|r| !i.draft && r.rev != "0");
        if self.live.is_some() && known.is_none() {
            let words = t!("linear-edit.the_issue_is_not_on_the");
            return self.warn(words, ToastAct::None);
        }
        let me = self.db.who.iter().find(|w| w.id == self.db.me);
        let me = me.and_then(|w| w.remote.as_ref()?.id.parse().ok());
        for (name, from) in new {
            let id = Id::new_v4();
            let mut file = File {
                id,
                mime: mime(&name).into(),
                name: name.clone(),
                size: 0,
                by: me.unwrap_or_default(),
            };
            if let (Some(live), Some(r)) = (&self.live, &known) {
                live.file(Ask::Add {
                    issue: r.id.clone(),
                    file: id,
                    name,
                    from,
                });
            } else {
                // The sample workspace has no server, and what is added stays in this window.
                match crate::sync::files::load(&from) {
                    Ok(bytes) => {
                        file.size = bytes.len() as u64;
                        if file.is_picture() {
                            let seen = crate::sync::files::read(bytes);
                            self.files.pictures.insert(id, seen);
                        }
                    }
                    Err(why) => {
                        self.warn(
                            t!("linear-edit.was_not_added", name = name, why = why),
                            ToastAct::None,
                        );
                        continue;
                    }
                }
            }
            let sending = self.live.is_some();
            let list = self.files.all.entry(on.clone()).or_default();
            list.push(Item { file, sending });
            if comment {
                self.files.with.entry(on.clone()).or_default().push(id);
            }
        }
    }

    /// The comment with its files, or why it cannot go yet.
    pub(super) fn with_files(&self, text: &str) -> Result<String, String> {
        let mut out = text.to_string();
        for x in self.files_with() {
            if x.sending {
                return Err(t!("linear-edit.is_still_on_its_way_send", a = x.file.name));
            }
            if !out.is_empty() {
                out.push('\n');
            }
            // Brackets would end the name early.
            let name = x.file.name.replace(['[', ']'], "");
            out.push_str(&format!("![{name}]({PLACE}{})", x.file.id));
        }
        Ok(out)
    }
    pub(super) fn files_sent(&mut self) {
        if let Some(on) = self.files_on().map(|i| i.lasting().to_string()) {
            self.files.with.remove(&on);
        }
    }

    pub(super) fn file_do(&mut self, act: Do) {
        if !matches!(act, Do::Remove(_)) {
            self.files.sure = None;
        }
        match act {
            Do::Add(new, comment) => self.add_files(new, comment),
            Do::Over(over) => self.files.over = over,
            Do::Without(id) => {
                let on = self.files_on().map(|i| i.lasting().to_string());
                if let Some(l) = on.and_then(|on| self.files.with.get_mut(&on)) {
                    l.retain(|x| *x != id);
                }
            }
            Do::Show(id) => {
                if self.picture(id).is_some() {
                    self.ov = Some(Overlay::File(id));
                }
            }
            Do::Step(by) => {
                let Some(Overlay::File(id)) = self.ov else {
                    return;
                };
                let list = self.files().iter().map(|x| x.file.id);
                let list: Vec<Id> = list.filter(|x| self.picture(*x).is_some()).collect();
                let at = list.iter().position(|x| *x == id).unwrap_or(0) as i32 + by;
                if let Some(next) = usize::try_from(at).ok().and_then(|n| list.get(n)) {
                    self.ov = Some(Overlay::File(*next));
                }
            }
            Do::Remove(id) if self.files.sure != Some(id) => self.files.sure = Some(id),
            Do::Remove(id) => {
                self.files.sure = None;
                let Some(on) = self.files_on().map(|i| i.lasting().to_string()) else {
                    return;
                };
                match (&self.live, &self.files.of) {
                    (Some(live), Some(r)) => {
                        let issue = r.id.clone();
                        live.file(Ask::Remove { issue, file: id });
                    }
                    _ => self.forget_file(&on, id),
                }
            }
        }
    }
    /// Asks for files, or where one goes. Only the window can open such a dialog.
    pub(super) fn file_dialog(&mut self, act: &Act, tx: &mut Tx) {
        match act {
            Act::PickFiles => {
                let options = rune::FileDialogOptions {
                    title: t!("linear-edit.add_files").into(),
                    ..Default::default()
                };
                tx.open_files(options, |s: &mut Self, found, tx| match found {
                    Ok(Some(paths)) => {
                        s.run(Act::Files(Do::Add(on_disk(&paths), false)), tx);
                    }
                    Ok(None) => {}
                    Err(e) => s.warn(e.to_string(), ToastAct::None),
                });
            }
            Act::SaveFile(id) => {
                let Some(x) = self.file(*id).filter(|x| !x.sending) else {
                    return;
                };
                let options = rune::FileDialogOptions {
                    title: t!("linear-edit.save_file").into(),
                    file_name: Some(x.file.name.clone()),
                    ..Default::default()
                };
                let file = *id;
                tx.save_file(options, move |s: &mut Self, found, _| match found {
                    Ok(Some(to)) => match &s.live {
                        Some(live) => {
                            live.file(Ask::Save { file, to });
                        }
                        None => s.warn("The sample workspace keeps no files.", ToastAct::None),
                    },
                    Ok(None) => {}
                    Err(e) => s.warn(e.to_string(), ToastAct::None),
                });
            }
            _ => {}
        }
    }
}

/// Only for the moment until the server says what it is.
fn mime(name: &str) -> &'static str {
    let end = Path::new(name).extension().map(|e| e.to_ascii_lowercase());
    match end.as_ref().and_then(|e| e.to_str()) {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_comment_names_its_files_and_keeps_its_words() {
        let id = Id::new_v4();
        let text = format!("Look here\n![a shot.png]({PLACE}{id})\nand there");
        assert_eq!(in_text(&text), ("Look here\nand there".into(), vec![id]));
        // A picture from elsewhere is only text: loading it would tell its server who reads this.
        for other in [
            "![x](https://example.com/x.png)",
            "![x](/attachments/no-id)",
            "[x](/attachments/)",
        ] {
            assert_eq!(in_text(other), (other.into(), vec![]));
        }
    }
    #[test]
    fn a_name_is_one_that_every_disk_takes() {
        assert_eq!(tidy("a/b:c.png"), "a-b-c.png");
        assert_eq!(tidy(".hidden.txt"), "hidden.txt");
        let long = tidy(&format!("{}.pdf", "ä".repeat(300)));
        assert!(long.len() <= 160 && long.ends_with(".pdf"));
    }
}
