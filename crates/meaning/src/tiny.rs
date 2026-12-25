//! Tiny invented models of the same kind as the real ones, so tests go
//! through the same code without a download. They know nothing: what they
//! say of a text is always the same, but means nothing.

use std::collections::HashMap;
use std::path::Path;

use candle_core::{Device, Tensor};
use serde_json::json;

use crate::MeaningError;

const SIZE: usize = 8;
const INNER: usize = 16;
/// Words are told apart by their first letter, and that is all.
const WORDS: usize = 32;

fn made(err: impl std::fmt::Display) -> MeaningError {
    MeaningError::Run(err.to_string())
}

/// Numbers that look random and are always the same.
fn numbers(shape: (usize, usize), seed: &mut u32) -> Result<Tensor, MeaningError> {
    let all: Vec<f32> = (0..shape.0 * shape.1)
        .map(|_| {
            *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            f32::from(u16::try_from(*seed >> 16).unwrap_or_default()) / 65_536.0 - 0.5
        })
        .collect();
    Tensor::from_vec(all, shape, &Device::Cpu).map_err(made)
}

fn write(path: &Path, tensors: &HashMap<String, Tensor>) -> Result<(), MeaningError> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(made)?;
    }
    candle_core::safetensors::save(tensors, path).map_err(made)
}

fn body(folder: &Path) -> Result<(), MeaningError> {
    let seed = &mut 7;
    let ones = || Tensor::ones(SIZE, candle_core::DType::F32, &Device::Cpu).map_err(made);
    let tensors = HashMap::from([
        (
            "embeddings.tok_embeddings.weight".to_owned(),
            numbers((WORDS, SIZE), seed)?,
        ),
        ("embeddings.norm.weight".to_owned(), ones()?),
        (
            "layers.0.attn.Wqkv.weight".to_owned(),
            numbers((3 * SIZE, SIZE), seed)?,
        ),
        (
            "layers.0.attn.Wo.weight".to_owned(),
            numbers((SIZE, SIZE), seed)?,
        ),
        ("layers.0.mlp_norm.weight".to_owned(), ones()?),
        (
            "layers.0.mlp.Wi.weight".to_owned(),
            numbers((2 * INNER, SIZE), seed)?,
        ),
        (
            "layers.0.mlp.Wo.weight".to_owned(),
            numbers((SIZE, INNER), seed)?,
        ),
        ("final_norm.weight".to_owned(), ones()?),
    ]);
    write(&folder.join("model.safetensors"), &tensors)?;
    let config = json!({
        "vocab_size": WORDS, "hidden_size": SIZE, "num_hidden_layers": 1,
        "num_attention_heads": 2, "intermediate_size": INNER, "max_position_embeddings": 512,
        "layer_norm_eps": 1e-5, "pad_token_id": 0, "global_attn_every_n_layers": 3,
        "local_attention": 128,
        "rope_parameters": {
            "full_attention": { "rope_theta": 10_000.0 },
            "sliding_attention": { "rope_theta": 10_000.0 },
        },
    });
    // Every word becomes its first letter.
    let mut vocab = serde_json::Map::new();
    for (word, id) in ["[PAD]", "[CLS]", "[SEP]", "[UNK]"].iter().zip(0_u32..) {
        vocab.insert((*word).to_owned(), id.into());
    }
    for (letter, id) in ('a'..='z').zip(4_u32..) {
        vocab.insert(letter.to_string(), id.into());
    }
    let special = |id: u32, word: &str| {
        json!({ "id": id, "content": word, "single_word": false, "lstrip": false,
            "rstrip": false, "normalized": false, "special": true })
    };
    let one = |word: &str, id: u32| json!({ "id": word, "ids": [id], "tokens": [word] });
    let mark = |word: &str| json!({ "SpecialToken": { "id": word, "type_id": 0 } });
    let text = |which: &str| json!({ "Sequence": { "id": which, "type_id": 0 } });
    let tokenizer = json!({
        "version": "1.0", "truncation": null, "padding": null, "decoder": null,
        "added_tokens": [special(0, "[PAD]"), special(1, "[CLS]"), special(2, "[SEP]"),
            special(3, "[UNK]")],
        "normalizer": { "type": "Sequence", "normalizers": [
            { "type": "Lowercase" },
            { "type": "Replace", "pattern": { "Regex": "([a-z])[a-z]*" }, "content": "$1" },
        ] },
        "pre_tokenizer": { "type": "Whitespace" },
        "post_processor": {
            "type": "TemplateProcessing",
            "single": [mark("[CLS]"), text("A"), mark("[SEP]")],
            "pair": [mark("[CLS]"), text("A"), mark("[SEP]"), text("B"), mark("[SEP]")],
            "special_tokens": { "[CLS]": one("[CLS]", 1), "[SEP]": one("[SEP]", 2) },
        },
        "model": { "type": "WordLevel", "vocab": vocab, "unk_token": "[UNK]" },
    });
    for (name, value) in [("config.json", config), ("tokenizer.json", tokenizer)] {
        std::fs::write(folder.join(name), value.to_string()).map_err(made)?;
    }
    Ok(())
}

/// Writes a model that makes vectors.
///
/// # Errors
///
/// If a file cannot be written.
pub fn vectors(folder: &Path) -> Result<(), MeaningError> {
    std::fs::create_dir_all(folder).map_err(made)?;
    body(folder)
}

/// Writes a model that puts passages in order. Its scores are all close to
/// `around`.
///
/// # Errors
///
/// If a file cannot be written.
pub fn order(folder: &Path, around: f32) -> Result<(), MeaningError> {
    vectors(folder)?;
    let seed = &mut 11;
    let flat = |value: f32, size: usize| Tensor::full(value, size, &Device::Cpu).map_err(made);
    write(
        &folder.join("2_Dense/model.safetensors"),
        &HashMap::from([("linear.weight".to_owned(), numbers((SIZE, SIZE), seed)?)]),
    )?;
    write(
        &folder.join("3_LayerNorm/model.safetensors"),
        &HashMap::from([
            ("norm.weight".to_owned(), flat(1.0, SIZE)?),
            ("norm.bias".to_owned(), flat(0.0, SIZE)?),
        ]),
    )?;
    let small = (numbers((1, SIZE), seed)? * 0.01).map_err(made)?;
    write(
        &folder.join("4_Dense/model.safetensors"),
        &HashMap::from([
            ("linear.weight".to_owned(), small),
            ("linear.bias".to_owned(), flat(around, 1)?),
        ]),
    )
}
