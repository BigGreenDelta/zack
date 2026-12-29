//! One page of what a team sells.
use crate::{Call, Tx};
use zack_proto::{ErrorCode::*, *};

pub async fn crm_report(tx: &mut Tx<'_>, call: Call<'_>, input: CrmReportInput) -> Result<CrmReportOutput, ErrorCode> {
    let _ = (tx, call, input);
    Err(Unavailable)
}
