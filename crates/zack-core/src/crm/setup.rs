//! Own fields, pipelines, views and settings.
use crate::{Call, Tx};
use zack_proto::{ErrorCode::*, *};

pub async fn crm_setup(tx: &mut Tx<'_>, call: Call<'_>, input: CrmSetupInput) -> Result<CrmSetupOutput, ErrorCode> {
    let _ = (tx, call, input);
    Err(Unavailable)
}

pub async fn crm_save(tx: &mut Tx<'_>, call: Call<'_>, input: CrmSaveInput) -> Result<CrmSaveOutput, ErrorCode> {
    let _ = (tx, call, input);
    Err(Unavailable)
}
