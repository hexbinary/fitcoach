//! Keeps the documents' text and index in step with what was added, and
//! searches them (ADR-0010).

use std::collections::BTreeMap;
use std::fmt::Write as _;

use clap::Args;
use fitcoach_api::{Document, Media, Shelf, kind, read};
use fitcoach_core::library::{PASSAGES, passages, query, shares};
use fitcoach_store::{
    Content, DataFolder, DocumentRow, FoundPassage, MediaStore, PartRow, PassageRow, Problem,
    RawStore, RecordReader, RecordStore, Shown, Source,
};
use fitcoach_text::Format;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use crate::fail::AppError;

/// Passages in an answer, unless the person says how many.
const PASSAGES_SHOWN: u32 = 5;
/// At most this many from one document, so one book is not the whole answer.
const FROM_ONE: u32 = 2;
/// This many characters of an id name a document in answers.
const SHORT_ID: usize = 12;
/// The fewest that are accepted.
const LEAST_ID: usize = 6;

/// How to search.
#[derive(Debug, Args)]
pub(crate) struct Asked {
    /// published, personal, or all. Otherwise published.
    #[arg(long, value_parser = shelves, default_value = "published")]
    shelf: Shelves,
    /// At most this many passages, up to 20. Otherwise 5.
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..=20))]
    limit: Option<u32>,
}

/// One shelf, or both.
#[derive(Debug, Clone, Copy)]
enum Shelves {
    One(Shelf),
    All,
}

fn shelves(name: &str) -> Result<Shelves, String> {
    match name {
        "all" => Ok(Shelves::All),
        _ => Shelf::ALL
            .into_iter()
            .find(|s| s.name() == name)
            .map(Shelves::One)
            .ok_or_else(|| "it is published, personal or all".to_owned()),
    }
}

/// How the library stands after a refresh.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Refreshed {
    pub(crate) documents: u64,
    pub(crate) without_text: u64,
    /// Whether every original was there and undamaged.
    pub(crate) complete: bool,
}

/// Every document as it was last entered, by its id.
pub(crate) fn documents(raw: &RawStore) -> Result<BTreeMap<String, Document>, AppError> {
    let mut found = BTreeMap::new();
    for (id, content) in raw.latest_all(Source::Entered, kind::DOCUMENT)? {
        let Content::Json(value) = content else {
            continue;
        };
        let document = read::<Document>(&value)
            .map_err(|err| AppError::internal(format!("document {}: {err}", short(&id))))?;
        found.insert(id, document);
    }
    Ok(found)
}

/// What the library has to be made from. Changes with a document, with the
/// reader, and with how text is cut.
fn signature(documents: &BTreeMap<String, Document>) -> Result<String, AppError> {
    let whole = json!([PASSAGES, fitcoach_text::reader(), documents]);
    let bytes = serde_json::to_vec(&whole).map_err(|err| AppError::internal(err.to_string()))?;
    Ok(hex(&Sha256::digest(bytes)))
}

/// Reads documents that were not read yet, or by another reader, and makes
/// the index again if anything changed.
pub(crate) fn refresh(folder: &DataFolder, raw: &RawStore) -> Result<Refreshed, AppError> {
    let documents = documents(raw)?;
    let signature = signature(&documents)?;
    let mut store = RecordStore::open(folder)?;
    let mut complete = true;
    if store.library_signature()?.as_deref() != Some(signature.as_str()) {
        let media = MediaStore::of(folder);
        let reader = fitcoach_text::reader();
        let replaced: BTreeMap<&str, &str> = documents
            .iter()
            .flat_map(|(id, d)| {
                d.replaces
                    .iter()
                    .map(move |old| (old.as_str(), id.as_str()))
            })
            .collect();
        let mut rows = Vec::with_capacity(documents.len());
        for (id, document) in &documents {
            if store.read_by(id)?.as_deref() != Some(reader.as_str()) {
                let (shown, there) = read_files(&media, document);
                // A file that is missing or damaged can come back from a
                // backup, so it is tried again next time.
                store.keep_text(id, if there { &reader } else { "" }, &shown)?;
                complete &= there;
            }
            let replaced_by = replaced.get(id.as_str()).map(|by| (*by).to_owned());
            let found = if replaced_by.is_none() {
                cut(&store.shown(id)?.parts)
            } else {
                Vec::new()
            };
            rows.push((row(id, document, replaced_by), found));
        }
        store.index(if complete { &signature } else { "" }, &rows)?;
    }
    drop(store);
    let without_text = match RecordReader::open(folder)? {
        Some(reader) => reader
            .read_counts()?
            .values()
            .filter(|c| c.no_text())
            .count() as u64,
        None => 0,
    };
    Ok(Refreshed {
        documents: documents.len() as u64,
        without_text,
        complete,
    })
}

/// A document's text, and whether its files are all there and undamaged.
fn read_files(media: &MediaStore, document: &Document) -> (Shown, bool) {
    let mut parts = Vec::new();
    for (file, index) in document.files.iter().zip(0_u32..) {
        let path = match media.checked(&file.file, &file.ext) {
            Ok(path) => path,
            Err(err) => return (failed(&err), false),
        };
        match fitcoach_text::read(&path, &file.ext) {
            Ok(read) => {
                parts.extend(
                    read.into_iter()
                        .zip(1_u32..)
                        .map(|(part, file_page)| PartRow {
                            file: index,
                            file_page,
                            heading: part.heading,
                            how: part.how.name().to_owned(),
                            text: part.text,
                        }),
                );
            }
            Err(err) => return (failed(&err), true),
        }
    }
    (
        Shown {
            parts,
            failed: None,
        },
        true,
    )
}

fn failed(err: &impl std::fmt::Display) -> Shown {
    Shown {
        parts: Vec::new(),
        failed: Some(err.to_string()),
    }
}

fn cut(parts: &[PartRow]) -> Vec<PassageRow> {
    parts
        .iter()
        .zip(1_u32..)
        .flat_map(|(part, position)| {
            passages(&part.text).into_iter().map(move |p| PassageRow {
                part: position,
                heading: p.heading.or_else(|| part.heading.clone()),
                text: p.text,
            })
        })
        .collect()
}

fn row(id: &str, document: &Document, replaced_by: Option<String>) -> DocumentRow {
    let part = document
        .files
        .first()
        .and_then(|file| Format::of(&file.ext))
        .map_or("part", Format::part);
    DocumentRow {
        id: id.to_owned(),
        shelf: document.shelf.name().to_owned(),
        title: document.title.clone(),
        date: document.date.clone(),
        document_type: document.document_type.name().to_owned(),
        written_by: document.written_by.name().to_owned(),
        source: document.source.clone(),
        citation: document.citation.clone(),
        text_is: document.text_is.map(|t| t.name().to_owned()),
        summary_by: document.summary_by.clone(),
        replaced_by,
        part: part.to_owned(),
    }
}

/// The records, and whether the library matches what was added.
pub(crate) fn open(folder: &DataFolder) -> Result<(RecordReader, bool), AppError> {
    let none = || AppError::invalid("there are no documents yet, or run `fitcoach rebuild`");
    let raw = RawStore::open_existing(folder)?.ok_or_else(none)?;
    let reader = RecordReader::open(folder)?.ok_or_else(none)?;
    let made = reader.library_signature()?.ok_or_else(none)?;
    let up_to_date = made == signature(&documents(&raw)?)?;
    Ok((reader, up_to_date))
}

/// Files that a document, image or video should have and that are not there.
pub(crate) fn missing(folder: &DataFolder, raw: &RawStore) -> Result<Vec<Problem>, AppError> {
    let store = MediaStore::of(folder);
    let mut wanted: Vec<(String, String)> = documents(raw)?
        .into_values()
        .flat_map(|d| d.files.into_iter().map(|f| (f.file, f.ext)))
        .collect();
    for (hash, content) in raw.latest_all(Source::Entered, kind::MEDIA)? {
        if let Content::Json(value) = content
            && let Ok(media) = read::<Media>(&value)
        {
            wanted.push((hash, media.ext));
        }
    }
    let mut problems = Vec::new();
    for (hash, ext) in wanted {
        let path = store
            .path(&hash, &ext)
            .map_err(|err| AppError::internal(err.to_string()))?;
        if !path.exists() {
            problems.push(Problem(format!("media {hash}: the file is missing")));
        }
    }
    Ok(problems)
}

pub(crate) fn search(folder: &DataFolder, words: &str, asked: &Asked) -> Result<Value, AppError> {
    let query = query(words).ok_or_else(|| AppError::invalid("there is no word to search for"))?;
    let (reader, up_to_date) = open(folder)?;
    let most = asked.limit.unwrap_or(PASSAGES_SHOWN);
    let wanted: Vec<Shelf> = match asked.shelf {
        Shelves::One(shelf) => vec![shelf],
        Shelves::All => Shelf::ALL.to_vec(),
    };
    let counts = reader.read_counts()?;
    let documents = reader.documents()?;
    let mut results = Vec::new();
    for shelf in &wanted {
        results.push(reader.search(shelf.name(), &query, most, FROM_ONE)?);
    }
    let found: Vec<usize> = results.iter().map(|r| r.found.len()).collect();
    let shares = shares(&found, most as usize);
    let shelves: Vec<Value> = wanted
        .iter()
        .zip(&results)
        .zip(shares)
        .map(|((shelf, result), share)| {
            let current = documents
                .iter()
                .filter(|d| d.shelf == shelf.name() && d.replaced_by.is_none());
            let without = current
                .clone()
                .filter(|d| {
                    counts
                        .get(&d.id)
                        .is_none_or(fitcoach_store::ReadCounts::no_text)
                })
                .count();
            json!({
                "shelf": shelf.name(),
                "documents": current.count(),
                "documents_without_text": without,
                "found_passages": result.passages,
                "found_in_documents": result.documents,
                "passages": result.found.iter().take(share).map(passage).collect::<Vec<_>>(),
            })
        })
        .collect();
    let left_out: Vec<&str> = Shelf::ALL
        .iter()
        .filter(|s| !wanted.contains(s))
        .map(|s| s.name())
        .collect();
    let mut value = json!({ "up_to_date": up_to_date, "shelves": shelves });
    if !left_out.is_empty() {
        value["not_searched"] = json!(left_out);
    }
    Ok(value)
}

fn passage(found: &FoundPassage) -> Value {
    let mut value = about(&found.document);
    value[found.document.part.as_str()] = found.part.into();
    if let Some(heading) = &found.heading {
        // A file's first heading is nearly always its title: said once.
        let inside = heading
            .strip_prefix(found.document.title.as_str())
            .and_then(|rest| rest.strip_prefix(" › "));
        value["heading"] = inside.unwrap_or(heading).into();
    }
    // Said only when letters can be wrong.
    if found.how == "recognised" {
        value["read"] = "recognised".into();
    }
    value["has_all_words"] = found.all.into();
    value["text"] = found.text.as_str().into();
    value
}

/// What every answer says about a document.
pub(crate) fn about(document: &DocumentRow) -> Value {
    let mut value = json!({
        "shelf": document.shelf,
        "id": short(&document.id),
        "title": document.title,
        "date": if document.date == "unknown" { None } else { Some(&document.date) },
        "type": document.document_type,
        "written_by": document.written_by,
    });
    for (field, given) in [
        ("source", &document.source),
        ("citation", &document.citation),
        ("text_is", &document.text_is),
        ("summary_by", &document.summary_by),
    ] {
        if let Some(given) = given {
            value[field] = given.as_str().into();
        }
    }
    if let Some(by) = &document.replaced_by {
        value["replaced_by"] = short(by).into();
    }
    value
}

/// An id as answers show it.
pub(crate) fn short(id: &str) -> &str {
    id.get(..SHORT_ID).unwrap_or(id)
}

/// The one id that starts like this.
pub(crate) fn one<'a>(
    ids: impl Iterator<Item = &'a str>,
    start: &str,
) -> Result<&'a str, AppError> {
    if start.len() < LEAST_ID {
        return Err(AppError::invalid(format!(
            "a document's id needs at least {LEAST_ID} characters"
        )));
    }
    let mut found = ids.filter(|id| id.starts_with(start));
    match (found.next(), found.next()) {
        (Some(id), None) => Ok(id),
        (None, _) => Err(AppError::invalid(format!("there is no document {start}"))),
        (Some(_), Some(_)) => Err(AppError::invalid(format!(
            "more than one document starts with {start}: give more of its id"
        ))),
    }
}

/// Bytes in lowercase hex.
pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}
