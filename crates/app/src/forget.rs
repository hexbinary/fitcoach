//! Deleting on purpose (ADR-0007 §5): shown first, done only when asked
//! again with `--yes`.

use fitcoach_api::kind;
use fitcoach_store::{DataFolder, Forget, Forgot, MediaStore, RawStore, Source};
use jiff::Timestamp;
use serde_json::{Value, json};

use crate::fail::AppError;
use crate::rebuild;

/// At most this many items are named; the rest are counted.
const NAMED: usize = 20;

/// What to forget, and whether to do it.
#[derive(Debug)]
pub(crate) struct Asked<'a> {
    pub(crate) source: Source,
    pub(crate) kind: Option<&'a str>,
    pub(crate) item: Option<&'a str>,
    pub(crate) reason: &'a str,
    pub(crate) yes: bool,
}

pub(crate) fn forget(folder: &DataFolder, asked: &Asked<'_>) -> Result<Value, AppError> {
    if asked.item.is_some() && asked.kind.is_none() {
        return Err(AppError::invalid("--item needs --kind"));
    }
    if asked.reason.trim().is_empty() {
        return Err(AppError::invalid("--reason is needed"));
    }
    if RawStore::open_existing(folder)?.is_none() {
        return Err(AppError::invalid("there is no original data yet"));
    }
    let mut raw = RawStore::open(folder)?;
    let what = Forget {
        source: asked.source,
        kind: asked.kind,
        item: asked.item,
    };
    if !asked.yes {
        let preview = raw.to_forget(what)?;
        let mut value = told(&preview);
        value["done"] = false.into();
        value["message"] =
            "nothing was deleted: run again with --yes to delete this for good".into();
        return Ok(value);
    }
    let forgot = raw.forget(what, Timestamp::now(), asked.reason)?;
    let media = MediaStore::of(folder);
    let mut removed = 0_u64;
    for (item_kind, item) in &forgot.items {
        if asked.source == Source::Entered
            && item_kind == kind::MEDIA
            && media
                .remove(item)
                .map_err(|err| AppError::internal(err.to_string()))?
        {
            removed += 1;
        }
    }
    let (rebuilt, _) = rebuild::rebuild(folder, &raw)?;
    let mut value = told(&forgot);
    value["done"] = true.into();
    value["media_files_removed"] = removed.into();
    value["activities_now"] = rebuilt["activities"].clone();
    value["earlier_backups"] = json!(backups(folder));
    value["message"] = "deleted for good here; backups made before now still hold it".into();
    Ok(value)
}

fn told(forgot: &Forgot) -> Value {
    let named: Vec<String> = forgot
        .items
        .iter()
        .take(NAMED)
        .map(|(item_kind, item)| format!("{item_kind} {item}"))
        .collect();
    json!({
        "fetches": forgot.fetches,
        "items": forgot.items.len(),
        "contents": forgot.contents,
        "named": named,
    })
}

/// The backups in the data folder's own `backups`; others are wherever the
/// athlete put them.
fn backups(folder: &DataFolder) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(folder.path().join("backups")) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| {
            name.starts_with("raw-")
                && std::path::Path::new(name)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("db"))
        })
        .collect();
    names.sort();
    names
}
