//! The two models that search by meaning (ADR-0012): which ones, and
//! fetching them once, when asked.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use clap::Subcommand;
use fitcoach_meaning::{Order, Vectors};
use fitcoach_store::{DataFolder, RawStore, checksum_of};
use serde_json::{Value, json};

use crate::fail::AppError;
use crate::{library, rebuild};

/// One file of a model: where it is in the model's folder, its checksum and
/// its size.
type File = (&'static str, &'static str, u64);

/// A model, at one fixed version.
#[derive(Debug)]
struct Model {
    name: &'static str,
    /// Where it is published, on huggingface.co.
    from: &'static str,
    version: &'static str,
    licence: &'static str,
    does: &'static str,
    files: &'static [File],
}

/// Turns a passage into a vector.
const VECTORS: Model = Model {
    name: "granite-embedding-small-english-r2",
    from: "ibm-granite/granite-embedding-small-english-r2",
    version: "2ab6fa8ea2d674564defd37171ae19079b864b33",
    licence: "Apache-2.0",
    does: "finds passages by their meaning",
    files: &[
        (
            "config.json",
            "154518e6452854eb11123ce433d165f2773437aa0f36935d2204249b2c327198",
            1_315,
        ),
        (
            "tokenizer.json",
            "6c8aaa9a542084f2457eab775d4eeb51f92a70c0fd9de28d5edb0ddec3c08d30",
            3_583_228,
        ),
        (
            "model.safetensors",
            "dcbfaf2ee50d358763cbc0c08e5b045ecbf6aeb02dc0e86ffb910029bf9ebb5f",
            95_332_048,
        ),
    ],
};

/// Puts passages in order.
const ORDER: Model = Model {
    name: "ettin-reranker-32m-v1",
    from: "cross-encoder/ettin-reranker-32m-v1",
    version: "b33e5ceb5110773ea9cf5e00c9bedc83a8c2afdd",
    licence: "Apache-2.0",
    does: "puts the best passages first",
    files: &[
        (
            "config.json",
            "a851a8c90dda8258ab60841d26cd68b69ce2e7950cf26cf7e61c8d30f9487cb9",
            1_730,
        ),
        (
            "tokenizer.json",
            "28c5e078e4c52aa37cf0e6de1a212878f3dbd58dd1c70466298efe0b6b86db35",
            3_583_327,
        ),
        (
            "model.safetensors",
            "1fb540f3ad6cd4d4e4c5cfe3be48586f1fd50ae80578f2d430d1b74f5d52d95e",
            127_538_496,
        ),
        (
            "2_Dense/model.safetensors",
            "ae4d8431b8ed8afeda16dd51608c4cb7e0f810724a91423dbbb867c047285000",
            589_912,
        ),
        (
            "3_LayerNorm/model.safetensors",
            "3e8b5ae0d2716b538d0cdd8664bef438f20a09a1b79654fc09f19560197d3274",
            3_224,
        ),
        (
            "4_Dense/model.safetensors",
            "03aa39279659756a52fb02cd569b97f2d1fb0d8036ab74d45c4736f358389e01",
            1_684,
        ),
    ],
};

/// What the vectors are kept under: another model version makes new ones.
pub(crate) const VECTORS_BY: &str = VECTORS.version;

/// What to do with the models.
#[derive(Debug, Subcommand)]
pub(crate) enum Action {
    /// Fetch both models from huggingface.co, about 230 MB, and check every
    /// file. Then make what search needs from the documents that are here.
    /// Nothing of yours is sent. Doing it again fetches only what is
    /// missing or damaged.
    Get {
        /// Take the files from this folder instead, with one folder in it
        /// for each model, by its name.
        #[arg(long, value_name = "FOLDER")]
        from: Option<PathBuf>,
    },
    /// Say which models there are, and whether they are here.
    List,
}

impl Model {
    fn folder(&self, data: &DataFolder) -> PathBuf {
        data.path()
            .join("models")
            .join(format!("{}-{}", self.name, &self.version[..12]))
    }

    /// Whether every file is there. Their checksums were checked when they
    /// were fetched.
    fn is_here(&self, data: &DataFolder) -> bool {
        let folder = self.folder(data);
        self.files
            .iter()
            .all(|(file, ..)| folder.join(file).is_file())
    }
}

/// Both models, or `None` if they were never fetched.
pub(crate) fn open(data: &DataFolder) -> Result<Option<(Vectors, Order)>, AppError> {
    let Some(vectors) = open_vectors(data)? else {
        return Ok(None);
    };
    if !ORDER.is_here(data) {
        return Ok(None);
    }
    let order = Order::open(&ORDER.folder(data)).map_err(|err| damaged(&err))?;
    Ok(Some((vectors, order)))
}

/// The model that makes vectors, or `None` if it was never fetched.
pub(crate) fn open_vectors(data: &DataFolder) -> Result<Option<Vectors>, AppError> {
    if !VECTORS.is_here(data) {
        return Ok(None);
    }
    Vectors::open(&VECTORS.folder(data))
        .map(Some)
        .map_err(|err| damaged(&err))
}

fn damaged(err: &fitcoach_meaning::MeaningError) -> AppError {
    AppError::invalid(format!("{err}: run `fitcoach models get`"))
}

pub(crate) fn run(data: &DataFolder, action: Action) -> Result<(Value, u8), AppError> {
    let value = match action {
        Action::Get { from } => get(data, from.as_deref())?,
        Action::List => {
            let models: Vec<Value> = [VECTORS, ORDER]
                .iter()
                .map(|model| {
                    json!({
                        "name": model.name,
                        "does": model.does,
                        "from": format!("https://huggingface.co/{}", model.from),
                        "version": model.version,
                        "licence": model.licence,
                        "bytes": model.files.iter().map(|(.., size)| size).sum::<u64>(),
                        "here": model.is_here(data),
                    })
                })
                .collect();
            json!({ "models": models })
        }
    };
    Ok((value, 0))
}

fn get(data: &DataFolder, from: Option<&Path>) -> Result<Value, AppError> {
    data.create()?;
    let (mut fetched, mut bytes, mut already) = (0_u64, 0, 0_u64);
    for model in [VECTORS, ORDER] {
        let folder = model.folder(data);
        for (file, checksum, size) in model.files {
            let to = folder.join(file);
            if checksum_of(&to).is_ok_and(|(there, _)| there == *checksum) {
                already += 1;
                continue;
            }
            let part = to.with_extension("part");
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent).map_err(|err| kept(&err))?;
            }
            let got = if let Some(from) = from {
                let source = from.join(model.name).join(file);
                std::fs::copy(&source, &part)
                    .map(|_| ())
                    .map_err(|err| AppError::invalid(format!("{}: {err}", source.display())))
            } else {
                download(&model, file, *size, &part)
            };
            // Only a whole, right file gets its name.
            let right = got.and_then(|()| {
                let (there, _) = checksum_of(&part).map_err(|err| kept(&err))?;
                if there == *checksum {
                    std::fs::rename(&part, &to).map_err(|err| kept(&err))
                } else {
                    Err(AppError::invalid(format!(
                        "{}/{file} is not the file it should be, and was not kept",
                        model.name
                    )))
                }
            });
            if let Err(err) = right {
                let _ = std::fs::remove_file(&part);
                return Err(err);
            }
            fetched += 1;
            bytes += size;
        }
    }
    let mut value = json!({
        "files_fetched": fetched,
        "bytes_fetched": bytes,
        "files_already_here": already,
    });
    if let Some(raw) = RawStore::open_existing(data)? {
        rebuild::rebuild(data, &raw)?;
        value["passages_read"] = library::make_vectors(data)?.unwrap_or(0).into();
    }
    Ok(value)
}

fn kept(err: &std::io::Error) -> AppError {
    AppError::internal(format!("keeping a model: {err}"))
}

/// Fetches one file, at the model's fixed version.
fn download(model: &Model, file: &str, size: u64, to: &Path) -> Result<(), AppError> {
    let failed = |err: reqwest::Error| {
        AppError::invalid(format!(
            "fetching {}/{file}: {}: run it again to carry on",
            model.name,
            err.without_url()
        ))
    };
    let url = format!(
        "https://huggingface.co/{}/resolve/{}/{file}",
        model.from, model.version
    );
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|err| AppError::internal(err.to_string()))?;
    let mut out = std::fs::File::create(to).map_err(|err| kept(&err))?;
    runtime.block_on(async {
        let answer = reqwest::get(url).await.map_err(failed)?;
        let mut answer = answer.error_for_status().map_err(failed)?;
        let mut left = size;
        while let Some(piece) = answer.chunk().await.map_err(failed)? {
            // More than it should be is wrong already: never fill the disk.
            left = left.checked_sub(piece.len() as u64).ok_or_else(|| {
                AppError::invalid(format!("{}/{file} is larger than it should be", model.name))
            })?;
            out.write_all(&piece).map_err(|err| kept(&err))?;
        }
        Ok(())
    })
}
