//! The documents: their text, and the index it is searched by (ADR-0010).
//!
//! All of it comes from the original files, so it can be thrown away and
//! made again. It is kept apart from the other records because reading a
//! scan takes seconds, and nothing in it changes when a workout is added.

use std::collections::BTreeMap;

use fitcoach_core::library::Query;
use rusqlite::{OptionalExtension as _, Row, params};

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

create table if not exists library (
    only_one  integer primary key check (only_one = 1),
    signature text    not null
) strict;
";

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
                    "insert into {index} (text, heading, title, document, part)
                     values (?1, ?2, ?3, ?4, ?5)"
                ))?;
                for p in passages {
                    add.execute(params![p.text, p.heading, d.title, d.id, p.part])?;
                }
            }
        }
        tx.execute_batch(
            "delete from document_part where id not in (select id from document);
             delete from document_text where id not in (select id from document);",
        )?;
        tx.execute(
            "insert or replace into library (only_one, signature) values (1, ?1)",
            [signature],
        )?;
        tx.commit()?;
        Ok(())
    }
}

fn index_of(shelf: &str) -> &'static str {
    INDEXES
        .iter()
        .find(|(name, _)| *name == shelf)
        .map_or(INDEXES[0].1, |(_, index)| index)
}

fn shown(db: &rusqlite::Connection, id: &str) -> Result<Shown, RecordError> {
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

impl RecordReader {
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
}
