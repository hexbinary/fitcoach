//! Finds passages by what they mean, with two small models that run on this
//! computer (ADR-0012). Nothing leaves it.
//!
//! One model turns a text into a vector: texts that mean similar things get
//! similar ones. The other reads a question next to a passage, and says how
//! well they belong together. Both are of the `ModernBERT` kind, and read
//! English only.
//!
//! Where the models are from, and fetching them, is not decided here.

#[cfg(feature = "tiny")]
pub mod tiny;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use candle_core::{DType, Device, IndexOp as _, Tensor};
use candle_nn::{LayerNorm, Linear, Module as _, VarBuilder};
use candle_transformers::models::modernbert::{Config, ModernBert};
use tokenizers::{Tokenizer, TruncationParams, TruncationStrategy};

/// Longer texts are cut. No passage is meant to be longer.
const MOST_TOKENS: usize = 512;

/// The files of the model that makes vectors.
pub const VECTOR_FILES: [&str; 3] = ["config.json", "model.safetensors", "tokenizer.json"];
/// The files of the model that puts passages in order.
pub const ORDER_FILES: [&str; 6] = [
    "config.json",
    "model.safetensors",
    "tokenizer.json",
    "2_Dense/model.safetensors",
    "3_LayerNorm/model.safetensors",
    "4_Dense/model.safetensors",
];

/// What went wrong. Never has any of the text that was read.
#[derive(Debug, thiserror::Error)]
pub enum MeaningError {
    /// A file of the model is not there, or cannot be read.
    #[error("{0}: {1}")]
    File(PathBuf, std::io::Error),
    /// The model is not one this program can run.
    #[error("the model in {0}: {1}")]
    Model(PathBuf, String),
    /// The model failed on a text.
    #[error("the model failed: {0}")]
    Run(String),
}

/// The part both models share.
struct Body {
    tokenizer: Tokenizer,
    net: ModernBert,
}

impl Body {
    fn open(folder: &Path) -> Result<(Self, usize), MeaningError> {
        let wrong = |err: String| MeaningError::Model(folder.to_owned(), err);
        let config = bytes(&folder.join("config.json"))?;
        let mut config: serde_json::Value =
            serde_json::from_slice(&config).map_err(|err| wrong(err.to_string()))?;
        settle(&mut config);
        let config: Config =
            serde_json::from_value(config).map_err(|err| wrong(err.to_string()))?;
        let mut tokenizer = Tokenizer::from_bytes(bytes(&folder.join("tokenizer.json"))?)
            .map_err(|err| wrong(err.to_string()))?;
        tokenizer
            .with_truncation(Some(TruncationParams {
                max_length: MOST_TOKENS,
                strategy: TruncationStrategy::LongestFirst,
                ..TruncationParams::default()
            }))
            .map_err(|err| wrong(err.to_string()))?;
        tokenizer.with_padding(None);
        let weights = weights(&folder.join("model.safetensors"))?
            // These files leave out the prefix the library asks for.
            .rename_f(|name| name.strip_prefix("model.").unwrap_or(name).to_owned());
        let net = ModernBert::load(weights, &config).map_err(|err| wrong(err.to_string()))?;
        Ok((Self { tokenizer, net }, config.hidden_size))
    }

    /// What the model makes of the whole text: its first place.
    fn read(&self, tokens: &[u32]) -> candle_core::Result<Tensor> {
        let ids = Tensor::new(tokens, &Device::Cpu)?.unsqueeze(0)?;
        self.net.forward(&ids, &ids.ones_like()?)?.i((.., 0))
    }
}

/// Newer files keep two numbers in another place than the library looks.
fn settle(config: &mut serde_json::Value) {
    for (field, place) in [
        ("global_rope_theta", "full_attention"),
        ("local_rope_theta", "sliding_attention"),
    ] {
        if config[field].is_null() {
            config[field] = config["rope_parameters"][place]["rope_theta"].clone();
        }
    }
    if let Some(fields) = config.as_object_mut() {
        // Names of classes, which neither model has.
        fields.remove("id2label");
        fields.remove("label2id");
    }
}

fn bytes(path: &Path) -> Result<Vec<u8>, MeaningError> {
    std::fs::read(path).map_err(|err| MeaningError::File(path.to_owned(), err))
}

fn weights(path: &Path) -> Result<VarBuilder<'static>, MeaningError> {
    VarBuilder::from_buffered_safetensors(bytes(path)?, DType::F32, &Device::Cpu)
        .map_err(|err| MeaningError::Model(path.to_owned(), err.to_string()))
}

/// Turns texts into vectors.
pub struct Vectors(Body);

impl std::fmt::Debug for Vectors {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Vectors").finish_non_exhaustive()
    }
}

impl Vectors {
    /// Loads the model from its folder.
    ///
    /// # Errors
    ///
    /// If a file is missing, or is not such a model.
    pub fn open(folder: &Path) -> Result<Self, MeaningError> {
        Ok(Self(Body::open(folder)?.0))
    }

    /// A vector of length 1 for each text, in the same order.
    ///
    /// # Errors
    ///
    /// If the model fails.
    pub fn of(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, MeaningError> {
        each(texts, |text| {
            let tokens = self.0.tokenizer.encode(text.as_str(), true).map_err(run)?;
            let read = self.0.read(tokens.get_ids()).and_then(|v| v.i(0));
            let mut vector: Vec<f32> = read.and_then(|v| v.to_vec1()).map_err(run)?;
            let length = vector.iter().map(|x| x * x).sum::<f32>().sqrt();
            for x in &mut vector {
                *x /= length.max(f32::MIN_POSITIVE);
            }
            Ok(vector)
        })
    }
}

/// Says how well passages belong to a question.
pub struct Order {
    body: Body,
    dense: Linear,
    norm: LayerNorm,
    score: Linear,
}

impl std::fmt::Debug for Order {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Order").finish_non_exhaustive()
    }
}

impl Order {
    /// Loads the model from its folder.
    ///
    /// # Errors
    ///
    /// If a file is missing, or is not such a model.
    pub fn open(folder: &Path) -> Result<Self, MeaningError> {
        let (body, size) = Body::open(folder)?;
        let wrong =
            |err: candle_core::Error| MeaningError::Model(folder.to_owned(), err.to_string());
        let dense = weights(&folder.join("2_Dense/model.safetensors"))?;
        let norm = weights(&folder.join("3_LayerNorm/model.safetensors"))?;
        let score = weights(&folder.join("4_Dense/model.safetensors"))?;
        Ok(Self {
            body,
            dense: candle_nn::linear_no_bias(size, size, dense.pp("linear")).map_err(wrong)?,
            norm: candle_nn::layer_norm(size, 1e-5, norm.pp("norm")).map_err(wrong)?,
            score: candle_nn::linear(size, 1, score.pp("linear")).map_err(wrong)?,
        })
    }

    /// A score for each passage, in the same order: higher belongs better.
    ///
    /// # Errors
    ///
    /// If the model fails.
    pub fn of(&self, question: &str, passages: &[String]) -> Result<Vec<f32>, MeaningError> {
        each(passages, |passage| {
            let pair = (question, passage.as_str());
            let tokens = self.body.tokenizer.encode(pair, true).map_err(run)?;
            let score = || {
                let read = self.dense.forward(&self.body.read(tokens.get_ids())?)?;
                let score = self.score.forward(&self.norm.forward(&read.gelu_erf()?)?)?;
                score.i((0, 0))?.to_scalar::<f32>()
            };
            score().map_err(run)
        })
    }
}

fn run(err: impl std::fmt::Display) -> MeaningError {
    MeaningError::Run(err.to_string())
}

/// Makes something of each text, several side by side, and keeps their order.
///
/// Each worker computes on one thread. Many short texts side by side are
/// three times as fast as one text spread over all cores.
///
/// The workers are candle's own. It does every sum on them, one at a time,
/// so other threads would stand in line; on a worker, it is done in place.
fn each<T: Send>(
    texts: &[String],
    work: impl Fn(&String) -> Result<T, MeaningError> + Sync,
) -> Result<Vec<T>, MeaningError> {
    let pool = candle_core::utils::barrier_pool();
    let next = AtomicUsize::new(0);
    let done = Mutex::new(Vec::with_capacity(texts.len()));
    let read = |worker: usize| {
        // The thread that asks takes part too, but is not a worker: its sums
        // would wait for the workers, which are busy with this. It only
        // works if it is alone.
        if worker == pool.n_workers() && worker > 0 {
            return;
        }
        loop {
            let at = next.fetch_add(1, Ordering::Relaxed);
            let Some(text) = texts.get(at) else { break };
            let made = stay_on_this_thread().and_then(|()| work(text));
            if let Ok(mut done) = done.lock() {
                done.push((at, made));
            }
        }
    };
    catch_unwind(AssertUnwindSafe(|| pool.execute(read)))
        .map_err(|_| MeaningError::Run("it stopped halfway".to_owned()))?;
    let mut done = done.into_inner().map_err(run)?;
    done.sort_by_key(|(at, _)| *at);
    done.into_iter().map(|(_, made)| made).collect()
}

/// Has rayon, which multiplies the matrices, use only the thread this is
/// called on. It stays that way, so once is enough.
fn stay_on_this_thread() -> Result<(), MeaningError> {
    if rayon::current_thread_index().is_none() {
        rayon::ThreadPoolBuilder::new()
            .num_threads(1)
            .use_current_thread()
            .build()
            .map_err(run)?;
    }
    Ok(())
}
