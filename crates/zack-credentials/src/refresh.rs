//! Under the profile lock, prepare for the keyring disappearing after the server rotates.
//! Only the current keyring entry can open a pending reply. Replacing it retires that key.
use super::*;
use ring::{
    aead,
    rand::{SecureRandom, SystemRandom},
};
use serde_json::json;

pub struct Refresh(Option<Zeroizing<[u8; 32]>>);

fn cipher(key: &[u8]) -> Result<aead::LessSafeKey, &'static str> {
    aead::UnboundKey::new(&aead::AES_256_GCM, key)
        .map(aead::LessSafeKey::new)
        .map_err(|_| INVALID)
}

impl Refresh {
    /// Refuse to spend the old token unless the keyring accepted the recovery key.
    pub fn begin(profile: Value) -> Result<Self, &'static str> {
        match storage(&profile)? {
            Some(Storage::File) => return Ok(Self(None)),
            Some(Storage::Keyring(_)) => {}
            None => return Err(INVALID),
        }
        let mut key = Zeroizing::new([0; 32]);
        SystemRandom::new()
            .fill(&mut *key)
            .map_err(|_| UNAVAILABLE)?;
        seal_with(profile, false, Some(&key[..]))?;
        Ok(Self(Some(key)))
    }

    /// A lost network reply can still be retried, so keep the same key until success.
    pub fn save(
        &self,
        mut profile: Value,
        publish: impl FnOnce(&Value) -> Result<(), String>,
    ) -> Result<(), String> {
        let Some(key) = &self.0 else {
            return publish(&seal(profile, false)?);
        };
        let pending = !profile["refresh_unknown_since"].is_null();
        for delay in [0, 200, 400] {
            if delay != 0 {
                std::thread::sleep(std::time::Duration::from_millis(delay));
            }
            match seal_with(profile.clone(), false, pending.then_some(&key[..])) {
                Ok(metadata) => return publish(&metadata),
                Err(UNAVAILABLE) => {}
                Err(e) => return Err(e.into()),
            }
        }

        // Never include the proof key in the receipt, even inside the ciphertext.
        let id = account(&profile)?;
        let mut nonce = [0; aead::NONCE_LEN];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| UNAVAILABLE)?;
        let mut reply = Zeroizing::new(Vec::with_capacity(4096));
        serde_json::to_writer(
            &mut *reply,
            &(
                &profile["access_token"],
                &profile["refresh_token"],
                &profile["token_expires_at"],
                &profile["refresh_unknown_since"],
            ),
        )
        .map_err(|_| INVALID)?;
        cipher(&key[..])?
            .seal_in_place_append_tag(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::from(id.as_bytes()),
                &mut *reply,
            )
            .map_err(|_| INVALID)?;
        let fields = profile.as_object_mut().ok_or(INVALID)?;
        for name in FIELDS {
            if let Some(Value::String(mut secret)) = fields.remove(name) {
                secret.zeroize();
            }
        }
        profile["pending_refresh"] = json!({
            "generation":hex::encode(Sha256::digest(&key[..])),
            "nonce":hex::encode(nonce), "reply":hex::encode(&*reply),
        });
        publish(&profile)?;
        Err(UNAVAILABLE.into())
    }
}

pub(super) fn recover(
    profile: &mut Value,
    entry: &mut Value,
    id: &str,
) -> Result<(), &'static str> {
    let receipt = profile
        .as_object_mut()
        .ok_or(INVALID)?
        .remove("pending_refresh");
    let Some(Value::String(encoded)) = entry.as_object_mut().ok_or(INVALID)?.remove("recovery_key")
    else {
        return Ok(());
    };
    let encoded = Zeroizing::new(encoded);
    let Some(receipt) = receipt else {
        return Ok(());
    };
    let key = Zeroizing::new(hex::decode(encoded.as_bytes()).map_err(|_| INVALID)?);
    // A newer entry can already be durable even if its metadata rename failed.
    if receipt["generation"] != hex::encode(Sha256::digest(&key[..])) {
        return Ok(());
    }
    let decode =
        |field: &str| hex::decode(receipt[field].as_str().ok_or(INVALID)?).map_err(|_| INVALID);
    let mut reply = Zeroizing::new(decode("reply")?);
    let plain = cipher(&key)?
        .open_in_place(
            aead::Nonce::try_assume_unique_for_key(&decode("nonce")?).map_err(|_| INVALID)?,
            aead::Aad::from(id.as_bytes()),
            &mut reply,
        )
        .map_err(|_| INVALID)?;
    let [access, refresh, expires, since]: [Value; 4] =
        serde_json::from_slice(plain).map_err(|_| INVALID)?;
    entry["access_token"] = access;
    entry["refresh_token"] = refresh;
    entry["token_expires_at"] = expires;
    entry["refresh_unknown_since"] = since;
    Ok(())
}
