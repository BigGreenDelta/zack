//! The microphone, through Rune: PipeWire, PulseAudio or ALSA, Core Audio, WASAPI.
use crate::{RATE, audio::Wave};
use rune_media_av::{
    AudioInputConfig, AudioInputError, AudioInputState, AudioInputStream, MicPermission, Recorder,
};
use std::sync::{Arc, Mutex};

/// Why nobody is heard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoMic {
    /// The system does not let Zack listen.
    Forbidden,
    /// There is none, or another program has it.
    Missing,
}

/// Half an hour in one go. Whoever forgets it does not fill the memory.
const MOST: usize = RATE * 60 * 30;

/// An open microphone. It is closed when this is dropped.
pub struct Mic {
    stream: AudioInputStream,
    heard: Arc<Mutex<Wave>>,
}
impl Mic {
    /// Asks the person first where the system wants that, so this may take as long as they think.
    /// `wanted` is asked right before it opens. Nothing when nobody wants it any more.
    pub fn open(wanted: &mut dyn FnMut() -> bool) -> Result<Option<Self>, NoMic> {
        let (tell, answer) = std::sync::mpsc::channel();
        Recorder::request_permission(move |p| {
            let _ = tell.send(p);
        });
        if !matches!(answer.recv(), Ok(MicPermission::Granted)) {
            return if wanted() {
                Err(NoMic::Forbidden)
            } else {
                Ok(None)
            };
        }
        if !wanted() {
            return Ok(None);
        }
        let heard = Arc::new(Mutex::new(Wave::new(MOST)));
        // Not every microphone can do 16,000, but all do 48,000.
        let (rate, into) = (48_000, heard.clone());
        let config = AudioInputConfig::new(rate, 1).on_samples(move |s| {
            let mut wave = into.lock().unwrap_or_else(|e| e.into_inner());
            // Full is full. What was said before that is kept.
            let _ = wave.push(s, 1, rate);
        });
        let stream = AudioInputStream::open(config).map_err(|e| {
            tracing::warn!("microphone: {e}");
            match e {
                AudioInputError::PermissionDenied(_) => NoMic::Forbidden,
                _ => NoMic::Missing,
            }
        })?;
        Ok(Some(Self { stream, heard }))
    }
    /// How loud it is right now, 0 to 1, the way an ear hears it.
    pub fn level(&self) -> f32 {
        let db = 20.0 * self.stream.rms_level().max(1e-6).log10();
        ((db + 60.0) / 50.0).clamp(0.0, 1.0)
    }
    /// It was pulled out.
    pub fn lost(&self) -> bool {
        matches!(self.stream.state(), AudioInputState::DeviceLost(_))
    }
    /// Closes it and gives what was heard.
    pub fn finish(self) -> Vec<i16> {
        self.stream.stop();
        let mut wave = self.heard.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::replace(&mut *wave, Wave::new(0)).finish()
    }
}
