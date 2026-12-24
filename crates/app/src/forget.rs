//! Deleting on purpose (ADR-0007 §5): shown first, done only when asked
//! again with `--yes`.

use std::collections::BTreeSet;

use fitcoach_api::kind;
use fitcoach_store::{DataFolder, Forget, Forgot, MediaStore, RawStore, RecordStore, Source};
use jiff::Timestamp;
use serde_json::{Value, json};

use crate::fail::AppError;
use crate::{library, rebuild, results};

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
    // A document can be named by the start of its id, as it is listed.
    let document = asked.item.filter(|_| asked.kind == Some(kind::DOCUMENT));
    let whole = document.map(|id| document_id(&raw, id)).transpose()?;
    let what = Forget {
        source: asked.source,
        kind: asked.kind,
        item: whole.as_deref().or(asked.item),
    };
    if !asked.yes {
        let preview = raw.to_forget(what)?;
        let mut value = told(&preview);
        value["done"] = false.into();
        value["message"] =
            "nothing was deleted: run again with --yes to delete this for good".into();
        return Ok(value);
    }
    // Which files a document has is part of what is deleted.
    let before = library::documents(&raw)?;
    let forgot = raw.forget(what, Timestamp::now(), asked.reason)?;
    let media = MediaStore::of(folder);
    let mut removed = 0_u64;
    let mut files = BTreeSet::new();
    for (item_kind, item) in &forgot.items {
        if asked.source != Source::Entered {
            break;
        }
        if item_kind == kind::MEDIA {
            files.insert(item.as_str());
        } else if item_kind == kind::DOCUMENT
            && let Some(document) = before.get(item)
        {
            files.extend(document.files.iter().map(|f| f.file.as_str()));
        }
    }
    // The same file can still be in another document, or be a picture.
    let after = library::documents(&raw)?;
    let kept = raw.items(Source::Entered, kind::MEDIA)?;
    files.retain(|file| {
        !kept.iter().any(|item| item == file)
            && !after
                .values()
                .any(|d| d.files.iter().any(|f| f.file == **file))
    });
    for file in files {
        if media
            .remove(file)
            .map_err(|err| AppError::internal(err.to_string()))?
        {
            removed += 1;
        }
    }
    let (rebuilt, _) = rebuild::rebuild(folder, &raw)?;
    let scrubbed = raw.scrub()? & RecordStore::open(folder)?.scrub()?;
    let mut value = told(&forgot);
    value["done"] = true.into();
    value["media_files_removed"] = removed.into();
    value["activities_now"] = rebuilt["activities"].clone();
    let gone: Vec<&str> = forgot
        .items
        .iter()
        .filter(|(item_kind, _)| asked.source == Source::Entered && item_kind == kind::DOCUMENT)
        .map(|(_, item)| item.as_str())
        .collect();
    let taken = results::taken_from(&raw, &gone)?;
    if taken > 0 {
        value["results_kept_from_it"] = taken.into();
    }
    value["earlier_backups"] = json!(backups(folder));
    value["message"] = "deleted for good here; backups made before now still hold it".into();
    if !scrubbed {
        value["warning"] = "another program has the data open, so traces can stay in the data \
            folder until it is closed: stop `fitcoach serve`, then run `fitcoach rebuild`"
            .into();
    }
    Ok(value)
}

/// The document whose id starts like this.
fn document_id(raw: &RawStore, start: &str) -> Result<String, AppError> {
    let ids = raw.items(Source::Entered, kind::DOCUMENT)?;
    library::one(ids.iter().map(String::as_str), start).map(str::to_owned)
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
