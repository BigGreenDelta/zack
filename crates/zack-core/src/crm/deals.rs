//! Deals and their way through a pipeline.
use crate::{Call, Tx};
use zack_proto::{ErrorCode::*, *};

pub async fn deal_list(tx: &mut Tx<'_>, call: Call<'_>, input: DealListInput) -> Result<DealListOutput, ErrorCode> {
    let _ = (tx, call, input);
    Err(Unavailable)
}

pub async fn deal_save(tx: &mut Tx<'_>, call: Call<'_>, input: DealSaveInput) -> Result<DealSaveOutput, ErrorCode> {
    let _ = (tx, call, input);
    Err(Unavailable)
}
