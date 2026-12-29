//! Attachments are separate from both Markdown and the offline replica.
use rune::Pixels;
use std::collections::HashMap;
use std::path::PathBuf;
use zack_proto::Id;

pub(crate) struct Preview {
    pub name: String,
    pub size: u32,
    pub picture: Option<Pixels>,
}

#[derive(Default)]
pub(crate) struct Files {
    pub previews: HashMap<Id, Preview>,
    pub large: Option<Id>,
    pub save: Option<(Id, PathBuf)>,
}
