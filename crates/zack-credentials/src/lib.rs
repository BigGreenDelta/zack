//! The CLI and desktop app share one profile format and one OS entry per sign-in.
mod backend;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, Zeroizing};

pub const UNAVAILABLE: &str = "The system keyring is locked or did not respond. Unlock it or restart the keyring, then try again in the same user session.";
pub const MISSING: &str =
    "This sign-in is missing from the system keyring. Run zack connect to sign in again.";
const SETUP: &str = "The system keyring is locked or unavailable. Unlock it, or explicitly allow a plaintext profile with zack connect --store file or ZACK_CREDENTIAL_STORE=file.";
const INVALID: &str = "The keyring entry does not belong to this profile.";
const FIELDS: [&str; 3] = ["access_token", "refresh_token", "proof_private_key_b64"];

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Storage {
    File,
    Keyring(String),
}

pub fn file_requested() -> bool {
    std::env::var("ZACK_CREDENTIAL_STORE").as_deref() == Ok("file")
}

pub fn check(file: bool) -> Result<(), &'static str> {
    if file || file_requested() {
        return Ok(());
    }
    backend::check()
}

// A profile is not allowed to redirect another installation's tokens to its own origin.
// Include the connection so a re-connect can commit its new file before retiring the old entry.
fn account(profile: &Value) -> Result<String, &'static str> {
    let mut hash = Sha256::new();
    for k in [
        "profile_id",
        "origin",
        "workspace_id",
        "actor_id",
        "connection_id",
        "proof_public_key_b64",
    ] {
        let text = profile[k].as_str().ok_or(INVALID)?;
        hash.update((text.len() as u64).to_be_bytes());
        hash.update(text);
    }
    Ok(hex::encode(hash.finalize()))
}

fn storage(profile: &Value) -> Result<Option<Storage>, &'static str> {
    let store = serde_json::from_value(profile["credential_store"].clone()).map_err(|_| INVALID)?;
    if let Some(Storage::Keyring(id)) = &store
        && account(profile)? != *id
    {
        return Err(INVALID);
    }
    Ok(store)
}

/// The entry, including expiry and the replay window, is authoritative after a torn save.
pub fn open(profile: &mut Value) -> Result<(), &'static str> {
    let Some(Storage::Keyring(id)) = storage(profile)? else {
        return Ok(());
    };
    let bytes = Zeroizing::new(backend::get(&id)?);
    let mut entry: Value = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
    for k in FIELDS.into_iter().chain(["token_expires_at"]) {
        if !entry[k].is_string() {
            return Err(INVALID);
        }
        profile[k] = entry[k].take();
    }
    profile["refresh_unknown_since"] = entry["refresh_unknown_since"].take();
    Ok(())
}

/// Only a new sign-in or disconnect may proceed without the old entry.
pub fn open_for_setup(profile: &mut Value) -> Result<(), &'static str> {
    match open(profile) {
        Err(MISSING) => {
            for k in FIELDS {
                profile[k] = "".into();
            }
            Ok(())
        }
        result => result,
    }
}

/// Consume a copy for the file writer. The caller publishes it only after this succeeds.
pub fn seal(mut profile: Value, file: bool) -> Result<Value, &'static str> {
    let store = storage(&profile)?;
    if store == Some(Storage::File) || (store.is_none() && (file || file_requested())) {
        profile["credential_store"] = "file".into();
        return Ok(profile);
    }
    let id = account(&profile)?;
    let mut entry = serde_json::json!({
        "token_expires_at":profile["token_expires_at"],
        "refresh_unknown_since":profile["refresh_unknown_since"]
    });
    for k in FIELDS {
        entry[k] = profile
            .as_object_mut()
            .and_then(|v| v.remove(k))
            .ok_or(INVALID)?;
    }
    let mut bytes = Zeroizing::new(Vec::with_capacity(4096));
    serde_json::to_writer(&mut *bytes, &entry).map_err(|_| INVALID)?;
    for k in FIELDS {
        if let Value::String(s) = &mut entry[k] {
            s.zeroize();
        }
    }
    backend::put(&id, &bytes).map_err(|e| if store.is_none() { SETUP } else { e })?;
    profile["credential_store"] = serde_json::json!({"keyring":id});
    Ok(profile)
}

/// After a rotation the old token is spent. Try again while the server still replays the reply.
pub fn seal_rotated(profile: &Value) -> Result<Value, &'static str> {
    for delay in [200, 400] {
        match seal(profile.clone(), false) {
            Err(UNAVAILABLE) => std::thread::sleep(std::time::Duration::from_millis(delay)),
            result => return result,
        }
    }
    seal(profile.clone(), false)
}

/// Only retire the old connection after its replacement is visible.
pub fn retire(old: &Value, new: &Value) -> Result<(), &'static str> {
    if let Some(Storage::Keyring(id)) = storage(old)?
        && old["credential_store"] != new["credential_store"]
    {
        backend::delete(&id)?;
    }
    Ok(())
}
