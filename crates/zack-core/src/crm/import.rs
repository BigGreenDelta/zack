//! Customers from another program.
use crate::{Call, Tx};
use zack_proto::{ErrorCode::*, *};

pub async fn crm_import(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    input: CrmImportInput,
) -> Result<CrmImportOutput, ErrorCode> {
    let _ = (tx, call, input);
    Err(Unavailable)
}
