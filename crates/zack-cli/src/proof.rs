//! Installation proof. This file is the only place that fixes the signed bytes.
use crate::error::{Error, Result};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ed25519_dalek::{Signer, SigningKey};
use rand::{RngCore, rngs::OsRng};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

pub struct ProofKey(SigningKey);
pub struct ProofHeaders {
    pub timestamp: String,
    pub nonce: String,
    pub proof: String,
}

/// Method, path with query, body digest, token digest, Unix seconds and nonce, joined by LF.
/// Digests are lowercase hex SHA-256. The token is the bearer token, the posted refresh token on
/// `/oauth/token`, or the empty string. The server's `auth::proof_message` builds the same bytes.
pub fn message(
    method: &str,
    target: &str,
    body: &[u8],
    token: &str,
    timestamp: &str,
    nonce: &str,
) -> String {
    let digest = |b: &[u8]| hex::encode(Sha256::digest(b));
    [
        method,
        target,
        &digest(body),
        &digest(token.as_bytes()),
        timestamp,
        nonce,
    ]
    .join("\n")
}
pub fn random_hex<const N: usize>() -> String {
    let mut bytes = [0u8; N];
    OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}
/// PKCE S256 verifier and challenge.
pub fn pkce() -> (Zeroizing<String>, String) {
    let mut bytes = Zeroizing::new([0u8; 32]);
    OsRng.fill_bytes(&mut *bytes);
    let verifier = Zeroizing::new(URL_SAFE_NO_PAD.encode(*bytes));
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}

impl ProofKey {
    pub fn generate() -> Self {
        Self(SigningKey::generate(&mut OsRng))
    }
    pub fn from_b64(value: &str) -> Result<Self> {
        let bytes = Zeroizing::new(
            URL_SAFE_NO_PAD
                .decode(value)
                .map_err(|_| Error::invalid("invalid installation key"))?,
        );
        let bytes = Zeroizing::new(
            <[u8; 32]>::try_from(bytes.as_slice())
                .map_err(|_| Error::invalid("invalid installation key"))?,
        );
        Ok(Self(SigningKey::from_bytes(&bytes)))
    }
    pub fn private_b64(&self) -> String {
        URL_SAFE_NO_PAD.encode(*Zeroizing::new(self.0.to_bytes()))
    }
    pub fn public_b64(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.0.verifying_key().to_bytes())
    }
    pub fn sign(&self, method: &str, target: &str, body: &[u8], token: &str) -> ProofHeaders {
        let timestamp = crate::now().timestamp().to_string();
        let nonce = random_hex::<16>();
        let text = message(method, target, body, token, &timestamp, &nonce);
        let proof = URL_SAFE_NO_PAD.encode(self.0.sign(text.as_bytes()).to_bytes());
        ProofHeaders {
            timestamp,
            nonce,
            proof,
        }
    }
}

#[cfg(test)]
mod tests {
    /// Changing these bytes locks out every installation, so they are pinned here.
    #[test]
    fn signed_bytes_are_pinned() {
        assert_eq!(
            super::message("POST", "/a?b=1", b"{}", "", "1700000000", "n"),
            "POST\n/a?b=1\n44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a\ne3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\n1700000000\nn"
        );
    }
}
