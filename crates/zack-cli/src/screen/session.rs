//! Where the screen of this computer is. The listener starts with the computer and knows none.
use std::ffi::OsString;

/// The variables that lead a program to the screen.
pub type Session = Vec<(String, OsString)>;

#[cfg(not(target_os = "linux"))]
pub async fn find() -> Result<Session, String> {
    Ok(vec![])
}
#[cfg(target_os = "linux")]
pub use linux::{find, key};

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use crate::os;
    use std::{os::unix::fs::MetadataExt, process::Stdio, time::Duration};

    const NAMES: [&str; 7] = [
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "XAUTHORITY",
        "DBUS_SESSION_BUS_ADDRESS",
        "XDG_RUNTIME_DIR",
        "XDG_SESSION_TYPE",
        "XDG_CURRENT_DESKTOP",
    ];
    /// Its own variables first, then what the desktop told the service manager, then those of a
    /// program that this user runs on it.
    pub async fn find() -> Result<Session, String> {
        let own = picked(|name| std::env::var_os(name));
        if has_screen(&own) {
            return Ok(own);
        }
        let mut ask = tokio::process::Command::new(os::program("systemctl"));
        ask.args(["--user", "show-environment"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let told = tokio::time::timeout(Duration::from_secs(3), ask.output()).await;
        if let Ok(Ok(told)) = told {
            let told = String::from_utf8_lossy(&told.stdout).into_owned();
            let lines: Vec<(&str, &str)> = told.lines().filter_map(|l| l.split_once('=')).collect();
            let value = |name: &str| lines.iter().find(|(n, _)| *n == name);
            let found = picked(|name| value(name).map(|(_, v)| OsString::from(v)));
            if has_screen(&found) {
                return Ok(found);
            }
        }
        tokio::task::spawn_blocking(running)
            .await
            .ok()
            .flatten()
            .ok_or_else(|| {
                "This computer has no screen that Zack can find. Somebody has to be signed in at it."
                    .into()
            })
    }
    fn picked(value: impl Fn(&str) -> Option<OsString>) -> Session {
        let named = |name: &&str| Some(((*name).to_owned(), value(name)?));
        let all = NAMES.iter().filter_map(named);
        all.filter(|(_, v)| !v.is_empty()).collect()
    }
    fn has_screen(all: &Session) -> bool {
        let screen = |n: &str| matches!(n, "DISPLAY" | "WAYLAND_DISPLAY");
        all.iter().any(|(n, _)| screen(n))
    }
    fn running() -> Option<Session> {
        let me = std::fs::metadata("/proc/self").ok()?.uid();
        let mut best: Option<Session> = None;
        for entry in std::fs::read_dir("/proc").ok()?.flatten() {
            let pid = entry.file_name().to_str().and_then(|n| n.parse().ok());
            let Some(pid) = pid.filter(|_| entry.metadata().is_ok_and(|m| m.uid() == me)) else {
                continue;
            };
            let Some((_, env)) = crate::terms::process(pid) else {
                continue;
            };
            let value = |name: &str| env.iter().find(|(n, _)| n == name);
            // An `ssh -X` of somebody else is no screen of this computer.
            if value("SSH_CONNECTION").is_some() {
                continue;
            }
            let found = picked(|name| value(name).map(|(_, v)| OsString::from(v)));
            if has_screen(&found) && best.as_ref().is_none_or(|b| b.len() < found.len()) {
                best = Some(found);
            }
        }
        best
    }
    /// The key to a display from the file of the desktop: its name and its value. The listener is
    /// started without the variable that leads to it.
    pub fn key(session: &[(String, OsString)], display: u16) -> (Vec<u8>, Vec<u8>) {
        let named = session.iter().find(|(name, _)| name == "XAUTHORITY");
        let file = match named {
            Some((_, file)) => Some(file.into()),
            None => os::home().map(|home| std::path::Path::new(&home).join(".Xauthority")),
        };
        let bytes = file.and_then(|file| std::fs::read(file).ok());
        bytes
            .and_then(|bytes| cookie(&bytes, display))
            .unwrap_or_default()
    }
    /// The entries: two bytes for the kind of address, then the address, the number of the display,
    /// the name and the value, each with its length in two bytes before it.
    fn cookie(mut bytes: &[u8], display: u16) -> Option<(Vec<u8>, Vec<u8>)> {
        while bytes.len() > 2 {
            bytes = &bytes[2..];
            let mut part = || {
                let (length, rest) = bytes.split_first_chunk::<2>()?;
                let (part, rest) = rest.split_at_checked(u16::from_be_bytes(*length).into())?;
                bytes = rest;
                Some(part)
            };
            let (_, number, name, value) = (part()?, part()?, part()?, part()?);
            let ours = number.is_empty() || number == display.to_string().as_bytes();
            if ours && name == b"MIT-MAGIC-COOKIE-1" {
                return Some((name.into(), value.into()));
            }
        }
        None
    }

    #[cfg(test)]
    #[test]
    fn the_key_of_one_display_is_found_among_others() {
        let mut file = vec![];
        for (number, name, value) in [
            ("1", "MIT-MAGIC-COOKIE-1", "one"),
            ("2", "OTHER", "no"),
            ("2", "MIT-MAGIC-COOKIE-1", "two"),
        ] {
            file.extend([1, 0]);
            for part in ["host", number, name, value] {
                file.extend((part.len() as u16).to_be_bytes());
                file.extend(part.as_bytes());
            }
        }
        let found = |display| cookie(&file, display).map(|(_, value)| value);
        assert_eq!(found(2).unwrap(), b"two");
        assert_eq!(found(3), None);
        assert_eq!(cookie(&file[..20], 1), None, "cut off");
    }
}
