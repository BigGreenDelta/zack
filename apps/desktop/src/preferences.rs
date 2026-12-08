use rune::{AudioClip, AudioClipPlayer};
use serde::{Deserialize, Serialize};
use std::io;
use std::time::Duration;

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub completion_sound: bool,
    pub copy_sound: bool,
    pub notifications: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            completion_sound: false,
            copy_sound: true,
            notifications: true,
        }
    }
}

impl Preferences {
    pub fn load() -> Self {
        crate::config::dir()
            .ok()
            .and_then(|dir| std::fs::read(dir.join("desktop-preferences.json")).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(self) -> io::Result<()> {
        let dir = crate::config::dir()?;
        std::fs::create_dir_all(&dir)?;
        let mut file = tempfile::NamedTempFile::new_in(&dir)?;
        serde_json::to_writer(&mut file, &self)?;
        file.as_file().sync_all()?;
        file.persist(dir.join("desktop-preferences.json"))?;
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub enum Sound {
    Completion,
    Copy,
}

impl Sound {
    pub fn play(self) {
        let _ = rune::task::spawn("zack-feedback-sound", move || {
            const RATE: u32 = 48_000;
            use std::f32::consts::TAU;
            let tick = |from: f32, to: f32, gain: f32, seconds: f32| {
                let mut phase = 0.0;
                (0..(RATE as f32 * seconds) as usize).map(move |sample| {
                    let time = sample as f32 / RATE as f32;
                    let fraction = time / seconds;
                    phase += (TAU / RATE as f32) * from * (to / from).powf(fraction);
                    phase.sin() * gain * (time / 0.003).min(1.0) * (-7.0 * fraction).exp()
                })
            };
            let samples: Vec<_> = match self {
                Self::Completion => tick(1180.0, 760.0, 0.06, 0.11).collect(),
                Self::Copy => tick(2600.0, 1900.0, 0.09, 0.045)
                    .chain(std::iter::repeat_n(0.0, 240))
                    .chain(tick(3400.0, 2800.0, 0.05, 0.06))
                    .collect(),
            };
            let Ok(clip) = AudioClip::from_pcm_f32(RATE, 1, samples) else {
                return;
            };
            let Ok(player) = AudioClipPlayer::open(clip) else {
                return;
            };
            player.play();
            std::thread::sleep(player.duration() + Duration::from_millis(120));
        });
    }
}
