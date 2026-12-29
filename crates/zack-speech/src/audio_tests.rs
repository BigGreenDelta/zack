use super::*;
use std::sync::Mutex;

fn sound(name: &str) -> Result<Vec<i16>, Fail> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sound/");
    read(Path::new(&format!("{dir}{name}")), &Stop::new(), &|_| {})
}
/// The same second and a half of an A in every kind of file: how long it is, and that it is an A.
#[test]
fn every_kind_of_recording_is_heard() {
    for name in [
        "tone.mp3",
        "low.mp3",
        "tone.m4a",
        "tone.mp4",
        "tone.webm",
        "tone.ogg",
        "vorbis.ogg",
        "tone.flac",
        "tone.wav",
        "tone.aac",
    ] {
        assert!(is_recording(name), "{name}");
        let wave = sound(name).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let long = wave.len() as f32 / RATE as f32;
        assert!((1.4..1.7).contains(&long), "{name}: {long} s");
        let mid = &wave[RATE / 2..RATE];
        let up = mid.windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count();
        assert!((218..=222).contains(&up), "{name}: {} Hz", up * 2);
    }
}
#[test]
fn what_is_no_recording_says_so() {
    let dir = std::env::temp_dir().join(format!("zack-sound-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut cut =
        std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sound/tone.m4a")).unwrap();
    cut.truncate(300);
    for bytes in [&b"no sound"[..], b"", b"ID3\x04\0\0\x7f\x7f\x7f\x7f", &cut] {
        let file = dir.join("a.mp3");
        std::fs::write(&file, bytes).unwrap();
        assert_eq!(read(&file, &Stop::new(), &|_| {}), Err(Fail::Sound));
    }
    assert_eq!(
        read(&dir.join("gone.mp3"), &Stop::new(), &|_| {}),
        Err(Fail::Gone)
    );
    assert_eq!(read(&dir, &Stop::new(), &|_| {}), Err(Fail::Gone));
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(!is_recording("notes.pdf") && !is_recording("mp3") && is_recording("A.M4A"));
}
#[test]
fn it_can_be_stopped_and_says_how_far_it_is() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/sound/tone.mp3");
    let stop = Stop::new();
    stop.cancel();
    assert_eq!(read(Path::new(file), &stop, &|_| {}), Err(Fail::Stopped));
    let far = Mutex::new(vec![]);
    read(Path::new(file), &Stop::new(), &|x| {
        far.lock().unwrap().push(x)
    })
    .unwrap();
    let far = far.into_inner().unwrap();
    assert!(
        far.is_sorted() && far.last().is_some_and(|x| *x > 0.95),
        "{far:?}"
    );
}
#[test]
fn a_wave_keeps_its_length_and_ends_when_it_is_full() {
    for rate in [8_000, 16_000, 22_050, 44_100, 48_000] {
        let mut w = Wave::new(RATE * 10);
        // Two channels, in the odd pieces in which a sound card gives them.
        let second = vec![0.25; rate as usize * 2];
        for part in second.chunks(966) {
            w.push(part, 2, rate).unwrap();
        }
        let out = w.finish();
        assert!(out.len().abs_diff(RATE) <= 1, "{rate}: {}", out.len());
        assert!((8_100..8_250).contains(&out[RATE / 2]), "{rate}");
    }
    let mut w = Wave::new(10);
    assert_eq!(w.push(&[0.1; 11], 1, 16_000), Err(Fail::Long));
    assert_eq!(w.finish().len(), 10);
    assert_eq!(Wave::new(10).push(&[0.1; 11], 0, 16_000), Err(Fail::Sound));
}

/// Two channels at 44,100 with a chunk of notes before the sound, longer than a few pieces. What comes
/// out has the right length and no seam between two pieces.
#[test]
fn a_long_wav_is_read_in_pieces() {
    let path = std::env::temp_dir().join(format!("zack-long-{}.wav", std::process::id()));
    let (rate, secs) = (44_100_u32, 90);
    let mut data = vec![];
    for n in 0..rate * secs {
        let x = (n as f32 / rate as f32 * 440.0 * std::f32::consts::TAU).sin() * 8000.0;
        data.extend_from_slice(&(x as i16).to_le_bytes());
        data.extend_from_slice(&(x as i16).to_le_bytes());
    }
    for unknown in [false, true] {
        let mut file = b"RIFF\0\0\0\0WAVELIST\x03\0\0\0abc\0fmt \x10\0\0\0\x01\0\x02\0".to_vec();
        file.extend_from_slice(&rate.to_le_bytes());
        file.extend_from_slice(&(rate * 4).to_le_bytes());
        file.extend_from_slice(&[4, 0, 16, 0]);
        file.extend_from_slice(b"data");
        let size = if unknown { u32::MAX } else { data.len() as u32 };
        file.extend_from_slice(&size.to_le_bytes());
        file.extend_from_slice(&data);
        std::fs::write(&path, &file).unwrap();
        let wave = read(&path, &Stop::new(), &|_| {}).unwrap();
        assert!(wave.len().abs_diff(RATE * secs as usize) < RATE / 10);
        // A tone of 440 Hz never jumps by more than this from one sample to the next.
        let step = wave
            .windows(2)
            .map(|w| (i32::from(w[0]) - i32::from(w[1])).abs());
        assert!(step.max().unwrap() < 1700);
    }
    std::fs::remove_file(path).unwrap();
}
