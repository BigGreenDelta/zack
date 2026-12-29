//! Diagnostics and removal also work for the desktop app's separate sign-in.
use super::*;
use crate::{commands, connect::APP_DIR};
use serde_json::{Value, json};
use zack_credentials::Storage;

fn metadata(dir: &Dir) -> Result<Value> {
    let bytes = dir.read_private(PROFILE)?;
    serde_json::from_slice(&bytes).map_err(|_| Error::invalid("Invalid sign-in profile."))
}

impl Store {
    /// Report the store even when there is no session bus to unlock it.
    pub fn show_stores(&self) -> Result<()> {
        let show = |name: &str, dir: &Dir| {
            let v = metadata(dir)?;
            let place = match &v["credential_store"] {
                v if v["keyring"].is_string() => "system keyring",
                Value::Null if v["refresh_token"] == "" => "signed out",
                Value::Null => "file (legacy)",
                v if v == "file" => "file",
                _ => "unknown store",
            };
            commands::print_line(&format!("{name} sign-in: {place}"))
        };
        for id in self.list()? {
            show(&id, &self.profile_dir(&id)?)?;
        }
        if let Ok(app) = self.home().child(APP_DIR)
            && app.entry(PROFILE).is_ok()
        {
            show(APP_DIR, &app)?;
        }
        Ok(())
    }

    pub(crate) async fn app_lock(&self) -> Result<ProfileLock> {
        let dir = self.home().private_child(APP_DIR)?;
        let lock = wait_lock(&dir, "profile.lock", LOCK_WAIT).await?;
        Ok(ProfileLock {
            lock,
            id: APP_DIR.into(),
            file_store: self.file_store,
        })
    }
}

impl ProfileLock {
    pub(crate) fn save_refresh(
        &self,
        profile: &Profile,
        refresh: &zack_credentials::Refresh,
    ) -> Result<()> {
        if profile.profile_id != self.id {
            return Err(Error::invalid("This lock belongs to another profile."));
        }
        refresh
            .save(json!(profile), |v| {
                let bytes = Zeroizing::new(v.to_string());
                own::write(self.dir(), PROFILE, bytes.as_bytes()).map_err(|e| e.to_string())
            })
            .map_err(Error::invalid)
    }

    /// Old versions of the command gave the person's profile a generated id.
    pub(crate) fn load_app(&self) -> Result<Profile> {
        let mut v = metadata(self.dir())?;
        if v["credential_store"]["keyring"].is_string() && v["profile_id"] != APP_DIR {
            return Err(Error::invalid("This is not the desktop sign-in."));
        }
        zack_credentials::open_for_setup(&mut v).map_err(Error::invalid)?;
        serde_json::from_value(v).map_err(|_| Error::invalid("Invalid desktop sign-in."))
    }

    /// A profile can outlive its listener, or a sweep can be interrupted. Leave no credentials
    /// there in either case. A locked keyring stops removal before the reference can disappear.
    pub(crate) fn forget(&self, mut profile: Profile, stays: bool) -> Result<()> {
        if matches!(profile.credential_store, Some(Storage::Keyring(_))) {
            zack_credentials::retire(&metadata(self.dir())?, &Value::Null)
                .map_err(Error::invalid)?;
        } else if !stays {
            return Ok(());
        }
        profile.credential_store = None;
        profile.clear_credentials();
        profile.proof_private_key_b64.zeroize();
        own::write(self.dir(), PROFILE, json!(profile).to_string().as_bytes())?;
        Ok(())
    }
}

/// When a new sign-in replaces an old one, retire the old entry after the atomic rename.
pub(super) fn publish(dir: &Dir, profile: &Value, bytes: &[u8], replacing: bool) -> Result<()> {
    let old = if replacing && dir.entry(PROFILE).is_ok() {
        Some(metadata(dir)?)
    } else {
        None
    };
    own::write(dir, PROFILE, bytes)?;
    if let Some(old) = old {
        zack_credentials::retire(&old, profile).map_err(Error::invalid)?;
    }
    Ok(())
}
