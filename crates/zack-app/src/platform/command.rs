//! Runs the `zack` command that came with this app, behind the window.
use crate::signin;
use crate::state::State;
use std::process::Stdio;
use zack_proto::fork;

/// Runs it with these words and hands over what it printed, or why it failed. False if there is no
/// window or no command, so nothing will come.
pub fn run(
    s: &State,
    words: &'static [&'static str],
    then: impl FnOnce(&mut State, Result<String, String>) + Send + 'static,
) -> bool {
    let Some(hand) = s.shell.hand.clone() else {
        return false;
    };
    let Some(zack) = signin::cli() else {
        return false;
    };
    std::thread::spawn(move || {
        let mut command = signin::behind(zack);
        command.args(words).stdin(Stdio::null());
        let said = match fork::patiently(|| command.output()) {
            Err(e) => Err(format!("The zack command did not start: {e}")),
            Ok(done) => {
                let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim().to_owned();
                if done.status.success() {
                    Ok(text(&done.stdout))
                } else {
                    let why = text(&done.stderr);
                    let why = why.lines().last().unwrap_or("The zack command failed.");
                    Err(why.trim_start_matches("error: ").into())
                }
            }
        };
        hand.update(move |s: &mut State, tx| {
            then(s, said);
            s.arm(tx);
        });
    });
    true
}
