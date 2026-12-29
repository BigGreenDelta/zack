//! The sound of a recording as the models want it: one channel, 16,000 samples a second. It is read
//! in small pieces, because an hour of music quality does not fit into the memory of a laptop.
use crate::{Fail, RATE, Stop};
use rubato::audioadapter_buffers::direct::SequentialSlice;
use rubato::{Fft, FixedSync, Indexing, Resampler, WindowFunction};
use rune_audio::*;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Samples of the longest recording: six hours.
pub const LONGEST: usize = RATE * 3600 * 6;
/// Bytes of the largest file. A video of three hours fits.
const LARGEST: u64 = 4 << 30;
/// Files whose sound can be written down.
pub const KINDS: [&str; 14] = [
    "m4a", "mp3", "mp4", "wav", "webm", "ogg", "opus", "oga", "flac", "aac", "mov", "m4v", "mka",
    "mkv",
];
pub fn is_recording(name: &str) -> bool {
    let end = name.rsplit_once('.').map(|x| x.1.to_ascii_lowercase());
    end.is_some_and(|e| KINDS.contains(&&*e))
}

const CHUNK: usize = 1024;

/// Takes sound of any kind and keeps it the way the models want it.
pub struct Wave {
    out: Vec<i16>,
    most: usize,
    /// Of the kind that comes in right now.
    rate: u32,
    change: Option<Fft<f32>>,
    /// Waits until the resampler has a whole chunk.
    wait: Vec<f32>,
    made: Vec<f32>,
    /// Samples the resampler still has to give back before the first real one.
    skip: usize,
    /// Real samples that went in, and came out.
    count: (usize, usize),
}
impl Wave {
    pub fn new(most: usize) -> Self {
        Self {
            out: vec![],
            most,
            rate: 0,
            change: None,
            wait: vec![],
            made: vec![],
            skip: 0,
            count: (0, 0),
        }
    }
    fn turn(&mut self, rate: u32) -> Result<(), Fail> {
        self.drain();
        self.rate = rate;
        self.count = (0, 0);
        self.change = None;
        if rate as usize != RATE {
            // The same settings as Handy's recorder.
            let window = WindowFunction::BlackmanHarris2;
            let (from, chunk) = (rate as usize, CHUNK);
            let f = Fft::new_custom(from, RATE, chunk, 1, 1, window, FixedSync::Input);
            let f = f.map_err(|_| Fail::Sound)?;
            self.made = vec![0.0; f.output_frames_max()];
            self.skip = f.output_delay();
            self.change = Some(f);
        }
        Ok(())
    }
    /// Samples of all channels in turn, at this rate.
    pub fn push(&mut self, samples: &[f32], channels: u16, rate: u32) -> Result<(), Fail> {
        if channels == 0 || !(4_000..=768_000).contains(&rate) {
            return Err(Fail::Sound);
        }
        if rate != self.rate {
            self.turn(rate)?;
        }
        let share = 1.0 / f32::from(channels);
        for frame in samples.chunks_exact(channels.into()) {
            let one = frame.iter().sum::<f32>() * share;
            let one = if one.is_finite() { one } else { 0.0 };
            self.count.0 += 1;
            if self.change.is_none() {
                self.keep(one);
                continue;
            }
            self.wait.push(one);
            if self.wait.len() == CHUNK {
                self.step(usize::MAX);
            }
        }
        if self.out.len() > self.most {
            self.out.truncate(self.most);
            return Err(Fail::Long);
        }
        Ok(())
    }
    fn keep(&mut self, s: f32) {
        self.out.push((s.clamp(-1.0, 1.0) * 32_767.0) as i16);
    }
    /// Turns what waits into samples of the right rate, at most `most` of them.
    fn step(&mut self, most: usize) {
        let Some(f) = &mut self.change else {
            return;
        };
        let (n, room) = (self.wait.len(), self.made.len());
        let how = Indexing::new().partial_len(n);
        let from = SequentialSlice::new(&self.wait, 1, n);
        let into = SequentialSlice::new_mut(&mut self.made, 1, room);
        let made = match (from, into) {
            (Ok(from), Ok(mut into)) => f.process_into_buffer(&from, &mut into, Some(&how)),
            _ => return,
        };
        self.wait.clear();
        let Ok((_, made)) = made else {
            return;
        };
        let skip = self.skip.min(made);
        self.skip -= skip;
        let take = (made - skip).min(most);
        self.count.1 += take;
        for n in skip..skip + take {
            self.keep(self.made[n]);
        }
    }
    /// What is still inside the resampler.
    fn drain(&mut self) {
        if self.change.is_none() {
            return;
        }
        let want = self.count.0 * RATE / self.rate as usize;
        for _ in 0..8 {
            let left = want.saturating_sub(self.count.1);
            if left == 0 {
                break;
            }
            self.step(left);
        }
        self.wait.clear();
    }
    pub fn finish(mut self) -> Vec<i16> {
        self.drain();
        self.out.truncate(self.most);
        self.out
    }
}

/// Reads the sound of a file. `tell` hears how far it is, 0 to 1.
pub fn read(path: &Path, stop: &Stop, tell: &dyn Fn(f32)) -> Result<Vec<i16>, Fail> {
    let about = std::fs::metadata(path).map_err(|_| Fail::Gone)?;
    if !about.is_file() || about.len() > LARGEST {
        return Err(if about.is_file() {
            Fail::Long
        } else {
            Fail::Gone
        });
    }
    let mut file = File::open(path).map_err(|_| Fail::Gone)?;
    // A decoder that stumbles over a strange file must not take the window with it.
    let safe = std::panic::AssertUnwindSafe(|| {
        let mut to = Into {
            wave: Wave::new(LONGEST),
            buf: vec![],
            all: about.len() as usize,
            at: 0,
            broken: 0,
            stop,
            tell,
        };
        if !wav(&mut file, &mut to)? {
            decode(&std::fs::read(path).map_err(|_| Fail::Gone)?, &mut to)?;
        }
        let (broken, wave) = (to.broken, to.wave.finish());
        if broken > 0 {
            tracing::info!("{broken} broken pieces in a recording");
        }
        if wave.is_empty() {
            return Err(Fail::Sound);
        }
        Ok(wave)
    });
    std::panic::catch_unwind(safe).unwrap_or(Err(Fail::Sound))
}

/// One wave, and what was decoded last.
struct Into<'a> {
    wave: Wave,
    buf: Vec<f32>,
    all: usize,
    at: usize,
    broken: usize,
    stop: &'a Stop,
    tell: &'a dyn Fn(f32),
}
impl Into<'_> {
    /// Takes over what `one` decoded. A broken piece is left out, as every player does.
    fn take<E>(
        &mut self,
        bytes: usize,
        (channels, rate): (u16, u32),
        one: impl FnOnce(&mut Vec<f32>) -> Result<usize, E>,
    ) -> Result<(), Fail> {
        if self.stop.is_cancelled() {
            return Err(Fail::Stopped);
        }
        self.buf.clear();
        match one(&mut self.buf) {
            Ok(_) => self.wave.push(&self.buf, channels, rate)?,
            Err(_) => self.broken += 1,
        }
        let before = self.at * 100 / self.all.max(1);
        self.at += bytes;
        if self.at * 100 / self.all.max(1) != before {
            (self.tell)((self.at as f32 / self.all as f32).min(1.0));
        }
        Ok(())
    }
}
fn bad<E>(_: E) -> Fail {
    Fail::Sound
}

/// A WAV is as large as the sound itself, so it comes from the disk a piece at a time, and every piece
/// is decoded as a small WAV of its own. False when the file is none.
fn wav(file: &mut File, to: &mut Into) -> Result<bool, Fail> {
    const PIECE: usize = 4 << 20;
    let mut head = vec![];
    file.by_ref().take(12).read_to_end(&mut head).map_err(bad)?;
    // RF64 is the same for files over 4 GB.
    let is = |mark: &[u8]| head.starts_with(mark) && head.ends_with(b"WAVE");
    if head.len() < 12 || !(is(b"RIFF") || is(b"RF64")) {
        file.rewind().map_err(bad)?;
        return Ok(false);
    }
    let mut kind = vec![];
    let mut left = loop {
        let mut part = [0; 8];
        file.read_exact(&mut part).map_err(bad)?;
        let size = u32::from_le_bytes([part[4], part[5], part[6], part[7]]);
        match &part[..4] {
            // A recorder that writes while it runs does not know the size yet.
            b"data" if matches!(size, 0 | u32::MAX) => break u64::MAX,
            b"data" => break size.into(),
            b"fmt " if size <= 1024 => {
                file.by_ref()
                    .take(size.into())
                    .read_to_end(&mut kind)
                    .map_err(bad)?;
                file.seek_relative((size & 1).into()).map_err(bad)?;
            }
            _ => file
                .seek(SeekFrom::Current(i64::from(size) + i64::from(size & 1)))
                .map(|_| ())
                .map_err(bad)?,
        }
    };
    let block = match kind.get(12..14) {
        Some(b) => usize::from(u16::from_le_bytes([b[0], b[1]])).max(1),
        None => return Err(Fail::Sound),
    };
    let limits = DecodeLimits {
        max_frames: u64::MAX,
        max_bytes: 1 << 28,
        ..DecodeLimits::default()
    };
    loop {
        let most = (PIECE / block).max(1) * block;
        let mut data = vec![];
        let want = left.min(most as u64);
        file.by_ref()
            .take(want)
            .read_to_end(&mut data)
            .map_err(bad)?;
        data.truncate(data.len() / block * block);
        if data.is_empty() {
            return Ok(true);
        }
        left -= data.len() as u64;
        let long = |n: usize| (n as u32).to_le_bytes();
        let mut one = Vec::with_capacity(data.len() + kind.len() + 28);
        one.extend_from_slice(b"RIFF");
        one.extend_from_slice(&long(20 + kind.len() + data.len()));
        one.extend_from_slice(b"WAVEfmt ");
        one.extend_from_slice(&long(kind.len()));
        one.extend_from_slice(&kind);
        one.extend_from_slice(b"data");
        one.extend_from_slice(&long(data.len()));
        one.extend_from_slice(&data);
        let all = decode_with_limits(&one, &limits).map_err(bad)?;
        to.take(data.len(), (all.channels(), all.sample_rate()), |out| {
            out.extend_from_slice(all.samples());
            Ok::<_, ()>(all.samples().len())
        })?;
    }
}

fn decode(bytes: &[u8], to: &mut Into) -> Result<(), Fail> {
    match probe(bytes) {
        AudioFormat::Mp4 => mp4(bytes, to)?,
        AudioFormat::Mp3 => mp3(bytes, to)?,
        AudioFormat::Ogg => ogg(bytes, to)?,
        AudioFormat::Ebml => webm(bytes, to)?,
        AudioFormat::Aac => adts(bytes, to)?,
        AudioFormat::Unknown => return Err(Fail::Sound),
        // FLAC comes out in one piece, and a laptop has to hold it: two hours of one voice.
        _ => {
            let limits = DecodeLimits {
                max_frames: u64::MAX,
                max_bytes: 3 << 29,
                ..DecodeLimits::default()
            };
            let all = decode_with_limits(bytes, &limits).map_err(|e| match e {
                AudioError::MemoryLimitExceeded { .. } | AudioError::OutOfMemory => Fail::Large,
                _ => Fail::Sound,
            })?;
            let kind = (all.channels(), all.sample_rate());
            for part in all.samples().chunks(usize::from(kind.0) * kind.1 as usize) {
                let n = bytes.len() * part.len() / all.samples().len().max(1);
                to.take(n, kind, |out| {
                    out.extend_from_slice(part);
                    Ok::<_, ()>(part.len())
                })?;
            }
        }
    }
    Ok(())
}

fn mp4(bytes: &[u8], to: &mut Into) -> Result<(), Fail> {
    let mut reader = Mp4AudioReader::new(bytes).map_err(bad)?;
    let info = *reader.info();
    // Of a video most bytes are pictures, so the pieces are counted.
    let one = (bytes.len() / info.sample_count.max(1) as usize).max(1);
    let mut next = || reader.next_sample().map_err(bad);
    match info.codec {
        Mp4Codec::Aac { asc } => {
            let mut dec = AacDecoder::from_asc(asc).map_err(bad)?;
            while let Some(s) = next()? {
                let kind = (dec.channels().into(), dec.sample_rate());
                to.take(one, kind, |out| dec.decode_frame(s.data, out))?;
            }
        }
        Mp4Codec::Opus { dops } => {
            let mut dec = OpusDecoder::from_dops(dops).map_err(bad)?;
            while let Some(s) = next()? {
                let kind = (dec.channels().into(), opus::SAMPLE_RATE_HZ);
                to.take(one, kind, |out| dec.decode_packet(s.data, out))?;
            }
        }
        _ => return Err(Fail::Sound),
    }
    Ok(())
}
fn adts(bytes: &[u8], to: &mut Into) -> Result<(), Fail> {
    let mut dec = AacDecoder::new_adts();
    let mut rest = bytes;
    while let Ok(head) = AdtsHeader::parse(rest) {
        let n = usize::from(head.frame_len);
        let (Some(frame), Some(channels)) = (rest.get(..n), head.channels()) else {
            break;
        };
        let kind = (channels.into(), head.sample_rate);
        to.take(n, kind, |out| dec.decode_frame(frame, out))?;
        rest = &rest[n..];
    }
    Ok(())
}
/// Bytes of the MP3 frame that begins here, its channels and its rate. ISO 11172-3, 2.4.2.3.
fn mp3_frame(b: &[u8]) -> Option<(usize, (u16, u32))> {
    let &[0xff, b1, b2, b3, ..] = b else {
        return None;
    };
    // Synchronization, and layer 3.
    if b1 & 0xe6 != 0xe2 {
        return None;
    }
    let first = match b1 >> 3 & 3 {
        3 => true,
        1 => return None,
        _ => false,
    };
    let kbit = match first {
        true => [
            0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 0,
        ],
        false => [
            0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160, 0,
        ],
    }[usize::from(b2 >> 4)];
    let rate = [44_100, 48_000, 32_000, 0][usize::from(b2 >> 2 & 3)];
    let rate = match b1 >> 3 & 3 {
        3 => rate,
        2 => rate / 2,
        _ => rate / 4,
    };
    if kbit == 0 || rate == 0 {
        return None;
    }
    let slots = if first { 144_000 } else { 72_000 };
    let n = slots * kbit / rate + usize::from(b2 >> 1 & 1);
    let channels = if b3 >> 6 == 3 { 1 } else { 2 };
    Some((n, (channels, rate as u32)))
}
fn mp3(bytes: &[u8], to: &mut Into) -> Result<(), Fail> {
    let limits = Mp3Limits {
        max_frames: u64::MAX,
        ..Mp3Limits::default()
    };
    let mut dec = Mp3Decoder::with_limits(limits);
    // A picture of the album in front of it may be large, and may look like sound.
    let mut at = match bytes {
        [b'I', b'D', b'3', _, _, _, a, b, c, d, ..] => {
            let size = [a, b, c, d]
                .iter()
                .fold(0, |n, b| n << 7 | usize::from(**b & 0x7f));
            10 + size
        }
        _ => 0,
    };
    while let Some(rest) = bytes.get(at..).filter(|r| r.len() >= 4) {
        let whole = mp3_frame(rest).filter(|(n, _)| {
            // The next one begins right behind it, or the file ends.
            rest.len() == *n
                || rest
                    .get(*n..)
                    .is_some_and(|r| r.len() < 4 || mp3_frame(r).is_some())
        });
        let Some((n, kind)) = whole else {
            at += 1;
            to.at += 1;
            continue;
        };
        to.take(n, kind, |out| dec.decode_frame(&rest[..n], out))?;
        at += n;
    }
    Ok(())
}
fn ogg(bytes: &[u8], to: &mut Into) -> Result<(), Fail> {
    let mut reader = OggPacketReader::new(bytes);
    let first = reader.next_packet().map_err(bad)?.ok_or(Fail::Sound)?;
    let mut next = || loop {
        match reader.next_packet() {
            Ok(Some(p)) if p.serial != first.serial => {}
            // A recording that was cut off is good up to there.
            Err(_) => return None,
            Ok(p) => return p,
        }
    };
    match identify_packet(&first.data) {
        OggCodec::Opus => {
            let mut dec = OpusDecoder::from_opus_head(&first.data).map_err(bad)?;
            // The comments.
            next();
            while let Some(p) = next() {
                let kind = (dec.channels().into(), opus::SAMPLE_RATE_HZ);
                to.take(p.data.len(), kind, |out| dec.decode_packet(&p.data, out))?;
            }
        }
        OggCodec::Vorbis => {
            let head = parse_vorbis_head(&first.data).map_err(bad)?;
            let (comment, setup) = (next().ok_or(Fail::Sound)?, next().ok_or(Fail::Sound)?);
            let dec = VorbisDecoder::from_headers(&first.data, &comment.data, &setup.data);
            let mut dec = dec.map_err(bad)?;
            while let Some(p) = next() {
                let kind = (head.channels.into(), head.sample_rate);
                to.take(p.data.len(), kind, |out| dec.decode_packet(&p.data, out))?;
            }
        }
        _ => return Err(Fail::Sound),
    }
    Ok(())
}
fn webm(bytes: &[u8], to: &mut Into) -> Result<(), Fail> {
    let limits = DecodeLimits {
        max_frames: u64::MAX,
        max_bytes: 1 << 30,
        ..DecodeLimits::default()
    };
    let mut reader = EbmlReader::with_limits(bytes, limits).map_err(bad)?;
    let track = *reader.info().default_track().ok_or(Fail::Sound)?;
    let private = track.codec_private;
    let rate = track.sample_rate;
    enum Dec {
        Opus(Box<OpusDecoder>),
        Aac(Box<AacDecoder>),
        Vorbis(Box<VorbisDecoder>),
    }
    let mut dec = match track.codec {
        EbmlCodec::Opus => Dec::Opus(Box::new(OpusDecoder::from_opus_head(private).map_err(bad)?)),
        _ if track.codec_id == "A_AAC" => {
            Dec::Aac(Box::new(AacDecoder::from_asc(private).map_err(bad)?))
        }
        EbmlCodec::Vorbis => {
            let heads = parse_xiph_laced_headers(private).map_err(bad)?;
            let [ident, comment, setup] = heads[..] else {
                return Err(Fail::Sound);
            };
            let dec = VorbisDecoder::from_headers(ident, comment, setup);
            Dec::Vorbis(Box::new(dec.map_err(bad)?))
        }
        _ => return Err(Fail::Sound),
    };
    // The pictures of a video are not counted, so the end may come early.
    while let Ok(Some(p)) = reader.next_packet() {
        if p.track_number != track.track_number {
            to.at += p.data.len();
            continue;
        }
        let (n, data) = (p.data.len(), p.data);
        match &mut dec {
            Dec::Opus(d) => {
                let kind = (d.channels().into(), opus::SAMPLE_RATE_HZ);
                to.take(n, kind, |out| d.decode_packet(data, out))?;
            }
            Dec::Aac(d) => {
                let kind = (d.channels().into(), d.sample_rate());
                to.take(n, kind, |out| d.decode_frame(data, out))?;
            }
            Dec::Vorbis(d) => {
                to.take(n, (track.channels, rate), |out| d.decode_packet(data, out))?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "audio_tests.rs"]
mod tests;
