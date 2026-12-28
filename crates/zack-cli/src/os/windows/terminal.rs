//! A console that does not show what is typed.
use crate::error::{Error, Result};
use std::io::Read;

/// Shows it again when it is dropped.
pub struct Terminal(());
impl Terminal {
    /// Character mode, because line mode cuts pasted input.
    pub fn hide() -> Result<Self> {
        Err(Error::invalid(
            "Cannot hide terminal input. Pipe the value in instead.",
        ))
    }
    /// The bytes that are typed, without waiting for the end of a line.
    pub fn typed(&self) -> Result<impl Read + Send + use<>> {
        Ok(std::io::empty())
    }
}
