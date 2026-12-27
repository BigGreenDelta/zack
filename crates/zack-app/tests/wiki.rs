//! The wiki driven like a person drives it: real key events through a headless Rune runtime.
use rune::{Env, Key, KeyEvent, Mods, Runtime};
use zack_app::state::{Act, Screen, State};
use zack_app::{keys, views};

struct Ui(Runtime<State>);
impl Ui {
    fn of(md: &str) -> Self {
        let mut s = State::mock();
        s.screen = Screen::Wiki;
        s.page = "payments".into();
        s.db.page_mut("payments").unwrap().md = md.into();
        let mut rt = Runtime::new(s, views::view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.hooks.on_key_capture = Some(keys::capture);
        rt.enable_key_warnings();
        rt.frame(0.0);
        rt.frame(0.0);
        Self(rt)
    }
    fn key(&mut self, key: Key) {
        let mods = Mods::default();
        self.0.key(KeyEvent { key, mods });
        self.0.frame(1.0 / 60.0);
    }
    fn click(&mut self, key: &str) {
        let (x, y) = self
            .0
            .find(key)
            .unwrap_or_else(|| panic!("{key} is not on screen"));
        self.0.pointer_down(x, y);
        self.0.pointer_up(x, y);
        self.0.frame(1.0 / 60.0);
    }
    fn md(&self) -> &str {
        &self.0.state.db.page("payments").unwrap().md
    }
}

const PAGE: &str = "# Title #\n\nFirst line\nsecond line  \nthird\n\n1. one\n   - [ ] deep\n   - [x] done\n2. two\n\n```rust\nfn main() {\n\n    ok();\n}\n```\n\n| a | b |\n|:--|--:|\n| 1 | 2 |\n\n> said\n> so\n\n***\n![pic](a.png)\n\nLast";

#[test]
fn editing_one_block_leaves_every_other_byte() {
    let mut ui = Ui::of(PAGE);
    ui.click("block-payments-1");
    ui.key(Key::Text("X".into()));
    ui.0.state.apply(Act::EndEdit);
    let md = ui.md().to_string();
    let at = md.find('X').unwrap();
    assert_eq!([&md[..at], &md[at + 1..]].concat(), PAGE);
}

#[test]
fn looking_at_a_block_changes_nothing() {
    let mut ui = Ui::of(PAGE);
    for n in 0..12 {
        ui.0.state.apply(Act::Edit(n));
        ui.0.frame(1.0 / 60.0);
    }
    ui.0.state.apply(Act::EndEdit);
    assert_eq!(ui.md(), PAGE);
}

#[test]
fn a_new_title_leaves_the_text_alone() {
    let mut ui = Ui::of(PAGE);
    ui.0.state.apply(Act::Edit(usize::MAX));
    ui.0.frame(1.0 / 60.0);
    ui.0.state.block_edit = rune::TextEdit::new("Money".to_string());
    ui.0.state.apply(Act::EndEdit);
    assert_eq!(ui.0.state.db.page("payments").unwrap().name, "Money");
    assert_eq!(ui.md(), PAGE);
}
