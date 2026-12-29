//! The companies behind the people.
use crate::{Call, Tx};
use zack_proto::{ErrorCode::*, *};

pub async fn company_list(tx: &mut Tx<'_>, call: Call<'_>, input: CompanyListInput) -> Result<CompanyListOutput, ErrorCode> {
    let _ = (tx, call, input);
    Err(Unavailable)
}

pub async fn company_save(tx: &mut Tx<'_>, call: Call<'_>, input: CompanySaveInput) -> Result<CompanySaveOutput, ErrorCode> {
    let _ = (tx, call, input);
    Err(Unavailable)
}
