//! The one table of keyboard shortcuts. The key handlers (`hit`, `sequence`), the `?` help,
//! the palette's key hints and every tooltip read these rows, so a key is written once.
//!
//! Ids, keys, labels and groups are the web's (`apps/web/src/keyboard/shortcuts.ts`), in its
//! tinykeys notation: `"g h"` is a sequence, `"$mod+k"` is ⌘K or Ctrl+K, `"[Shift]+?"` lets Shift
//! be held or not (symbols need it on some layouts). Native rows the web has no binding for carry
//! their own ids and stand in `scripts/parity/exceptions.json` with the reason.

use crate::{Screen, State};
use rune::{Key, KeyEvent, Tx};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Allgemein,
    Navigation,
    Liste,
    Aufgabe,
    Inbox,
    Wiki,
    ProjekteAgents,
    /// Keys inside a text field. The web handles them in its editors and lists none of them in
    /// its help; the desktop does the same.
    Text,
}

impl Group {
    /// The help's sections, in the web's order.
    pub const HELP: [Group; 7] =
        [Group::Allgemein, Group::Navigation, Group::Liste, Group::Aufgabe, Group::Inbox, Group::Wiki, Group::ProjekteAgents];

    pub fn title(self) -> &'static str {
        match self {
            Group::Allgemein => "Allgemein",
            Group::Navigation => "Navigation",
            Group::Liste => "Liste",
            Group::Aufgabe => "Aufgabe",
            Group::Inbox => "Inbox",
            Group::Wiki => "Wiki",
            Group::ProjekteAgents => "Projekte und Agents",
            Group::Text => "Im Text",
        }
    }
}

/// Where a row fires. The handlers add finer conditions (an open panel, a selected row); a key
/// never fires outside its scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Also while typing (the web's `inInputs`).
    Always,
    /// Anywhere, but not while a text field has focus (the web's default).
    Keys,
    /// On one screen, not while typing.
    On(Screen),
    TaskColumns,
    /// On one screen, also while typing.
    OnAlways(Screen),
    /// Only while a text field has focus.
    Text,
}

pub struct Binding {
    pub id: &'static str,
    pub keys: &'static [&'static str],
    pub label: &'static str,
    pub group: Group,
    pub scope: Scope,
}

pub const KEYS: &[Binding] = &[
    // Allgemein
    Binding { id: "palette", keys: &["$mod+k"], label: "Befehle und Suche", group: Group::Allgemein, scope: Scope::Always },
    Binding { id: "newTask", keys: &["c"], label: "Neue Aufgabe", group: Group::Allgemein, scope: Scope::Keys },
    Binding { id: "idea.new", keys: &["i"], label: "Idee festhalten", group: Group::Allgemein, scope: Scope::Keys },
    // A native window takes these from the menu; browsers keep them for windows and tabs.
    Binding { id: "newTask", keys: &["$mod+n", "$mod+t"], label: "Neue Aufgabe", group: Group::Allgemein, scope: Scope::Always },
    Binding { id: "search", keys: &["[Shift]+/"], label: "Suchen", group: Group::Allgemein, scope: Scope::Keys },
    Binding { id: "help", keys: &["[Shift]+?"], label: "Tastenkürzel", group: Group::Allgemein, scope: Scope::Keys },
    Binding { id: "undo", keys: &["$mod+z", "z"], label: "Rückgängig", group: Group::Allgemein, scope: Scope::Keys },
    Binding { id: "rail", keys: &["["], label: "Seitenleiste ein/aus", group: Group::Allgemein, scope: Scope::Keys },
    Binding { id: "close", keys: &["Escape"], label: "Schließen", group: Group::Allgemein, scope: Scope::Always },
    Binding { id: "time.toggle", keys: &["Shift+T"], label: "Timer starten oder stoppen", group: Group::Allgemein, scope: Scope::Keys },
    Binding { id: "transcript", keys: &["t"], label: "Transkript ablegen", group: Group::Allgemein, scope: Scope::Keys },
    Binding { id: "settings.open", keys: &["$mod+,"], label: "Einstellungen", group: Group::Allgemein, scope: Scope::Always },
    Binding { id: "browser.open", keys: &["$mod+Shift+o"], label: "Im Browser öffnen", group: Group::Allgemein, scope: Scope::Always },
    // Navigation
    Binding { id: "nav.zeit", keys: &["g z"], label: "Zeit", group: Group::Navigation, scope: Scope::Keys },
    Binding { id: "nav.heute", keys: &["g h"], label: "Heute", group: Group::Navigation, scope: Scope::Keys },
    Binding { id: "nav.inbox", keys: &["g i"], label: "Inbox", group: Group::Navigation, scope: Scope::Keys },
    Binding { id: "nav.pinnwand", keys: &["g n"], label: "Pinnwand", group: Group::Navigation, scope: Scope::Keys },
    Binding { id: "nav.backlog", keys: &["g b"], label: "Backlog", group: Group::Navigation, scope: Scope::Keys },
    Binding { id: "nav.projekte", keys: &["g p"], label: "Projekte", group: Group::Navigation, scope: Scope::Keys },
    Binding { id: "nav.asse", keys: &["g s"], label: "Asse", group: Group::Navigation, scope: Scope::Keys },
    Binding { id: "nav.alle", keys: &["g a"], label: "Alle", group: Group::Navigation, scope: Scope::Keys },
    Binding { id: "nav.ideen", keys: &["g d"], label: "Ideen", group: Group::Navigation, scope: Scope::Keys },
    Binding { id: "nav.team", keys: &["g t"], label: "Team", group: Group::Navigation, scope: Scope::Keys },
    Binding { id: "nav.wiki", keys: &["g w"], label: "Wiki", group: Group::Navigation, scope: Scope::Keys },
    Binding { id: "nav.verlauf", keys: &["g v"], label: "Verlauf", group: Group::Navigation, scope: Scope::Keys },
    Binding { id: "nav.agents", keys: &["g k"], label: "Agents", group: Group::Navigation, scope: Scope::Keys },
    Binding { id: "alle.list", keys: &["g l"], label: "Alle: Liste", group: Group::Navigation, scope: Scope::Keys },
    Binding { id: "alle.board", keys: &["g o"], label: "Alle: Board", group: Group::Navigation, scope: Scope::Keys },
    Binding { id: "alle.table", keys: &["g e"], label: "Alle: Tabelle", group: Group::Navigation, scope: Scope::Keys },
    Binding { id: "alle.graph", keys: &["g r"], label: "Alle: Graph", group: Group::Navigation, scope: Scope::Keys },
    // A native window's tabs; browsers keep these for their own.
    Binding {
        id: "nav.jump",
        keys: &["$mod+1", "$mod+2", "$mod+3", "$mod+4", "$mod+5", "$mod+6", "$mod+7", "$mod+8", "$mod+9"],
        label: "Über die Seitenleiste springen",
        group: Group::Navigation,
        scope: Scope::Always,
    },
    // Liste
    Binding { id: "list.down", keys: &["j", "ArrowDown"], label: "Nächste Aufgabe", group: Group::Liste, scope: Scope::Keys },
    Binding { id: "list.up", keys: &["k", "ArrowUp"], label: "Vorige Aufgabe", group: Group::Liste, scope: Scope::Keys },
    Binding { id: "list.open", keys: &["Enter"], label: "Öffnen", group: Group::Liste, scope: Scope::Keys },
    Binding { id: "list.left", keys: &["ArrowLeft"], label: "Vorige Spalte", group: Group::Liste, scope: Scope::Keys },
    Binding { id: "list.right", keys: &["ArrowRight"], label: "Nächste Spalte", group: Group::Liste, scope: Scope::Keys },
    Binding { id: "project.tab", keys: &["1", "2", "3"], label: "Aufgaben, Timeline, Graph", group: Group::Liste, scope: Scope::On(Screen::Project) },
    Binding { id: "timeline.zoomIn", keys: &["[Shift]++", "="], label: "Timeline genauer", group: Group::Liste, scope: Scope::On(Screen::Project) },
    Binding { id: "timeline.zoomOut", keys: &["-"], label: "Timeline gröber", group: Group::Liste, scope: Scope::On(Screen::Project) },
    // Aufgabe
    Binding { id: "task.done", keys: &["x"], label: "Erledigt", group: Group::Aufgabe, scope: Scope::Keys },
    Binding { id: "task.start", keys: &["s"], label: "Starten", group: Group::Aufgabe, scope: Scope::Keys },
    Binding { id: "task.backlog", keys: &["b"], label: "In den Backlog", group: Group::Aufgabe, scope: Scope::Keys },
    Binding { id: "task.assign", keys: &["a"], label: "Zuweisen", group: Group::Aufgabe, scope: Scope::Keys },
    Binding { id: "task.priority", keys: &["p"], label: "Priorität", group: Group::Aufgabe, scope: Scope::Keys },
    Binding { id: "task.project", keys: &["[Shift]+#"], label: "Projekt", group: Group::Aufgabe, scope: Scope::Keys },
    Binding { id: "task.plan", keys: &["d"], label: "Für Tag einplanen", group: Group::Aufgabe, scope: Scope::Keys },
    Binding { id: "task.today", keys: &["h"], label: "In Heute holen", group: Group::Aufgabe, scope: Scope::On(Screen::Backlog) },
    Binding { id: "task.extend", keys: &["v"], label: "Verlängern", group: Group::Aufgabe, scope: Scope::On(Screen::Backlog) },
    Binding { id: "task.drop", keys: &["w"], label: "Weg damit", group: Group::Aufgabe, scope: Scope::On(Screen::Backlog) },
    Binding { id: "task.moveLeft", keys: &["Shift+ArrowLeft"], label: "In vorige Spalte", group: Group::Aufgabe, scope: Scope::TaskColumns },
    Binding { id: "task.moveRight", keys: &["Shift+ArrowRight"], label: "In nächste Spalte", group: Group::Aufgabe, scope: Scope::TaskColumns },
    Binding { id: "task.answer", keys: &["1", "2", "3", "4"], label: "Antwortoption wählen", group: Group::Aufgabe, scope: Scope::Keys },
    // Inbox
    Binding { id: "inbox.option", keys: &["1", "2", "3", "4"], label: "Option der Karte wählen", group: Group::Inbox, scope: Scope::On(Screen::Inbox) },
    Binding {
        id: "inbox.decide",
        keys: &["ArrowRight", "ArrowLeft"],
        label: "Ja (→) oder Nein / nicht jetzt (←)",
        group: Group::Inbox,
        scope: Scope::On(Screen::Inbox),
    },
    Binding { id: "inbox.move", keys: &["ArrowDown", "j", "ArrowUp", "k"], label: "Nächste / vorige Karte", group: Group::Inbox, scope: Scope::On(Screen::Inbox) },
    Binding {
        id: "inbox.card",
        keys: &["Enter", "d", "r", "o", "f"],
        label: "Karte: Details (Enter, D), eigene Antwort (R), öffnen (O), wer wartet nach vorn (F)",
        group: Group::Inbox,
        scope: Scope::On(Screen::Inbox),
    },
    // Wiki
    Binding { id: "wiki.new", keys: &["n"], label: "Neue Seite (im Wiki)", group: Group::Wiki, scope: Scope::On(Screen::Wiki) },
    Binding { id: "wiki.save", keys: &["$mod+s"], label: "Jetzt speichern", group: Group::Wiki, scope: Scope::OnAlways(Screen::Wiki) },
    Binding {
        id: "wiki.move",
        keys: &["$mod+Shift+ArrowUp", "$mod+Shift+ArrowDown", "$mod+Shift+ArrowRight", "$mod+Shift+ArrowLeft"],
        label: "Seite im Baum verschieben, ein- oder ausrücken",
        group: Group::Wiki,
        scope: Scope::On(Screen::Wiki),
    },
    // Projekte und Agents
    Binding { id: "agent.new", keys: &["n"], label: "Neuer Agent (auf Agents)", group: Group::ProjekteAgents, scope: Scope::On(Screen::Agents) },
    Binding { id: "project.new", keys: &["Shift+N"], label: "Neues Projekt (auf Projekte)", group: Group::ProjekteAgents, scope: Scope::On(Screen::Projects) },
    // Im Text: the web editor's keys with its tooltip labels (`wiki/editor/Chrome.tsx`,
    // `blocks.ts`, `useWikiEditor.tsx`) and the form keys of `Composer` and `Editors`.
    Binding { id: "text.bold", keys: &["$mod+b"], label: "Fett", group: Group::Text, scope: Scope::Text },
    Binding { id: "text.italic", keys: &["$mod+i"], label: "Kursiv", group: Group::Text, scope: Scope::Text },
    Binding { id: "text.strike", keys: &["$mod+Shift+s"], label: "Durchgestrichen", group: Group::Text, scope: Scope::Text },
    Binding { id: "text.code", keys: &["$mod+e"], label: "Code", group: Group::Text, scope: Scope::Text },
    Binding { id: "text.highlight", keys: &["$mod+Shift+h"], label: "Markieren", group: Group::Text, scope: Scope::Text },
    Binding { id: "text.link", keys: &["$mod+k"], label: "Link", group: Group::Text, scope: Scope::Text },
    Binding { id: "text.paragraph", keys: &["$mod+Alt+0"], label: "Text", group: Group::Text, scope: Scope::Text },
    Binding { id: "text.heading", keys: &["$mod+Alt+1", "$mod+Alt+2", "$mod+Alt+3"], label: "Überschrift", group: Group::Text, scope: Scope::Text },
    Binding { id: "text.bullet", keys: &["$mod+Shift+8"], label: "Liste", group: Group::Text, scope: Scope::Text },
    Binding { id: "text.numbered", keys: &["$mod+Shift+7"], label: "Nummerierte Liste", group: Group::Text, scope: Scope::Text },
    Binding { id: "text.checklist", keys: &["$mod+Shift+9"], label: "Checkliste", group: Group::Text, scope: Scope::Text },
    Binding { id: "text.quote", keys: &["$mod+Shift+b"], label: "Zitat", group: Group::Text, scope: Scope::Text },
    Binding { id: "text.codeBlock", keys: &["$mod+Alt+c"], label: "Code-Block", group: Group::Text, scope: Scope::Text },
    Binding { id: "text.blockUp", keys: &["$mod+Shift+ArrowUp"], label: "Block nach oben", group: Group::Text, scope: Scope::Text },
    Binding { id: "text.blockDown", keys: &["$mod+Shift+ArrowDown"], label: "Block nach unten", group: Group::Text, scope: Scope::Text },
    Binding { id: "text.indent", keys: &["Tab"], label: "Listenpunkt einrücken", group: Group::Text, scope: Scope::Text },
    Binding { id: "text.outdent", keys: &["Shift+Tab"], label: "Listenpunkt ausrücken", group: Group::Text, scope: Scope::Text },
    // The composer and the comment field send with ⌘↩ wherever the focus sits inside them.
    Binding { id: "text.send", keys: &["$mod+Enter"], label: "Senden und weiter", group: Group::Text, scope: Scope::Always },
];

/// The screen a `nav.*` row opens.
pub fn nav_screen(id: &str) -> Option<Screen> {
    Some(match id {
        "nav.zeit" => Screen::Zeit,
        "nav.heute" => Screen::Today,
        "nav.inbox" => Screen::Inbox,
        "nav.pinnwand" => Screen::Pinnwand,
        "nav.backlog" => Screen::Backlog,
        "nav.projekte" => Screen::Projects,
        "nav.asse" => Screen::Asse,
        "nav.alle" => Screen::Alle,
        "nav.team" => Screen::Team,
        "nav.wiki" => Screen::Wiki,
        "nav.verlauf" => Screen::Verlauf,
        "nav.agents" => Screen::Agents,
        "nav.ideen" => Screen::Ideen,
        _ => return None,
    })
}

/// The `nav.*` row that opens `screen`, for the rail's tooltips.
pub fn nav_id(screen: Screen) -> Option<&'static str> {
    ids().into_iter().find(|id| nav_screen(id) == Some(screen))
}

/// The `alle.*` view a row picks, as the view letter `alle_view` takes.
pub fn alle_view(id: &str) -> Option<char> {
    Some(match id {
        "alle.list" => 'l',
        "alle.board" => 'o',
        "alle.table" => 'e',
        "alle.graph" => 'r',
        _ => return None,
    })
}

pub fn rows(id: &str) -> impl Iterator<Item = &'static Binding> + '_ {
    KEYS.iter().filter(move |b| b.id == id)
}

/// Every id once, in table order.
pub fn ids() -> Vec<&'static str> {
    let mut seen: Vec<&'static str> = Vec::new();
    for binding in KEYS {
        if !seen.contains(&binding.id) {
            seen.push(binding.id);
        }
    }
    seen
}

fn known(id: &str) {
    debug_assert!(KEYS.iter().any(|b| b.id == id), "unknown shortcut id {id}");
}

struct Press<'a> {
    command: bool,
    shift: Option<bool>,
    alt: bool,
    key: &'a str,
}

fn press(binding: &str) -> Press<'_> {
    let (mods, key) = match binding.strip_suffix("++") {
        Some(mods) => (mods, "+"),
        None => binding.rsplit_once('+').filter(|(_, key)| !key.is_empty()).unwrap_or(("", binding)),
    };
    let mut press = Press { command: false, shift: Some(false), alt: false, key };
    for part in mods.split('+').filter(|p| !p.is_empty()) {
        match part {
            "$mod" => press.command = true,
            "Shift" => press.shift = Some(true),
            "[Shift]" => press.shift = None,
            "Alt" => press.alt = true,
            other => debug_assert!(false, "unknown modifier {other} in {binding}"),
        }
    }
    press
}

fn named(key: &str) -> Option<Key> {
    Some(match key {
        "Enter" => Key::Enter,
        "Escape" => Key::Escape,
        "Tab" => Key::Tab,
        "ArrowUp" => Key::Up,
        "ArrowDown" => Key::Down,
        "ArrowLeft" => Key::Left,
        "ArrowRight" => Key::Right,
        "Delete" => Key::Delete,
        _ => return None,
    })
}

/// Whether `event` is this single press (sequences never match here).
fn matches(binding: &str, event: &KeyEvent) -> bool {
    if binding.contains(' ') {
        return false;
    }
    let p = press(binding);
    let mods = event.mods;
    let command = mods.ctrl || mods.cmd || mods.logo;
    if command != p.command || mods.alt != p.alt || p.shift.is_some_and(|shift| shift != mods.shift) {
        return false;
    }
    if let Some(key) = named(p.key) {
        return event.key == key;
    }
    let mut chars = p.key.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else { return false };
    match &event.key {
        Key::Text(text) => text.eq_ignore_ascii_case(p.key),
        _ => p.command && event.is_command(c),
    }
}

/// Whether the row's scope holds right now.
pub fn in_scope(scope: Scope, state: &State, tx: &Tx) -> bool {
    match scope {
        Scope::Always => true,
        Scope::Keys => !tx.text_focused(),
        Scope::On(screen) => state.model.screen == screen && !tx.text_focused(),
        Scope::TaskColumns => !tx.text_focused()
            && matches!(state.model.screen, Screen::Alle | Screen::Ideen | Screen::Project),
        Scope::OnAlways(screen) => state.model.screen == screen,
        Scope::Text => tx.text_focused(),
    }
}

/// The dispatch test every handler uses: `event` is one of `id`'s keys and the row's scope holds.
pub fn hit(state: &State, event: &KeyEvent, tx: &Tx, id: &str) -> bool {
    known(id);
    rows(id).any(|b| in_scope(b.scope, state, tx) && b.keys.iter().any(|k| matches(k, event)))
}

/// Which of `id`'s keys was pressed (for rows like `1 2 3` or `← →` that carry a value).
pub fn which(state: &State, event: &KeyEvent, tx: &Tx, id: &str) -> Option<usize> {
    known(id);
    rows(id)
        .filter(|b| in_scope(b.scope, state, tx))
        .find_map(|b| b.keys.iter().position(|k| matches(k, event)))
}

/// The row a G sequence names with its second key, among those in scope.
pub fn sequence(state: &State, tx: &Tx, second: char) -> Option<&'static str> {
    KEYS.iter()
        .filter(|b| in_scope(b.scope, state, tx))
        .find(|b| b.keys.iter().any(|k| k.strip_prefix("g ").is_some_and(|rest| rest.len() == 1 && rest.starts_with(second))))
        .map(|b| b.id)
}

fn cap(press: &str, mac: bool) -> String {
    let p = self::press(press);
    let mut parts = Vec::new();
    if p.command {
        parts.push(if mac { "⌘" } else { "Ctrl" }.to_string());
    }
    if p.shift == Some(true) {
        parts.push(if mac { "⇧" } else { "Shift" }.to_string());
    }
    if p.alt {
        parts.push(if mac { "⌥" } else { "Alt" }.to_string());
    }
    parts.push(match p.key {
        "ArrowDown" => "↓".into(),
        "ArrowUp" => "↑".into(),
        "ArrowLeft" => "←".into(),
        "ArrowRight" => "→".into(),
        "Escape" => "Esc".into(),
        "Enter" | "Tab" | "Delete" => p.key.into(),
        key => key.to_uppercase(),
    });
    parts.join(if mac { "" } else { "+" })
}

/// Key caps for display, one string per binding: `"G H"`, `"⌘K"`, `"Ctrl+K"`.
pub fn caps_for(id: &str, mac: bool) -> Vec<String> {
    known(id);
    let mut out: Vec<String> = Vec::new();
    for binding in rows(id).flat_map(|b| b.keys.iter()) {
        let shown = binding.split(' ').map(|p| cap(p, mac)).collect::<Vec<_>>().join(" ");
        // A row repeated for another screen (task.moveLeft on Alle and Ideen) shows its keys once.
        if !out.contains(&shown) {
            out.push(shown);
        }
    }
    out
}

pub fn caps(id: &str) -> Vec<String> {
    caps_for(id, cfg!(target_os = "macos"))
}

/// The first key of `id`, for a tooltip or a palette hint.
pub fn hint(id: &str) -> String {
    caps(id).into_iter().next().unwrap_or_default()
}

/// The `index`th key of `id` (`text.heading` 1 to 3, `inbox.decide` → and ←).
pub fn hint_at(id: &str, index: usize) -> String {
    caps(id).into_iter().nth(index).unwrap_or_default()
}


#[cfg(test)]
mod tests {
    use super::*;
    use rune::Mods;

    fn text(s: &str, mods: Mods) -> KeyEvent {
        KeyEvent { key: Key::Text(s.into()), mods }
    }

    #[test]
    fn every_binding_parses_and_no_key_is_taken_twice_in_one_scope() {
        let mut seen: Vec<(String, String)> = Vec::new();
        for b in KEYS {
            assert!(!b.keys.is_empty() && !b.label.is_empty(), "{}", b.id);
            for k in b.keys {
                let p = press(k);
                assert!(!p.key.is_empty(), "{k}");
                let slot = (format!("{:?}", b.scope), k.to_lowercase());
                // Rows that share a key must be told apart by scope or by the handler (task
                // keys on a list or panel, inbox keys on the Inbox); the table names them all.
                let shared = ["1", "2", "3", "4", "enter", "j", "k", "arrowdown", "arrowup", "arrowleft", "arrowright", "n"];
                if !shared.contains(&slot.1.as_str()) {
                    assert!(!seen.contains(&slot), "{k} twice in {:?}", b.scope);
                }
                seen.push(slot);
            }
        }
    }

    #[test]
    fn presses_match_with_the_web_s_modifier_rules() {
        let none = Mods::default();
        let shift = Mods { shift: true, ..none };
        let ctrl = Mods { ctrl: true, cmd: true, ..none };
        assert!(matches("c", &text("c", none)));
        assert!(!matches("c", &text("c", ctrl)));
        assert!(!matches("c", &text("C", shift)));
        assert!(matches("Shift+T", &text("T", shift)));
        assert!(!matches("Shift+T", &text("t", none)));
        assert!(matches("[Shift]+?", &text("?", shift)));
        assert!(matches("[Shift]+?", &text("?", none)));
        assert!(matches("[Shift]++", &text("+", shift)));
        assert!(matches("$mod+k", &KeyEvent { key: Key::Command('k'), mods: ctrl }));
        assert!(matches("$mod+,", &KeyEvent { key: Key::Command(','), mods: ctrl }));
        assert!(!matches("$mod+k", &KeyEvent { key: Key::Command('k'), mods: Mods { shift: true, ..ctrl } }));
        assert!(matches("$mod+Shift+o", &KeyEvent { key: Key::Command('o'), mods: Mods { shift: true, ..ctrl } }));
        assert!(matches("ArrowDown", &KeyEvent { key: Key::Down, mods: none }));
        assert!(matches("Shift+ArrowLeft", &KeyEvent { key: Key::Left, mods: shift }));
        assert!(!matches("ArrowLeft", &KeyEvent { key: Key::Left, mods: shift }));
        assert!(!matches("g h", &text("h", none)));
    }

    #[test]
    fn application_undo_matches_plain_and_platform_z_outside_editors() {
        let binding = rows("undo").next().unwrap();
        assert_eq!(binding.scope, Scope::Keys);
        let none = Mods::default();
        for mods in [none, Mods { ctrl: true, ..none }, Mods { cmd: true, ..none }] {
            assert!(binding.keys.iter().any(|key| matches(key, &text("z", mods))));
        }
        let redo = text("z", Mods { ctrl: true, shift: true, ..none });
        assert!(!binding.keys.iter().any(|key| matches(key, &redo)));
    }

    #[test]
    fn caps_read_like_the_web_s() {
        assert_eq!(caps_for("palette", false), ["Ctrl+K"]);
        assert_eq!(caps_for("palette", true), ["⌘K"]);
        assert_eq!(caps_for("nav.agents", false), ["G K"]);
        assert_eq!(caps_for("time.toggle", false), ["Shift+T"]);
        assert_eq!(caps_for("help", false), ["?"]);
        assert_eq!(caps_for("list.down", false), ["J", "↓"]);
        assert_eq!(caps_for("task.moveLeft", false).len(), 1);
        assert_eq!(caps_for("newTask", false), ["C", "Ctrl+N", "Ctrl+T"]);
    }

    #[test]
    fn every_nav_row_opens_a_screen_and_every_alle_row_a_view() {
        for id in ids() {
            if id.starts_with("nav.") && id != "nav.jump" {
                assert!(nav_screen(id).is_some(), "{id}");
            }
            if id.starts_with("alle.") {
                assert!(alle_view(id).is_some(), "{id}");
            }
        }
    }
}
