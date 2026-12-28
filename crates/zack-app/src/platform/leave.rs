//! Leaving. What was typed is on the disk before the window goes, whoever asks it to go: the person,
//! an update, the system. Nobody waits for the network.
use crate::state::{State, ToastAct};
use rune::{AppHandle, CloseResponse, QuitReason, QuitResponse, Tx};
use std::fs::{File, OpenOptions};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Whoever asks again this soon has read the warning.
const AGAIN: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, Default)]
pub(crate) struct Leave {
    warned: Option<Instant>,
    /// Held shared by every window process of this device. An update needs it alone, because the
    /// updater ends the others.
    here: Option<Arc<File>>,
}
impl Leave {
    pub(super) fn new(dir: Option<&Path>) -> Self {
        let open = |dir: &Path| {
            std::fs::create_dir_all(dir)?;
            OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(dir.join("open"))
        };
        let here = dir.and_then(|d| open(d).inspect_err(|e| tracing::warn!("{e}")).ok());
        let leave = Self {
            warned: None,
            here: here.map(Arc::new),
        };
        leave.share();
        leave
    }
    /// True once no other window is open. Until [`Leave::share`], or the end of this process.
    pub(super) fn alone(&self) -> bool {
        let Some(f) = &self.here else { return true };
        let _ = f.unlock();
        let alone = f.try_lock().is_ok();
        if !alone {
            self.share();
        }
        alone
    }
    pub(super) fn share(&self) {
        if let Some(f) = &self.here {
            let _ = f.unlock();
            if let Err(e) = f.try_lock_shared() {
                tracing::warn!("another Zack is updating: {e}");
            }
        }
    }
    /// A warning is on screen. Nothing else may talk over it.
    pub(super) fn warned(&self) -> bool {
        self.warned.is_some_and(|t| t.elapsed() < AGAIN)
    }
}

/// Hands open editors over and waits until the local store has everything.
pub(super) fn save(s: &mut State) -> Result<(), String> {
    s.commit();
    s.live.as_mut().map_or(Ok(()), |l| l.settle())
}

/// True if the window may go. Otherwise it says why not, and asking again is the answer.
fn may_go(s: &mut State, why: Option<String>, tx: &mut Tx) -> bool {
    let Some(why) = why else { return true };
    if s.shell.leave.warned() {
        s.shell.leave.warned = None;
        return true;
    }
    s.shell.leave.warned = Some(Instant::now());
    super::links::front(s, None);
    s.say(why, ToastAct::None);
    s.arm(tx);
    false
}

/// `App::on_quit_request_with_reason`.
pub(crate) fn quit(s: &mut State, reason: QuitReason, tx: &mut Tx) -> QuitResponse {
    let saved = save(s);
    // The system does not wait for an answer, and it asks at the worst moment.
    if reason.is_session_end() {
        return QuitResponse::Quit;
    }
    let again = if reason.is_update() {
        "Restart"
    } else {
        "Quit"
    };
    let why = match (saved, s.unsent()) {
        (Err(e), _) => Some(format!("{e} {again} again to leave without it.")),
        (_, Some(what)) => Some(format!(
            "Your {what} is not sent. {again} again to discard it."
        )),
        _ => None,
    };
    if may_go(s, why, tx) {
        QuitResponse::Quit
    } else {
        QuitResponse::Defer
    }
}

/// The red button on macOS. The window only hides, so text in dialogs is safe. Edits still go to the
/// disk: nobody expects a hidden window to hold anything back.
pub(super) fn hide(s: &mut State, tx: &mut Tx) -> CloseResponse {
    let why = save(s)
        .err()
        .map(|e| format!("{e} Close again to hide anyway."));
    if may_go(s, why, tx) {
        CloseResponse::Close
    } else {
        CloseResponse::Defer
    }
}

/// The updater and the system end a process with a signal, which no window hook hears of.
pub(super) fn on_signal(app: AppHandle<State>) {
    #[cfg(unix)]
    std::thread::spawn(move || {
        use tokio::signal::unix::{SignalKind, signal};
        let mut rt = tokio::runtime::Builder::new_current_thread();
        let Ok(rt) = rt.enable_io().build() else {
            return;
        };
        rt.block_on(async {
            let Ok(mut end) = signal(SignalKind::terminate()) else {
                return;
            };
            end.recv().await;
            app.update(|s: &mut State, tx: &mut Tx| {
                let _ = save(s);
                tx.quit();
            });
            // A second one does not wait for a window that hangs.
            end.recv().await;
            std::process::exit(143);
        });
    });
    #[cfg(not(unix))]
    let _ = app;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Act;
    use rune::TextEdit;

    #[test]
    fn unsent_text_asks_once() {
        for (reason, word) in [
            (QuitReason::User, "Quit again"),
            (QuitReason::Update, "Restart again"),
        ] {
            let (mut s, mut tx) = (State::mock(), Tx::default());
            assert_eq!(quit(&mut s, reason, &mut tx), QuitResponse::Quit);
            s.run(Act::New("Mine".into()), &mut tx);
            assert_eq!(quit(&mut s, reason, &mut tx), QuitResponse::Defer);
            let said = s.toast.as_ref().unwrap().text.clone();
            assert!(said.contains("new issue") && said.contains(word), "{said}");
            assert_eq!(quit(&mut s, reason, &mut tx), QuitResponse::Quit);
            // Later it is a new question.
            assert_eq!(quit(&mut s, reason, &mut tx), QuitResponse::Defer);
            // A hidden window keeps it, a shutdown does not wait.
            assert_eq!(hide(&mut s, &mut tx), CloseResponse::Close);
            let end = quit(&mut s, QuitReason::SessionEnd, &mut tx);
            assert_eq!(end, QuitResponse::Quit);
        }
    }
    #[test]
    fn open_editors_are_handed_over() {
        let (mut s, mut tx) = (State::mock(), Tx::default());
        s.run(Act::Open("Z-42".into()), &mut tx);
        s.title_edit = TextEdit::new("Renamed while leaving");
        assert_eq!(quit(&mut s, QuitReason::User, &mut tx), QuitResponse::Quit);
        assert_eq!(s.db.issue("Z-42").unwrap().title, "Renamed while leaving");
        s.run(Act::OpenPage("payments".into()), &mut tx);
        s.run(Act::Edit(usize::MAX), &mut tx);
        s.block_edit = TextEdit::new("Money");
        assert_eq!(hide(&mut s, &mut tx), CloseResponse::Close);
        assert_eq!(s.db.page("payments").unwrap().name, "Money");
    }
    #[test]
    fn an_update_waits_for_other_windows() {
        let dir = std::env::temp_dir().join(format!("zack-leave-{}", uuid::Uuid::new_v4()));
        let one = Leave::new(Some(&dir));
        assert!(one.alone());
        one.share();
        let two = Leave::new(Some(&dir));
        assert!(!one.alone() && !two.alone());
        drop(two);
        assert!(one.alone());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
