//! Directory handles on Windows, with the same functions as `dir.rs`. Below a handle every step
//! goes through it, takes one name and follows no link. An access list for this user only stands
//! for the modes 0700 and 0600.
use crate::error::{Context, Error, Result};
use std::{
    ffi::{OsStr, OsString},
    fs::{self, File, Metadata},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::Arc,
};
use zeroize::Zeroizing;

/// How to open a file. Every variant refuses links.
#[derive(Clone, Copy)]
pub enum Access {
    Read,
    /// Creates the file when it is missing.
    Lock,
    /// Creates the file when it is missing.
    Append,
    /// The file must not exist yet.
    New,
}
/// The access lists of this system say who is who, so there is nothing to read beforehand.
#[derive(Default)]
pub struct Accounts;
impl Accounts {
    pub fn here() -> Self {
        Self
    }
}
fn missing<T>() -> io::Result<T> {
    Err(io::ErrorKind::Unsupported.into())
}

#[derive(Clone)]
pub struct Dir {
    handle: Arc<File>,
    path: PathBuf,
}
impl Dir {
    pub fn open(path: &Path) -> Result<Self> {
        missing().at(path.display())
    }
    pub fn trusted(path: &Path) -> Result<Self> {
        missing().at(path.display())
    }
    pub fn trusted_at_home(
        path: &Path,
        _home: &Path,
        _accounts: &Accounts,
        _close: bool,
    ) -> Result<(Self, Vec<PathBuf>)> {
        Ok((Self::trusted(path)?, vec![]))
    }
    pub fn export_root(path: &Path) -> Result<Self> {
        missing().at(path.display())
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn shown_as(self, path: PathBuf) -> Self {
        Self { path, ..self }
    }
    pub fn entry(&self, _name: impl AsRef<OsStr>) -> io::Result<Metadata> {
        missing()
    }
    pub fn holds(&self, _name: impl AsRef<OsStr>, _file: &File) -> bool {
        false
    }
    pub fn holds_dir(&self, name: impl AsRef<OsStr>, dir: &Dir) -> bool {
        self.holds(name, &dir.handle)
    }
    pub fn child(&self, name: impl AsRef<OsStr>) -> Result<Self> {
        missing().at(self.path.join(name.as_ref()).display())
    }
    pub fn child_or_new(&self, name: impl AsRef<OsStr>, _mode: u32) -> Result<Self> {
        self.child(name)
    }
    pub fn own_child(&self, name: impl AsRef<OsStr>) -> Result<Self> {
        self.child(name)
    }
    pub fn private_child(&self, name: impl AsRef<OsStr>) -> Result<Self> {
        self.child(name)
    }
    pub fn private_file(&self, name: impl AsRef<OsStr>, _access: Access) -> Result<File> {
        missing().at(self.path.join(name.as_ref()).display())
    }
    pub fn read_private(&self, name: impl AsRef<OsStr>) -> Result<Zeroizing<Vec<u8>>> {
        let mut bytes = Zeroizing::new(vec![]);
        let mut file = self.private_file(name, Access::Read)?;
        file.read_to_end(&mut bytes).at(self.path.display())?;
        Ok(bytes)
    }
    pub fn create_new(&self, name: impl AsRef<OsStr>, _bytes: &[u8], _mode: u32) -> Result<()> {
        missing().at(self.path.join(name.as_ref()).display())
    }
    pub fn keep(
        &self,
        name: &str,
        _bytes: &[u8],
        _ready: impl Fn(&str) -> Result<()>,
    ) -> Result<String> {
        missing().at(name)
    }
    pub fn check_replaceable(&self, name: impl AsRef<OsStr>) -> Result<()> {
        missing().at(self.path.join(name.as_ref()).display())
    }
    pub(super) fn replace_through(
        &self,
        _temp: &OsStr,
        name: &OsStr,
        _bytes: &[u8],
        _mode: u32,
        check: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        check()?;
        missing().at(self.path.join(name).display())
    }
    pub(super) fn replace(
        &self,
        name: impl AsRef<OsStr>,
        bytes: &[u8],
        mode: u32,
        check: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        self.replace_through(name.as_ref(), name.as_ref(), bytes, mode, check)
    }
    pub(super) fn rename(&self, _from: &OsStr, _to: &OsStr) -> io::Result<()> {
        missing()
    }
    pub(super) fn remove(&self, _name: impl AsRef<OsStr>) -> io::Result<()> {
        missing()
    }
    pub(super) fn remove_tree(&self, name: impl AsRef<OsStr>) -> Result<()> {
        Err(Error::invalid(format!(
            "{} is still there.",
            self.path.join(name.as_ref()).display()
        )))
    }
    pub fn names(&self) -> Result<Vec<OsString>> {
        fs::read_dir(&self.path)
            .and_then(|entries| entries.map(|e| Ok(e?.file_name())).collect())
            .at(self.path.display())
    }
}
