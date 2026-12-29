//! Hands a phone number to the program of this computer that makes calls.
use std::process::Command;

/// `false`: nothing here makes calls. The number has only digits and a plus, so it is no argument of
/// another kind anywhere.
pub fn call(number: &str) -> bool {
    let digits = number.trim_start_matches('+');
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    start(&format!("tel:{number}")).is_some()
}
#[cfg(target_os = "macos")]
fn start(link: &str) -> Option<()> {
    super::terminal::spawn(Command::new("/usr/bin/open").arg(link))
}
#[cfg(all(unix, not(target_os = "macos")))]
fn start(link: &str) -> Option<()> {
    // Without a program for it the browser would open and show nothing.
    let mut ask = Command::new("xdg-mime");
    ask.args(["query", "default", "x-scheme-handler/tel"]);
    let known = zack_proto::fork::patiently(|| ask.output()).ok()?;
    if known.stdout.trim_ascii().is_empty() {
        return None;
    }
    super::terminal::spawn(Command::new("xdg-open").arg(link))
}
#[cfg(windows)]
fn start(link: &str) -> Option<()> {
    Command::new("explorer.exe")
        .arg(link)
        .spawn()
        .ok()
        .map(drop)
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_a_number_is_called() {
        for no in ["", "+", "12 34", "-x", "+49;ls", "file:///etc", "1&2"] {
            assert!(!super::call(no), "{no}");
        }
    }
}
