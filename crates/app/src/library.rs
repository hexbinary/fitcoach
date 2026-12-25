//! Keeps the documents' text and index in step with what was added, and
//! searches them, by words (ADR-0010) and by meaning (ADR-0012).

use std::collections::BTreeMap;
use std::fmt::Write as _;

use clap::Args;
use fitcoach_api::{Document, Media, Shelf, kind, read};
use fitcoach_core::library::{
    Match, PASSAGES, Query, merge, nearest, passages, pick, query, shares,
};
use fitcoach_meaning::{Order, Vectors};
use fitcoach_store::{
    Content, DataFolder, DocumentRow, FoundPassage, LAYOUT, MediaStore, PartRow, PassageRow,
    Problem, RawStore, RecordReader, RecordStore, Shown, Source,
};
use fitcoach_text::Format;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use crate::fail::AppError;
use crate::models;

/// Passages in an answer, unless the person says how many.
const PASSAGES_SHOWN: u32 = 5;
/// At most this many from one document, so one book is not the whole answer.
const FROM_ONE: u32 = 2;
/// Passages the second model reads next to the question, at least.
const READ_CLOSELY: usize = 20;
/// Vectors are kept after this many, so stopping halfway loses little.
const AT_ONCE: usize = 60;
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
    let whole = json!([LAYOUT, PASSAGES, fitcoach_text::reader(), documents]);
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

/// Makes the vectors that are missing. How many, or `None` without the model.
///
/// Not part of [`refresh`]: a book takes minutes, and a workout logged on the
/// phone must not wait for one.
pub(crate) fn make_vectors(folder: &DataFolder) -> Result<Option<usize>, AppError> {
    let mut store = RecordStore::open(folder)?;
    if store.library_signature()?.is_none() {
        return Ok(Some(0));
    }
    let missing: Vec<(String, String)> = store
        .without_vector(models::VECTORS_BY)?
        .into_iter()
        .collect();
    if missing.is_empty() {
        return Ok(Some(0));
    }
    let Some(model) = models::open_vectors(folder)? else {
        return Ok(None);
    };
    for some in missing.chunks(AT_ONCE) {
        let texts: Vec<String> = some.iter().map(|(_, text)| text.clone()).collect();
        let vectors = model.of(&texts).map_err(|err| failed_model(&err))?;
        let named: Vec<(String, Vec<f32>)> = some
            .iter()
            .map(|(passage, _)| passage.clone())
            .zip(vectors)
            .collect();
        store.keep_vectors(models::VECTORS_BY, &named)?;
    }
    Ok(Some(missing.len()))
}

fn failed_model(err: &fitcoach_meaning::MeaningError) -> AppError {
    AppError::internal(err.to_string())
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
    let (models, why_not) = if up_to_date {
        match models::open(folder) {
            Ok(Some(models)) => (Some(models), None),
            Ok(None) => (
                None,
                Some("to search by meaning, run `fitcoach models get`".into()),
            ),
            Err(err) => (None, Some(err.message().to_owned())),
        }
    } else {
        (
            None,
            Some("the library is behind: run `fitcoach rebuild`".into()),
        )
    };
    let mut results = Vec::new();
    let mut unread = Vec::new();
    let mut found = Vec::new();
    for shelf in &wanted {
        let on = shelf.name();
        let result = reader.search(on, &query, most, FROM_ONE)?;
        if let Some((vectors, order)) = &models {
            found.push(by_meaning(
                &reader, on, words, &query, most, vectors, order,
            )?);
            unread.push(reader.count_without_vector(on, models::VECTORS_BY)?);
        } else {
            found.push(result.found.iter().map(|p| (p.clone(), None)).collect());
        }
        results.push(result);
    }
    let lengths: Vec<usize> = found.iter().map(Vec::len).collect();
    let shares = shares(&lengths, most as usize);
    let mut shelves: Vec<Value> = wanted
        .iter()
        .zip(&results)
        .zip(found.iter().zip(shares))
        .map(|((shelf, result), (found, share))| {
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
                "passages_with_words": result.passages,
                "documents_with_words": result.documents,
                "passages": found.iter().take(share).map(passage).collect::<Vec<_>>(),
            })
        })
        .collect();
    let left_out: Vec<&str> = Shelf::ALL
        .iter()
        .filter(|s| !wanted.contains(s))
        .map(|s| s.name())
        .collect();
    for (shelf, unread) in shelves.iter_mut().zip(unread) {
        if unread > 0 {
            shelf["passages_searched_by_words_only"] = unread.into();
        }
    }
    let how = if models.is_some() {
        "words_and_meaning"
    } else {
        "words"
    };
    let mut value = json!({ "up_to_date": up_to_date, "searched_by": how, "shelves": shelves });
    if let Some(why) = why_not {
        value["why_words_only"] = why.into();
    }
    if !left_out.is_empty() {
        value["not_searched"] = json!(left_out);
    }
    Ok(value)
}

/// The closest passages on one shelf: found by words and by meaning, then put
/// in order by a model that reads each next to the question (ADR-0012 §1).
fn by_meaning(
    reader: &RecordReader,
    on: &str,
    question: &str,
    query: &Query,
    most: u32,
    vectors: &Vectors,
    order: &Order,
) -> Result<Vec<(FoundPassage, Option<Match>)>, AppError> {
    let asked = vectors
        .of(&[question.to_owned()])
        .map_err(|err| failed_model(&err))?;
    let near = nearest(
        asked.first().map_or(&[], Vec::as_slice),
        &reader.vectors(on, models::VECTORS_BY)?,
    );
    let mut close = merge(&[reader.by_words(on, query)?, near]);
    let most = most as usize;
    close.truncate(READ_CLOSELY.max(most * 2));
    let read = reader.to_read(on, &close)?;
    let texts: Vec<String> = read.iter().map(|p| p.text.clone()).collect();
    let scores = order
        .of(question, &texts)
        .map_err(|err| failed_model(&err))?;
    let mut ranked: Vec<_> = read
        .into_iter()
        .zip(scores)
        .filter(|(_, score)| Match::of(*score).is_some())
        .collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    let best = pick(
        ranked,
        |(passage, _)| passage.document.clone(),
        most,
        FROM_ONE as usize,
    );
    let rows: Vec<i64> = best.iter().map(|(passage, _)| passage.passage).collect();
    let matches = best.iter().map(|(_, score)| Match::of(*score));
    Ok(reader
        .found(on, query, &rows)?
        .into_iter()
        .zip(matches)
        .collect())
}

fn passage((found, close): &(FoundPassage, Option<Match>)) -> Value {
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
    if let Some(close) = close {
        value["match"] = close.name().into();
    }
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
