//! Schlüssel: the team's key store, as the web's page shows it (`KeysPage`, `KeySheet`,
//! `AddKeys`, `Reveal`). One group per collection, a row per key; a key opens its sheet
//! (value, who may use it, live grants, earlier values, move and delete), a collection its own
//! (purpose, access, "Immer fragen"); adding takes a name and a masked value or a pasted
//! `.env` block whose values are never drawn.
//!
//! A value appears only where a person asks for it: "Anzeigen" fetches it once (recorded on
//! the server) into a secure field that hides again after 30 seconds, when the window loses
//! focus, the sheet closes or the screen changes; "Kopieren" sends it straight to a clipboard
//! copy that clears itself. Typed values live in secure fields (no undo, copy or accessibility
//! text, wiped on drop) and move into a [`Secret`] for the one write that sends them.
use super::*;
use crate::{
    Submitted,
    api::{
        Edit, Loaded, Outcome, Page, Result,
        keys::{self, Bundle, Grant, KeysData, KeysEdit, KeysPage, Overview, Subject, Version, Who, list_names},
    },
    requests::Secret,
};
use std::collections::HashMap;
use std::time::Duration;

/// How long a shown value stays on screen.
const SHOWN: f64 = 30.0;
/// How long a copied value stays on the clipboard.
const CLIPBOARD: Duration = Duration::from_secs(60);
const KEYS_WAKE: rune::WakeKey = rune::WakeKey::new(41);
/// Said under every field that takes a value, as on the web.
const STORED_NOTE: &str = "Wird verschlüsselt gespeichert. Sichtbar wird er nur, wenn jemand mit Zugriff „Anzeigen“ wählt.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Open {
    Key { bundle: String, name: String },
    Bundle(String),
}

/// A value on screen for the person who asked, in a secure field that keeps it out of
/// accessibility text, undo and copies, and wipes it when dropped.
pub struct Shown {
    pub bundle: String,
    pub name: String,
    pub text: TextEdit,
    pub until: f64,
}

/// Where new keys go.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Target {
    #[default]
    Personal,
    Bundle(String),
    New,
}

/// A pasted `.env` block: names to show, values kept as secrets for the save.
pub struct Block {
    pub entries: Vec<(String, Secret)>,
    pub invalid: Vec<String>,
    /// Existing names whose value should be replaced.
    pub replace: Vec<String>,
}

#[derive(Default)]
pub struct AddForm {
    pub name: TextEdit,
    pub value: TextEdit,
    pub target: Target,
    pub fresh: TextEdit,
    pub fresh_purpose: TextEdit,
    pub block: Option<Block>,
    /// The steps of this save that went through, so a retry continues after them.
    pub done: Vec<(String, String)>,
    pub error: Option<String>,
}

#[derive(Default)]
pub struct Keys {
    pub overview: Option<Result<Overview>>,
    pub open: Option<Open>,
    pub versions: HashMap<(String, String), Result<Vec<Version>>>,
    pub add: Option<AddForm>,
    /// "Neuer Wert" on a key's sheet.
    pub new_value: TextEdit,
    pub purpose: TextEdit,
    pub shown: Option<Shown>,
    /// The delete confirmation on a key's sheet.
    pub erase: bool,
    /// The "Zugriff geben" choices are open.
    pub giving: bool,
    pub error: Option<String>,
    copy: Option<(rune::SecretCopy, f64)>,
    copied: Option<f64>,
}

impl Keys {
    fn overview(&self) -> Option<&Overview> {
        self.overview.as_ref().and_then(|o| o.as_ref().ok())
    }

    fn bundle(&self, name: &str) -> Option<&Bundle> {
        self.overview()?.bundles.iter().find(|b| b.name == name)
    }

    fn personal(&self) -> Option<&Bundle> {
        self.overview()?.bundles.iter().find(|b| b.mine && b.personal)
    }
}

/// What a finished key write does next.
#[derive(Clone, Debug)]
pub enum Action {
    Write,
    Reveal { bundle: String, name: String, copy: bool },
    /// One step of adding keys, by its id and what it did.
    Add(String, String),
    Erased,
    Moved { name: String, to: String },
}

fn secure() -> TextEdit {
    TextEdit::default().secure()
}

/// "du" for me, otherwise the name.
fn person_name(who: &Who, me: &str) -> String {
    if who.id == me {
        "du".into()
    } else if who.name.is_empty() {
        format!("@{}", who.handle)
    } else {
        who.name.clone()
    }
}

/// "@scout (dein Agent)", "@scout (Agent von Mara)" or a person asking for themselves.
fn grantee(grant: &Grant, me: &str) -> String {
    if grant.to.kind != "agent" {
        return person_name(&grant.to, me);
    }
    let owner = if grant.person.id == me { "dein Agent".to_string() } else { format!("Agent von {}", grant.person.name) };
    format!("@{} ({owner})", grant.to.handle)
}

fn role_words(role: &str) -> String {
    match role {
        "member" => "alle Mitglieder".into(),
        "owner" => "die Workspace-Leitung".into(),
        other => other.into(),
    }
}

/// Who may use a collection's keys, the responsible person first.
fn access_words(bundle: &Bundle, me: &str) -> Vec<String> {
    let mut words = vec![if bundle.owner.id == me { "du".to_string() } else { bundle.owner.name.clone() }];
    words.extend(bundle.access.people.iter().filter(|p| p.id != bundle.owner.id).map(|p| person_name(p, me)));
    words.extend(bundle.access.roles.iter().map(|r| role_words(r)));
    words.extend(bundle.access.groups.iter().map(|g| format!("Gruppe {g}")));
    let mut seen = Vec::new();
    words.retain(|w| if seen.contains(w) { false } else { seen.push(w.clone()); true });
    words
}

fn bundle_label(bundle: &Bundle) -> String {
    if bundle.personal { "Nur für dich".into() } else { bundle.name.clone() }
}

/// "20:39" today, otherwise "10.12., 20:39", in local time. The server writes
/// `2026-12-09 05:17:55.765+00` as well as RFC 3339.
fn until(at: &str) -> String {
    let Some(at) = crate::api::parse_time(at) else {
        return at.to_string();
    };
    let local = at.with_timezone(&chrono::Local);
    if local.date_naive() == chrono::Local::now().date_naive() {
        local.format("%H:%M").to_string()
    } else {
        local.format("%-d.%-m., %H:%M").to_string()
    }
}

/// Whether a grant's end has passed: it no longer runs, even before the server's sweep.
fn live(grant: &Grant) -> bool {
    grant.until.as_deref().and_then(crate::api::parse_time).is_none_or(|at| at > chrono::Utc::now())
}

impl State {
    pub fn load_keys(&mut self) {
        self.load(Page::Keys(KeysPage::Overview));
        if let Some(Open::Key { bundle, name }) = self.keys.open.clone() {
            self.load(Page::Keys(KeysPage::Versions { bundle, name }));
        }
    }

    pub fn keys_loaded(&mut self, page: KeysPage, result: Result<Loaded>) {
        match (page, result) {
            (KeysPage::Overview, Ok(Loaded::Keys(KeysData::Overview(overview)))) => {
                // A sheet whose key or collection is gone closes.
                let gone = match &self.keys.open {
                    Some(Open::Key { bundle, name }) => !overview.bundles.iter()
                        .any(|b| &b.name == bundle && b.keys.iter().any(|k| &k.name == name)),
                    Some(Open::Bundle(bundle)) => !overview.bundles.iter().any(|b| &b.name == bundle),
                    None => false,
                };
                self.keys.overview = Some(Ok(overview));
                if gone {
                    self.close_keys_sheet();
                }
            }
            (KeysPage::Overview, Err(error)) => self.keys.overview = Some(Err(error)),
            (KeysPage::Versions { bundle, name }, Ok(Loaded::Keys(KeysData::Versions(list)))) => {
                self.keys.versions.insert((bundle, name), Ok(list));
            }
            (KeysPage::Versions { bundle, name }, Err(error)) => {
                self.keys.versions.insert((bundle, name), Err(error));
            }
            _ => {}
        }
    }

    pub fn open_key(&mut self, bundle: &str, name: &str, tx: &mut Tx) {
        self.close_keys_sheet();
        self.keys.open = Some(Open::Key { bundle: bundle.into(), name: name.into() });
        self.load(Page::Keys(KeysPage::Versions { bundle: bundle.into(), name: name.into() }));
        tx.focus("key-sheet-close", false);
    }

    pub fn open_key_bundle(&mut self, bundle: &str, tx: &mut Tx) {
        self.close_keys_sheet();
        let purpose = self.keys.bundle(bundle).map(|b| b.purpose.clone()).unwrap_or_default();
        self.keys.purpose.replace_text(&purpose);
        self.keys.open = Some(Open::Bundle(bundle.into()));
        tx.focus("key-sheet-close", false);
    }

    /// Close a sheet and everything on it: a shown value and a typed one are wiped.
    pub fn close_keys_sheet(&mut self) -> bool {
        let open = self.keys.open.take().is_some();
        self.hide_key_value();
        self.keys.new_value = secure();
        self.keys.erase = false;
        self.keys.giving = false;
        self.keys.error = None;
        open
    }

    /// Esc: the innermost layer of the page first.
    pub fn keys_back(&mut self, tx: &mut Tx) -> bool {
        if self.keys.add.is_some() {
            self.close_add_keys(tx);
            true
        } else if std::mem::take(&mut self.keys.erase) || std::mem::take(&mut self.keys.giving) {
            true
        } else {
            self.close_keys_sheet()
        }
    }

    /// Leaving the page takes every value with it.
    pub fn leave_keys(&mut self) {
        self.close_keys_sheet();
        self.keys.add = None;
    }

    pub fn hide_key_value(&mut self) {
        // Dropping the secure field wipes its buffers.
        self.keys.shown = None;
    }

    fn keys_submit(&mut self, edit: KeysEdit, action: Action, tx: &mut Tx) {
        self.keys.error = None;
        self.submit(Edit::Keys(edit), Submitted::Keys(action), tx);
    }

    pub fn reveal_key(&mut self, bundle: &str, name: &str, copy: bool, tx: &mut Tx) {
        if !copy && self.keys.shown.as_ref().is_some_and(|s| s.bundle == bundle && s.name == name) {
            return self.hide_key_value();
        }
        let shown = self.keys.shown.as_ref().filter(|s| s.bundle == bundle && s.name == name);
        if let Some(shown) = shown.filter(|_| copy) {
            // Already on screen: copy what is shown, no second fetch.
            let copy = tx.copy_secret(shown.text.text.clone(), CLIPBOARD);
            self.keys_copied(copy, tx);
            return;
        }
        self.keys_submit(
            KeysEdit::Reveal { bundle: bundle.into(), name: name.into(), copy },
            Action::Reveal { bundle: bundle.into(), name: name.into(), copy },
            tx,
        );
    }

    fn keys_copied(&mut self, copy: rune::SecretCopy, tx: &mut Tx) {
        let clock = tx.clock();
        self.keys.copy = Some((copy, clock + 1.0));
        tx.wake_at_key(KEYS_WAKE, clock + 0.06);
    }

    pub fn keys_edited(&mut self, action: Action, mut outcome: Outcome, tx: &mut Tx) {
        match action {
            Action::Reveal { bundle, name, copy } => {
                let Some(secret) = outcome.revealed.take() else {
                    self.keys.error = Some("Der Wert konnte nicht geholt werden.".into());
                    return;
                };
                if copy {
                    let copy = tx.copy_secret(secret.expose().to_string(), CLIPBOARD);
                    self.keys_copied(copy, tx);
                    self.notice(&format!("{name} kopiert."), false);
                } else {
                    let mut text = secure().revealed(true);
                    text.replace_text(secret.expose());
                    let until = tx.clock() + SHOWN;
                    self.keys.shown = Some(Shown { bundle, name, text, until });
                    tx.wake_at_key(KEYS_WAKE, until);
                }
                // The secret is dropped here and its bytes overwritten.
                drop(secret);
                return;
            }
            Action::Add(id, done) => {
                if let Some(form) = &mut self.keys.add {
                    form.done.push((id, done));
                }
                return self.add_keys_next(tx);
            }
            Action::Erased => {
                self.close_keys_sheet();
            }
            Action::Moved { name, to } => {
                self.close_keys_sheet();
                self.keys.open = Some(Open::Key { bundle: to.clone(), name: name.clone() });
                self.notice(&format!("{name} liegt jetzt in {to}."), false);
            }
            Action::Write => {}
        }
        self.load_keys();
    }

    /// A failed key write, shown where it was made; `false` when that place is gone.
    pub fn keys_failed(&mut self, action: &Action, message: String) -> bool {
        match action {
            Action::Add(..) => {
                let Some(form) = &mut self.keys.add else { return false };
                {
                    let earlier: Vec<String> = form.done.iter().map(|(_, d)| d.clone()).collect();
                    form.error = Some(if earlier.is_empty() {
                        message
                    } else {
                        format!("Schon erledigt: {}. {message}", earlier.join(", "))
                    });
                }
            }
            _ if self.keys.open.is_some() => self.keys.error = Some(message),
            _ => return false,
        }
        true
    }

    pub fn poll_keys(&mut self, clock: f64, tx: &mut Tx) -> bool {
        let mut changed = false;
        // A shown value goes after 30 seconds, or as soon as the window is left.
        if self.keys.shown.as_ref().is_some_and(|s| clock >= s.until || !self.focused) {
            self.hide_key_value();
            changed = true;
        }
        if self.keys.copied.is_some_and(|at| clock >= at) {
            self.keys.copied = None;
            changed = true;
        }
        if let Some((copy, deadline)) = &self.keys.copy {
            match copy.state() {
                rune::SecretState::Pending if clock < *deadline => tx.wake_at_key(KEYS_WAKE, clock + 0.06),
                rune::SecretState::Holding => {
                    self.keys.copied = Some(clock + 1.6);
                    self.keys.copy = None;
                    tx.wake_at_key(KEYS_WAKE, clock + 1.6);
                    changed = true;
                }
                _ => {
                    self.keys.error = Some("Kopieren ging nicht. Zeig den Wert an und markier ihn.".into());
                    self.keys.copy = None;
                    changed = true;
                }
            }
        }
        changed
    }

    /// "Speichern" under "Neuer Wert": the value moves out of the field into the write.
    fn save_new_value(&mut self, tx: &mut Tx) {
        let Some(Open::Key { bundle, name }) = self.keys.open.clone() else { return };
        if self.keys.new_value.text.is_empty() {
            return;
        }
        let value = Secret::new(std::mem::take(&mut self.keys.new_value.text));
        self.keys.new_value = secure();
        self.keys_submit(KeysEdit::Set { bundle, name, value }, Action::Write, tx);
    }

    fn save_purpose(&mut self, tx: &mut Tx) {
        let Some(Open::Bundle(bundle)) = self.keys.open.clone() else { return };
        let purpose = self.keys.purpose.text.trim().to_string();
        if purpose.is_empty() || self.keys.bundle(&bundle).is_some_and(|b| b.purpose == purpose) {
            return;
        }
        self.keys_submit(KeysEdit::Purpose { bundle, purpose }, Action::Write, tx);
    }

    pub fn open_add_keys(&mut self, tx: &mut Tx) {
        self.close_keys_sheet();
        self.keys.add = Some(AddForm { value: secure(), ..AddForm::default() });
        tx.focus("key-add-name", true);
    }

    fn close_add_keys(&mut self, tx: &mut Tx) {
        // Typed values and a pasted block are wiped as the form drops.
        self.keys.add = None;
        tx.blur();
    }

    /// A paste into the name or value field: a block of several variables becomes the list of
    /// names it holds; its values go straight into secrets and are never drawn.
    fn paste_into_add(&mut self, text: &str, from_name: bool) -> bool {
        let multi = text.trim().contains('\n');
        if !(multi || (from_name && keys::is_env_block(text))) {
            return false;
        }
        let parsed = keys::parse_env_block(text);
        if parsed.entries.is_empty() && parsed.invalid.is_empty() {
            return false;
        }
        if let Some(form) = &mut self.keys.add {
            form.block = Some(Block { entries: parsed.entries, invalid: parsed.invalid, replace: Vec::new() });
            form.error = None;
            form.done.clear();
        }
        true
    }

    /// The collection the form writes into, and whether a name is already there.
    fn add_target(&self) -> (Option<&Bundle>, String) {
        let Some(form) = &self.keys.add else { return (None, String::new()) };
        match &form.target {
            Target::Personal => (self.keys.personal(), "personal".into()),
            Target::Bundle(name) => (self.keys.bundle(name), name.clone()),
            Target::New => (None, keys::bundle_slug(&form.fresh.text)),
        }
    }

    fn add_holds(&self, name: &str) -> bool {
        self.add_target().0.is_some_and(|b| b.keys.iter().any(|k| k.name == name))
    }

    pub fn save_add_keys(&mut self, tx: &mut Tx) {
        if let Some(form) = &mut self.keys.add {
            form.error = None;
        }
        self.add_keys_next(tx);
    }

    /// The next step of the save that has not gone through yet; none left closes the form.
    fn add_keys_next(&mut self, tx: &mut Tx) {
        let (_, bundle) = self.add_target();
        let Some(form) = &self.keys.add else { return };
        let fail = |state: &mut State, message: &str| {
            if let Some(form) = &mut state.keys.add {
                form.error = Some(message.into());
            }
        };
        if form.target == Target::New && bundle.is_empty() {
            return fail(self, "Gib der neuen Sammlung einen Namen.");
        }
        let done = |id: &str| form.done.iter().any(|(d, _)| d == id);
        let (fresh, replaced): (Vec<(String, Secret)>, Vec<(String, Secret)>) = match &form.block {
            Some(block) => {
                let fresh = block.entries.iter().filter(|(n, _)| !self.add_holds(n)).cloned().collect();
                let replaced = block.entries.iter()
                    .filter(|(n, _)| self.add_holds(n) && block.replace.contains(n)).cloned().collect();
                (fresh, replaced)
            }
            None => {
                let name = keys::normalize_name(&form.name.text);
                if !keys::valid_name(&name) {
                    return fail(self, "Der Name braucht Großbuchstaben, Ziffern oder _, zum Beispiel SPEECH_API_KEY.");
                }
                if form.value.text.is_empty() && !done(&format!("set:{bundle}:{name}")) {
                    return fail(self, "Füg den Wert ein.");
                }
                if self.add_holds(&name) && !done(&format!("set:{bundle}:{name}")) {
                    return fail(self, &format!("{name} gibt es schon hier. Öffne ihn dort, um den Wert zu wechseln."));
                }
                (vec![(name, Secret::new(form.value.text.clone()))], Vec::new())
            }
        };
        if form.block.is_some() && fresh.is_empty() && replaced.is_empty() {
            return fail(self, "Es gibt nichts Neues zu speichern.");
        }
        let names = |list: &[(String, Secret)]| list.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>();
        let mut steps: Vec<(String, String, KeysEdit)> = Vec::new();
        if form.target == Target::New && !fresh.is_empty() {
            let purpose = match form.fresh_purpose.text.trim() {
                "" => form.fresh.text.trim().to_string(),
                text => text.to_string(),
            };
            steps.push((format!("create:{bundle}"), format!("Sammlung „{bundle}“ angelegt"),
                KeysEdit::Create { bundle: bundle.clone(), purpose, variables: names(&fresh) }));
        }
        if form.block.is_none() {
            let (name, value) = fresh.into_iter().next().expect("one key");
            steps.push((format!("set:{bundle}:{name}"), format!("{name} gespeichert"),
                KeysEdit::Set { bundle: bundle.clone(), name, value }));
        } else {
            if !fresh.is_empty() {
                steps.push((format!("import:{bundle}:{}", names(&fresh).join(",")), format!("{} gespeichert", list_names(&names(&fresh))),
                    KeysEdit::Import { bundle: bundle.clone(), entries: fresh, overwrite: false }));
            }
            if !replaced.is_empty() {
                steps.push((format!("replace:{}", names(&replaced).join(",")), format!("{} ersetzt", list_names(&names(&replaced))),
                    KeysEdit::Import { bundle: bundle.clone(), entries: replaced, overwrite: true }));
            }
        }
        match steps.into_iter().find(|(id, _, _)| !done(id)) {
            Some((id, what, edit)) => self.keys_submit(edit, Action::Add(id, what), tx),
            None => {
                let saved: Vec<String> = form.done.iter().map(|(_, d)| d.clone()).collect();
                let single = form.block.is_none().then(|| keys::normalize_name(&form.name.text));
                let open = self.keys.personal().filter(|_| bundle == "personal").map(|b| b.name.clone()).unwrap_or(bundle);
                self.close_add_keys(tx);
                self.notice(&format!("{}.", saved.last().cloned().unwrap_or_else(|| "Gespeichert".into())), false);
                self.load_keys();
                if let Some(name) = single {
                    self.keys.open = Some(Open::Key { bundle: open.clone(), name: name.clone() });
                    self.load(Page::Keys(KeysPage::Versions { bundle: open, name }));
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// The page
// ---------------------------------------------------------------------------

pub fn view(state: &State, _look: Look) -> El {
    let me = state.model.data.as_ref().map(|d| d.me.id.clone()).unwrap_or_default();
    let mut body = col().key("keys-list").w_full().grow(1.0).min_h(0.0).gap(28.0).pb(24.0)
        .scroll(rune::ScrollSpec { stick_bottom: false });
    let mut lede = "API-Schlüssel und Tokens des Teams, verschlüsselt".to_string();
    let mut right = row().gap(8.0).center_y();
    match &state.keys.overview {
        None => body = body.child(label("Schlüssel werden geladen …", META, text_2()).key("keys-loading").px(16.0)),
        Some(Err(_)) => {
            body = body.child(label("Die Schlüssel konnten nicht geladen werden. Versuch es gleich noch einmal.", BODY, text_2()).role("alert").key("keys-error").px(16.0).wrap());
        }
        Some(Ok(overview)) => {
            let mut bundles: Vec<Bundle> = overview.bundles.iter()
                .filter(|b| !b.keys.is_empty() || (b.mine && !b.personal))
                .cloned()
                .map(|mut b| { b.grants.retain(live); b })
                .collect();
            // Shared collections first, then the person's own keys.
            bundles.sort_by(|a, b| a.personal.cmp(&b.personal).then_with(|| a.name.cmp(&b.name)));
            let count: usize = bundles.iter().map(|b| b.keys.len()).sum();
            let running: usize = bundles.iter().map(|b| b.grants.len()).sum();
            if count > 0 {
                lede = format!("{count} Schlüssel{}", match running {
                    0 => String::new(),
                    1 => " · 1 Freigabe läuft".into(),
                    n => format!(" · {n} Freigaben laufen"),
                });
                right = right.child(ghost("keys-add", "Hinzufügen", Some(&icons::PLUS), State::open_add_keys));
            } else {
                body = body.child(
                    tile(col().w_full().padding(22.0).gap(12.0).items_center().radius(20.0))
                        .key("keys-empty")
                        .child(label("Noch keine Schlüssel.", TITLE, text_1()))
                        .child(label("Hier liegen API-Schlüssel und Tokens, verschlüsselt. Braucht ein Agent einen, fragt er danach, und du gibst ihn in der Inbox frei. Den Wert sieht er dabei nie im Chat.", BODY, text_2()).max_w(480.0).wrap())
                        .child(ghost("keys-add-first", "Ersten Schlüssel hinzufügen", Some(&icons::PLUS), State::open_add_keys)),
                );
            }
            for bundle in &bundles {
                body = body.child(group(bundle, &me));
            }
        }
    }
    col().key("keys").w_full().grow(1.0).min_h(0.0).px(28.0).items_center()
        .child(col().w_full().max_w(COLUMN).grow(1.0).min_h(0.0)
            .child(header("Schlüssel", Some(lede), Some(right.child(browser_button()))))
            .child(body))
}

fn group(bundle: &Bundle, me: &str) -> El {
    let name = bundle.name.clone();
    let who = if bundle.personal {
        "Nur du und deine Agents nach deiner Freigabe.".to_string()
    } else {
        format!("Nutzen dürfen: {}{}", access_words(bundle, me).join(", "), if bundle.always_ask { " · immer fragen" } else { "" })
    };
    let mut head = col().key(format!("key-bundle-{name}")).role("button").label(bundle_label(bundle))
        .focusable(true).press_on_return().w_full().px(12.0).pb(8.0).gap(2.0).radius(10.0)
        .hover_fill(fill_1())
        .on_press_tx(move |s: &mut State, tx| s.open_key_bundle(&name, tx))
        .child(row().gap(8.0).items_end()
            .child(label(bundle_label(bundle), META_STRONG, text_2()))
            .child(label(bundle.keys.len().to_string(), META, text_3())));
    if !bundle.personal && !bundle.purpose.is_empty() {
        head = head.child(label(&bundle.purpose, META, text_3()).wrap());
    }
    head = head.child(label(who, META, text_3()).wrap());
    let mut list = col().w_full();
    if bundle.keys.is_empty() {
        list = list.child(label("Noch leer. Beim Hinzufügen kannst du diese Sammlung wählen.", META, text_3()).px(12.0));
    }
    for key in &bundle.keys {
        let grants: Vec<&Grant> = bundle.grants.iter().filter(|g| g.names.contains(&key.name)).collect();
        let note = match grants.first() {
            Some(next) => format!("{} bis {}{}", grantee(next, me), until(next.until.as_deref().unwrap_or_default()),
                if grants.len() > 1 { format!(" · +{}", grants.len() - 1) } else { String::new() }),
            None => match key.changed_at.as_deref().and_then(|at| ago(Some(at))) {
                Some(at) => format!("geändert {at}"),
                None => "noch kein Wert".into(),
            },
        };
        let (bundle_name, key_name) = (bundle.name.clone(), key.name.clone());
        list = list.child(
            row().key(format!("key-row-{}-{}", bundle.name, key.name)).role("button").label(&key.name)
                .focusable(true).press_on_return().w_full().min_h(46.0).px(12.0).gap(12.0).center_y().radius(14.0)
                .hover_fill(fill_1())
                .on_press_tx(move |s: &mut State, tx| s.open_key(&bundle_name, &key_name, tx))
                .child(icon(&icons::KEY, 14.0, text_3()))
                .child(label(&key.name, MONO, text_1()).grow(1.0).min_w(0.0).wrap())
                .children((!grants.is_empty()).then(|| el().size(6.0, 6.0).radius(3.0).fill(strom())))
                .child(label(note, META, if grants.is_empty() { text_3() } else { text_2() })),
        );
    }
    col().key(format!("key-group-{}", bundle.name)).w_full().gap(4.0).child(head).child(list)
}

// ---------------------------------------------------------------------------
// Sheets and the add dialog
// ---------------------------------------------------------------------------

pub fn overlays(state: &State, look: Look) -> Vec<El> {
    let mut out = Vec::new();
    if state.model.screen != Screen::Keys {
        return out;
    }
    let me = state.model.data.as_ref().map(|d| d.me.id.clone()).unwrap_or_default();
    match &state.keys.open {
        Some(Open::Key { bundle, name }) => {
            if let Some((b, key)) = state.keys.bundle(bundle).and_then(|b| b.keys.iter().find(|k| &k.name == name).map(|k| (b, k))) {
                out.push(super::time::modal_shell("key-sheet", &key.name, 560.0, look, close_sheet, key_sheet(state, b, key, &me)));
            }
        }
        Some(Open::Bundle(bundle)) => {
            if let Some(b) = state.keys.bundle(bundle) {
                out.push(super::time::modal_shell("key-sheet", &bundle_label(b), 560.0, look, close_sheet, bundle_sheet(state, b, &me)));
            }
        }
        None => {}
    }
    if let Some(form) = &state.keys.add {
        out.push(super::time::modal_shell("key-add", "Schlüssel hinzufügen", 560.0, look, close_add, add_form(state, form)));
    }
    out
}

fn close_sheet(state: &mut State, tx: &mut Tx) {
    state.close_keys_sheet();
    tx.blur();
}

fn close_add(state: &mut State, tx: &mut Tx) {
    state.close_add_keys(tx);
}

fn part(title: &str, hint: Option<String>, content: El) -> El {
    col().w_full().gap(8.0).pt(14.0).border_sides([1.0, 0.0, 0.0, 0.0], line())
        .child(label(title, META_STRONG, text_2()))
        .children(hint.map(|h| label(h, META, text_3()).wrap()))
        .child(content)
}

fn error_line(error: &str) -> El {
    label(error, META, glut()).wrap().role("status")
}

fn key_sheet(state: &State, bundle: &Bundle, key: &keys::KeyRow, me: &str) -> El {
    let mut lede = if bundle.personal { "Nur für dich".to_string() } else { format!("Sammlung {}", bundle.name) };
    if key.version > 0 && let Some(at) = key.changed_at.as_deref().and_then(|at| ago(Some(at))) {
        lede.push_str(&format!(" · Wert {} {at}", if key.version > 1 { "geändert" } else { "gespeichert" }));
    }
    if !key.services.is_empty() {
        lede.push_str(&format!(" · auch „{}“", key.services.join("“, „")));
    }
    let bundle_name = bundle.name.clone();
    let mut sheet = col().w_full().gap(14.0)
        .child(row().w_full().gap(8.0).center_y()
            .child(label(lede, META, text_2()).grow(1.0).min_w(0.0).wrap())
            .child(ghost("key-open-bundle", "Sammlung", None, move |s, tx| s.open_key_bundle(&bundle_name, tx))))
        .children(state.keys.error.as_deref().map(error_line));
    sheet = sheet.child(part("Wert", None, if bundle.usable {
        reveal(state, bundle, key)
    } else {
        label(if bundle.always_ask {
            format!("Für diese Sammlung fragt man jedes Mal {}. Lass deinen Agent danach fragen.", bundle.owner.name)
        } else {
            format!("Du hast keinen Dauerzugriff. {} kann ihn dir geben, oder dein Agent fragt danach.", bundle.owner.name)
        }, BODY, text_2()).wrap()
    }));
    if bundle.mine {
        sheet = sheet.child(part("Neuer Wert", Some("Zum Wechseln, nachdem du ihn beim Anbieter geändert hast. Der alte bleibt als frühere Version.".into()),
            row().w_full().gap(8.0).center_y()
                .child(
                    well(text_input(&state.keys.new_value, MONO).key("key-new-value").label(format!("Neuer Wert für {}", key.name))
                        .single_line().secure().w_full().h(40.0).px(12.0).py(9.0).radius(12.0).color(text_1()).max_len(crate::text_limits::CREDENTIAL)
                        .on_edit(|s: &mut State| &mut s.keys.new_value)
                        .on_submit(|s: &mut State, tx| s.save_new_value(tx)))
                    .placeholder("Wert einfügen", text_3()).grow(1.0),
                )
                .child(ghost("key-new-value-save", "Speichern", None, |s, tx| s.save_new_value(tx))
                    .disabled(state.keys.new_value.text.is_empty() || state.pending.is_some()))));
    }
    let hint = if bundle.personal {
        "Nur du. Deine Agents fragen dich jedes Mal. Zum Teilen verschiebst du ihn in eine Sammlung.".to_string()
    } else {
        format!("Gilt für {} in {}. Agents fragen trotzdem jedes Mal, ihre Person gibt frei.",
            if bundle.keys.len() == 1 { "diesen Schlüssel".to_string() } else { format!("alle {} Schlüssel", bundle.keys.len()) }, bundle.name)
    };
    sheet = sheet.child(part("Wer ihn nutzen darf", Some(hint), if bundle.personal { el() } else { access(state, bundle, me) }));
    sheet = sheet.child(grants(state, bundle, key, me));
    if bundle.mine {
        sheet = sheet.children(versions(state, bundle, key)).child(manage(state, bundle, key));
    }
    sheet
}

/// The value, masked until asked for (the web's `Reveal`).
fn reveal(state: &State, bundle: &Bundle, key: &keys::KeyRow) -> El {
    let shown = state.keys.shown.as_ref().filter(|s| s.bundle == bundle.name && s.name == key.name);
    let (b1, n1, b2, n2) = (bundle.name.clone(), key.name.clone(), bundle.name.clone(), key.name.clone());
    let field = match shown {
        // A secure field, revealed: the characters show, every other protection stays.
        Some(shown) => well(text_input(&shown.text, MONO).key("key-value").label(format!("Wert von {}", key.name))
            .single_line().secure().revealed(true).read_only(true).w_full().h(40.0).px(12.0).py(9.0).radius(12.0).color(text_1())),
        None => well(label("••••••••••••••••", MONO, text_3()).key("key-value").label(format!("{}, verdeckt", key.name))
            .w_full().h(40.0).px(12.0).py(9.0).radius(12.0)),
    };
    let busy = state.pending.is_some();
    col().w_full().gap(6.0)
        .child(row().w_full().gap(8.0).center_y()
            .child(field.grow(1.0).min_w(0.0))
            .child(ghost("key-reveal", if shown.is_some() { "Verbergen" } else { "Anzeigen" }, None,
                move |s, tx| s.reveal_key(&b1, &n1, false, tx)).disabled(busy))
            .child(ghost("key-copy", if state.keys.copied.is_some() { "Kopiert" } else { "Kopieren" }, Some(&icons::COPY),
                move |s, tx| s.reveal_key(&b2, &n2, true, tx)).disabled(busy)))
        .child(label(if shown.is_some() {
            "Verschwindet nach 30 Sekunden wieder."
        } else {
            "Anzeigen und Kopieren werden im Verlauf vermerkt. Eine Kopie löscht sich nach einer Minute aus der Zwischenablage."
        }, META, text_3()).wrap())
}

/// Standing access: the responsible person, people, roles and groups; give and take it.
fn access(state: &State, bundle: &Bundle, me: &str) -> El {
    let Some(overview) = state.keys.overview() else { return el() };
    let mut list = col().w_full().gap(2.0);
    list = list.child(row().w_full().min_h(36.0).center_y()
        .child(label(format!("{} · verantwortlich", person_name(&bundle.owner, me)), BODY, text_1()).grow(1.0).truncate()));
    let mut rows: Vec<(String, String, Subject)> = Vec::new();
    for p in bundle.access.people.iter().filter(|p| p.id != bundle.owner.id) {
        rows.push((format!("person-{}", p.handle), person_name(p, me), Subject::Person(p.handle.clone())));
    }
    for role in &bundle.access.roles {
        rows.push((format!("role-{role}"), role_words(role), Subject::Role(role.clone())));
    }
    for group in &bundle.access.groups {
        let members = overview.groups.iter().find(|g| &g.name == group)
            .map(|g| g.members.iter().map(|h| format!("@{h}")).collect::<Vec<_>>().join(", ")).unwrap_or_default();
        rows.push((format!("group-{group}"), if members.is_empty() { format!("Gruppe {group}") } else { format!("Gruppe {group} · {members}") }, Subject::Group(group.clone())));
    }
    let busy = state.pending.is_some();
    for (id, caption, subject) in rows {
        let name = bundle.name.clone();
        list = list.child(row().key(format!("key-access-{id}")).w_full().min_h(36.0).gap(8.0).center_y()
            .child(label(&caption, BODY, text_1()).grow(1.0).truncate())
            .children(bundle.mine.then(|| ghost(&format!("key-revoke-{id}"), "Entziehen", None, move |s, tx| {
                s.keys_submit(KeysEdit::Revoke { bundle: name.clone(), from: subject.clone() }, Action::Write, tx)
            }).disabled(busy))));
    }
    if !bundle.mine {
        return list.child(label(format!("Ändern kann das {}.", bundle.owner.name), META, text_3()));
    }
    let mut options: Vec<(String, String, Subject)> = overview.people.iter()
        .filter(|p| p.id != bundle.owner.id && !bundle.access.people.iter().any(|x| x.id == p.id))
        .map(|p| (format!("person-{}", p.handle), if p.name.is_empty() { format!("@{}", p.handle) } else { p.name.clone() }, Subject::Person(p.handle.clone())))
        .collect();
    options.extend(["member", "owner"].into_iter().filter(|r| !bundle.access.roles.iter().any(|x| x == r))
        .map(|r| (format!("role-{r}"), role_words(r), Subject::Role(r.into()))));
    options.extend(overview.groups.iter().filter(|g| !bundle.access.groups.contains(&g.name))
        .map(|g| (format!("group-{}", g.name), format!("Gruppe {}", g.name), Subject::Group(g.name.clone()))));
    if options.is_empty() {
        return list;
    }
    list = list.child(row().pt(4.0).child(ghost("key-give", "Zugriff geben", Some(&icons::PLUS), |s, _| s.keys.giving = !s.keys.giving).disabled(busy)));
    if state.keys.giving {
        let mut choices = row().key("key-give-choices").w_full().gap(6.0).flex_wrap();
        for (id, caption, subject) in options {
            let name = bundle.name.clone();
            choices = choices.child(ghost(&format!("key-give-{id}"), &caption, None, move |s, tx| {
                s.keys.giving = false;
                s.keys_submit(KeysEdit::Grant { bundle: name.clone(), to: subject.clone() }, Action::Write, tx)
            }));
        }
        list = list.child(choices);
    }
    list
}

/// Live grants on a key: who, which names, until when; end one early.
fn grants(state: &State, bundle: &Bundle, key: &keys::KeyRow, me: &str) -> El {
    let live: Vec<&Grant> = bundle.grants.iter().filter(|g| g.names.contains(&key.name) && live(g)).collect();
    let mut list = col().w_full().gap(2.0);
    if live.is_empty() {
        list = list.child(label("Gerade hat niemand eine Freigabe.", BODY, text_3()));
    }
    for grant in live {
        let mut line = format!("{} · bis {}", list_names(&grant.names), until(grant.until.as_deref().unwrap_or_default()));
        line.push_str(&if grant.fetched.is_empty() { " · noch nicht abgerufen".to_string() } else { format!(" · abgerufen: {}", list_names(&grant.fetched)) });
        if grant.automatic {
            line.push_str(" · nach Regel, ohne Nachfrage");
        }
        let id = grant.id.clone();
        list = list.child(row().key(format!("key-grant-{}", grant.id)).w_full().min_h(44.0).gap(10.0).center_y()
            .child(col().grow(1.0).min_w(0.0)
                .child(label(grantee(grant, me), BODY, text_1()).wrap())
                .child(label(line, META, text_3()).wrap()))
            .children((bundle.mine || grant.person.id == me).then(|| ghost(&format!("key-end-{}", grant.id), "Beenden", None,
                move |s, tx| s.keys_submit(KeysEdit::End { id: id.clone() }, Action::Write, tx)).disabled(state.pending.is_some()))));
    }
    part("Freigaben", Some("Wer den Schlüssel gerade benutzen darf, weil jemand die Anfrage in der Inbox freigegeben hat.".into()), list)
}

/// The retained older values; one comes back as the newest version.
fn versions(state: &State, bundle: &Bundle, key: &keys::KeyRow) -> Option<El> {
    let list = state.keys.versions.get(&(bundle.name.clone(), key.name.clone()))?.as_ref().ok()?;
    let older: Vec<&Version> = list.iter().filter(|v| v.version != key.version).collect();
    if older.is_empty() {
        return None;
    }
    let mut rows = col().w_full().gap(2.0);
    for version in older {
        let (b, n, v) = (bundle.name.clone(), key.name.clone(), version.version);
        rows = rows.child(row().key(format!("key-version-{v}")).w_full().min_h(36.0).gap(8.0).center_y()
            .child(label(format!("Version {v} · {}", ago(Some(&version.created_at)).unwrap_or_default()), BODY, text_2()).grow(1.0))
            .child(ghost(&format!("key-restore-{v}"), "Zurückholen", None, move |s, tx| {
                s.keys_submit(KeysEdit::Restore { bundle: b.clone(), name: n.clone(), version: v }, Action::Write, tx)
            }).disabled(state.pending.is_some())));
    }
    Some(part("Frühere Werte", Some("Falls ein neuer Wert nicht funktioniert: hol einen früheren zurück.".into()), rows))
}

/// Move to another of my collections, or delete after a confirmation that names the loss.
fn manage(state: &State, bundle: &Bundle, key: &keys::KeyRow) -> El {
    let targets: Vec<&Bundle> = state.keys.overview().map(|o| o.bundles.iter()
        .filter(|b| b.mine && b.name != bundle.name && !b.keys.iter().any(|k| k.name == key.name)).collect()).unwrap_or_default();
    let busy = state.pending.is_some();
    let mut out = col().w_full().gap(10.0).pt(14.0).border_sides([1.0, 0.0, 0.0, 0.0], line());
    if !targets.is_empty() {
        let mut moves = row().key("key-move").w_full().gap(6.0).center_y().flex_wrap().child(label("Verschieben nach", META, text_2()));
        for target in targets {
            let (b, n, to) = (bundle.name.clone(), key.name.clone(), target.name.clone());
            moves = moves.child(ghost(&format!("key-move-{}", target.name), &bundle_label(target), None, move |s, tx| {
                s.keys_submit(KeysEdit::Move { bundle: b.clone(), name: n.clone(), to: to.clone() }, Action::Moved { name: n.clone(), to: to.clone() }, tx)
            }).disabled(busy));
        }
        out = out.child(moves);
    }
    if !state.keys.erase {
        return out.child(row().w_full().justify_end().child(ghost("key-erase", "Löschen …", Some(&icons::TRASH), |s, _| s.keys.erase = true)));
    }
    let count = key.version.min(3);
    let grants: Vec<String> = bundle.grants.iter().filter(|g| g.names.contains(&key.name)).map(|g| format!("@{}", g.to.handle)).collect();
    let (b, n) = (bundle.name.clone(), key.name.clone());
    out.child(tile(col().key("key-erase-confirm").role("alertdialog").label(format!("{} löschen?", key.name)).w_full().padding(14.0).gap(8.0).radius(16.0))
        .child(label(format!("{} löschen?", key.name), TITLE, text_1()))
        .child(label(format!("• Der Wert und {} werden endgültig gelöscht. Zurückholen geht nicht.",
            if count == 1 { "seine gespeicherte Version".to_string() } else { format!("alle {count} gespeicherten Versionen") }), BODY, text_2()).wrap())
        .child(label(format!("• Agents können {} danach nicht mehr abrufen{}.", key.name,
            if grants.is_empty() { String::new() } else { format!(", auch nicht mit laufender Freigabe ({})", grants.join(", ")) }), BODY, text_2()).wrap())
        .child(label("• Wer den Wert schon gelesen hat, kann ihn weiter benutzen, bis du ihn beim Anbieter änderst.", BODY, text_2()).wrap())
        .child(row().w_full().gap(8.0).justify_end()
            .child(ghost("key-erase-cancel", "Abbrechen", None, |s, _| s.keys.erase = false))
            .child(ghost("key-erase-confirm-button", &format!("{} endgültig löschen", key.name), Some(&icons::TRASH), move |s, tx| {
                s.keys_submit(KeysEdit::Erase { bundle: b.clone(), name: n.clone() }, Action::Erased, tx)
            }).disabled(busy))))
}

fn bundle_sheet(state: &State, bundle: &Bundle, me: &str) -> El {
    let lede = if bundle.personal {
        "Deine eigenen Schlüssel. Niemand sonst sieht sie.".to_string()
    } else if bundle.owner.id == me {
        "Deine Sammlung".into()
    } else {
        format!("Sammlung von {}", person_name(&bundle.owner, me))
    };
    let mut sheet = col().w_full().gap(14.0).child(label(lede, META, text_2()))
        .children(state.keys.error.as_deref().map(error_line));
    if !bundle.personal {
        sheet = sheet.child(part("Wofür", None, if bundle.mine {
            row().w_full().gap(8.0).center_y()
                .child(input(&state.keys.purpose, "key-purpose", "Wofür diese Sammlung ist", "Wofür, z. B. Sprach- und Suchtests")
                    .max_len(crate::text_limits::KEY_PURPOSE).on_edit(|s: &mut State| &mut s.keys.purpose).on_submit(|s: &mut State, tx| s.save_purpose(tx)).grow(1.0))
                .child(ghost("key-purpose-save", "Speichern", None, |s, tx| s.save_purpose(tx))
                    .disabled(state.keys.purpose.text.trim() == bundle.purpose || state.keys.purpose.text.trim().is_empty()))
        } else {
            label(if bundle.purpose.is_empty() { "Keine Beschreibung." } else { &bundle.purpose }, BODY, text_2()).wrap()
        }));
        sheet = sheet.child(part("Wer sie nutzen darf",
            Some(format!("Nutzen dürfen: {}. Agents fragen trotzdem jedes Mal, ihre Person gibt frei.", access_words(bundle, me).join(", "))),
            access(state, bundle, me)));
        if bundle.mine {
            let (name, on) = (bundle.name.clone(), bundle.always_ask);
            sheet = sheet.child(row().w_full().gap(10.0).pt(14.0).border_sides([1.0, 0.0, 0.0, 0.0], line())
                .child(col().grow(1.0).min_w(0.0)
                    .child(label("Immer fragen", BODY, text_1()))
                    .child(label("Auch wer Zugriff hat, braucht für seinen Agent jedes Mal deine Freigabe. Für Bank, Zahlung und Ähnliches.", META, text_3()).wrap()))
                .child(super::time::checkbox("key-always-ask", if on { "An" } else { "Aus" }, on, move |s, tx| {
                    s.keys_submit(KeysEdit::AlwaysAsk { bundle: name.clone(), on: !on }, Action::Write, tx)
                })));
        }
    }
    let mut list = col().w_full().gap(2.0);
    if bundle.keys.is_empty() {
        list = list.child(label("Noch leer.", BODY, text_3()));
    }
    for key in &bundle.keys {
        let (b, n) = (bundle.name.clone(), key.name.clone());
        list = list.child(row().key(format!("key-sheet-row-{}", key.name)).role("button").label(&key.name).focusable(true).press_on_return()
            .w_full().min_h(36.0).px(8.0).center_y().radius(10.0).hover_fill(fill_1())
            .on_press_tx(move |s: &mut State, tx| s.open_key(&b, &n, tx))
            .child(label(&key.name, MONO, text_1()).wrap()));
    }
    sheet.child(part("Schlüssel", None, list))
}

fn add_form(state: &State, form: &AddForm) -> El {
    let (into, _) = state.add_target();
    let holds = |name: &str| into.is_some_and(|b| b.keys.iter().any(|k| k.name == name));
    let mut body = col().w_full().gap(14.0)
        .child(label("Name und Wert. Eine ganze .env-Datei kannst du auch einfügen.", META, text_2()).wrap());
    match &form.block {
        Some(block) => {
            let mut list = col().key("key-add-block").w_full().gap(2.0);
            for (name, _) in &block.entries {
                let mut line = row().key(format!("key-add-entry-{name}")).w_full().min_h(36.0).gap(10.0).center_y()
                    .child(label(name, MONO, text_1()).grow(1.0).min_w(0.0).wrap());
                line = if holds(name) {
                    let n = name.clone();
                    line.child(super::time::checkbox(&format!("key-add-replace-{name}"), "gibt es schon · Wert ersetzen", block.replace.contains(name), move |s, _| {
                        if let Some(Block { replace, .. }) = s.keys.add.as_mut().and_then(|f| f.block.as_mut()) {
                            if let Some(at) = replace.iter().position(|x| x == &n) { replace.remove(at); } else { replace.push(n.clone()); }
                        }
                    }))
                } else {
                    line.child(label("neu", META, minze()))
                };
                list = list.child(line);
            }
            body = body
                .child(label(format!("{} Die Werte bleiben verdeckt.", if block.entries.len() == 1 { "1 Name gefunden.".to_string() } else { format!("{} Namen gefunden.", block.entries.len()) }), BODY, text_2()))
                .child(well(list.padding(10.0)).radius(14.0))
                .children((!block.invalid.is_empty()).then(|| label(format!("Übersprungen: {}. Namen bestehen aus Großbuchstaben, Ziffern und _.", block.invalid.join(", ")), META, text_3()).wrap()))
                .child(row().child(ghost("key-add-single", "Doch nur einen Schlüssel", None, |s, _| {
                    if let Some(form) = &mut s.keys.add { form.block = None; form.done.clear(); }
                })));
        }
        None => {
            let name = keys::normalize_name(&form.name.text);
            body = body
                .child(col().w_full().gap(6.0)
                    .child(label("Name", META_STRONG, text_2()))
                    .child(input(&form.name, "key-add-name", "Name", "SPEECH_API_KEY").max_len(keys::NAME_MAX)
                        .on_edit(|s: &mut State| &mut s.keys.add.as_mut().unwrap().name)
                        .on_input_paste(|s: &mut State, content: &rune::ClipboardContent, _| s.paste_into_add(content.text(), true)))
                    .children((!name.is_empty() && holds(&name)).then(|| label(format!("{name} gibt es hier schon."), META, text_3()))))
                .child(col().w_full().gap(6.0)
                    .child(label("Wert", META_STRONG, text_2()))
                    .child(well(text_input(&form.value, MONO).key("key-add-value").label("Wert").single_line().secure()
                        .w_full().h(44.0).px(14.0).py(11.0).radius(12.0).color(text_1()).max_len(crate::text_limits::CREDENTIAL)
                        .on_edit(|s: &mut State| &mut s.keys.add.as_mut().unwrap().value)
                        .on_input_paste(|s: &mut State, content: &rune::ClipboardContent, _| s.paste_into_add(content.text(), false))
                        .on_submit(|s: &mut State, tx| s.save_add_keys(tx)))
                        .placeholder("Wert einfügen", text_3()))
                    .child(label(STORED_NOTE, META, text_3()).wrap()));
        }
    }
    let mut targets = row().key("key-add-where").w_full().gap(6.0).flex_wrap();
    let mut choices = vec![(Target::Personal, "Nur für dich".to_string())];
    if let Some(overview) = state.keys.overview() {
        choices.extend(overview.bundles.iter().filter(|b| b.mine && !b.personal).map(|b| (Target::Bundle(b.name.clone()), format!("Sammlung {}", b.name))));
    }
    choices.push((Target::New, "Neue Sammlung für das Team …".into()));
    for (index, (target, caption)) in choices.into_iter().enumerate() {
        let selected = form.target == target;
        let pick = target.clone();
        targets = targets.child(ghost(&format!("key-add-target-{index}"), &caption, selected.then_some(&icons::CHECK), move |s, tx| {
            if let Some(form) = &mut s.keys.add {
                form.target = pick.clone();
                form.done.clear();
                form.error = None;
            }
            if pick == Target::New { tx.focus("key-add-fresh", true); }
        }).a11y_selected(selected));
    }
    let hint = match &form.target {
        Target::Personal => "Nur du siehst ihn. Teilen kannst du ihn später.".to_string(),
        Target::New => "Eine Sammlung teilst du mit Personen, Rollen oder Gruppen.".into(),
        Target::Bundle(name) => format!("Nutzen dürfen, wer Zugriff auf {name} hat."),
    };
    body = body.child(col().w_full().gap(6.0).child(label("Wo", META_STRONG, text_2())).child(targets).child(label(hint, META, text_3()).wrap()));
    if form.target == Target::New {
        body = body.child(row().w_full().gap(8.0)
            .child(input(&form.fresh, "key-add-fresh", "Name der neuen Sammlung", "Name, z. B. Staging").max_len(crate::text_limits::SLUG)
                .on_edit(|s: &mut State| &mut s.keys.add.as_mut().unwrap().fresh).w(200.0))
            .child(input(&form.fresh_purpose, "key-add-fresh-purpose", "Wofür die Sammlung ist", "Wofür, z. B. Sprach- und Suchtests").max_len(crate::text_limits::KEY_PURPOSE)
                .on_edit(|s: &mut State| &mut s.keys.add.as_mut().unwrap().fresh_purpose).grow(1.0)));
    }
    let ready = match &form.block {
        Some(block) => block.entries.iter().any(|(n, _)| !holds(n) || block.replace.contains(n)),
        None => !form.name.text.trim().is_empty() && !form.value.text.is_empty(),
    };
    let count = form.block.as_ref().map(|b| b.entries.iter().filter(|(n, _)| !holds(n) || b.replace.contains(n)).count());
    body.children(form.error.as_deref().map(error_line))
        .child(row().w_full().justify_end().child(
            ghost("key-add-save", &count.map_or_else(|| "Speichern".to_string(), |n| format!("{n} speichern")), None, |s, tx| s.save_add_keys(tx))
                .disabled(!ready || state.pending.is_some()),
        ))
}

// ---------------------------------------------------------------------------
// Scenes
// ---------------------------------------------------------------------------

pub mod scenes {
    use super::*;
    use crate::api::Api;

    /// The made-up team of the Inbox scenes, then the key page with its demo collections.
    pub fn page(state: &mut State) {
        if let Some(mock) = &mut state.mock {
            crate::mock::inbox::fragen(mock);
            mock.keys = crate::mock::keys::MockKeys::seed(&mock.data.me);
            if let Ok(snapshot) = mock.snapshot() {
                state.model.replace(snapshot);
            }
        }
        state.show(Screen::Keys, &mut Tx::default());
    }

    pub fn key(state: &mut State) {
        page(state);
        state.open_key("lantern-test", "LANTERN_TEST_TOKEN", &mut Tx::default());
    }

    pub fn bundle(state: &mut State) {
        page(state);
        state.open_key_bundle("lantern-test", &mut Tx::default());
    }

    pub fn add(state: &mut State) {
        page(state);
        state.open_add_keys(&mut Tx::default());
    }

    /// A pasted `.env` block with made-up names; its values are never drawn.
    pub fn env(state: &mut State) {
        add(state);
        if let Some(form) = &mut state.keys.add {
            form.target = Target::Bundle("lantern-test".into());
        }
        state.paste_into_add("# Testumgebung\nLANTERN_TEST_TOKEN=demo-eins\nLANTERN_ARCHIVE_KEY=demo-zwei\nlantern_lower=demo-drei\n", true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grant_ends_at_the_servers_time_in_either_format() {
        let ended = Grant { until: Some("2020-01-01 05:17:55.765+00".into()), ..Grant::default() };
        let running = Grant { until: Some((chrono::Utc::now() + chrono::TimeDelta::minutes(30)).format("%Y-%m-%d %H:%M:%S%.3f+00").to_string()), ..Grant::default() };
        let rfc = Grant { until: Some((chrono::Utc::now() + chrono::TimeDelta::minutes(30)).to_rfc3339()), ..Grant::default() };
        assert!(!live(&ended));
        assert!(live(&running) && live(&rfc));
        assert_eq!(until("2020-01-01 05:17:55.765+00"), chrono::DateTime::parse_from_rfc3339("2020-01-01T05:17:55+00:00").unwrap()
            .with_timezone(&chrono::Local).format("%-d.%-m., %H:%M").to_string());
    }
}
