//! How the app looks on this device: which design, glass or plain, light or dark, how dense, which
//! accent, where it starts and what stands around the page. The rules are `packages/core/src/view.ts`'s, and
//! both run the cases in `packages/core/test/view.cases.json`.
//!
//! Both designs draw the same state. A switch changes what is drawn and nothing else: the screen,
//! the selection, an open task and half-written text stay where they are.

use crate::{State, theme::Appearance};
use rune::Tx;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `Glass` is the frame since 0.10 ("Neu"), `Classic` the one before it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Design {
    #[default]
    Glass,
    Classic,
}

/// `Plain` is flat white or flat black: nothing behind it, nothing shines through.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Surface {
    Glass,
    Plain,
    #[default]
    Auto,
}

impl Surface {
    /// `shownSurface`: glass or plain, once it is known whether light or dark is on screen. Who
    /// never chose sees what each look always was: Classic in the light is plain white,
    /// everything else is glass.
    pub fn shown(self, design: Design, dark: bool) -> Self {
        match self {
            Self::Auto if design == Design::Classic && !dark => Self::Plain,
            Self::Auto => Self::Glass,
            chosen => chosen,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Density {
    Compact,
    #[default]
    Standard,
    Airy,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Accent {
    #[default]
    Standard,
    Graphite,
    Titan,
    Copper,
    Petrol,
}

impl Accent {
    pub const ALL: [Self; 5] = [Self::Standard, Self::Graphite, Self::Titan, Self::Copper, Self::Petrol];

    /// `accentTones`: the ink on dark, the ink on light, and what tints the polished key.
    /// `Standard` is the design's own.
    pub fn tones(self) -> Option<[&'static str; 3]> {
        Some(match self {
            Self::Standard => return None,
            Self::Graphite => ["#c9ccd2", "#3f4349", "#c2c5cb"],
            Self::Titan => ["#d3c6bd", "#65564b", "#d9cbc0"],
            Self::Copper => ["#d9a691", "#7d5140", "#e2b7a3"],
            Self::Petrol => ["#8fc4c8", "#1f5c63", "#b2d3d6"],
        })
    }
}

/// What the app opens with: everybody's open tasks, or my day.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StartView {
    All,
    Day,
}

/// What stands around the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub start: StartView,
    /// The people and agents at their desks, at the foot of every page.
    pub desks: bool,
    /// The question that comes first, beside the tasks.
    pub pile: bool,
    /// Navigation as icons only.
    pub slim: bool,
}

impl Design {
    pub const ALL: [Self; 2] = [Self::Glass, Self::Classic];

    pub fn frame(self) -> Frame {
        match self {
            Self::Glass => Frame { start: StartView::All, desks: true, pile: true, slim: false },
            Self::Classic => Frame { start: StartView::Day, desks: false, pile: false, slim: false },
        }
    }

    pub fn other(self) -> Self {
        if self == Self::Glass { Self::Classic } else { Self::Glass }
    }
}

/// Everything that applies now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View {
    pub design: Design,
    pub look: Appearance,
    pub surface: Surface,
    pub density: Density,
    pub accent: Accent,
    pub frame: Frame,
}

impl View {
    /// What is on screen while the look on it is `dark` or light: `Glass` or `Plain`.
    pub fn shown_surface(&self, dark: bool) -> Surface {
        self.surface.shown(self.design, dark)
    }

    /// Whether the system may draw its own material behind the window: under Classic's glass
    /// only, on a device that is dark (`system_dark`) or is not.
    pub fn see_through(&self, system_dark: bool) -> bool {
        self.design == Design::Classic && self.shown_surface(self.look.is_dark(system_dark)) == Surface::Glass
    }
}

/// What of its frame a design was given; each has its own, so a switch and back changes nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Own {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<StartView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub desks: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pile: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slim: Option<bool>,
}

impl Own {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// These over what `under` says.
    fn over(self, under: Self) -> Self {
        Self {
            start: self.start.or(under.start),
            desks: self.desks.or(under.desks),
            pile: self.pile.or(under.pile),
            slim: self.slim.or(under.slim),
        }
    }

    /// Without what the design does anyway.
    fn beyond(self, frame: Frame) -> Self {
        Self {
            start: self.start.filter(|start| *start != frame.start),
            desks: self.desks.filter(|on| *on != frame.desks),
            pile: self.pile.filter(|on| *on != frame.pile),
            slim: self.slim.filter(|on| *on != frame.slim),
        }
    }

    fn read(value: Option<&Value>) -> Self {
        let Some(value) = value else { return Self::default() };
        let on = |name: &str| value.get(name).and_then(Value::as_bool);
        Self { start: one(value.get("start")), desks: on("desks"), pile: on("pile"), slim: on("slim") }
    }
}

/// Only what differs from the default, so a better default reaches everybody who did not choose.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Choices {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub design: Option<Design>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub look: Option<Appearance>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface: Option<Surface>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub density: Option<Density>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent: Option<Accent>,
    #[serde(skip_serializing_if = "Own::is_empty")]
    pub glass: Own,
    #[serde(skip_serializing_if = "Own::is_empty")]
    pub classic: Own,
}

/// One change in "Ansicht anpassen".
#[derive(Clone, Copy, Debug, Default)]
pub struct Change {
    pub design: Option<Design>,
    pub look: Option<Appearance>,
    pub surface: Option<Surface>,
    pub density: Option<Density>,
    pub accent: Option<Accent>,
    pub own: Own,
}

/// A stored word, if it is one of ours.
fn one<T: serde::de::DeserializeOwned>(value: Option<&Value>) -> Option<T> {
    serde_json::from_value(value?.clone()).ok()
}

impl Choices {
    pub fn own(&self, design: Design) -> Own {
        match design {
            Design::Glass => self.glass,
            Design::Classic => self.classic,
        }
    }

    pub fn view(&self) -> View {
        let design = self.design.unwrap_or_default();
        let (frame, own) = (design.frame(), self.own(design));
        View {
            design,
            look: self.look.unwrap_or_default(),
            surface: self.surface.unwrap_or_default(),
            density: self.density.unwrap_or_default(),
            accent: self.accent.unwrap_or_default(),
            frame: Frame {
                start: own.start.unwrap_or(frame.start),
                desks: own.desks.unwrap_or(frame.desks),
                pile: own.pile.unwrap_or(frame.pile),
                slim: own.slim.unwrap_or(frame.slim),
            },
        }
    }

    /// The choices after one change. What is back at its default is forgotten.
    pub fn choose(mut self, change: Change) -> Self {
        self.design = change.design.or(self.design);
        self.look = change.look.or(self.look);
        self.surface = change.surface.or(self.surface);
        self.density = change.density.or(self.density);
        self.accent = change.accent.or(self.accent);
        match self.design.unwrap_or_default() {
            Design::Glass => self.glass = change.own.over(self.glass),
            Design::Classic => self.classic = change.own.over(self.classic),
        }
        self.clean()
    }

    fn clean(self) -> Self {
        fn beyond<T: Default + PartialEq>(value: Option<T>) -> Option<T> {
            value.filter(|value| *value != T::default())
        }
        Self {
            design: beyond(self.design),
            look: beyond(self.look),
            surface: beyond(self.surface),
            density: beyond(self.density),
            accent: beyond(self.accent),
            glass: self.glass.beyond(Design::Glass.frame()),
            classic: self.classic.beyond(Design::Classic.frame()),
        }
    }

    /// Stored choices. Anything unknown, broken or from another version is left out.
    pub fn read(value: &Value) -> Self {
        Self {
            design: one(value.get("design")),
            look: one(value.get("look")),
            surface: one(value.get("surface")),
            density: one(value.get("density")),
            accent: one(value.get("accent")),
            glass: Own::read(value.get("glass")),
            classic: Own::read(value.get("classic")),
        }
        .clean()
    }

    pub fn parse(raw: &str) -> Self {
        serde_json::from_str(raw).map(|value| Self::read(&value)).unwrap_or_default()
    }

    /// Nothing was chosen: "Zurücksetzen" has nothing to do.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

impl State {
    /// Everything that applies now.
    pub fn view(&self) -> View {
        self.preferences.view.view()
    }

    pub fn classic(&self) -> bool {
        self.view().design == Design::Classic
    }

    pub fn change_view(&mut self, change: Change, tx: &mut Tx) {
        self.present_view(self.preferences.view.choose(change), tx);
    }

    /// Back to standard, everything at once; the notice offers the way back.
    pub fn reset_view(&mut self, tx: &mut Tx) {
        let before = self.preferences.view;
        if !before.is_default() && self.present_view(Choices::default(), tx) {
            self.notice(crate::i18n::messages::view_reset_done(), true);
            self.activity.view = Some(before);
        }
    }

    /// Shows `next` at once and keeps it. Whether it took.
    pub fn present_view(&mut self, next: Choices, tx: &mut Tx) -> bool {
        let before = self.view();
        let answering = self.pile_open() && self.inbox_ui.field.as_ref().is_some_and(|(_, field)| *field != crate::requests::Field::Credential);
        if next == self.preferences.view {
            return true;
        }
        if !self.update_prefs(crate::preferences::Preferences { view: next, ..self.preferences }) {
            return false;
        }
        let after = self.view();
        if before.look != after.look {
            tx.set_color_scheme(after.look.color_scheme());
        }
        self.play_user_sound(crate::preferences::Sound::Toggle);
        // The pile may just have gone: half an answer waits for it, unless it is a credential.
        self.inbox_ui.parked = answering;
        self.settle_view();
        self.fit_window(tx);
        if (before.design, before.look, before.surface) != (after.design, after.look, after.surface) {
            // Two whole pages fading through each other are a grey flash.
            tx.instant();
        }
        if before.design != after.design {
            // The page is drawn in another frame: whoever was typing goes on typing.
            if let Some(key) = tx.focused().map(str::to_owned) {
                tx.focus_when_shown(key, true);
            }
        }
        true
    }

    /// The window behind the page as the view needs it; also after the device went dark or light.
    pub fn fit_window(&mut self, tx: &mut Tx) {
        let through = self.view().see_through(self.system_dark.get());
        if self.see_through != through {
            self.see_through = through;
            crate::window_material(through, tx);
        }
    }

    /// What the rest of the app keeps from the view: which lists there are, who sits in the room.
    pub fn settle_view(&mut self) {
        let classic = self.classic();
        if self.model.classic != classic {
            // The same task stays selected where the other design orders the list its own way.
            self.model.keeping_selection(|model| model.classic = classic);
            self.enter_room();
        }
        self.inbox_check();
        crate::desktop::refresh_menus(self);
    }

    /// "Zu Classic wechseln" and back.
    pub fn switch_design(&mut self, tx: &mut Tx) {
        let design = self.view().design.other();
        self.change_view(Change { design: Some(design), ..Default::default() }, tx);
    }

    /// `[`: the navigation as icons only, or with its words.
    pub fn toggle_slim(&mut self, tx: &mut Tx) {
        let slim = !self.view().frame.slim;
        self.change_view(Change { own: Own { slim: Some(slim), ..Default::default() }, ..Default::default() }, tx);
    }

    /// Opens or closes "Ansicht anpassen". Whoever is typing goes on typing: it takes no focus.
    pub fn toggle_view_panel(&mut self, _: &mut Tx) {
        self.shell.view = !self.shell.view;
        self.shell.menu = false;
    }

    /// The screen the app starts with, and falls back to.
    pub fn start_screen(&self) -> crate::Screen {
        match self.view().frame.start {
            StartView::All => crate::Screen::Alle,
            StartView::Day => crate::Screen::Today,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize)]
    struct Shared {
        cases: Vec<Case>,
        surfaces: Vec<OnScreen>,
    }

    #[derive(Debug, Deserialize)]
    struct OnScreen {
        design: Design,
        surface: Surface,
        shown: Appearance,
        shows: Surface,
    }

    #[derive(Deserialize)]
    struct Case {
        name: String,
        stored: Option<String>,
        change: Option<Value>,
        keeps: Value,
        shows: Value,
    }

    fn change(value: &Value) -> Change {
        Change {
            design: one(value.get("design")),
            look: one(value.get("look")),
            surface: one(value.get("surface")),
            density: one(value.get("density")),
            accent: one(value.get("accent")),
            own: Own::read(Some(value)),
        }
    }

    /// A window on the demo, `key` pressed as somebody would.
    fn window(state: State) -> rune::Runtime<State> {
        crate::team::tests::window(state, (1440.0, 900.0), true)
    }

    fn run(rt: &mut rune::Runtime<State>, from: f64) {
        for step in 0..10 { rt.frame(from + f64::from(step) * 0.05); }
    }

    fn switch(rt: &mut rune::Runtime<State>, change: Change, at: f64) {
        rt.update(|state, tx| state.change_view(change, tx));
        run(rt, at);
    }

    fn to(design: Design) -> Change {
        Change { design: Some(design), ..Default::default() }
    }

    fn rect(rt: &rune::Runtime<State>, key: &str) -> Option<[f32; 4]> {
        rt.elements().iter().find(|e| e.key.as_deref() == Some(key)).map(|e| e.rect)
    }

    #[test]
    fn a_switch_keeps_the_open_task_and_a_half_written_comment() {
        let mut rt = window(crate::team::tests::state());
        run(&mut rt, 0.0);
        rt.update(|state, tx| state.open_task(48, tx));
        run(&mut rt, 1.0);
        rt.update(|state, tx| {
            state.shell.view = true;
            state.panel.as_mut().unwrap().input.insert("Halb geschrie");
            tx.focus("comment-input", true);
        });
        run(&mut rt, 2.0);
        let panel = rect(&rt, "view-panel").unwrap();
        for (design, at) in [(Design::Classic, 3.0), (Design::Glass, 4.0)] {
            switch(&mut rt, to(design), at);
            let state = &rt.state;
            assert_eq!((state.model.screen, state.panel.as_ref().map(|p| p.task.num)), (crate::Screen::Alle, Some(48)), "{design:?}");
            assert_eq!(state.panel.as_ref().unwrap().input.text, "Halb geschrie");
            assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("comment-input") && e.focused), "{design:?}");
            assert_eq!(rect(&rt, "view-panel"), Some(panel), "the window stays where it is");
            assert_eq!(rect(&rt, "rail").is_some(), design == Design::Classic);
        }
    }

    #[test]
    fn a_switch_keeps_the_selection_and_half_an_answer_but_no_credential() {
        let mut rt = window(crate::team::tests::state());
        run(&mut rt, 0.0);
        rt.update(|state, _| {
            state.model.selected = 9;
            let card = state.model.inbox().into_iter().find(|card| card.id == "in-d2").map(|card| card.id.clone()).unwrap();
            state.bring_card(&card);
            state.inbox_ui.field = Some((card, crate::requests::Field::Reply));
            state.inbox_ui.reply.insert("Eher drei Sä");
        });
        run(&mut rt, 1.0);
        let selected = rt.state.model.selected_task().unwrap().num;
        switch(&mut rt, to(Design::Classic), 2.0);
        assert_eq!(rt.state.model.selected_task().unwrap().num, selected, "though Classic orders the list its own way");
        assert!(!rt.state.pile_open(), "Classic has the pile on a page of its own");
        rt.update(|state, tx| state.show(crate::Screen::Inbox, tx));
        run(&mut rt, 3.0);
        assert_eq!(rt.state.inbox_ui.reply.text, "Eher drei Sä", "the answer waits on its card");
        rt.update(|state, tx| state.show(crate::Screen::Alle, tx));
        assert_eq!(rt.state.inbox_ui.reply.text, "", "leaving the card by hand still drops it");
        // A credential is wiped the moment its card is out of sight, whatever took it away.
        switch(&mut rt, to(Design::Glass), 4.0);
        rt.update(|state, _| {
            let card = state.card().unwrap().id.clone();
            state.inbox_ui.field = Some((card, crate::requests::Field::Credential));
            state.inbox_ui.credential.insert("geheim");
        });
        switch(&mut rt, to(Design::Classic), 5.0);
        assert!(rt.state.inbox_ui.credential.text.is_empty() && rt.state.inbox_ui.field.is_none());
    }

    #[test]
    fn a_page_keeps_its_scroll_position() {
        // A whole page in a debug build wants more stack than a test thread has.
        std::thread::Builder::new().stack_size(16 << 20).spawn(scrolled_page).unwrap().join().unwrap();
    }

    fn scrolled_page() {
        let mut state = crate::team::tests::state();
        let mut mock = state.mock.take().unwrap();
        state.wiki = crate::wiki::Wiki::mock(&mut mock, state.model.data.as_ref());
        state.mock = Some(mock);
        let mut rt = window(state);
        rt.update(|state, tx| {
            state.show(crate::Screen::Wiki, tx);
            state.wiki_open("architektur", tx);
        });
        run(&mut rt, 0.0);
        let top = |rt: &rune::Runtime<State>| rect(rt, "wiki-title").unwrap()[1];
        let before = top(&rt);
        rt.wheel(700.0, 500.0, -260.0);
        run(&mut rt, 1.0);
        let moved = before - top(&rt);
        assert!(moved > 100.0, "{moved}");
        switch(&mut rt, to(Design::Classic), 2.0);
        switch(&mut rt, to(Design::Glass), 3.0);
        assert!((before - top(&rt) - moved).abs() < 2.0, "{} after, {moved} before", before - top(&rt));
    }

    #[test]
    fn reset_goes_back_at_once_and_can_be_taken_back() {
        let mut state = crate::team::tests::state();
        let mut tx = Tx::default();
        let chosen = Choices::parse(r#"{"design":"classic","density":"airy","classic":{"slim":true}}"#);
        assert!(state.present_view(chosen, &mut tx));
        assert_eq!(state.start_screen(), crate::Screen::Today);
        state.reset_view(&mut tx);
        assert!(state.preferences.view.is_default() && !state.model.classic);
        assert_eq!(state.activity.notice, Some((crate::i18n::messages::view_reset_done().to_string(), true)));
        state.undo_last(&mut tx);
        assert_eq!(state.preferences.view, chosen);
        // Later the notice is another one's, and so is the undo.
        state.reset_view(&mut tx);
        state.notice("Erledigt", true); // i18n-ignore: test text
        state.undo_last(&mut tx);
        assert!(state.preferences.view.is_default());
    }

    #[test]
    fn without_the_question_the_inbox_stays_one_step_away() {
        for design in Design::ALL {
            let mut state = crate::team::tests::state();
            let mut tx = Tx::default();
            state.present_view(Choices::default().choose(Change { design: Some(design), own: Own { pile: Some(false), desks: Some(false), ..Default::default() }, ..Default::default() }), &mut tx);
            state.show(state.start_screen(), &mut tx);
            assert!(!state.pile_open());
            let mut rt = window(state);
            run(&mut rt, 0.0);
            assert!(rect(&rt, "nav-inbox").is_some(), "{design:?}");
            assert!(rect(&rt, "shelf").is_none() && rect(&rt, "beside").is_none());
            rt.update(|state, tx| state.show(crate::Screen::Inbox, tx));
            assert!(rt.state.pile_open() && rt.state.pile_focused());
        }
    }

    #[test]
    fn a_change_of_the_surface_keeps_everything_and_reset_takes_it_back() {
        let mut state = crate::team::tests::state();
        state.preferences.view = Choices::parse(r#"{"look":"light"}"#);
        let mut rt = window(state);
        run(&mut rt, 0.0);
        rt.update(|state, tx| state.open_task(48, tx));
        run(&mut rt, 1.0);
        rt.update(|state, tx| {
            state.shell.view = true;
            state.panel.as_mut().unwrap().input.insert("Halb geschrie");
            tx.focus("comment-input", true);
        });
        run(&mut rt, 2.0);
        let before = ["view-panel", "task-panel", "task-48", "shelf"].map(|key| rect(&rt, key));
        let surface = |surface| Change { surface: Some(surface), ..Default::default() };
        for (value, at) in [(Surface::Plain, 3.0), (Surface::Glass, 4.0), (Surface::Plain, 5.0)] {
            switch(&mut rt, surface(value), at);
            assert_eq!(crate::theme::flat(), value == Surface::Plain);
            assert_eq!(["view-panel", "task-panel", "task-48", "shelf"].map(|key| rect(&rt, key)), before, "{value:?}");
            assert_eq!(rt.state.panel.as_ref().unwrap().input.text, "Halb geschrie");
            assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("comment-input") && e.focused), "{value:?}");
        }
        // Across the designs it stays, and the window is see-through under Classic's glass only.
        switch(&mut rt, to(Design::Classic), 6.0);
        assert!(crate::theme::flat() && !rt.state.see_through);
        switch(&mut rt, surface(Surface::Glass), 7.0);
        assert!(!crate::theme::flat() && rt.state.see_through);
        rt.update(State::reset_view);
        run(&mut rt, 8.0);
        assert!(rt.state.preferences.view.is_default() && !rt.state.see_through);
        assert_eq!(rt.state.view().surface, Surface::Auto);
        rt.update(State::undo_last);
        run(&mut rt, 9.0);
        assert_eq!(rt.state.view().surface, Surface::Glass, "undo brings the choice back");
    }

    #[test]
    fn follows_the_shared_cases() {
        let shared: Shared = serde_json::from_str(include_str!("../../../packages/core/test/view.cases.json")).unwrap();
        assert!(!shared.cases.is_empty());
        for case in shared.cases {
            let stored = case.stored.as_deref().map(Choices::parse).unwrap_or_default();
            let kept = case.change.as_ref().map_or(stored, |value| stored.choose(change(value)));
            assert_eq!(serde_json::to_value(kept).unwrap(), case.keeps, "{}", case.name);
            let View { design, look, surface, density, accent, frame } = kept.view();
            let shows = serde_json::json!({
                "design": design, "look": look, "surface": surface, "density": density, "accent": accent,
                "start": frame.start, "desks": frame.desks, "pile": frame.pile, "slim": frame.slim,
            });
            assert_eq!(shows, case.shows, "{}", case.name);
        }
        assert!(!shared.surfaces.is_empty());
        for row in shared.surfaces {
            assert_eq!(row.surface.shown(row.design, row.shown == Appearance::Dark), row.shows, "{row:?}");
        }
    }
}
