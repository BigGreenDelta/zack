//! Paths belong to this command only. Neither MCP nor a server reply can
//! choose a local path.
use crate::{
    Client, commands,
    error::{Context, Error, Result},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::json;
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    path::PathBuf,
};
use zack_proto::{FILE_PART, FileAddOutput, FileGetOutput, Id};

#[derive(clap::Subcommand)]
pub enum Action {
    /// Upload a file. Save the returned Markdown in an issue, comment or page.
    Add { path: PathBuf },
    /// Download a file into a new path. Existing files are never replaced.
    Get { id: Id, path: PathBuf },
}

pub async fn run(client: &Client, action: Action) -> Result<()> {
    match action {
        Action::Add { path } => {
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .ok_or_else(|| Error::invalid("Give a file with a UTF-8 name."))?;
            let mut file = File::open(&path).at(path.display())?;
            let info = file.metadata().at(path.display())?;
            if !info.is_file() || info.len() == 0 || info.len() > i32::MAX as u64 {
                return Err(Error::invalid(
                    "Give a nonempty regular file smaller than 2 GiB.",
                ));
            }
            let size = info.len() as u32;
            let mut bytes = vec![0; FILE_PART as usize];
            let mut offset = 0;
            let mut next = json!({"name":name});
            loop {
                let n = FILE_PART.min(size - offset);
                file.read_exact(&mut bytes[..n as usize])
                    .at(path.display())?;
                offset += n;
                next["last"] = json!(offset == size);
                next["data"] = STANDARD.encode(&bytes[..n as usize]).into();
                let reply = client.call_op("file.add", &next, None).await?;
                let part: FileAddOutput = reply.parse()?;
                if part.offset != offset || part.markdown.is_some() != (offset == size) {
                    return Err(Error::Network("Unexpected file offset.".into()));
                }
                if offset == size {
                    return commands::print_reply(&reply);
                }
                next = json!({"id":part.id,"offset":offset});
            }
        }
        Action::Get { id, path } => {
            let mut file = None;
            let mut offset = 0u32;
            let mut size = None;
            loop {
                let input = json!({"id":id,"offset":offset});
                let part: FileGetOutput =
                    client.call_op("file.get", &input, None).await?.parse()?;
                let bad = || Error::Network("Unexpected file part.".into());
                let bytes = STANDARD.decode(part.data).map_err(|_| bad())?;
                let end = offset.checked_add(bytes.len() as u32).ok_or_else(bad)?;
                if *size.get_or_insert(part.size) != part.size
                    || end > part.size
                    || bytes.len() > FILE_PART as usize
                    || (bytes.is_empty() && part.size != 0)
                    || part.next != (end < part.size).then_some(end)
                {
                    return Err(bad());
                }
                if file.is_none() {
                    let mut options = OpenOptions::new();
                    #[cfg(unix)]
                    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
                    file = Some(
                        options
                            .create_new(true)
                            .write(true)
                            .open(&path)
                            .at(path.display())?,
                    );
                }
                let out = file.as_mut().expect("opened above");
                out.write_all(&bytes).at(path.display())?;
                if end == part.size {
                    return out.flush().at(path.display());
                }
                offset = end;
            }
        }
    }
}
