//! Six quiet sounds, for things that happen while you look elsewhere, and a click for buttons that
//! stays off until somebody wants it. Made with earshot, no
//! recordings. The system's own mute and volume apply, and no device stays open while nothing sounds.
use rune::{AudioClip, AudioClipPlayer};
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    /// Your answer is on its way.
    Answer,
    /// An agent started waiting for you.
    Waiting,
    /// A card landed in another column.
    Drop,
    /// A deal is won.
    Won,
    /// An agent connected.
    Connected,
    /// The server refused a change.
    Refused,
    /// A button did what it says. Only for who turned it on.
    Click,
}
impl Sound {
    pub const ALL: [Self; 7] = [
        Self::Answer,
        Self::Waiting,
        Self::Drop,
        Self::Won,
        Self::Connected,
        Self::Refused,
        Self::Click,
    ];
    pub fn wav(self) -> &'static [u8] {
        match self {
            Self::Answer => include_bytes!("../assets/sounds/answer.wav"),
            Self::Waiting => include_bytes!("../assets/sounds/waiting.wav"),
            Self::Drop => include_bytes!("../assets/sounds/drop.wav"),
            Self::Won => include_bytes!("../assets/sounds/won.wav"),
            Self::Connected => include_bytes!("../assets/sounds/connected.wav"),
            Self::Refused => include_bytes!("../assets/sounds/refused.wav"),
            Self::Click => include_bytes!("../assets/sounds/click.wav"),
        }
    }
}

/// Longer than any of the sounds.
const HOLD: Duration = Duration::from_secs(1);

/// Play it without holding up the frame. A machine without a speaker stays silent.
pub fn play(sound: Sound) {
    static OUT: OnceLock<Sender<Sound>> = OnceLock::new();
    let out = OUT.get_or_init(|| {
        let (tx, rx) = channel();
        let thread = std::thread::Builder::new().name("sounds".into());
        if let Err(e) = thread.spawn(move || run(&rx)) {
            tracing::debug!("no sounds: {e}");
        }
        tx
    });
    let _ = out.send(sound);
}

fn run(rx: &Receiver<Sound>) {
    let mut open: Vec<AudioClipPlayer> = vec![];
    loop {
        let next = if open.is_empty() {
            rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            rx.recv_timeout(HOLD)
        };
        match next {
            Ok(sound) => {
                open.retain(AudioClipPlayer::is_playing);
                let clip = AudioClip::from_wav_bytes(sound.wav()).map_err(|e| e.to_string());
                match clip.and_then(|c| AudioClipPlayer::open(c).map_err(|e| e.to_string())) {
                    Ok(player) => {
                        player.play();
                        open.push(player);
                    }
                    Err(e) => tracing::debug!("{sound:?} not played: {e}"),
                }
            }
            Err(RecvTimeoutError::Timeout) => open.clear(),
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}
