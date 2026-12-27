//! Transport keys. Everything here is derived from the deployment root, so
//! tokens and digests survive a restart and share no key with the vault.
use base64::{
    Engine,
    engine::general_purpose::{STANDARD_NO_PAD, URL_SAFE_NO_PAD},
};
use ring::{
    aead, digest, hkdf, hmac,
    rand::{SecureRandom, SystemRandom},
};
use zack_vault::VaultRoot;
use zeroize::Zeroize;

/// The deployment root from its settings. Rows name the epoch that sealed them, so
/// `ZACK_KEY_EPOCH` keeps the number of the current key once the previous one is
/// retired. Without it the first rotation counts as epoch 2.
pub fn vault_root(
    current: &str,
    previous: Option<&str>,
    epoch: Option<&str>,
) -> Result<VaultRoot, String> {
    let mut root = VaultRoot::from_env_keys(current, previous).map_err(|_| {
        "ZACK_REQUEST_SECRET_KEY and ZACK_PREVIOUS_REQUEST_SECRET_KEY must be different keys of 32 bytes in base64"
    })?;
    let Some(epoch) = epoch else {
        return Ok(root);
    };
    // The database stores epochs as positive bigint values.
    let epoch = epoch
        .trim()
        .parse()
        .ok()
        .filter(|n| (1..=i64::MAX.cast_unsigned()).contains(n))
        .ok_or("ZACK_KEY_EPOCH must be a positive number")?;
    if epoch == 1 && !root.previous_keys.is_empty() {
        return Err("ZACK_KEY_EPOCH must be above 1 while a previous key is set".into());
    }
    let mut numbered = VaultRoot::new(epoch, *root.key_bytes());
    for (_, key) in std::mem::take(&mut root.previous_keys) {
        numbered.previous_keys.push((epoch - 1, key));
    }
    Ok(numbered)
}

/// The current root comes first. Earlier roots only verify and open.
pub struct KeyRing(Vec<[u8; 32]>);

impl Drop for KeyRing {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

pub fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    SystemRandom::new()
        .fill(&mut bytes)
        .expect("operating system randomness");
    bytes
}
pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    digest::digest(&digest::SHA256, bytes)
        .as_ref()
        .try_into()
        .expect("SHA-256 length")
}
pub fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}
/// Accepts both alphabets, with or without padding.
pub fn unb64(text: &str) -> Option<Vec<u8>> {
    let text = text.trim_end_matches('=');
    URL_SAFE_NO_PAD
        .decode(text)
        .or_else(|_| STANDARD_NO_PAD.decode(text))
        .ok()
}
/// Constant-time equality for secrets and digests.
pub fn same(a: &[u8], b: &[u8]) -> bool {
    let key = hmac::Key::new(hmac::HMAC_SHA256, &random::<32>());
    hmac::verify(&key, b, hmac::sign(&key, a).as_ref()).is_ok()
}

fn framed(parts: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    for part in parts {
        out.extend((part.len() as u64).to_be_bytes());
        out.extend(*part);
    }
    out
}

impl KeyRing {
    /// Without a deployment root the ring lives as long as this process.
    pub fn new(root: Option<&VaultRoot>) -> Self {
        Self(match root {
            None => vec![random()],
            Some(root) => std::iter::once(*root.key_bytes())
                .chain(root.previous_keys.iter().map(|(_, key)| *key))
                .collect(),
        })
    }
    fn derive(root: &[u8; 32], purpose: &str) -> [u8; 32] {
        let mut out = [0; 32];
        hkdf::Salt::new(hkdf::HKDF_SHA256, b"zack-server/v1")
            .extract(root)
            .expand(&[purpose.as_bytes()], hkdf::HKDF_SHA256)
            .and_then(|okm| okm.fill(&mut out))
            .expect("HKDF output length");
        out
    }
    fn mac_with(root: &[u8; 32], purpose: &str, parts: &[&[u8]]) -> [u8; 32] {
        let key = hmac::Key::new(hmac::HMAC_SHA256, &Self::derive(root, purpose));
        hmac::sign(&key, &framed(parts))
            .as_ref()
            .try_into()
            .expect("HMAC length")
    }
    pub fn mac(&self, purpose: &str, parts: &[&[u8]]) -> [u8; 32] {
        Self::mac_with(&self.0[0], purpose, parts)
    }
    /// One tag per root, the current one first. A one-time value spent before a
    /// key rotation is recognized by the later ones.
    pub fn macs(&self, purpose: &str, parts: &[&[u8]]) -> Vec<[u8; 32]> {
        let tag = |root| Self::mac_with(root, purpose, parts);
        self.0.iter().map(tag).collect()
    }
    pub fn verify(&self, purpose: &str, parts: &[&[u8]], tag: &[u8]) -> bool {
        self.0
            .iter()
            .any(|root| same(&Self::mac_with(root, purpose, parts), tag))
    }
    /// `prefix` doubles as the MAC purpose, so token kinds never interchange.
    pub fn sign_token(&self, prefix: &str, payload: &[u8]) -> String {
        let tag = self.mac(prefix, &[payload]);
        format!("{prefix}{}", b64(&[payload, &tag].concat()))
    }
    pub fn open_token<const N: usize>(&self, prefix: &str, token: &str) -> Option<[u8; N]> {
        let bytes = URL_SAFE_NO_PAD.decode(token.strip_prefix(prefix)?).ok()?;
        if bytes.len() != N + 32 {
            return None;
        }
        let (payload, tag) = bytes.split_at(N);
        self.verify(prefix, &[payload], tag)
            .then(|| payload.try_into().expect("checked length"))
    }
    pub fn seal(&self, purpose: &str, aad: &[&[u8]], plain: &[u8]) -> Vec<u8> {
        let key = aead_key(&Self::derive(&self.0[0], purpose));
        let nonce = random::<12>();
        let mut data = plain.to_vec();
        key.seal_in_place_append_tag(
            aead::Nonce::assume_unique_for_key(nonce),
            aead::Aad::from(framed(aad)),
            &mut data,
        )
        .expect("bounded AEAD input");
        [nonce.as_slice(), &data].concat()
    }
    pub fn open(&self, purpose: &str, aad: &[&[u8]], sealed: &[u8]) -> Option<Vec<u8>> {
        let (nonce, data) = sealed.split_at_checked(12)?;
        self.0.iter().find_map(|root| {
            let mut data = data.to_vec();
            let plain = aead_key(&Self::derive(root, purpose))
                .open_in_place(
                    aead::Nonce::try_assume_unique_for_key(nonce).ok()?,
                    aead::Aad::from(framed(aad)),
                    &mut data,
                )
                .ok()?;
            Some(plain.to_vec())
        })
    }
}
fn aead_key(key: &[u8; 32]) -> aead::LessSafeKey {
    aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_256_GCM, key).expect("key length"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epochs_follow_the_settings() {
        let (a, b) = (b64(&[1; 32]), b64(&[2; 32]));
        let shape = |previous: Option<&str>, epoch: Option<&str>| {
            vault_root(&b, previous, epoch).map(|r| (r.epoch(), r.previous_keys.clone()))
        };
        assert_eq!(shape(None, None), Ok((1, vec![])));
        assert_eq!(shape(Some(&a), None), Ok((2, vec![(1, [1; 32])])));
        // The fallback is retired, then the key rotates once more.
        assert_eq!(shape(None, Some("2")), Ok((2, vec![])));
        assert_eq!(shape(Some(&a), Some("3")), Ok((3, vec![(2, [1; 32])])));
        for epoch in ["0", "-1", "x", "18446744073709551615"] {
            assert!(shape(None, Some(epoch)).is_err(), "{epoch}");
        }
        assert!(shape(Some(&a), Some("1")).is_err());
        assert!(shape(Some(&b), None).is_err());
        assert!(shape(Some("short"), None).is_err());
    }
    #[test]
    fn tokens_and_seals_are_bound_and_survive_rotation() {
        let old = KeyRing::new(Some(&VaultRoot::new(1, [1; 32])));
        let mut root = VaultRoot::new(2, [2; 32]);
        root.previous_keys.push((1, [1; 32]));
        let new = KeyRing::new(Some(&root));
        let token = old.sign_token("a_", b"1234");
        assert_eq!(new.open_token::<4>("a_", &token), Some(*b"1234"));
        assert_eq!(new.open_token::<5>("a_", &token), None);
        let other = token.replacen("a_", "b_", 1);
        assert_eq!(new.open_token::<4>("b_", &other), None);
        assert_eq!(
            old.open_token::<4>("a_", &new.sign_token("a_", b"1234")),
            None
        );
        let sealed = old.seal("s", &[b"x"], b"plain");
        assert_eq!(new.open("s", &[b"x"], &sealed).unwrap(), b"plain");
        assert!(new.open("s", &[b"y"], &sealed).is_none());
        assert!(new.open("s", &[b"x"], &sealed[..5]).is_none());
    }
}
