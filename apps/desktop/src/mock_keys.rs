//! The demo's key store: invented collections, names and grants. It holds no values at all,
//! so a reveal in the demo is refused and nothing secret can reach a screen or a screenshot.

use super::Mock;
use crate::api::keys::*;
use crate::api::{ApiError, Outcome, Result};
use chrono::{TimeDelta, Utc};
use std::collections::HashMap;

#[derive(Default)]
pub struct MockKeys {
    pub overview: Overview,
    /// Retained versions by (collection, name), newest first.
    versions: HashMap<(String, String), Vec<Version>>,
}

fn who(id: &str, handle: &str, name: &str, kind: &str) -> Who {
    Who { id: id.into(), handle: handle.into(), name: name.into(), kind: kind.into() }
}

fn ago(hours: i64) -> String {
    (Utc::now() - TimeDelta::hours(hours)).to_rfc3339()
}

fn hence(minutes: i64) -> String {
    (Utc::now() + TimeDelta::minutes(minutes)).to_rfc3339()
}

fn row(name: &str, version: u32, hours: i64) -> KeyRow {
    KeyRow { name: name.into(), services: Vec::new(), version, changed_at: (version > 0).then(|| ago(hours)) }
}

impl MockKeys {
    /// Two shared collections, one of them a colleague's, and the person's own keys.
    pub fn seed(me: &crate::api::Actor) -> Self {
        let me = who(&me.id, &me.handle, &me.name, "human");
        let mara = who("mara", "mara", "Mara Lindqvist", "human");
        let jonas = who("jonas", "jonas", "Jonas Weber", "human");
        let scout = who("scout-robin", "scout-robin", "scout-robin", "agent");
        let mut lantern = Bundle {
            name: "lantern-test".into(),
            purpose: "Testumgebung von Lantern Chat".into(),
            owner: me.clone(),
            mine: true,
            usable: true,
            access: Access { people: vec![mara.clone()], roles: Vec::new(), groups: vec!["werkstatt".into()] },
            keys: vec![row("LANTERN_TEST_TOKEN", 2, 30), row("LANTERN_WEBHOOK_SECRET", 1, 70), row("LANTERN_REGION", 0, 0)],
            grants: vec![Grant {
                id: "grant-1".into(),
                to: scout,
                person: me.clone(),
                names: vec!["LANTERN_TEST_TOKEN".into()],
                fetched: vec!["LANTERN_TEST_TOKEN".into()],
                until: Some(hence(24)),
                automatic: false,
            }],
            ..Bundle::default()
        };
        lantern.keys[0].services = vec!["lantern".into()];
        let staging = Bundle {
            name: "werkstatt-staging".into(),
            purpose: "Staging-Server der Werkstatt".into(),
            owner: jonas.clone(),
            mine: false,
            usable: false,
            always_ask: true,
            access: Access { people: vec![me.clone()], roles: vec!["member".into()], groups: Vec::new() },
            keys: vec![row("STAGING_DATABASE_URL", 3, 200), row("STAGING_MAIL_PASSWORD", 1, 400)],
            ..Bundle::default()
        };
        let own = Bundle {
            name: "personal".into(),
            personal: true,
            owner: me.clone(),
            mine: true,
            usable: true,
            keys: vec![row("KARTEN_API_KEY", 1, 5)],
            ..Bundle::default()
        };
        let mut versions = HashMap::new();
        versions.insert(
            ("lantern-test".to_string(), "LANTERN_TEST_TOKEN".to_string()),
            vec![Version { version: 2, created_at: ago(30) }, Version { version: 1, created_at: ago(300) }],
        );
        Self {
            overview: Overview {
                people: vec![me, mara, jonas, who("lea", "lea", "Lea Sommer", "human")],
                groups: vec![Group { name: "werkstatt".into(), members: vec!["mara".into(), "jonas".into()] }],
                bundles: vec![lantern, staging, own],
            },
            versions,
        }
    }

    fn bundle(&mut self, name: &str) -> Result<&mut Bundle> {
        self.overview.bundles.iter_mut().find(|b| b.name == name)
            .ok_or_else(|| ApiError::local(&format!("Die Sammlung {name} gibt es nicht.")))
    }

    fn save(&mut self, bundle: &str, name: &str, overwrite: bool) -> Result<u32> {
        let b = self.bundle(bundle)?;
        let version = match b.keys.iter_mut().find(|k| k.name == name) {
            Some(_) if !overwrite => return Err(ApiError::local(&format!("{name} gibt es schon in {bundle}."))),
            Some(key) => {
                key.version += 1;
                key.changed_at = Some(Utc::now().to_rfc3339());
                key.version
            }
            None => {
                b.keys.push(KeyRow { name: name.into(), version: 1, changed_at: Some(Utc::now().to_rfc3339()), ..KeyRow::default() });
                1
            }
        };
        self.versions.entry((bundle.into(), name.into())).or_default()
            .insert(0, Version { version, created_at: Utc::now().to_rfc3339() });
        Ok(version)
    }
}

impl Mock {
    pub(super) fn load_keys(&self, page: &KeysPage) -> Result<KeysData> {
        Ok(match page {
            KeysPage::Overview => KeysData::Overview(self.keys.overview.clone()),
            KeysPage::Versions { bundle, name } => {
                KeysData::Versions(self.keys.versions.get(&(bundle.clone(), name.clone())).cloned().unwrap_or_default())
            }
        })
    }

    pub(super) fn edit_keys(&mut self, edit: KeysEdit) -> Result<Outcome> {
        let me = self.data.me.clone();
        let keys = &mut self.keys;
        let mut outcome = Outcome::default();
        match edit {
            KeysEdit::Create { bundle, purpose, variables } => {
                if keys.overview.bundles.iter().any(|b| b.name == bundle) {
                    return Err(ApiError::local(&format!("Die Sammlung {bundle} gibt es schon.")));
                }
                keys.overview.bundles.push(Bundle {
                    name: bundle,
                    purpose,
                    owner: who(&me.id, &me.handle, &me.name, "human"),
                    mine: true,
                    usable: true,
                    keys: variables.into_iter().map(|n| row(&n, 0, 0)).collect(),
                    ..Bundle::default()
                });
            }
            KeysEdit::Set { bundle, name, value } => {
                drop(value);
                let version = keys.save(&bundle, &name, true)?;
                outcome.notice = Some(if version > 1 {
                    format!("Neuer Wert für {name} gespeichert. Programme bekommen ihn beim nächsten Start.")
                } else {
                    format!("{name} gespeichert.")
                });
            }
            KeysEdit::Import { bundle, entries, overwrite } => {
                let names: Vec<String> = entries.iter().map(|(n, _)| n.clone()).collect();
                drop(entries);
                for name in &names {
                    keys.save(&bundle, name, overwrite)?;
                }
                outcome.notice = Some(format!("{} gespeichert.", list_names(&names)));
            }
            KeysEdit::Grant { bundle, to } => {
                let person = match &to {
                    Subject::Person(handle) => keys.overview.people.iter().find(|p| &p.handle == handle).cloned(),
                    _ => None,
                };
                let b = keys.bundle(&bundle)?;
                match to {
                    Subject::Person(_) => b.access.people.extend(person),
                    Subject::Role(role) => b.access.roles.push(role),
                    Subject::Group(group) => b.access.groups.push(group),
                }
            }
            KeysEdit::Revoke { bundle, from } => {
                let b = keys.bundle(&bundle)?;
                match &from {
                    Subject::Person(handle) => b.access.people.retain(|p| &p.handle != handle),
                    Subject::Role(role) => b.access.roles.retain(|r| r != role),
                    Subject::Group(group) => b.access.groups.retain(|g| g != group),
                }
                outcome.notice = Some(format!("Kein Dauerzugriff mehr auf {bundle}.{}", rotate_hint(&[])));
            }
            KeysEdit::Purpose { bundle, purpose } => keys.bundle(&bundle)?.purpose = purpose,
            KeysEdit::AlwaysAsk { bundle, on } => keys.bundle(&bundle)?.always_ask = on,
            KeysEdit::Move { bundle, name, to } => {
                let from = keys.bundle(&bundle)?;
                let at = from.keys.iter().position(|k| k.name == name)
                    .ok_or_else(|| ApiError::local(&format!("{name} gibt es in {bundle} nicht.")))?;
                let key = from.keys.remove(at);
                keys.bundle(&to)?.keys.push(key);
            }
            KeysEdit::Erase { bundle, name } => {
                keys.bundle(&bundle)?.keys.retain(|k| k.name != name);
                keys.versions.remove(&(bundle, name.clone()));
                outcome.notice = Some(format!("{name} ist gelöscht."));
            }
            KeysEdit::Restore { bundle, name, version } => {
                keys.save(&bundle, &name, true)?;
                outcome.notice = Some(format!(
                    "Version {version} von {name} gilt wieder. Programme bekommen sie beim nächsten Start."
                ));
            }
            KeysEdit::End { id } => {
                let mut fetched = Vec::new();
                for b in &mut keys.overview.bundles {
                    if let Some(at) = b.grants.iter().position(|g| g.id == id) {
                        fetched = b.grants.remove(at).fetched;
                    }
                }
                outcome.notice = Some(format!("Freigabe beendet.{}", rotate_hint(&fetched)));
            }
            KeysEdit::Reveal { .. } => {
                return Err(ApiError::local("In der Demo gibt es keine Werte zum Anzeigen."));
            }
        }
        Ok(outcome)
    }
}
