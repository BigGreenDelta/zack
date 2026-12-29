//! Speech to text on this computer. Recordings and the microphone go in, words come out, and nothing
//! but the download of the model ever touches the network.
//!
//! The engine is `transcribe-cpp`, the one that Handy (<https://github.com/cjpais/Handy>) uses.
pub mod audio;
mod engine;
mod mic;
pub mod model;

pub use engine::{Engine, Turn};
pub use mic::{Mic, NoMic};
pub use transcribe_cpp::CancelToken as Stop;

/// Samples a second, in one channel. All models want it like this.
pub const RATE: usize = 16_000;

/// Whether this processor has what the engine is built for: nearly everything sold since 2013.
pub fn runs() -> bool {
    #[cfg(all(target_arch = "x86_64", target_os = "macos"))]
    return is_x86_feature_detected!("avx") && is_x86_feature_detected!("f16c");
    #[cfg(all(target_arch = "x86_64", not(target_os = "macos")))]
    return is_x86_feature_detected!("avx2")
        && is_x86_feature_detected!("fma")
        && is_x86_feature_detected!("f16c")
        && is_x86_feature_detected!("bmi2");
    #[cfg(not(target_arch = "x86_64"))]
    true
}

/// Why there are no words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fail {
    /// Somebody stopped it.
    Stopped,
    /// The model is not on this computer.
    NoModel,
    /// This file has no sound that Zack can read.
    Sound,
    /// Nobody speaks in it.
    Silent,
    /// Longer than [`audio::LONGEST`].
    Long,
    /// It would not fit into the memory.
    Large,
    /// The file is gone or may not be read.
    Gone,
    Other(String),
}
impl std::fmt::Display for Fail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Stopped => "Stopped",
            Self::NoModel => "The speech model is not on this computer",
            Self::Sound => "Zack cannot read the sound in this file",
            Self::Silent => "Nobody speaks in it",
            Self::Long => "Longer than six hours",
            Self::Large => "Too large in this format. Save it as M4A or MP3.",
            Self::Gone => "This file cannot be opened",
            Self::Other(why) => why,
        })
    }
}
impl std::error::Error for Fail {}
