//! Two records of the same customer become one, and two again.
use crate::{Call, Tx};
use zack_proto::{ErrorCode::*, *};

pub async fn crm_merge(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    input: CrmMergeInput,
) -> Result<CrmMergeOutput, ErrorCode> {
    let _ = (tx, call, input);
    Err(Unavailable)
}

/// A merge has several subjects and its own inverse. It shares the save's availability.
pub(crate) async fn undo(
    _tx: &mut Tx<'_>,
    _call: Call<'_>,
    _event: &Event,
) -> Result<(), ErrorCode> {
    Err(Unavailable)
}
