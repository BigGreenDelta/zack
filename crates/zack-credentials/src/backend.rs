//! No fallback store. In particular, never accept a library's in-memory mock on an unsupported OS.
use super::UNAVAILABLE;

enum Action<'a> {
    Check,
    Read,
    Write(&'a [u8]),
    Delete,
}
const SERVICE: &str = "zack-profile";

#[cfg(target_os = "linux")]
fn apply(account: &str, action: Action) -> Result<Vec<u8>, secret_service::Error> {
    use secret_service::{EncryptionType, Error, blocking::SecretService};
    use std::collections::HashMap;

    // Use the persistent default collection only. Never ask a headless caller to unlock it.
    let service = SecretService::connect(EncryptionType::Dh)?;
    let collection = service.get_default_collection()?;
    collection.ensure_unlocked()?;
    let attrs = HashMap::from([("service", SERVICE), ("account", account)]);
    match action {
        Action::Check => {}
        Action::Write(bytes) => {
            collection.create_item("Zack sign-in", attrs, bytes, true, "application/json")?;
        }
        Action::Read | Action::Delete => {
            let items = collection.search_items(attrs)?;
            let [item] = items.as_slice() else {
                return Err(Error::NoResult);
            };
            item.ensure_unlocked()?;
            if matches!(action, Action::Read) {
                return item.get_secret();
            }
            item.delete()?;
        }
    }
    Ok(vec![])
}

#[cfg(any(target_os = "macos", windows))]
fn apply(account: &str, action: Action) -> Result<Vec<u8>, keyring::Error> {
    let entry = keyring::Entry::new(SERVICE, account)?;
    match action {
        Action::Check => match entry.get_secret() {
            Err(keyring::Error::NoEntry) | Ok(_) => {}
            Err(error) => return Err(error),
        },
        Action::Read => return entry.get_secret(),
        Action::Write(bytes) => entry.set_secret(bytes)?,
        Action::Delete => entry.delete_credential()?,
    }
    Ok(vec![])
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn apply(_: &str, _: Action) -> Result<Vec<u8>, ()> {
    Err(())
}

pub fn check() -> Result<(), &'static str> {
    apply("availability", Action::Check)
        .map(|_| ())
        .map_err(|_| super::SETUP)
}
pub fn get(account: &str) -> Result<Vec<u8>, &'static str> {
    apply(account, Action::Read).map_err(|_| UNAVAILABLE)
}
pub fn put(account: &str, bytes: &[u8]) -> Result<(), &'static str> {
    apply(account, Action::Write(bytes))
        .map(|_| ())
        .map_err(|_| UNAVAILABLE)
}
pub fn delete(account: &str) -> Result<(), &'static str> {
    apply(account, Action::Delete)
        .map(|_| ())
        .map_err(|_| UNAVAILABLE)
}
