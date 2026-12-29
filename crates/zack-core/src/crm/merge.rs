//! Two records of the same customer become one, and two again.
use crate::{Call, Tx};
use zack_proto::{ErrorCode::*, *};

pub async fn crm_merge(tx: &mut Tx<'_>, call: Call<'_>, input: CrmMergeInput) -> Result<CrmMergeOutput, ErrorCode> {
    let _ = (tx, call, input);
    Err(Unavailable)
}
