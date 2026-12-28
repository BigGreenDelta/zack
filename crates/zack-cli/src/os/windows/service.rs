//! What starts the listener at sign-in and after a crash: a task of this user in the Task Scheduler.
use crate::{
    adapters::Homes,
    error::{Error, Result},
    profile::{Store, valid_profile_id},
};
use std::path::{Path, PathBuf};

/// Has the service manager start what `service_file` describes, unless this is a test home.
/// `changed`: the file is new. `restart`: the one that runs has an older sign-in.
pub async fn start(
    _store: &Store,
    _id: &str,
    homes: &Homes,
    _changed: bool,
    _restart: bool,
) -> Result<()> {
    match homes.isolated {
        true => Ok(()),
        false => Err(Error::invalid("not yet on Windows")),
    }
}
/// Has the service manager start the listener again. A process that this one starts ends together
/// with the agent above, so on this system nobody else can do it.
pub fn wake(_store: &Store, _id: &str) -> Option<Result<()>> {
    Some(Err(Error::invalid("not yet on Windows")))
}
/// The file with which the service manager of this system finds the listener, and what is in it.
/// Only the `door` writes and removes it.
pub fn service_file(
    _store: &Store,
    id: &str,
    _exe: &Path,
    homes: &Homes,
) -> Result<(PathBuf, String)> {
    let [file] = service_files(id, homes);
    Ok((file, String::new()))
}
pub fn service_files(id: &str, homes: &Homes) -> [PathBuf; 1] {
    [homes.config.join(format!("zack-tasks/zack-{id}.xml"))]
}
/// Whose listener such a file starts.
pub fn service_id(file: &Path) -> Option<String> {
    let name = file.file_name()?.to_str()?;
    let id = name.strip_prefix("zack-")?.strip_suffix(".xml")?;
    valid_profile_id(id).then(|| id.to_owned())
}
/// Stops what the service manager runs, so that the file can go. An error says why it would still
/// start the listener.
pub fn end_service(_id: &str, _homes: &Homes) -> std::result::Result<(), String> {
    Ok(())
}
/// Version 1 had none on this system.
pub fn end_earlier(_service: &str) -> Result<()> {
    Ok(())
}
/// Nothing remembers a file that is gone here.
pub fn forget_services(_: &Homes) {}
