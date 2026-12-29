//! What was said and done with customers, page by page.
use crate::{Call, Tx};
use zack_proto::{ErrorCode::*, *};

pub async fn note_list(tx: &mut Tx<'_>, call: Call<'_>, input: NoteListInput) -> Result<NoteListOutput, ErrorCode> {
    let _ = (tx, call, input);
    Err(Unavailable)
}
