//! The documents: their text, and the index it is searched by (ADR-0010).
//!
//! All of it comes from the original files, so it can be thrown away and
//! made again. It is kept apart from the other records because reading a
//! scan takes seconds, and nothing in it changes when a workout is added.
//! So are the vectors (ADR-0012), which take longer still.

use std::collections::BTreeMap;

use fitcoach_core::library::{Query, whole};
use rusqlite::{Connection, OptionalExtension as _, Row, params};
use sha2::{Digest as _, Sha256};

use crate::{RecordError, RecordReader, RecordStore};

/// Kept across rebuilds. `document` and the two indexes are made again when
/// a document changes; `document_part` only when its files would be read
/// differently.
pub(crate) const KEPT: &str = "
create table if not exists document_text (
    id      text primary key,
    reader  text not null,
    failed  text
) strict;

create table if not exists document_part (
    id       text    not null,
    position integer not null,
    file     integer not null,
    file_page integer not null,
    heading  text,
    how      text    not null,
    text     text    not null,
    primary key (id, position)
) strict;

create table if not exists document (
    id          text primary key,
    shelf       text not null check (shelf in ('personal', 'published')),
    title       text not null,
    date        text not null,
    type        text not null,
    written_by  text not null,
    source      text,
    citation    text,
    text_is     text,
    summary_by  text,
    replaced_by text,
    part        text not null
) strict;

-- By the checksum of what the model read, so a passage that did not change
-- keeps its vector.
create table if not exists vector (
    passage text primary key,
    model   text not null,
    vector  blob not null
) strict;

create table if not exists library (
    only_one  integer primary key check (only_one = 1),
    signature text    not null
) strict;
";

/// Raised when the indexes get other columns, so they are made again.
pub const LAYOUT: u32 = 2;

/// Words shown of a passage that was found by its meaning.
const START_SHOWN: usize = 48;
/// Passages found by their words that are worth comparing further.
const BY_WORDS: u32 = 50;

/// One index per shelf, so a search of one never opens the other. The title
/// is searched too, but counts less than the words of the passage.
const INDEXES: [(&str, &str); 2] = [
    ("personal", "passage_personal"),
    ("published", "passage_published"),
];

/// A document as it is listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentRow {
    /// The checksum it is kept under.
    pub id: String,
    /// `personal` or `published`.
    pub shelf: String,
    /// Its title.
    pub title: String,
    /// Its own date, or `unknown`.
    pub date: String,
    /// What it is.
    pub document_type: String,
    /// Who wrote it.
    pub written_by: String,
    /// Where it was published.
    pub source: Option<String>,
    /// How to cite it.
    pub citation: Option<String>,
    /// `original` or `summary`.
    pub text_is: Option<String>,
    /// Who summarised it.
    pub summary_by: Option<String>,
    /// The document that took over from it.
    pub replaced_by: Option<String>,
    /// What one of its parts is called: `page`, `chapter`, `section`, `part`.
    pub part: String,
}

/// One page, chapter or section of a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartRow {
    /// Which of the document's files it is in, from 0.
    pub file: u32,
    /// Which part of that file it is, from 1.
    pub file_page: u32,
    /// Its heading.
    pub heading: Option<String>,
    /// How it was read: `embedded`, `recognised` or `nothing`.
    pub how: String,
    /// Its text.
    pub text: String,
}

/// A passage to be found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PassageRow {
    /// The part it is in, from 1.
    pub part: u32,
    /// The heading it stands under.
    pub heading: Option<String>,
    /// Its text.
    pub text: String,
}

/// A document's text: its parts, or why there are none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    /// Its parts, in order.
    pub parts: Vec<PartRow>,
    /// Why it could not be read.
    pub failed: Option<String>,
}

/// How much of a document could be read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReadCounts {
    /// Its pages, chapters or sections.
    pub parts: u64,
    /// Those the file holds as text.
    pub embedded: u64,
    /// Those recognised from an image.
    pub recognised: u64,
    /// Why nothing could be read.
    pub failed: Option<String>,
}

impl ReadCounts {
    /// Whether nothing in it can be found.
    #[must_use]
    pub const fn no_text(&self) -> bool {
        self.embedded + self.recognised == 0
    }
}

/// A passage that was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundPassage {
    /// Its document.
    pub document: DocumentRow,
    /// The part it is in, from 1.
    pub part: u32,
    /// The heading it stands under.
    pub heading: Option<String>,
    /// The words around what was found.
    pub text: String,
    /// How that part was read.
    pub how: String,
    /// Whether it has all the words of the question.
    pub all: bool,
}

/// What a search of one shelf gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Search {
    /// Passages with at least one of the words.
    pub passages: u64,
    /// Documents they are in.
    pub documents: u64,
    /// The best ones.
    pub found: Vec<FoundPassage>,
}

const DOCUMENT: &str = "d.id, d.shelf, d.title, d.date, d.type, d.written_by, d.source, \
    d.citation, d.text_is, d.summary_by, d.replaced_by, d.part";

fn document(row: &Row<'_>) -> rusqlite::Result<DocumentRow> {
    Ok(DocumentRow {
        id: row.get(0)?,
        shelf: row.get(1)?,
        title: row.get(2)?,
        date: row.get(3)?,
        document_type: row.get(4)?,
        written_by: row.get(5)?,
        source: row.get(6)?,
        citation: row.get(7)?,
        text_is: row.get(8)?,
        summary_by: row.get(9)?,
        replaced_by: row.get(10)?,
        part: row.get(11)?,
    })
}

/// The first words of a passage.
fn start(text: &str) -> String {
    let end = text
        .split_whitespace()
        .nth(START_SHOWN)
        .map(|word| word.as_ptr().addr() - text.as_ptr().addr());
    end.map_or_else(
        || text.to_owned(),
        |end| format!("{}…", text[..end].trim_end()),
    )
}

const SIGNATURE: &str = "select signature from library";

impl RecordStore {
    /// What the library was last made from; `None` if it never was.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn library_signature(&self) -> Result<Option<String>, RecordError> {
        Ok(self
            .db
            .query_row(SIGNATURE, [], |row| row.get(0))
            .optional()?)
    }

    /// Which reader a document's text came from; `None` if it was not read.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn read_by(&self, id: &str) -> Result<Option<String>, RecordError> {
        let sql = "select reader from document_text where id = ?1";
        Ok(self.db.query_row(sql, [id], |row| row.get(0)).optional()?)
    }

    /// A document's text.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn shown(&self, id: &str) -> Result<Shown, RecordError> {
        shown(&self.db, id)
    }

    /// Keeps a document's text, replacing what was read before.
    ///
    /// # Errors
    ///
    /// If the database refuses; then nothing changed.
    pub fn keep_text(&mut self, id: &str, reader: &str, text: &Shown) -> Result<(), RecordError> {
        let tx = self.db.transaction()?;
        tx.execute("delete from document_part where id = ?1", [id])?;
        tx.execute(
            "insert or replace into document_text (id, reader, failed) values (?1, ?2, ?3)",
            params![id, reader, text.failed],
        )?;
        {
            let mut insert = tx.prepare(
                "insert into document_part (id, position, file, file_page, heading, how, text)
                 values (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for (part, position) in text.parts.iter().zip(1_u32..) {
                insert.execute(params![
                    id,
                    position,
                    part.file,
                    part.file_page,
                    part.heading,
                    part.how,
                    part.text
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Makes the list of documents and both indexes again. Text of documents
    /// that are not in `documents` is deleted.
    ///
    /// # Errors
    ///
    /// If the database refuses; then the old library stays.
    pub fn index(
        &mut self,
        signature: &str,
        documents: &[(DocumentRow, Vec<PassageRow>)],
    ) -> Result<(), RecordError> {
        let tx = self
            .db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute_batch("delete from document;")?;
        for (_, index) in INDEXES {
            // Dropped, not emptied: an index keeps deleted words otherwise.
            tx.execute_batch(&format!(
                "drop table if exists {index};
                 create virtual table {index} using fts5 (
                     text, heading, title, document unindexed, part unindexed,
                     passage unindexed,
                     tokenize = 'porter unicode61 remove_diacritics 2'
                 );"
            ))?;
        }
        {
            let mut insert = tx.prepare(
                "insert into document (id, shelf, title, date, type, written_by, source,
                     citation, text_is, summary_by, replaced_by, part)
                 values (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            )?;
            for (d, passages) in documents {
                insert.execute(params![
                    d.id,
                    d.shelf,
                    d.title,
                    d.date,
                    d.document_type,
                    d.written_by,
                    d.source,
                    d.citation,
                    d.text_is,
                    d.summary_by,
                    d.replaced_by,
                    d.part
                ])?;
                let index = index_of(&d.shelf);
                let mut add = tx.prepare_cached(&format!(
                    "insert into {index} (text, heading, title, document, part, passage)
                     values (?1, ?2, ?3, ?4, ?5, ?6)"
                ))?;
                for p in passages {
                    let read = whole(&d.title, p.heading.as_deref(), &p.text);
                    add.execute(params![
                        p.text,
                        p.heading,
                        d.title,
                        d.id,
                        p.part,
                        checksum(&read)
                    ])?;
                }
            }
        }
        tx.execute_batch(
            "delete from document_part where id not in (select id from document);
             delete from document_text where id not in (select id from document);
             delete from vector where passage not in (
                 select passage from passage_personal
                 union select passage from passage_published
             );",
        )?;
        tx.execute(
            "insert or replace into library (only_one, signature) values (1, ?1)",
            [signature],
        )?;
        tx.commit()?;
        Ok(())
    }
}

/// The checksum a passage's vector is kept under.
fn checksum(read: &str) -> String {
    use std::fmt::Write as _;
    Sha256::digest(read.as_bytes())
        .iter()
        .fold(String::new(), |mut text, byte| {
            let _ = write!(text, "{byte:02x}");
            text
        })
}

/// Passages this model made no vector of yet, with what it has to read.
fn unread(
    db: &Connection,
    index: &str,
    model: &str,
) -> Result<BTreeMap<String, String>, RecordError> {
    Ok(db
        .prepare(&format!(
            "select p.passage, p.title, p.heading, p.text from {index} p
             where not exists (
                 select 1 from vector v where v.passage = p.passage and v.model = ?1
             )"
        ))?
        .query_map([model], |row| {
            let title: String = row.get(1)?;
            let heading: Option<String> = row.get(2)?;
            let text: String = row.get(3)?;
            Ok((row.get(0)?, whole(&title, heading.as_deref(), &text)))
        })?
        .collect::<Result<_, _>>()?)
}

/// Rows of an index, as SQL has them in a list. Numbers only.
fn listed(passages: &[i64]) -> String {
    let all: Vec<String> = passages.iter().map(i64::to_string).collect();
    all.join(",")
}

fn index_of(shelf: &str) -> &'static str {
    INDEXES
        .iter()
        .find(|(name, _)| *name == shelf)
        .map_or(INDEXES[0].1, |(_, index)| index)
}

fn shown(db: &Connection, id: &str) -> Result<Shown, RecordError> {
    let failed = db
        .query_row(
            "select failed from document_text where id = ?1",
            [id],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    let parts = db
        .prepare(
            "select file, file_page, heading, how, text from document_part
             where id = ?1 order by position",
        )?
        .query_map([id], |row| {
            Ok(PartRow {
                file: row.get(0)?,
                file_page: row.get(1)?,
                heading: row.get(2)?,
                how: row.get(3)?,
                text: row.get(4)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(Shown { parts, failed })
}

impl RecordStore {
    /// Passages on both shelves that this model made no vector of yet: the
    /// checksum each is kept under, and what the model has to read.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn without_vector(&self, model: &str) -> Result<BTreeMap<String, String>, RecordError> {
        let mut found = BTreeMap::new();
        for (_, index) in INDEXES {
            found.extend(unread(&self.db, index, model)?);
        }
        Ok(found)
    }

    /// Keeps vectors by their passage's checksum. Those of a passage that is
    /// gone by now are not kept.
    ///
    /// # Errors
    ///
    /// If the database refuses; then none of them is kept.
    pub fn keep_vectors(
        &mut self,
        model: &str,
        vectors: &[(String, Vec<f32>)],
    ) -> Result<(), RecordError> {
        let tx = self
            .db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        {
            let mut insert = tx.prepare(
                "insert or replace into vector (passage, model, vector)
                 select ?1, ?2, ?3 where exists (
                     select 1 from passage_personal where passage = ?1
                     union all select 1 from passage_published where passage = ?1
                 )",
            )?;
            for (passage, vector) in vectors {
                let bytes: Vec<u8> = vector.iter().flat_map(|x| x.to_le_bytes()).collect();
                insert.execute(params![passage, model, bytes])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}

/// A passage as a model reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToRead {
    /// Its row in the shelf's index.
    pub passage: i64,
    /// Its document.
    pub document: String,
    /// What the model reads.
    pub text: String,
}

impl RecordReader {
    /// Passages on one shelf with the question's words, best first: those
    /// with all of them, then those with some.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn by_words(&self, on: &str, query: &Query) -> Result<Vec<i64>, RecordError> {
        let index = index_of(on);
        Ok(self
            .db
            .prepare(&format!(
                "with every as (
                     select rowid as at from {index} where {index} match ?1
                 ), ranked as materialized (
                     select rowid as at, bm25({index}, 1.0, 1.0, 0.5) as score,
                         rowid in (select at from every) as whole
                     from {index} where {index} match ?2
                 )
                 select at from ranked order by whole desc, score, at limit ?3"
            ))?
            .query_map(params![query.all, query.any, BY_WORDS], |row| row.get(0))?
            .collect::<Result<_, _>>()?)
    }

    /// The vectors this model made of one shelf's passages, by their row.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn vectors(&self, on: &str, model: &str) -> Result<Vec<(i64, Vec<f32>)>, RecordError> {
        let index = index_of(on);
        Ok(self
            .db
            .prepare(&format!(
                "select p.rowid, v.vector from {index} p
                 join vector v on v.passage = p.passage and v.model = ?1 order by p.rowid"
            ))?
            .query_map([model], |row| {
                let bytes: Vec<u8> = row.get(1)?;
                let (numbers, _) = bytes.as_chunks::<4>();
                let vector = numbers.iter().map(|x| f32::from_le_bytes(*x)).collect();
                Ok((row.get(0)?, vector))
            })?
            .collect::<Result<_, _>>()?)
    }

    /// How many passages on one shelf this model made no vector of yet.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn count_without_vector(&self, on: &str, model: &str) -> Result<usize, RecordError> {
        Ok(unread(&self.db, index_of(on), model)?.len())
    }

    /// These passages in full, in the order asked for.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn to_read(&self, on: &str, passages: &[i64]) -> Result<Vec<ToRead>, RecordError> {
        let index = index_of(on);
        let mut found = self
            .db
            .prepare(&format!(
                "select rowid, document, title, heading, text from {index} where rowid in ({})",
                listed(passages)
            ))?
            .query_map([], |row| {
                let title: String = row.get(2)?;
                let heading: Option<String> = row.get(3)?;
                let text: String = row.get(4)?;
                Ok(ToRead {
                    passage: row.get(0)?,
                    document: row.get(1)?,
                    text: whole(&title, heading.as_deref(), &text),
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        found.sort_by_key(|p| passages.iter().position(|at| *at == p.passage));
        Ok(found)
    }

    /// These passages as answers show them, in the order asked for: the
    /// words around what was found, or the start of a passage that has none
    /// of the question's words.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn found(
        &self,
        on: &str,
        query: &Query,
        passages: &[i64],
    ) -> Result<Vec<FoundPassage>, RecordError> {
        let index = index_of(on);
        let these = listed(passages);
        let around: BTreeMap<i64, String> = self
            .db
            .prepare(&format!(
                "select rowid, snippet({index}, 0, '', '', '…', {START_SHOWN}) from {index}
                 where {index} match ?1 and rowid in ({these})"
            ))?
            .query_map([&query.any], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        let mut found = self
            .db
            .prepare(&format!(
                "select {DOCUMENT}, p.part, p.heading, p.text, t.how, p.rowid,
                     p.rowid in (select rowid from {index} where {index} match ?1)
                 from {index} p
                 join document d on d.id = p.document
                 join document_part t on t.id = p.document and t.position = p.part
                 where p.rowid in ({these})"
            ))?
            .query_map([&query.all], |row| {
                let at: i64 = row.get(16)?;
                let text: String = row.get(14)?;
                let shown = around.get(&at).cloned();
                let found = FoundPassage {
                    document: document(row)?,
                    part: row.get(12)?,
                    heading: row.get(13)?,
                    text: shown.unwrap_or_else(|| start(&text)),
                    how: row.get(15)?,
                    all: row.get(17)?,
                };
                Ok((at, found))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        found.sort_by_key(|(at, _)| passages.iter().position(|p| p == at));
        Ok(found.into_iter().map(|(_, passage)| passage).collect())
    }

    /// What the library was made from; `None` if there is none yet.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn library_signature(&self) -> Result<Option<String>, RecordError> {
        // Records made before there was a library do not have its tables.
        let there = self
            .db
            .prepare("select 1 from sqlite_schema where name = 'library'")?
            .exists([])?;
        if !there {
            return Ok(None);
        }
        Ok(self
            .db
            .query_row(SIGNATURE, [], |row| row.get(0))
            .optional()?)
    }

    /// Every document, newest first; those without a date last.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn documents(&self) -> Result<Vec<DocumentRow>, RecordError> {
        Ok(self
            .db
            .prepare(&format!(
                "select {DOCUMENT} from document d
                 order by d.date = 'unknown', d.date desc, d.title, d.id"
            ))?
            .query_map([], document)?
            .collect::<Result<_, _>>()?)
    }

    /// How much of each document could be read, by its id.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn read_counts(&self) -> Result<BTreeMap<String, ReadCounts>, RecordError> {
        Ok(self
            .db
            .prepare(
                "select t.id, count(p.id), count(p.id) filter (where p.how = 'embedded'),
                     count(p.id) filter (where p.how = 'recognised'), t.failed
                 from document_text t left join document_part p on p.id = t.id
                 group by t.id",
            )?
            .query_map([], |row| {
                let counts = ReadCounts {
                    parts: row.get(1)?,
                    embedded: row.get(2)?,
                    recognised: row.get(3)?,
                    failed: row.get(4)?,
                };
                Ok((row.get(0)?, counts))
            })?
            .collect::<Result<_, _>>()?)
    }

    /// A document's text.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn shown(&self, id: &str) -> Result<Shown, RecordError> {
        shown(&self.db, id)
    }

    /// The best passages on one shelf: those with all the words first, then
    /// those with some, and at most `each` from one document.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn search(
        &self,
        on: &str,
        query: &Query,
        most: u32,
        each: u32,
    ) -> Result<Search, RecordError> {
        let index = index_of(on);
        let (passages, documents) = self.db.query_row(
            &format!(
                "select count(*), count(distinct document) from {index} where {index} match ?1"
            ),
            [&query.any],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        // `snippet` only works next to the match itself, so the best are
        // chosen by row first.
        let sql = format!(
            "with every as (
                 select rowid as at from {index} where {index} match ?1
             ), ranked as materialized (
                 select rowid as at, document, bm25({index}, 1.0, 1.0, 0.5) as score,
                     rowid in (select at from every) as whole
                 from {index} where {index} match ?2
             ), best as materialized (
                 select at, whole, score, row_number() over (
                     partition by document order by whole desc, score, at
                 ) as place from ranked
             ), chosen as materialized (
                 select at, whole, score from best where place <= ?3
                 order by whole desc, score, at limit ?4
             )
             select {DOCUMENT}, p.part, p.heading,
                 snippet({index}, 0, '', '', '…', 48), t.how, c.whole
             from {index} p
             join chosen c on c.at = p.rowid
             join document d on d.id = p.document
             join document_part t on t.id = p.document and t.position = p.part
             where {index} match ?2
             order by c.whole desc, c.score, c.at"
        );
        let found = self
            .db
            .prepare(&sql)?
            .query_map(params![query.all, query.any, each, most], |row| {
                Ok(FoundPassage {
                    document: document(row)?,
                    part: row.get(12)?,
                    heading: row.get(13)?,
                    text: row.get(14)?,
                    how: row.get(15)?,
                    all: row.get(16)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(Search {
            passages,
            documents,
            found,
        })
    }
}

#[cfg(test)]
mod tests {
    use fitcoach_core::Records;
    use fitcoach_core::library::query;
    use jiff::Timestamp;

    use super::*;
    use crate::DataFolder;

    fn row(id: &str, shelf: &str) -> DocumentRow {
        DocumentRow {
            id: id.to_owned(),
            shelf: shelf.to_owned(),
            title: format!("Title of {id}"),
            date: "2030".to_owned(),
            document_type: "other".to_owned(),
            written_by: "other".to_owned(),
            source: None,
            citation: None,
            text_is: None,
            summary_by: None,
            replaced_by: None,
            part: "section".to_owned(),
        }
    }

    /// A library where each document is one part per text.
    fn library(documents: &[(&str, &str, &[&str])]) -> (tempfile::TempDir, DataFolder) {
        let tmp = tempfile::tempdir().unwrap();
        let folder = DataFolder::at(tmp.path().join("data")).unwrap();
        let mut store = RecordStore::open(&folder).unwrap();
        store
            .rebuild()
            .unwrap()
            .finish(&Records::default(), Timestamp::UNIX_EPOCH, 0, 1)
            .unwrap();
        index(&mut store, documents);
        (tmp, folder)
    }

    fn index(store: &mut RecordStore, documents: &[(&str, &str, &[&str])]) {
        let mut rows = Vec::new();
        for (id, shelf, texts) in documents {
            let parts = texts
                .iter()
                .zip(1..)
                .map(|(text, file_page)| PartRow {
                    file: 0,
                    file_page,
                    heading: None,
                    how: "embedded".to_owned(),
                    text: (*text).to_owned(),
                })
                .collect();
            let shown = Shown {
                parts,
                failed: None,
            };
            store.keep_text(id, "1", &shown).unwrap();
            let passages = texts
                .iter()
                .zip(1..)
                .map(|(text, part)| PassageRow {
                    part,
                    heading: None,
                    text: (*text).to_owned(),
                })
                .collect();
            rows.push((row(id, shelf), passages));
        }
        store.index("s", &rows).unwrap();
    }

    fn found(folder: &DataFolder, shelf: &str, typed: &str) -> Vec<(String, u32, bool)> {
        let reader = RecordReader::open(folder).unwrap().unwrap();
        let search = reader.search(shelf, &query(typed).unwrap(), 5, 2).unwrap();
        search
            .found
            .into_iter()
            .map(|f| (f.document.id, f.part, f.all))
            .collect()
    }

    #[test]
    fn all_words_come_before_some_whatever_their_endings() {
        let (_tmp, folder) = library(&[
            ("a", "published", &["load load load load", "rest"]),
            ("b", "published", &["Loading of tendons helps."]),
        ]);
        assert_eq!(
            found(&folder, "published", "tendon loads"),
            [("b".to_owned(), 1, true), ("a".to_owned(), 1, false)]
        );
        assert_eq!(found(&folder, "published", "swimming"), []);
        assert_eq!(found(&folder, "personal", "tendon"), []);
    }

    #[test]
    fn one_document_does_not_fill_the_list() {
        let (_tmp, folder) = library(&[
            ("a", "published", &["hills up", "hills down", "hills again"]),
            ("b", "published", &["a long word about hills among others"]),
        ]);
        let hits = found(&folder, "published", "hills");
        let of = |id: &str| hits.iter().filter(|(found, ..)| found == id).count();
        assert_eq!((of("a"), of("b")), (2, 1));
        let reader = RecordReader::open(&folder).unwrap().unwrap();
        let search = reader
            .search("published", &query("hills").unwrap(), 5, 2)
            .unwrap();
        assert_eq!((search.passages, search.documents), (4, 2));
    }

    #[test]
    fn deleted_text_is_in_no_file() {
        let word = "zygomorphic";
        let text = format!("A {word} word. ").repeat(2_000);
        let (_tmp, folder) = library(&[("a", "personal", &[&text]), ("b", "personal", &["kept"])]);
        assert_eq!(found(&folder, "personal", word).len(), 1);
        let holds = || {
            std::fs::read_dir(folder.path()).unwrap().any(|file| {
                let bytes = std::fs::read(file.unwrap().path()).unwrap();
                // The index keeps the start of a word apart from its end.
                bytes.windows(8).any(|w| w == b"zygomorp")
            })
        };
        assert!(holds());
        let mut store = RecordStore::open(&folder).unwrap();
        index(&mut store, &[("b", "personal", &["kept"])]);
        assert!(store.scrub().unwrap());
        assert!(!holds());
        assert_eq!(found(&folder, "personal", "kept").len(), 1);
    }

    #[test]
    fn records_from_before_there_was_a_library_have_none() {
        let (_tmp, folder) = library(&[]);
        let store = RecordStore::open(&folder).unwrap();
        store.db.execute_batch("drop table library").unwrap();
        let reader = RecordReader::open(&folder).unwrap().unwrap();
        assert_eq!(reader.library_signature().unwrap(), None);
    }

    /// Gives every passage without one a vector: 1, 2, 3 … in no order.
    fn give_vectors(folder: &DataFolder, model: &str) -> usize {
        let mut store = RecordStore::open(folder).unwrap();
        let missing = store.without_vector(model).unwrap();
        let vectors: Vec<_> = missing
            .into_iter()
            .map(|(passage, text)| {
                (
                    passage,
                    vec![1.5, f32::from(u8::try_from(text.len()).unwrap())],
                )
            })
            .collect();
        store.keep_vectors(model, &vectors).unwrap();
        vectors.len()
    }

    #[test]
    fn vectors_stay_until_their_passage_or_model_changes() {
        let (_tmp, folder) = library(&[
            ("a", "published", &["one", "two"]),
            ("b", "personal", &["three"]),
        ]);
        assert_eq!(give_vectors(&folder, "m1"), 3);
        assert_eq!(give_vectors(&folder, "m1"), 0);
        // Made again, with one passage changed: only that one is missing.
        let mut store = RecordStore::open(&folder).unwrap();
        let changed: [(&str, &str, &[&str]); 2] = [
            ("a", "published", &["one", "two!"]),
            ("b", "personal", &["three"]),
        ];
        index(&mut store, &changed);
        let missing = store.without_vector("m1").unwrap();
        assert_eq!(missing.values().collect::<Vec<_>>(), ["Title of a\n\ntwo!"]);
        let reader = RecordReader::open(&folder).unwrap().unwrap();
        assert_eq!(reader.vectors("published", "m1").unwrap().len(), 1);
        assert_eq!(reader.count_without_vector("published", "m1").unwrap(), 1);
        // Another model starts over, and replaces what was there.
        assert_eq!(give_vectors(&folder, "m2"), 3);
        let reader = RecordReader::open(&folder).unwrap().unwrap();
        assert_eq!(reader.vectors("personal", "m1").unwrap(), []);
        assert_eq!(reader.vectors("personal", "m2").unwrap().len(), 1);
    }

    #[test]
    fn vectors_are_read_from_one_shelf_only() {
        let (_tmp, folder) = library(&[
            ("a", "published", &["paper"]),
            ("b", "personal", &["my report"]),
        ]);
        give_vectors(&folder, "m");
        let reader = RecordReader::open(&folder).unwrap().unwrap();
        let read = |shelf: &str| {
            let vectors = reader.vectors(shelf, "m").unwrap();
            let rows: Vec<i64> = vectors.iter().map(|(row, _)| *row).collect();
            let read = reader.to_read(shelf, &rows).unwrap();
            read.into_iter()
                .map(|p| (p.document, p.text))
                .collect::<Vec<_>>()
        };
        let own = |id: &str, text: &str| (id.to_owned(), format!("Title of {id}\n\n{text}"));
        assert_eq!(read("published"), [own("a", "paper")]);
        assert_eq!(read("personal"), [own("b", "my report")]);
    }

    #[test]
    fn a_forgotten_vector_is_in_no_file() {
        let (_tmp, folder) = library(&[("a", "personal", &["gone"]), ("b", "personal", &["kept"])]);
        let mut store = RecordStore::open(&folder).unwrap();
        let mark = f32::from_le_bytes(*b"GONE");
        let vectors: Vec<_> = store
            .without_vector("m")
            .unwrap()
            .into_iter()
            .map(|(passage, text)| {
                let x = if text.ends_with("gone") { mark } else { 1.0 };
                (passage, vec![x; 64])
            })
            .collect();
        store.keep_vectors("m", &vectors).unwrap();
        let holds = || {
            std::fs::read_dir(folder.path()).unwrap().any(|file| {
                let bytes = std::fs::read(file.unwrap().path()).unwrap();
                bytes.windows(8).any(|w| w == b"GONEGONE")
            })
        };
        assert!(holds());
        index(&mut store, &[("b", "personal", &["kept"])]);
        assert!(store.scrub().unwrap());
        assert!(!holds());
        // Made while the document was being forgotten: not kept either.
        store.keep_vectors("m", &vectors).unwrap();
        assert!(store.scrub().unwrap());
        assert!(!holds());
        assert_eq!(store.without_vector("m").unwrap().len(), 0);
    }

    #[test]
    fn a_passage_found_by_its_meaning_shows_how_it_starts() {
        let long = format!("Gentle {}hills at the end", "word ".repeat(80));
        let (_tmp, folder) = library(&[("a", "published", &[&long, "Short."])]);
        let reader = RecordReader::open(&folder).unwrap().unwrap();
        let shown = |typed: &str, rows: &[i64]| -> Vec<(String, bool)> {
            let found = reader
                .found("published", &query(typed).unwrap(), rows)
                .unwrap();
            found.into_iter().map(|f| (f.text, f.all)).collect()
        };
        let around = &shown("hills", &[1])[0];
        assert!(
            around.0.ends_with("hills at the end") && around.1,
            "{around:?}"
        );
        let start = shown("climbs", &[2, 1]);
        assert_eq!(start[0], ("Short.".to_owned(), false));
        assert!(start[1].0.starts_with("Gentle word"));
        assert!(start[1].0.ends_with("word…"));
        assert_eq!(start[1].0.split_whitespace().count(), START_SHOWN);
        assert_eq!(shown("climbs", &[]), []);
    }
}
