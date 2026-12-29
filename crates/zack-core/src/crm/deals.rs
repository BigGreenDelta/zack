//! Deals and their way through a pipeline.
use crate::access::{json, unjson};
use crate::{Call, Tx};
use zack_proto::{ErrorCode::*, crm_fields, *};

/// These have a rule of their own, or every deal has them anyway.
const FIXED: &[&str] = &["name", "stage", "pipeline", "currency", "scope"];

/// Whether a stage can ask for this field of every deal.
pub(crate) fn needed(name: &str) -> bool {
    let field = crm_fields::find(CrmKind::Deal, name, &[]);
    !FIXED.contains(&name) && field.is_some_and(|f| f.edits())
}
/// What a stage can set by itself. Never the stage: nothing happens in a chain.
fn sets(name: &str) -> bool {
    let field = crm_fields::find(CrmKind::Deal, name, &[]);
    needed(name) && !field.is_some_and(|f| matches!(f.holds(), crm_fields::Holds::Many(_)))
}
/// Whether a stage can put this value there.
pub(crate) fn settable(field: &str, value: &FieldValue) -> bool {
    let blank = serde_json::json!({"id":Id::nil(),"expected":"0"});
    sets(field)
        && unjson(blank)
            .and_then(|blank| set(&blank, field, value))
            .and_then(|set| Input::DealSave(Box::new(set)).validate())
            .is_ok()
}
/// The save with this value in it, as if it had been sent.
fn set(input: &DealSaveInput, field: &str, value: &FieldValue) -> Result<DealSaveInput, ErrorCode> {
    let mut all = json(input)?;
    all[field] = match value {
        // A number of the settings is never a float, and the types of a deal are whole.
        FieldValue::Number(n) if n.fract() == 0.0 && n.abs() < 9e15 => (*n as i64).into(),
        value => json(value)?,
    };
    serde_json::from_value(all).map_err(|_| InvalidInput)
}

pub async fn deal_list(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    input: DealListInput,
) -> Result<DealListOutput, ErrorCode> {
    let _ = (tx, call, input);
    Err(Unavailable)
}

pub async fn deal_save(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    input: DealSaveInput,
) -> Result<DealSaveOutput, ErrorCode> {
    let _ = (tx, call, input);
    Err(Unavailable)
}
