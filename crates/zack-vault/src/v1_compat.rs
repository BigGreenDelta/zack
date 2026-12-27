//! Import-only reader for the Node v1 wire format.
use crate::crypto::{decrypt, secret};
use base64::{Engine, engine::general_purpose::STANDARD};
use uuid::Uuid;
use zack_proto::{
    ErrorCode::{self, Forbidden},
    Secret,
};
use zeroize::Zeroizing;

fn open(key: &[u8], aad: &[u8], encoded: &str) -> Result<Zeroizing<Vec<u8>>, ErrorCode> {
    let mut bytes = STANDARD.decode(encoded).map_err(|_| Forbidden)?;
    if bytes.len() < 28 {
        return Err(Forbidden);
    }
    let (nonce, body) = bytes.split_at_mut(12);
    body.rotate_left(16);
    decrypt(key, nonce, aad, body)
}

#[allow(clippy::too_many_arguments)]
pub fn unseal_v1(
    kek: &[u8; 32],
    prev_kek: Option<&[u8; 32]>,
    workspace_identity: Uuid,
    bundle_id: Uuid,
    name: &str,
    version: i32,
    wrapped: &str,
    ciphertext: &str,
) -> Result<Secret, ErrorCode> {
    let aad = |purpose: &str| {
        serde_json::to_vec(&(
            "zack-keys-v1",
            workspace_identity,
            bundle_id,
            name,
            version,
            purpose,
        ))
        .map_err(|_| Forbidden)
    };
    let key_aad = aad("key")?;
    let dek = open(kek, &key_aad, wrapped)
        .or_else(|_| open(prev_kek.ok_or(Forbidden)?, &key_aad, wrapped))?;
    secret(open(&dek, &aad("value")?, ciphertext)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn node_vector() {
        let wrapped =
            "AwMDAwMDAwMDAwMDgolTpMjnGXOcVY+iuOxuRvpjFpj9hjVrr/7kZc4bJqq6MaNPhc3AsK4Sv0SoSIRx";
        let value = "BAQEBAQEBAQEBAQELda4AhYYjahHxD6uCGEjyGwpvWKRZuo7/jU=";
        let workspace = "00000000-0000-4000-8000-00000000000a".parse().unwrap();
        let bundle = "00000000-0000-4000-8000-00000000000b".parse().unwrap();
        let read =
            |key, prev, name, ct| unseal_v1(key, prev, workspace, bundle, name, 1, wrapped, ct);
        assert_eq!(
            read(&[1; 32], None, "DATABASE_URL", value)
                .unwrap()
                .expose()
                .as_bytes(),
            b"hello-zack"
        );
        assert_eq!(
            read(&[9; 32], Some(&[1; 32]), "DATABASE_URL", value)
                .unwrap()
                .expose(),
            "hello-zack"
        );
        assert!(read(&[1; 32], None, "OTHER", value).is_err());
        let mut damaged = STANDARD.decode(value).unwrap();
        damaged[12] ^= 1;
        assert!(read(&[1; 32], None, "DATABASE_URL", &STANDARD.encode(damaged)).is_err());
    }
}
