//! Adding images and videos (ADR-0007).

use std::path::Path;

use fitcoach_api::{By, FORMAT, Media, MediaType, Origin, kept, kind};
use fitcoach_core::check;
use fitcoach_store::{DataFolder, MediaStore};
use jiff::Timestamp;
use serde_json::Value;

use crate::enter::{self, Entry, Exists};
use crate::fail::AppError;

/// Credits for a file from elsewhere.
#[derive(Debug, Default)]
pub(crate) struct Credits {
    pub(crate) licence: Option<String>,
    pub(crate) author: Option<String>,
    pub(crate) source: Option<String>,
}

/// Who added a file, and when.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Added {
    pub(crate) by: By,
    pub(crate) taken_at: Option<Timestamp>,
    pub(crate) saved_at: Timestamp,
}

/// Stores a file under its checksum and keeps what it is. Adding it again
/// changes nothing.
pub(crate) fn add(
    folder: &DataFolder,
    path: &Path,
    elsewhere: bool,
    credits: Credits,
    added: Added,
) -> Result<Value, AppError> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_lowercase)
        .ok_or_else(|| AppError::invalid("the file needs an extension such as .jpg or .mp4"))?;
    let media_type = match ext.as_str() {
        "jpg" | "jpeg" | "heic" | "png" | "webp" | "gif" => MediaType::Image,
        "mp4" | "mov" | "m4v" | "webm" => MediaType::Video,
        _ => {
            return Err(AppError::invalid(format!(
                "a .{ext} file is not an image or video"
            )));
        }
    };
    let size = std::fs::metadata(path)
        .map_err(|err| AppError::invalid(format!("{}: {err}", path.display())))?
        .len();
    let media = Media {
        format: FORMAT,
        by: added.by,
        media_type,
        ext: ext.clone(),
        size,
        origin: if elsewhere {
            Origin::Elsewhere
        } else {
            Origin::Own
        },
        width: None,
        height: None,
        duration_s: None,
        taken_at: added.taken_at,
        licence: credits.licence,
        author: credits.author,
        source: credits.source,
    };
    // Checked before the file is copied, so a refusal leaves nothing.
    let problems = check::media(&media);
    if !problems.is_empty() {
        return Err(AppError::refused("the file was not added", problems));
    }
    folder.create()?;
    let stored = MediaStore::of(folder)
        .put(path, &ext)
        .map_err(|err| AppError::invalid(err.to_string()))?;
    let mut value = enter::enter(
        folder,
        Entry {
            command: "media add",
            kind: kind::MEDIA,
            id: Some(stored.hash.clone()),
            value: kept(&media).map_err(|err| AppError::internal(err.0))?,
            saved_at: added.saved_at,
            exists: Exists::Either,
            check: true,
        },
    )?;
    value["size"] = stored.size.into();
    value["file_already_there"] = stored.already.into();
    Ok(value)
}
