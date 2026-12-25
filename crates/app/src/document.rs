//! Adding documents and looking into them (ADR-0010).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use clap::{Args, Subcommand};
use fitcoach_api::{
    By, Document, DocumentFile, DocumentType, FORMAT, Shelf, TextIs, WrittenBy, kept, kind,
};
use fitcoach_core::check;
use fitcoach_store::{
    DataFolder, DocumentRow, MediaStore, RawStore, ReadCounts, RecordReader, Shown, checksum_of,
};
use fitcoach_text::Format;
use jiff::Timestamp;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use crate::enter::{self, Entry, Exists};
use crate::fail::AppError;
use crate::library::{self, about, hex, short};

/// Unless the person says how many.
const DOCUMENTS: usize = 20;
/// Entries of an outline: enough for any book's chapters.
const OUTLINE: usize = 100;

/// What to do with documents.
#[derive(Debug, Subcommand)]
pub(crate) enum Action {
    /// Keep a document and take its text. Adding the same file again changes
    /// what is said about it. A folder, or several files, is one document in
    /// several files, in the order of their names or as given.
    Add(Box<Add>),
    /// List documents, newest first, and which of them have no text.
    List {
        /// Only this shelf.
        #[arg(long, value_parser = shelf, value_name = "personal|published")]
        shelf: Option<Shelf>,
        /// At most this many, up to 100. Otherwise 20.
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..=100))]
        limit: Option<u32>,
    },
    /// The text of one page, chapter or section. For finding a place: a
    /// table's rows can be mixed up, so check a number on the page itself.
    Show {
        /// Its id, or the start of it.
        id: String,
        /// Which page, chapter or section.
        #[arg(long, default_value_t = 1)]
        page: u32,
    },
    /// A document's chapters or sections, or how many pages it has.
    Outline {
        /// Its id, or the start of it.
        id: String,
    },
    /// Draw one page as an image, with its tables intact. For PDFs, photos
    /// and scans, on a Mac.
    Page {
        /// Its id, or the start of it.
        id: String,
        /// Which page.
        #[arg(long, default_value_t = 1)]
        page: u32,
        /// The new PNG file.
        #[arg(long)]
        to: PathBuf,
    },
    /// Open the original.
    Open {
        /// Its id, or the start of it.
        id: String,
        /// For a document in several files: the file with this page, chapter
        /// or section.
        #[arg(long, default_value_t = 1)]
        page: u32,
        /// Only say where it is.
        #[arg(long)]
        path_only: bool,
    },
}

/// A document to add.
#[derive(Debug, Args)]
pub(crate) struct Add {
    /// The file, the files, or a folder.
    #[arg(required = true)]
    paths: Vec<PathBuf>,
    /// personal for the athlete's own records, published for knowledge.
    #[arg(long, value_parser = shelf, value_name = "personal|published")]
    shelf: Shelf,
    /// Its title.
    #[arg(long)]
    title: String,
    /// Its own date, as exactly as you know it: 2030-01-31, 2030-01, 2030 or
    /// unknown.
    #[arg(long)]
    date: String,
    /// What it is.
    #[arg(long = "type", value_parser = document_type, value_name = "TYPE")]
    document_type: DocumentType,
    /// Who wrote it: clinician, athlete, coach, publisher or other.
    #[arg(long, value_parser = written_by, value_name = "WHO")]
    written_by: WrittenBy,
    /// Where it was published.
    #[arg(long)]
    source: Option<String>,
    /// How to cite it.
    #[arg(long)]
    citation: Option<String>,
    /// Published: the work itself, or a summary of it.
    #[arg(long, value_parser = text_is, value_name = "original|summary")]
    text_is: Option<TextIs>,
    /// Who made the summary, such as a model's name.
    #[arg(long)]
    summary_by: Option<String>,
    /// A document it takes over from, which is then no longer searched. Can
    /// be given more than once.
    #[arg(long, value_name = "ID")]
    replaces: Vec<String>,
    /// Who adds it: athlete or claude.
    #[arg(long, value_parser = crate::by, default_value = "athlete")]
    by: By,
}

fn shelf(name: &str) -> Result<Shelf, String> {
    let found = Shelf::ALL.into_iter().find(|s| s.name() == name);
    found.ok_or_else(|| "it is personal or published".to_owned())
}

fn document_type(name: &str) -> Result<DocumentType, String> {
    let all = DocumentType::ALL;
    let found = all.into_iter().find(|t| t.name() == name);
    found.ok_or_else(|| format!("it is one of {}", all.map(DocumentType::name).join(", ")))
}

fn written_by(name: &str) -> Result<WrittenBy, String> {
    let all = WrittenBy::ALL;
    let found = all.into_iter().find(|w| w.name() == name);
    found.ok_or_else(|| format!("it is one of {}", all.map(WrittenBy::name).join(", ")))
}

fn text_is(name: &str) -> Result<TextIs, String> {
    let found = [TextIs::Original, TextIs::Summary]
        .into_iter()
        .find(|t| t.name() == name);
    found.ok_or_else(|| "it is original or summary".to_owned())
}

pub(crate) fn run(folder: &DataFolder, action: Action) -> Result<(Value, u8), AppError> {
    let value = match action {
        Action::Add(add) => add_document(folder, *add)?,
        Action::List { shelf, limit } => list(folder, shelf, limit)?,
        Action::Show { id, page } => show(folder, &id, page)?,
        Action::Outline { id } => outline(folder, &id)?,
        Action::Page { id, page, to } => draw(folder, &id, page, &to)?,
        Action::Open {
            id,
            page,
            path_only,
        } => open(folder, &id, page, path_only)?,
    };
    Ok((value, 0))
}

/// Files to add, and names in a folder that are not.
#[derive(Debug)]
struct Chosen {
    files: Vec<(PathBuf, DocumentFile)>,
    left_out: Vec<String>,
}

fn choose(paths: &[PathBuf]) -> Result<Chosen, AppError> {
    let mut left_out = Vec::new();
    let paths: Vec<PathBuf> = match paths {
        [one] if one.is_dir() => {
            let mut inside = Vec::new();
            for entry in std::fs::read_dir(one).map_err(|err| unreadable(&err))? {
                let path = entry.map_err(|err| unreadable(&err))?.path();
                if path.is_file() && Format::of(&extension(&path)).is_some() {
                    inside.push(path);
                } else {
                    left_out.push(file_name(&path));
                }
            }
            inside.sort();
            left_out.sort();
            inside
        }
        several => several.to_vec(),
    };
    let mut files = Vec::new();
    for path in paths {
        let (file, size) = checksum_of(&path).map_err(|err| unreadable(&err))?;
        let about = DocumentFile {
            file,
            ext: extension(&path),
            size,
            name: file_name(&path),
        };
        files.push((path, about));
    }
    Ok(Chosen { files, left_out })
}

// The path is not named: a file's name can say what a person has.
fn unreadable(err: &std::io::Error) -> AppError {
    AppError::invalid(format!("the file could not be read: {err}"))
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_lowercase()
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// One file is known by its own checksum, several by that of their list.
fn id_of(files: &[DocumentFile]) -> String {
    match files {
        [one] => one.file.clone(),
        several => {
            let mut hasher = Sha256::new();
            for file in several {
                hasher.update(format!("{}.{}\n", file.file, file.ext));
            }
            hex(&hasher.finalize())
        }
    }
}

fn add_document(folder: &DataFolder, add: Add) -> Result<Value, AppError> {
    let chosen = choose(&add.paths)?;
    let files: Vec<DocumentFile> = chosen.files.iter().map(|(_, f)| f.clone()).collect();
    let id = id_of(&files);
    let known = match RawStore::open_existing(folder)? {
        Some(raw) => library::documents(&raw)?,
        None => std::collections::BTreeMap::new(),
    };
    let replaces = add
        .replaces
        .iter()
        .map(|start| library::one(known.keys().map(String::as_str), start).map(str::to_owned))
        .collect::<Result<_, _>>()?;
    let document = Document {
        format: FORMAT,
        by: add.by,
        shelf: add.shelf,
        title: add.title,
        date: add.date,
        document_type: add.document_type,
        written_by: add.written_by,
        files,
        source: add.source,
        citation: add.citation,
        text_is: add.text_is,
        summary_by: add.summary_by,
        replaces,
    };
    // Checked before a file is copied, so a refusal leaves nothing.
    let earlier = known.into_iter().map(|(id, d)| (id, d.replaces)).collect();
    let problems = check::document(&document, &id, &earlier, &Format::EXTENSIONS);
    if !problems.is_empty() {
        return Err(AppError::refused("the document was not added", problems));
    }
    folder.create()?;
    let media = MediaStore::of(folder);
    let mut new = Vec::new();
    let entered = store(&media, &chosen.files, &mut new).and_then(|()| {
        enter::enter(
            folder,
            Entry {
                command: "document add",
                kind: kind::DOCUMENT,
                id: Some(id.clone()),
                value: kept(&document).map_err(|err| AppError::internal(err.0))?,
                saved_at: Timestamp::now(),
                exists: Exists::Either,
                check: true,
            },
        )
    });
    let entered = match entered {
        Ok(entered) => entered,
        Err(err) => {
            // Not kept, such as one that was forgotten: no file stays.
            for hash in new {
                let _ = media.remove(&hash);
            }
            return Err(err);
        }
    };
    // Added, whatever becomes of this: search then says what is missing.
    let vectors = library::make_vectors(folder);
    let (reader, row) = find(folder, &id)?;
    let counts = reader.read_counts()?.remove(&id).unwrap_or_default();
    let mut value = about(&row);
    value["id"] = id.into();
    value["outcome"] = entered["outcome"].clone();
    value["files"] = chosen.files.len().into();
    value["new_files"] = new.len().into();
    if !chosen.left_out.is_empty() {
        value["left_out"] = json!(chosen.left_out);
    }
    value["text"] = told(&row, &counts);
    if let Err(err) = vectors {
        value["not_found_by_meaning"] = err.message().into();
    }
    Ok(value)
}

fn store(
    media: &MediaStore,
    files: &[(PathBuf, DocumentFile)],
    new: &mut Vec<String>,
) -> Result<(), AppError> {
    for (path, file) in files {
        let stored = media
            .put(path, &file.ext)
            .map_err(|err| AppError::internal(err.to_string()))?;
        if !stored.already {
            new.push(stored.hash.clone());
        }
        if stored.hash != file.file {
            return Err(AppError::invalid("the file changed while it was added"));
        }
    }
    Ok(())
}

/// How much of a document has text.
fn told(row: &DocumentRow, counts: &ReadCounts) -> Value {
    let mut value = json!({ format!("{}s", row.part): counts.parts });
    if counts.recognised > 0 {
        value["recognised"] = counts.recognised.into();
    }
    value["without_text"] = (counts.parts - counts.embedded - counts.recognised).into();
    if let Some(failed) = &counts.failed {
        value["failed"] = failed.as_str().into();
    }
    value
}

fn list(folder: &DataFolder, shelf: Option<Shelf>, limit: Option<u32>) -> Result<Value, AppError> {
    let (reader, up_to_date) = library::open(folder)?;
    let counts = reader.read_counts()?;
    let mut rows = reader.documents()?;
    rows.retain(|row| shelf.is_none_or(|s| row.shelf == s.name()));
    let without = rows
        .iter()
        .filter(|row| counts.get(&row.id).is_none_or(ReadCounts::no_text))
        .count();
    let most = limit.map_or(DOCUMENTS, |n| n as usize);
    let none = ReadCounts::default();
    let shown: Vec<Value> = rows
        .iter()
        .take(most)
        .map(|row| {
            let mut value = about(row);
            // Long, and one `show` away.
            if let Some(fields) = value.as_object_mut() {
                fields.remove("citation");
                fields.remove("source");
            }
            value["text"] = told(row, counts.get(&row.id).unwrap_or(&none));
            value
        })
        .collect();
    Ok(json!({
        "up_to_date": up_to_date,
        "found": rows.len(),
        "shown": shown.len(),
        "without_text": without,
        "documents": shown,
    }))
}

/// The document whose id starts like this.
fn find(folder: &DataFolder, start: &str) -> Result<(RecordReader, DocumentRow), AppError> {
    let (reader, _) = library::open(folder)?;
    let rows = reader.documents()?;
    let id = library::one(rows.iter().map(|row| row.id.as_str()), start)?.to_owned();
    let row = rows
        .into_iter()
        .find(|row| row.id == id)
        .ok_or_else(|| AppError::internal("the document is gone"))?;
    Ok((reader, row))
}

/// One part, counted from 1, or an error that says how many there are.
fn part_at(row: &DocumentRow, shown: &Shown, page: u32) -> Result<usize, AppError> {
    if let Some(failed) = &shown.failed {
        return Err(AppError::invalid(format!(
            "document {} has no text: {failed}",
            short(&row.id)
        )));
    }
    (page as usize)
        .checked_sub(1)
        .filter(|at| *at < shown.parts.len())
        .ok_or_else(|| {
            AppError::invalid(format!(
                "document {} has {} {}s",
                short(&row.id),
                shown.parts.len(),
                row.part
            ))
        })
}

fn show(folder: &DataFolder, id: &str, page: u32) -> Result<Value, AppError> {
    let (reader, row) = find(folder, id)?;
    let shown = reader.shown(&row.id)?;
    let part = &shown.parts[part_at(&row, &shown, page)?];
    let mut value = about(&row);
    value[row.part.as_str()] = page.into();
    value["of"] = shown.parts.len().into();
    if let Some(heading) = &part.heading {
        value["heading"] = heading.as_str().into();
    }
    value["read"] = part.how.as_str().into();
    value["text"] = part.text.as_str().into();
    Ok(value)
}

fn outline(folder: &DataFolder, id: &str) -> Result<Value, AppError> {
    let (reader, row) = find(folder, id)?;
    let shown = reader.shown(&row.id)?;
    let named: Vec<Value> = shown
        .parts
        .iter()
        .zip(1_u32..)
        .filter_map(|(part, n)| {
            let heading = part.heading.as_ref()?;
            Some(json!({
                row.part.as_str(): n,
                "heading": heading,
                "words": part.text.split_whitespace().count(),
            }))
        })
        .collect();
    let mut value = about(&row);
    value[format!("{}s", row.part)] = shown.parts.len().into();
    if let Some(failed) = &shown.failed {
        value["failed"] = failed.as_str().into();
    }
    if !named.is_empty() {
        value["found"] = named.len().into();
        value["shown"] = named.len().min(OUTLINE).into();
        value["outline"] = named.into_iter().take(OUTLINE).collect();
    }
    Ok(value)
}

/// The original file that holds a part, checked, and which part of that file
/// it is.
fn original(
    folder: &DataFolder,
    row: &DocumentRow,
    shown: &Shown,
    page: u32,
) -> Result<(PathBuf, String, u32), AppError> {
    // Without text there is still the file itself.
    let (index, file_page) = if shown.failed.is_some() {
        (0, page)
    } else {
        let part = &shown.parts[part_at(row, shown, page)?];
        (part.file, part.file_page)
    };
    let raw = RawStore::open_existing(folder)?
        .ok_or_else(|| AppError::internal("the original data is gone"))?;
    let document = library::documents(&raw)?
        .remove(&row.id)
        .ok_or_else(|| AppError::invalid("run `fitcoach rebuild` first"))?;
    let file = document
        .files
        .get(index as usize)
        .ok_or_else(|| AppError::internal("the document has no such file"))?;
    let path = MediaStore::of(folder)
        .checked(&file.file, &file.ext)
        .map_err(|err| AppError::invalid(err.to_string()))?;
    Ok((path, file.ext.clone(), file_page))
}

fn draw(folder: &DataFolder, id: &str, page: u32, to: &Path) -> Result<Value, AppError> {
    let to = std::path::absolute(to).map_err(|err| unreadable(&err))?;
    if extension(&to) != "png" {
        return Err(AppError::invalid("--to: a new file ending in .png"));
    }
    if to.exists() {
        return Err(AppError::invalid("--to: there is a file already"));
    }
    // The same rule as for the data folder: a page of a report must not end
    // up in a repository.
    DataFolder::at(to.parent().unwrap_or(&to))?;
    let (reader, row) = find(folder, id)?;
    let shown = reader.shown(&row.id)?;
    let (path, ext, file_page) = original(folder, &row, &shown, page)?;
    let (width, height) = fitcoach_text::draw(&path, &ext, file_page as usize, &to)
        .map_err(|err| AppError::invalid(err.to_string()))?;
    let mut value = about(&row);
    value["page"] = page.into();
    value["file"] = to.display().to_string().into();
    value["width"] = width.into();
    value["height"] = height.into();
    Ok(value)
}

fn open(folder: &DataFolder, id: &str, page: u32, path_only: bool) -> Result<Value, AppError> {
    let (reader, row) = find(folder, id)?;
    let shown = reader.shown(&row.id)?;
    let (path, _, _) = original(folder, &row, &shown, page)?;
    if !path_only {
        let opener = if cfg!(target_os = "macos") {
            "/usr/bin/open"
        } else {
            "xdg-open"
        };
        let status = Command::new(opener)
            .arg(&path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if !status.is_ok_and(|status| status.success()) {
            return Err(AppError::invalid(
                "no program opened it: see where it is with --path-only",
            ));
        }
    }
    let mut value = about(&row);
    value["opened"] = (!path_only).into();
    value["file"] = path.display().to_string().into();
    Ok(value)
}
