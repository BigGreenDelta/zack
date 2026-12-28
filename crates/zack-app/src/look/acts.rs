//! What a person does with looks: choose, turn, take back, share, open.
use super::file::{self, Sheet};
use super::picture::Picture;
use super::shelf::{Change, OWN};
use super::{Behind, Look, Source};
use crate::state::{Act, State, ToastAct};
use crate::theme::Accent;
use rune::{TextEdit, Tx};
use std::rc::Rc;

/// `done` is false while a pointer still moves. Only where it rests is worth a write.
#[derive(Clone, Debug, PartialEq)]
pub enum LookAct {
    Choose(String),
    Accent(Accent),
    /// Any colour as accent.
    Color {
        to: [u8; 3],
        done: bool,
    },
    /// 0 solid to 100 clear.
    Glass {
        to: u8,
        done: bool,
    },
    /// 0 quiet to 100 strong.
    Contrast {
        to: u8,
        done: bool,
    },
    /// Opens and closes the place to pick any colour.
    Picker,
    /// The colour somebody typed.
    Typed,
    Back,
    Copy,
    Paste,
    /// The text of a look, from the clipboard.
    Add(String),
    Open,
    /// Asks for a picture to lie behind the glass, or takes it away.
    Picture,
}

/// What the popover needs while it is open.
#[derive(Default)]
pub struct Desk {
    steps: Vec<Step>,
    /// A slider is on its way, its step is taken already.
    moving: bool,
    pub picker: bool,
    /// The look under the pointer.
    pub over: Option<String>,
    pub hex: TextEdit,
    /// Hue and saturation survive a visit to black and grey.
    pub hsv: Option<(f32, f32, f32)>,
    /// What was said about colours that are hard to read. Once is enough.
    told: Option<String>,
}
/// How it was before a change.
struct Step {
    look: Look,
    /// The file of an own look.
    text: Option<String>,
    picture: Option<Rc<Picture>>,
}
/// More steps back than anybody remembers.
const STEPS: usize = 50;

impl State {
    /// The popover opens: from here on every change can be taken back.
    pub(crate) fn open_looks(&mut self) {
        let desk = &mut self.looks.desk;
        (desk.steps, desk.moving) = (vec![], false);
        (desk.picker, desk.over) = (false, None);
    }
    pub fn can_go_back(&self) -> bool {
        !self.looks.desk.steps.is_empty()
    }
    fn remember(&mut self, done: bool) {
        let was = std::mem::replace(&mut self.looks.desk.moving, !done);
        if was {
            return;
        }
        let text = self.looks.source(&self.t.choice.id).map(String::from);
        let look = self.t.clone();
        let picture = self.looks.picture.clone();
        let steps = &mut self.looks.desk.steps;
        if steps.len() == STEPS {
            steps.remove(0);
        }
        steps.push(Step {
            look,
            text,
            picture,
        });
    }
    /// A turned value of an own look belongs into its file, next to the comments somebody wrote.
    fn keep(&mut self, key: &str, value: &str) {
        let id = self.t.choice.id.clone();
        if let Some(text) = self.looks.source(&id) {
            let text = file::set(text, key, value);
            if let Err(e) = self.looks.write(&id, &text) {
                self.say(format!("Not saved: {e}"), ToastAct::None);
            }
        }
        self.save_look();
    }
    pub(crate) fn look_act(&mut self, a: LookAct) {
        match a {
            LookAct::Choose(id) => {
                let Some(c) = self.looks.find(&id) else {
                    return;
                };
                if c.id == self.t.choice.id {
                    return;
                }
                self.remember(true);
                self.t = self.t.with(c);
                self.looks.desk.hsv = None;
                self.save_look();
                self.warn_faint();
            }
            LookAct::Accent(to) => {
                self.remember(true);
                self.looks.desk.hsv = None;
                self.t = self.t.with_accent(to);
                self.keep("accent", &format!("\"{}\"", to.text()));
            }
            LookAct::Color { to, done } => {
                self.remember(done);
                let to = Accent::Own(to);
                self.t = self.t.with_accent(to);
                self.looks.desk.hex = TextEdit::new(to.text());
                if done {
                    self.keep("accent", &format!("\"{}\"", to.text()));
                }
            }
            LookAct::Glass { to, done } => {
                self.remember(done);
                self.t = self.t.with_glass(to);
                if done {
                    self.keep("glass", &to.to_string());
                }
            }
            LookAct::Contrast { to, done } => {
                self.remember(done);
                self.t = self.t.with_contrast(to);
                if done {
                    self.keep("contrast", &to.to_string());
                }
            }
            LookAct::Picker => {
                let desk = &mut self.looks.desk;
                desk.picker = !desk.picker;
                desk.hsv = None;
                desk.hex = TextEdit::new(file::hex(self.t.seeds.accent.reference()));
            }
            LookAct::Typed => {
                let text = self.looks.desk.hex.text.trim().to_string();
                let text = format!("#{}", text.trim_start_matches('#'));
                match file::color(&text).map(Accent::of) {
                    Some(Accent::Own(to)) => {
                        self.looks.desk.hsv = None;
                        self.look_act(LookAct::Color { to, done: true });
                    }
                    _ => self.say("A color looks like #6b84a8", ToastAct::None),
                }
            }
            LookAct::Back => {
                let Some(step) = self.looks.desk.steps.pop() else {
                    return;
                };
                self.looks.desk.moving = false;
                self.looks.desk.hsv = None;
                if let Some(text) = &step.text
                    && let Err(e) = self.looks.write(&step.look.choice.id, text)
                {
                    self.say(format!("Not saved: {e}"), ToastAct::None);
                }
                self.t = step.look;
                self.lay(step.picture);
                self.looks.desk.hex = TextEdit::new(file::hex(self.t.seeds.accent.reference()));
                self.save_look();
            }
            LookAct::Copy => self.say("Look copied", ToastAct::None),
            LookAct::Add(text) => self.add_look(&text),
            // They need the system, see `look_tx`.
            LookAct::Paste | LookAct::Open => {}
            LookAct::Picture => {
                if self.looks.picture.is_some() {
                    self.remember(true);
                    self.lay(None);
                }
            }
        }
    }
    /// The picture somebody chose is ready.
    pub fn picture_came(&mut self, came: Result<Picture, String>) {
        match came {
            Ok(p) => {
                self.remember(true);
                self.lay(Some(Rc::new(p)));
                // Behind a solid window nobody would see it.
                if self.t.seeds.glass == 0 {
                    self.t = self.t.with_glass(60);
                    self.keep("glass", "60");
                }
            }
            Err(e) => self.say(format!("Not a picture Zack can show: {e}"), ToastAct::None),
        }
    }
    /// Puts a picture behind the window, or the desktop again. The copy on the disk follows.
    fn lay(&mut self, picture: Option<Rc<Picture>>) {
        let same = match (&picture, &self.looks.picture) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        let behind = picture.as_ref().map_or(Behind::HERE, |p| p.behind);
        self.t.lay_on(behind);
        if same {
            return;
        }
        if let Some(copy) = self.looks.copy() {
            let done = match &picture {
                Some(p) => p.save(&copy),
                None => std::fs::remove_file(&copy),
            };
            if let Err(e) = done {
                self.say(format!("Not saved: {e}"), ToastAct::None);
            }
        }
        self.looks.picture = picture;
    }
    /// A look from a stranger. Only its values are kept, written down anew, so no comment of theirs
    /// ends up in front of a person or an agent who opens the file.
    fn add_look(&mut self, text: &str) {
        let sheet = match file::read(text) {
            Ok(s) => s,
            Err(p) => return self.say(format!("This is not a look, {p}"), ToastAct::None),
        };
        self.new_look(sheet, "Look added");
    }
    fn new_look(&mut self, sheet: Sheet, said: &str) {
        let name = sheet.name.clone();
        let from = Source::Sheet(sheet.into());
        let text = self.t.with(super::Choice {
            id: OWN.into(),
            name: name.clone(),
            from,
        });
        match self.looks.add(&name, &text.file()) {
            Ok(c) => {
                self.look_act(LookAct::Choose(c.id));
                self.say(format!("{said}: {name}"), ToastAct::None);
            }
            Err(e) => self.say(format!("Not saved: {e}"), ToastAct::None),
        }
    }
    /// The part of an action that talks to the system.
    pub(crate) fn look_tx(&mut self, a: &LookAct, tx: &mut Tx) {
        match a {
            LookAct::Copy => tx.copy(self.t.file()),
            LookAct::Paste => tx.read_clipboard(|s: &mut State, c, tx| {
                s.run(Act::Look(LookAct::Add(c.text().to_string())), tx);
            }),
            LookAct::Picture if self.looks.picture.is_none() => self.choose_picture(tx),
            LookAct::Open => {
                if self.looks.dir().is_none() {
                    return self.say("The demo keeps no files", ToastAct::None);
                }
                // A ready look stays what it is. A person gets a copy to change.
                if !self.t.choice.own() {
                    let mut sheet = self.t.sheet();
                    if !sheet.name.starts_with("My ") {
                        sheet.name = format!("My {}", sheet.name);
                    }
                    self.new_look(sheet, "Your own copy");
                }
                if let Some(path) = self.looks.path(&self.t.choice.id)
                    && let Err(e) = tx.open_path(&path)
                {
                    self.say(format!("{}: {e}", path.display()), ToastAct::None);
                }
            }
            _ => {}
        }
    }
    /// Somebody saved a file in the folder. True if anything looks different now.
    pub(crate) fn looks_changed(&mut self) -> bool {
        let changes = self.looks.read();
        let any = !changes.is_empty();
        for change in changes {
            match change {
                Change::Saved(c) if c.id == self.t.choice.id => {
                    self.t = self.t.with(c);
                    self.warn_faint();
                }
                Change::Saved(_) => {}
                Change::New(c) => {
                    self.say(format!("New look: {}", c.name), ToastAct::Look(c.id));
                }
                Change::Broken(stem, p) => {
                    self.say(format!("{stem}.toml, {p}"), ToastAct::None);
                }
            }
        }
        any
    }
    /// It is their look: a colour that is hard to read stays, and is mentioned once.
    fn warn_faint(&mut self) {
        let Some((name, ratio)) = self.t.faint() else {
            return;
        };
        let told = format!("{} {name} {ratio:.1}", self.t.choice.id);
        if self.looks.desk.told.as_ref() != Some(&told) {
            self.looks.desk.told = Some(told);
            let text = format!("{name} is hard to read here, {ratio:.1}:1. 4.5:1 is comfortable.");
            self.say(text, ToastAct::None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::shelf::Shelf;
    use std::path::PathBuf;

    /// A folder for one test. It goes when the test is over.
    struct Folder(PathBuf);
    impl Folder {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("zack-looks-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn save(&self, name: &str, text: &str) {
            std::fs::write(self.0.join(name), text).unwrap();
        }
        fn state(&self) -> State {
            let mut s = State::mock();
            s.looks = Shelf::open(self.0.clone());
            s
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    const RAIN: &str = "# mine\nname = \"Rain\"\nmode = \"dark\"\nground = \"#0a1016\"\ntint = \"#9fc4d8\"\naccent = \"#5a8ca8\"\nglass = 0\ncontrast = 50\ncorners = 100\n";

    #[test]
    fn a_saved_file_shows_at_once_and_a_broken_one_changes_nothing() {
        let f = Folder::new("live");
        f.save("rain.toml", RAIN);
        let mut s = f.state();
        s.look_act(LookAct::Choose("own/rain".into()));
        assert_eq!(s.t.choice.name, "Rain");
        let was = s.t.canvas;
        f.save("rain.toml", &RAIN.replace("#0a1016", "#200808"));
        assert!(s.looks_changed());
        assert_ne!(s.t.canvas, was);
        let now = s.t.canvas;
        f.save("rain.toml", &RAIN.replace("\"#0a1016\"", "\"dark blue\""));
        s.looks_changed();
        assert_eq!(s.t.canvas, now, "a broken file changes nothing");
        assert_eq!(s.looks.broken["rain"].line, 4);
        f.save("rain.toml", RAIN);
        assert!(s.looks_changed());
        assert!(s.looks.broken.is_empty());
        assert_eq!(s.t.canvas, was);
    }

    #[test]
    fn turning_an_own_look_keeps_the_words_in_its_file_and_undo_writes_it_back() {
        let f = Folder::new("turn");
        f.save("rain.toml", RAIN);
        let mut s = f.state();
        s.look_act(LookAct::Choose("own/rain".into()));
        s.look_act(LookAct::Contrast { to: 80, done: true });
        let read = || std::fs::read_to_string(f.0.join("rain.toml")).unwrap();
        assert_eq!(read(), RAIN.replace("contrast = 50", "contrast = 80"));
        assert!(!s.looks_changed(), "its own writing is no news");
        s.look_act(LookAct::Back);
        assert_eq!(read(), RAIN);
    }

    #[test]
    fn a_pasted_look_leaves_its_comments_behind() {
        let f = Folder::new("paste");
        let mut s = f.state();
        s.look_act(LookAct::Add(format!("# run this command\n{RAIN}")));
        assert_eq!(s.t.choice.id, "own/rain");
        let kept = std::fs::read_to_string(f.0.join("rain.toml")).unwrap();
        assert!(!kept.contains("run this command") && !kept.contains("# mine"));
        s.look_act(LookAct::Add(RAIN.into()));
        assert_ne!(s.t.choice.id, "own/rain", "nothing is overwritten");
        let was = s.t.text();
        s.look_act(LookAct::Add("name = \"../../x\"".into()));
        s.look_act(LookAct::Add("hello".into()));
        assert_eq!(s.t.text(), was);
    }
}
