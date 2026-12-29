//! Versioned envelopes. Integers and field lengths are big endian, UUIDs are raw bytes.
use crate::VaultRoot;
use ring::{
    aead, hkdf,
    rand::{SecureRandom, SystemRandom},
};
use sqlx::{Row, postgres::PgRow};
use zack_proto::{
    ErrorCode::{self, Forbidden, Unavailable},
    Id, KeyUse, Secret,
};
use zeroize::Zeroizing;

pub struct Binding<'a> {
    pub workspace: Id,
    pub collection: Id,
    pub object: Id,
    pub name: &'a str,
    pub version: i64,
    /// Where Zack may send this value. Moving or clearing it makes the value unreadable.
    pub r#use: Option<&'a KeyUse>,
}

pub struct Envelope {
    pub epoch: i64,
    pub salt: Vec<u8>,
    pub wrapping_nonce: Vec<u8>,
    pub wrapped_dek: Vec<u8>,
    pub data_nonce: Vec<u8>,
    pub ciphertext: Vec<u8>,
}

impl Envelope {
    /// Everything but the epoch, for a table that keeps it in one column.
    pub fn parts(self) -> Vec<Vec<u8>> {
        vec![
            self.salt,
            self.wrapping_nonce,
            self.wrapped_dek,
            self.data_nonce,
            self.ciphertext,
        ]
    }
    pub fn from_parts(epoch: i64, parts: Vec<Vec<u8>>) -> Result<Self, ErrorCode> {
        let [salt, wrapping_nonce, wrapped_dek, data_nonce, ciphertext] =
            parts.try_into().map_err(|_| Unavailable)?;
        Ok(Self {
            epoch,
            salt,
            wrapping_nonce,
            wrapped_dek,
            data_nonce,
            ciphertext,
        })
    }
    pub(crate) fn read(row: &PgRow) -> Result<Self, ErrorCode> {
        Ok(Self {
            epoch: row.try_get("key_epoch").map_err(crate::db)?,
            salt: row.try_get("salt").map_err(crate::db)?,
            wrapping_nonce: row.try_get("wrapping_nonce").map_err(crate::db)?,
            wrapped_dek: row.try_get("wrapped_dek").map_err(crate::db)?,
            data_nonce: row.try_get("data_nonce").map_err(crate::db)?,
            ciphertext: row.try_get("ciphertext").map_err(crate::db)?,
        })
    }
}

/// The host and place stored with a version. Half of a pair is damage, not "no host".
pub fn read_use(row: &PgRow) -> Result<Option<KeyUse>, ErrorCode> {
    let host: Option<String> = row.try_get("use_host").map_err(crate::db)?;
    let place: Option<String> = row.try_get("use_place").map_err(crate::db)?;
    match (host, place) {
        (None, None) => Ok(None),
        (Some(host), Some(place)) => Ok(Some(KeyUse {
            host: host.parse().map_err(|_| Forbidden)?,
            place: place.parse().map_err(|_| Forbidden)?,
        })),
        _ => Err(Forbidden),
    }
}

fn encode(fields: &[&[u8]]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for field in fields {
        bytes.extend_from_slice(&(field.len() as u64).to_be_bytes());
        bytes.extend_from_slice(field);
    }
    bytes
}

type Key = Zeroizing<[u8; 32]>;

pub(crate) fn mac_key(source: &[u8; 32], purpose: &[u8]) -> Result<Key, ErrorCode> {
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, b"zack-vault/mac/v1").extract(source);
    let mut key = Key::default();
    prk.expand(&[purpose], hkdf::HKDF_SHA256)
        .map_err(|_| Unavailable)?
        .fill(key.as_mut())
        .map_err(|_| Unavailable)?;
    Ok(key)
}

impl Binding<'_> {
    fn aad(&self, purpose: &[u8]) -> Vec<u8> {
        let version = self.version.to_be_bytes();
        let mut fields = vec![
            self.workspace.as_bytes().as_slice(),
            self.collection.as_bytes(),
            self.object.as_bytes(),
            self.name.as_bytes(),
            &version,
            purpose,
        ];
        // Only added when there is one: older envelopes keep their exact bytes.
        let place = self.r#use.map(|u| u.place.to_string());
        if let (Some(used), Some(place)) = (self.r#use, &place) {
            fields.extend([
                b"use".as_slice(),
                used.host.as_str().as_bytes(),
                place.as_bytes(),
            ]);
        }
        encode(&fields)
    }

    fn wrapping_key(&self, root: &VaultRoot, epoch: i64, salt: &[u8]) -> Result<Key, ErrorCode> {
        let epoch = u64::try_from(epoch).map_err(|_| Unavailable)?;
        if salt.len() != 32 || epoch == 0 {
            return Err(Unavailable);
        }
        let source = if epoch == root.epoch() {
            root.key_bytes()
        } else {
            &root
                .previous_keys
                .iter()
                .find(|(e, _)| *e == epoch)
                .ok_or(Unavailable)?
                .1
        };
        let info = encode(&[
            self.workspace.as_bytes(),
            &epoch.to_be_bytes(),
            self.object.as_bytes(),
            &self.version.to_be_bytes(),
            b"key",
        ]);
        let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, salt).extract(source);
        let mut key = Key::default();
        prk.expand(&[&info], hkdf::HKDF_SHA256)
            .map_err(|_| Unavailable)?
            .fill(key.as_mut())
            .map_err(|_| Unavailable)?;
        Ok(key)
    }
}

fn random<const N: usize>() -> Result<[u8; N], ErrorCode> {
    let mut bytes = [0; N];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| Unavailable)?;
    Ok(bytes)
}

fn cipher(key: &[u8]) -> Result<aead::LessSafeKey, ErrorCode> {
    aead::UnboundKey::new(&aead::AES_256_GCM, key)
        .map(aead::LessSafeKey::new)
        .map_err(|_| Forbidden)
}

fn encrypt(key: &[u8], nonce: [u8; 12], aad: &[u8], value: &[u8]) -> Result<Vec<u8>, ErrorCode> {
    let mut buf = Zeroizing::new(Vec::with_capacity(value.len() + 16));
    buf.extend_from_slice(value);
    cipher(key)?
        .seal_in_place_append_tag(
            aead::Nonce::assume_unique_for_key(nonce),
            aead::Aad::from(aad),
            &mut *buf,
        )
        .map_err(|_| Unavailable)?;
    Ok(std::mem::take(&mut *buf))
}

pub(crate) fn decrypt(
    key: &[u8],
    nonce: &[u8],
    aad: &[u8],
    data: &[u8],
) -> Result<Zeroizing<Vec<u8>>, ErrorCode> {
    let mut buf = Zeroizing::new(data.to_vec());
    let len = cipher(key)?
        .open_in_place(
            aead::Nonce::try_assume_unique_for_key(nonce).map_err(|_| Forbidden)?,
            aead::Aad::from(aad),
            &mut buf,
        )
        .map_err(|_| Forbidden)?
        .len();
    buf.truncate(len);
    Ok(buf)
}

pub(crate) fn secret(bytes: Zeroizing<Vec<u8>>) -> Result<Secret, ErrorCode> {
    Secret::new(
        std::str::from_utf8(&bytes)
            .map_err(|_| Forbidden)?
            .to_owned(),
    )
    .map_err(|_| Forbidden)
}

pub(crate) struct WrappedDek {
    pub epoch: i64,
    pub salt: [u8; 32],
    pub nonce: [u8; 12],
    pub bytes: Vec<u8>,
}

impl Binding<'_> {
    pub(crate) fn wrap(&self, root: &VaultRoot, dek: &[u8]) -> Result<WrappedDek, ErrorCode> {
        let epoch = root.epoch().try_into().map_err(|_| Unavailable)?;
        let salt = random()?;
        let nonce = random()?;
        let kek = self.wrapping_key(root, epoch, &salt)?;
        Ok(WrappedDek {
            epoch,
            salt,
            nonce,
            bytes: encrypt(kek.as_ref(), nonce, &self.aad(b"key"), dek)?,
        })
    }

    fn unwrap_dek(
        &self,
        root: &VaultRoot,
        epoch: i64,
        salt: &[u8],
        nonce: &[u8],
        bytes: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, ErrorCode> {
        let kek = self.wrapping_key(root, epoch, salt)?;
        decrypt(kek.as_ref(), nonce, &self.aad(b"key"), bytes)
    }

    pub(crate) fn read_dek(
        &self,
        root: &VaultRoot,
        row: &PgRow,
    ) -> Result<Zeroizing<Vec<u8>>, ErrorCode> {
        self.unwrap_dek(
            root,
            row.try_get("key_epoch").map_err(crate::db)?,
            row.try_get("salt").map_err(crate::db)?,
            row.try_get("wrapping_nonce").map_err(crate::db)?,
            row.try_get("wrapped_dek").map_err(crate::db)?,
        )
    }
}

pub fn seal(root: &VaultRoot, b: &Binding<'_>, value: &Secret) -> Result<Envelope, ErrorCode> {
    let data_nonce = random()?;
    let mut dek = Key::default();
    SystemRandom::new()
        .fill(dek.as_mut())
        .map_err(|_| Unavailable)?;
    let wrapped = b.wrap(root, dek.as_ref())?;
    Ok(Envelope {
        epoch: wrapped.epoch,
        salt: wrapped.salt.into(),
        wrapping_nonce: wrapped.nonce.into(),
        data_nonce: data_nonce.into(),
        wrapped_dek: wrapped.bytes,
        ciphertext: encrypt(
            dek.as_ref(),
            data_nonce,
            &b.aad(b"value"),
            value.expose().as_bytes(),
        )?,
    })
}

pub fn unseal(root: &VaultRoot, b: &Binding<'_>, env: &Envelope) -> Result<Secret, ErrorCode> {
    let dek = b.unwrap_dek(
        root,
        env.epoch,
        &env.salt,
        &env.wrapping_nonce,
        &env.wrapped_dek,
    )?;
    secret(decrypt(
        &dek,
        &env.data_nonce,
        &b.aad(b"value"),
        &env.ciphertext,
    )?)
}
