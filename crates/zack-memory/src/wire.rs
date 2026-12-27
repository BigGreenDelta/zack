//! Conversions between DTOs, columns, database errors and list cursors.
use chrono::SubsecRound;
use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use zack_proto::{ErrorCode, Rev, Time};

use crate::scope::Viewer;

/// Keeps SQL text and bound values out of replies and logs.
pub(crate) fn db(error: sqlx::Error) -> ErrorCode {
    let state = error
        .as_database_error()
        .and_then(|e| e.code())
        .unwrap_or_default();
    match state.as_ref() {
        s if s.starts_with("22") => ErrorCode::InvalidInput,
        "23505" => ErrorCode::StaleRevision,
        s if s.starts_with("23") => ErrorCode::InvalidInput,
        "54000" => ErrorCode::TooLarge,
        s => {
            tracing::warn!(sqlstate = s, "memory query failed");
            ErrorCode::Unavailable
        }
    }
}

/// Column text of a snake_case enum.
pub(crate) fn word<T: Serialize>(value: T) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(s)) => s,
        _ => unreachable!("unit enums serialize as strings"),
    }
}
pub(crate) fn unword<T: DeserializeOwned>(value: String) -> Result<T, ErrorCode> {
    json(serde_json::Value::String(value))
}
pub(crate) fn json<T: DeserializeOwned>(value: serde_json::Value) -> Result<T, ErrorCode> {
    serde_json::from_value(value).map_err(|_| ErrorCode::Unavailable)
}
pub(crate) fn rev(value: i64) -> Result<Rev, ErrorCode> {
    Rev::new(value).map_err(|_| ErrorCode::Unavailable)
}

/// Postgres text cannot hold NUL.
pub(crate) fn nonblank(value: &str) -> Result<(), ErrorCode> {
    if value.trim().is_empty() || value.contains('\0') {
        return Err(ErrorCode::InvalidInput);
    }
    Ok(())
}

/// Postgres stores microseconds. Compare the values that will be stored.
pub(crate) fn micros(value: Time) -> Time {
    value.trunc_subsecs(6)
}
pub(crate) fn instant(as_of: Option<Time>) -> Time {
    micros(as_of.unwrap_or_else(chrono::Utc::now))
}
pub(crate) fn from_micros(value: &str) -> Result<Time, ErrorCode> {
    value
        .parse()
        .ok()
        .and_then(chrono::DateTime::from_timestamp_micros)
        .ok_or(ErrorCode::InvalidInput)
}

pub(crate) fn page_size(limit: Option<u32>) -> Result<usize, ErrorCode> {
    match limit.unwrap_or(25) {
        n @ 1..=100 => Ok(n as usize),
        _ => Err(ErrorCode::InvalidInput),
    }
}
pub(crate) fn count(value: i64) -> u32 {
    value.try_into().unwrap_or(u32::MAX)
}

/// Opaque keyset position, bound to connection, access epoch, operation and filter.
/// It carries no authority: visibility is evaluated again on every page.
pub(crate) struct Cursor(String);
impl Cursor {
    pub fn new(viewer: &Viewer, op: &str, filter: impl Serialize) -> Self {
        let filter = serde_json::to_string(&filter).unwrap_or_default();
        let digest = Sha256::digest(format!(
            "{}\n{}\n{}\n{}\n{op}\n{filter}",
            viewer.workspace, viewer.actor, viewer.connection, viewer.epoch
        ));
        Self(hex::encode(&digest[..12]))
    }
    pub fn encode(&self, key: &[String]) -> String {
        hex::encode(format!("{}\n{}", self.0, key.join("\n")))
    }
    pub fn decode<const N: usize>(
        &self,
        cursor: Option<&str>,
    ) -> Result<Option<[String; N]>, ErrorCode> {
        let Some(cursor) = cursor else {
            return Ok(None);
        };
        let text = hex::decode(cursor)
            .ok()
            .and_then(|b| String::from_utf8(b).ok())
            .ok_or(ErrorCode::InvalidInput)?;
        let mut parts = text.split('\n').map(str::to_owned);
        if parts.next().as_ref() != Some(&self.0) {
            return Err(ErrorCode::CursorExpired);
        }
        parts
            .collect::<Vec<_>>()
            .try_into()
            .map(Some)
            .map_err(|_| ErrorCode::InvalidInput)
    }
}
