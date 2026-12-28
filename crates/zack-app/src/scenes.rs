//! Named still states for `--scene`. Each one is reached through the same actions a person would use.
use crate::state::*;
use crate::theme::{Accent, Theme};
use rune::TextEdit;

fn at(s: &mut State, acts: impl IntoIterator<Item = Act>) {
    for a in acts {
        s.apply(a);
    }
    s.pointer = false;
    s.freeze();
}
fn issues(s: &mut State) {
    at(s, [Act::Go(Screen::Issues)]);
}
fn palette(s: &mut State, q: &str) {
    issues(s);
    at(s, [Act::Palette]);
    s.query = TextEdit::new(q);
}
fn choose(id: &str) -> Act {
    Act::Look(LookAct::Choose(id.into()))
}
fn look(s: &mut State, id: &str) {
    at(s, [Act::Go(Screen::Inbox), choose(id)]);
}
/// The open handoff, with nothing over it. The launch film cuts between these.
fn theme(s: &mut State, t: Theme) {
    at(s, [Act::Go(Screen::Inbox), choose(t.id())]);
}
fn theme_popover(s: &mut State, t: Theme) {
    theme(s, t);
    at(s, [Act::ThemePicker]);
}
fn accent(s: &mut State, a: Accent) {
    at(s, [Act::Go(Screen::Inbox), Act::Look(LookAct::Accent(a))]);
}
fn projects(s: &mut State, t: PTab) {
    at(s, [Act::Go(Screen::Projects), Act::ProjectTab(t)]);
}

type Scene = (&'static str, fn(&mut State));

pub static SCENES: &[Scene] = &[
    ("inbox-dark", |s| at(s, [Act::Go(Screen::Inbox)])),
    ("inbox-released", |s| at(s, [Act::Choose("i1".into(), 0)])),
    ("issues-dark", issues),
    ("issues-cursor-dark", |s| {
        issues(s);
        s.cur = "Z-45".into();
        s.sel.extend(["Z-45".to_string(), "Z-53".to_string()]);
    }),
    ("board-dark", |s| {
        at(s, [Act::Go(Screen::Issues), Act::Board(true)])
    }),
    ("palette-1", |s| palette(s, "")),
    ("palette-2", |s| palette(s, "str")),
    ("palette-3", |s| palette(s, "stripe")),
    ("peek-dark", |s| {
        issues(s);
        s.ov = Some(Overlay::Peek { id: "Z-42".into() });
    }),
    ("theme-light", |s| theme(s, Theme::Light)),
    ("theme-obsidian", |s| theme(s, Theme::Dark)),
    ("theme-black", |s| theme(s, Theme::Black)),
    ("theme-glass", |s| theme(s, Theme::Glass)),
    ("theme-popover-glass", |s| theme_popover(s, Theme::Glass)),
    ("theme-popover-light", |s| theme_popover(s, Theme::Light)),
    ("theme-popover-color", |s| {
        theme_popover(s, Theme::Glass);
        at(s, [Act::Look(LookAct::Picker)]);
    }),
    ("look-evening", |s| look(s, "evening")),
    ("look-forest", |s| look(s, "forest")),
    ("look-nocturne", |s| look(s, "nocturne")),
    ("look-paper", |s| look(s, "paper")),
    ("look-frost", |s| look(s, "frost")),
    ("look-blossom", |s| look(s, "blossom")),
    ("accent-ember", |s| accent(s, Accent::Ember)),
    ("accent-cobalt", |s| accent(s, Accent::Cobalt)),
    ("accent-emerald", |s| accent(s, Accent::Emerald)),
    ("accent-indigo", |s| accent(s, Accent::Indigo)),
    ("wiki-payments", |s| {
        at(s, [Act::OpenPage("payments".into())])
    }),
    ("wiki-facts", |s| {
        at(s, [Act::OpenPage("payments".into())]);
        s.scene_scroll = Some("facts");
    }),
    ("agents-connect", |s| at(s, [Act::Go(Screen::Agents)])),
    ("agents-connected", |s| {
        at(s, [Act::Go(Screen::Agents), Act::CopyPrompt]);
        s.connect_studio();
    }),
    ("projects-overview", |s| projects(s, PTab::Overview)),
    ("projects-roadmap", |s| projects(s, PTab::Roadmap)),
    ("vault-dark", |s| at(s, [Act::OpenVault])),
];
