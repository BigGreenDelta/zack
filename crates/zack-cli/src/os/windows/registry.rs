//! What starts when this user signs in.
use std::{io, os::windows::ffi::OsStrExt, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_UNSUPPORTED_TYPE},
    System::Registry::{
        HKEY_CURRENT_USER, REG_SZ, RRF_NOEXPAND, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW,
        RegSetKeyValueW,
    },
};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

fn wide(text: &str) -> Vec<u16> {
    let text = std::ffi::OsStr::new(text).encode_wide();
    text.chain([0]).collect()
}
fn done(error: u32) -> io::Result<()> {
    match error {
        0 => Ok(()),
        error => Err(io::Error::from_raw_os_error(error as i32)),
    }
}
pub enum Entry {
    Missing,
    Line(String),
    /// Of another kind or longer than any that Zack writes.
    Other,
}
/// What this name starts. An error says that nobody can tell.
pub fn at_login(name: &str) -> io::Result<Entry> {
    let (key, name) = (wide(RUN), wide(name));
    let mut text = vec![0_u16; 32 * 1024];
    let mut size = size_of_val(&text[..]) as u32;
    // SAFETY: both names end with a zero, and the size is that of the place.
    let error = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            // Or one with variables in it would look like a plain one.
            RRF_RT_REG_SZ | RRF_NOEXPAND,
            null_mut(),
            text.as_mut_ptr().cast(),
            &mut size,
        )
    };
    match error {
        ERROR_FILE_NOT_FOUND => return Ok(Entry::Missing),
        ERROR_UNSUPPORTED_TYPE | ERROR_MORE_DATA => return Ok(Entry::Other),
        error => done(error)?,
    }
    let line = text.split(|unit| *unit == 0).next().unwrap_or_default();
    Ok(String::from_utf16(line).map_or(Entry::Other, Entry::Line))
}
pub fn set_at_login(name: &str, line: &str) -> io::Result<()> {
    let (key, name, line) = (wide(RUN), wide(name), wide(line));
    // SAFETY: all three end with a zero, and the size is that of the line with its zero.
    done(unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            REG_SZ,
            line.as_ptr().cast(),
            size_of_val(&line[..]) as u32,
        )
    })
}
/// One that is gone already is no error.
pub fn remove_at_login(name: &str) -> io::Result<()> {
    let (key, name) = (wide(RUN), wide(name));
    // SAFETY: both names end with a zero.
    match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) } {
        ERROR_FILE_NOT_FOUND => Ok(()),
        error => done(error),
    }
}
