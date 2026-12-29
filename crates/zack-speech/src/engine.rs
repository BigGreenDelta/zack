//! The models at work: what was said, when, and by whom.
use crate::{Fail, RATE, Stop, model};
use std::path::Path;
use transcribe_cpp::{
    Backend, DiarizeOptions, Error, Model, ModelOptions, RunOptions, Session, SessionOptions,
    SpeakerSegment, TimestampKind, TranscriptStyle,
};

/// Something one person said in one go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Turn {
    /// 1, 2, 3 in the order in which they first speak. Nothing when nobody could tell.
    pub who: Option<u32>,
    /// Seconds from the start.
    pub at: u32,
    pub words: String,
}
/// A word and the milliseconds in which it is said.
#[derive(Clone, Debug, PartialEq)]
struct Word {
    from: i64,
    to: i64,
    text: String,
}

/// The speech model, ready to listen.
pub struct Engine {
    session: Session,
}

fn threads() -> i32 {
    #[cfg(test)]
    if let Some(n) = std::env::var("ZACK_SPEECH_THREADS")
        .ok()
        .and_then(|n| n.parse().ok())
    {
        return n;
    }
    let all = std::thread::available_parallelism().map_or(4, |n| n.get());
    // They wait for each other without sleeping. On a busy computer more of them are slower, not faster.
    (all / 2).clamp(2, 4) as i32
}
fn load(file: &Path) -> Result<Model, Fail> {
    transcribe_cpp::disable_logging();
    // On an Intel Mac the graphics chip only costs time.
    let backend = match cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        true => Backend::Auto,
        false => Backend::Cpu,
    };
    let how = ModelOptions {
        backend,
        ..ModelOptions::default()
    };
    Model::load_with(file, &how).map_err(fail)
}
fn fail(e: Error) -> Fail {
    match e {
        Error::Aborted { .. } => Fail::Stopped,
        e => {
            tracing::warn!("speech: {e}");
            Fail::Other("The speech model does not run on this computer".into())
        }
    }
}
fn floats(wave: &[i16]) -> Vec<f32> {
    wave.iter().map(|s| f32::from(*s) / 32_768.0).collect()
}

/// Loudness of a tenth of a second.
fn loud(part: &[i16]) -> f32 {
    let sum: f64 = part.iter().map(|s| f64::from(*s).powi(2)).sum();
    ((sum / part.len().max(1) as f64).sqrt() / 32_768.0) as f32
}
/// A model that hears nothing at all makes something up. This is far below a whisper.
fn silent(wave: &[i16]) -> bool {
    wave.chunks(RATE / 10).all(|p| loud(p) < 0.0015)
}
/// Where to cut a long recording: into pieces of 40 to 60 seconds, at the quietest place.
fn cuts(wave: &[i16]) -> Vec<std::ops::Range<usize>> {
    const STEP: usize = RATE / 10;
    let (mut out, mut from) = (vec![], 0);
    while wave.len() - from > 60 * RATE {
        let quiet = (from + 40 * RATE..from + 60 * RATE)
            .step_by(STEP)
            .map(|at| (at, loud(&wave[at..at + STEP])));
        let best = quiet.min_by(|a, b| a.1.total_cmp(&b.1));
        let to = best.map_or(from + 60 * RATE, |b| b.0 + STEP / 2);
        out.push(from..to);
        from = to;
    }
    if from < wave.len() {
        out.push(from..wave.len());
    }
    out
}

impl Engine {
    /// Takes a second or two, so never on the window.
    pub fn open(dir: &Path) -> Result<Self, Fail> {
        if !model::WORDS.is_here(dir) {
            return Err(Fail::NoModel);
        }
        let how = SessionOptions {
            n_threads: threads(),
            ..SessionOptions::default()
        };
        let session = load(&model::WORDS.path(dir))?.session_with(&how);
        Ok(Self {
            session: session.map_err(fail)?,
        })
    }

    /// What somebody said into the microphone, without the "um".
    pub fn words(&mut self, wave: &[i16], stop: &Stop) -> Result<String, Fail> {
        let mut out: Vec<String> = vec![];
        self.session.set_cancel_token(stop);
        for part in cuts(wave) {
            let part = &wave[part];
            if silent(part) {
                continue;
            }
            let how = RunOptions {
                timestamps: TimestampKind::None,
                transcript_style: TranscriptStyle::Clean,
                ..RunOptions::default()
            };
            let said = self.session.run(&floats(part), &how).map_err(fail)?;
            let said = said.text.trim();
            if !said.is_empty() {
                out.push(said.into());
            }
        }
        if out.is_empty() {
            return Err(Fail::Silent);
        }
        Ok(out.join(" "))
    }

    /// Writes a recording down. Who speaks is only told apart when that model is here as well.
    /// `tell` hears how far it is, 0 to 1.
    pub fn write_down(
        &mut self,
        wave: &[i16],
        dir: &Path,
        stop: &Stop,
        tell: &dyn Fn(f32),
    ) -> Result<Vec<Turn>, Fail> {
        // About a tenth of the work is telling the people apart.
        let first = if model::PEOPLE.is_here(dir) { 0.1 } else { 0.0 };
        let who = match first > 0.0 {
            true => people(wave, dir, stop, &|x| tell(x * first))?,
            false => vec![],
        };
        self.session.set_cancel_token(stop);
        let mut words = vec![];
        for part in cuts(wave) {
            let to = part.end;
            let start = (part.start * 1000 / RATE) as i64;
            let part = &wave[part];
            if !silent(part) {
                let how = RunOptions {
                    timestamps: TimestampKind::Word,
                    transcript_style: TranscriptStyle::Clean,
                    ..RunOptions::default()
                };
                let said = self.session.run(&floats(part), &how).map_err(fail)?;
                words.extend(said.words.into_iter().map(|w| Word {
                    from: start + w.t0_ms,
                    to: start + w.t1_ms,
                    text: w.text,
                }));
            }
            tell(first + (1.0 - first) * to as f32 / wave.len() as f32);
        }
        let turns = turns(&words, &who);
        if turns.is_empty() {
            return Err(Fail::Silent);
        }
        Ok(turns)
    }
}

fn people(
    wave: &[i16],
    dir: &Path,
    stop: &Stop,
    tell: &dyn Fn(f32),
) -> Result<Vec<SpeakerSegment>, Fail> {
    let how = transcribe_cpp::DiarizeSessionOptions {
        n_threads: threads(),
    };
    let model = load(&model::PEOPLE.path(dir))?;
    let mut session = model.diarize_session_with(&how).map_err(fail)?;
    session.set_cancel_token(stop);
    let mut stream = session.stream(&DiarizeOptions::default()).map_err(fail)?;
    let mut out = vec![];
    for (n, part) in wave.chunks(RATE * 30).enumerate() {
        let new = stream.feed(&floats(part)).map_err(fail)?;
        out.extend(new.segments);
        tell(((n + 1) * RATE * 30) as f32 / wave.len() as f32);
    }
    out.extend(stream.flush().map_err(fail)?.segments);
    Ok(out)
}

/// Who says a word: whoever speaks longest while it is said, else whoever is nearest to it.
fn speaker(w: &Word, who: &[SpeakerSegment]) -> Option<i32> {
    let near = who.iter().max_by_key(|s| {
        // Below zero it is how far away they are.
        let both = w.to.min(s.t1_ms) - w.from.max(s.t0_ms);
        // Of two who speak at once, the one who has just begun is the one who is heard.
        (both, s.t0_ms)
    });
    near.map(|s| s.speaker_id)
}
/// Words that follow each other become what one person said in one go.
fn turns(words: &[Word], who: &[SpeakerSegment]) -> Vec<Turn> {
    let mut by: Vec<Option<i32>> = words.iter().map(|w| speaker(w, who)).collect();
    // One or two words in the middle of a sentence of somebody else are a mistake at the edge.
    let ends = |w: &Word| {
        w.text
            .trim_end()
            .ends_with(['.', '?', '!', '…', '。', '？', '！'])
    };
    let mut at = 0;
    while at < by.len() {
        let len = by[at..].iter().take_while(|b| **b == by[at]).count();
        let (before, after) = (at.checked_sub(1).map(|n| by[n]), by.get(at + len).copied());
        if len <= 2 && before.is_some() && before == after && !ends(&words[at - 1]) {
            let same = by[at - 1];
            by[at..at + len].fill(same);
        }
        at += len;
    }
    let mut names: Vec<i32> = vec![];
    let mut out: Vec<Turn> = vec![];
    let mut last: Option<(Option<i32>, i64)> = None;
    for (w, by) in words.iter().zip(by) {
        let text = w.text.trim();
        if text.is_empty() {
            continue;
        }
        // After a minute the next sentence begins a new piece, so that its time can be found.
        let long = last.is_some_and(|(b, from)| b == by && w.from - from > 60_000);
        let done = out
            .last()
            .is_some_and(|t| t.words.ends_with(['.', '?', '!', '…']));
        if last.is_none_or(|(b, _)| b != by) || long && done {
            let who = by.map(|id| {
                let n = names.iter().position(|n| *n == id).unwrap_or_else(|| {
                    names.push(id);
                    names.len() - 1
                });
                n as u32 + 1
            });
            out.push(Turn {
                who,
                at: (w.from.max(0) / 1000) as u32,
                words: String::new(),
            });
            last = Some((by, w.from));
        }
        if let Some(t) = out.last_mut() {
            // Chinese and Japanese have no spaces, and a comma never has one before it.
            let close = text.starts_with([',', '.', '?', '!', ';', ':', '%', '…', '\'', '’']);
            let han = |c: Option<char>| {
                c.is_some_and(|c| ('\u{2e80}'..='\u{9fff}').contains(&c) || c > '\u{ff00}')
            };
            let bare = han(text.chars().next()) && han(t.words.chars().last());
            if !t.words.is_empty() && !close && !bare {
                t.words.push(' ');
            }
            t.words.push_str(text);
        }
    }
    // One voice alone needs no name.
    if names.len() < 2 {
        out.iter_mut().for_each(|t| t.who = None);
    }
    out
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
