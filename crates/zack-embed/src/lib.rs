//! The search model, inside the server: no outside call and no second service.
//!
//! hs-embed-1 (MIT, 384 dimensions, German and English among eight languages) runs on
//! `rten`, an ONNX runtime in plain Rust. Its two files are data. They are pinned by
//! digest, part of the image, and never fetched at runtime. Anything missing, damaged or
//! too large for this machine leaves search as it is without a model.
mod pieces;
mod room;
pub use pieces::Pieces;
pub use room::free_memory;

use rten::{Model, NodeId, RunOptions, ThreadPool};
use rten_tensor::{NdTensor, prelude::*};
use sha2::{Digest, Sha256};
use std::{fmt, io::Read, path::Path, sync::Arc};

/// Stored beside every vector. Change it with the files or with the way text is prepared,
/// and the server reads every document again.
pub const NAME: &str = "hs-embed-1/1";
/// File name and SHA-256, from revision 241c31fa81801ed1fedc5370a008b89d8ccba025.
pub const FILES: [(&str, &str); 2] = [
    (
        "model.onnx",
        "ad880bb19889113774d139ca02c20d4eeda936ebefb3e0d647492b20968ce432",
    ),
    (
        "tokenizer.json",
        "f34b44a6dc8a0eef651bfa10e8325057530152606a69d9c3b6ae02efb1558f0a",
    ),
];
/// Memory that must be free before loading. The model keeps about 170 MB, and the rest
/// stays for requests. A server that dies of its search is worse than one without.
pub const NEEDED: u64 = 320 << 20;
/// Below this similarity a passage is not shown. It cannot tell an answer from a neighbour:
/// questions without an answer reach 0.64, and some right answers have only 0.39. At this
/// value about half of such questions still show something, always marked as related.
/// A higher one hides right answers as well (`search_quality.rs`).
pub const FLOOR: f32 = 0.42;
const WIDTH: usize = 384;

#[derive(Debug, PartialEq)]
pub enum Missing {
    File(&'static str),
    Digest(&'static str),
    Memory { free: u64 },
    Unreadable(String),
}
impl fmt::Display for Missing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(name) => write!(f, "{name} is not there"),
            Self::Digest(name) => write!(f, "{name} is not the pinned file"),
            Self::Memory { free } => write!(
                f,
                "{} MB of memory are free, {} are needed",
                free >> 20,
                NEEDED >> 20
            ),
            Self::Unreadable(why) => write!(f, "the model cannot be read: {why}"),
        }
    }
}

struct Inner {
    model: Model,
    pieces: Pieces,
    ids: NodeId,
    mask: NodeId,
    out: NodeId,
}
/// One loaded model with its own threads. Clones share the weights.
#[derive(Clone)]
pub struct Embedder {
    inner: Arc<Inner>,
    threads: Arc<ThreadPool>,
}
impl Embedder {
    /// Takes about a second, so it belongs on a thread that may block.
    pub fn load(dir: &Path, threads: usize) -> Result<Self, Missing> {
        for (name, _) in FILES {
            if !dir.join(name).is_file() {
                return Err(Missing::File(name));
            }
        }
        // Reading the vocabulary needs room for a moment, so it comes before the weights.
        let free = free_memory().unwrap_or(u64::MAX);
        if free < NEEDED {
            return Err(Missing::Memory { free });
        }
        for (name, pinned) in FILES {
            if digest(&dir.join(name)).map_err(unreadable)? != pinned {
                return Err(Missing::Digest(name));
            }
        }
        let text = std::fs::read(dir.join("tokenizer.json")).map_err(unreadable)?;
        let pieces = Pieces::parse(&text).map_err(unreadable)?;
        drop(text);
        let model = Model::load_file(dir.join("model.onnx")).map_err(unreadable)?;
        let node = |name| model.node_id(name).map_err(unreadable);
        let (ids, mask) = (node("input_ids")?, node("attention_mask")?);
        let out = *model
            .output_ids()
            .first()
            .ok_or_else(|| Missing::Unreadable("no output".into()))?;
        let inner = Inner {
            model,
            pieces,
            ids,
            mask,
            out,
        };
        Ok(Self {
            inner: Arc::new(inner),
            threads: Arc::new(ThreadPool::with_num_threads(threads.max(1))),
        })
    }
    /// The same weights on another set of threads, so slow work never delays a question.
    pub fn beside(&self, threads: usize) -> Self {
        Self {
            inner: self.inner.clone(),
            threads: Arc::new(ThreadPool::with_num_threads(threads.max(1))),
        }
    }
}
impl zack_memory::meaning::Model for Embedder {
    fn name(&self) -> &str {
        NAME
    }
    fn floor(&self) -> f32 {
        FLOOR
    }
    fn embed(&self, text: &str) -> Option<Vec<f32>> {
        let ids = self.inner.pieces.ids(text);
        let size = [1, ids.len()];
        let ids = NdTensor::from_data(size, ids);
        let mask = NdTensor::<i32, 2>::full(size, 1);
        let mut options = RunOptions::default();
        options.thread_pool = Some(self.threads.clone());
        let input = vec![
            (self.inner.ids, ids.view().into()),
            (self.inner.mask, mask.view().into()),
        ];
        let run = self
            .inner
            .model
            .run_n(input, [self.inner.out], Some(options));
        let hidden = match run {
            Ok([value]) => NdTensor::<f32, 3>::try_from(value).ok()?.to_vec(),
            Err(error) => {
                tracing::warn!(%error, "search model");
                return None;
            }
        };
        // The mean over all tokens. Its length does not matter to a cosine.
        let mut mean = vec![0f32; WIDTH];
        for token in hidden.as_chunks::<WIDTH>().0 {
            mean.iter_mut().zip(token).for_each(|(m, t)| *m += t);
        }
        Some(mean)
    }
}

fn unreadable(error: impl fmt::Display) -> Missing {
    Missing::Unreadable(error.to_string())
}
fn digest(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let (mut hash, mut part) = (Sha256::new(), vec![0; 1 << 16]);
    loop {
        match file.read(&mut part)? {
            0 => return Ok(hex::encode(hash.finalize())),
            n => hash.update(&part[..n]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_missing_or_foreign_file_is_an_answer_and_no_crash() {
        let dir = std::env::temp_dir().join(format!("zack-embed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let load = || Embedder::load(&dir, 1).err();
        assert_eq!(load(), Some(Missing::File("model.onnx")));
        std::fs::write(dir.join("model.onnx"), "x").unwrap();
        assert_eq!(load(), Some(Missing::File("tokenizer.json")));
        std::fs::write(dir.join("tokenizer.json"), "{}").unwrap();
        assert!(matches!(
            load(),
            Some(Missing::Digest("model.onnx") | Missing::Memory { .. })
        ));
        std::fs::remove_dir_all(&dir).unwrap();
    }
    /// The script that fills the image checks the same digests.
    #[test]
    fn the_download_pins_the_same_files() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let script = std::fs::read_to_string(root.join("scripts/search-model.sh")).unwrap();
        for (name, digest) in FILES {
            assert!(script.contains(&format!("{digest}  {name}")), "{name}");
        }
    }
}
