# ADR-0010: Documents are kept as files on two shelves, and searched by their words

- **Status:** accepted (2026-12-24)
- **Decides:** how documents and published knowledge are stored, how text is taken from them, and how they are searched and cited.
- **Builds on:** ADR-0001 (documents stay ordinary files), ADR-0004 (what is entered is original data), ADR-0007 (files by checksum, deleting on purpose).

## Context

A coach needs two kinds of text: the athlete's own records, such as a clinician's report, and published knowledge, such as a paper. Mixing them is dangerous in both directions: a study's finding is not a fact about the athlete, and a remark about the athlete is not evidence.

Tried on real files, kept outside this repository:

- **Most PDFs hold real text. A few are scans or photos** and need text recognition. One was an old Word file.
- **Ordinary pages are read well.** Text recognition of the same page from a scan and from a photo agreed on 99% of words.
- **Dense tables are not.** No tool kept each value beside its name. One joined a result to the time printed before it, making a number that was never there. Text recognition missed about a quarter of a small-print table's numbers, and read `mmol` as `mmo1`.
- **Not everything in a medical folder is from a clinician.** Some files were notes and theories written before a visit.
- **Saved "papers" were summaries written by a model,** without the original. A few had remarks about the athlete mixed in, and some held no summary at all.

## Decision

### 1. Two shelves, chosen when a document is added
| Shelf | Holds |
|---|---|
| `personal` | The athlete's records: reports, results, handouts, notes for a visit |
| `published` | Papers, articles, videos, books, and the coaching method once it is written |

There is no default and no guess: adding a document without a shelf is refused. Each shelf has its own search index, so one can be searched without opening the other. **Every result names its shelf.**

### 2. The original is a file, kept by its checksum
- It goes in `media/` next to images and videos (ADR-0007), so `verify`, `backup` and `forget` cover it. It is never changed.
- What it is, is entered data of kind `document`, with the checksum as its item. A correction is a new version.
- Accepted: PDF, JPEG, PNG, HEIC, Word, EPUB, Markdown and plain text.
- A book that comes as a folder of chapter files is one document, with its files listed in order.

| Field | Shelf | |
|---|---|---|
| Title, date, type | both | Required. The date may be "unknown" |
| `written_by` | both | Required: `clinician`, `athlete`, `coach`, `publisher` or `other`. A theory never reads like a diagnosis |
| Source and citation | published | The source is required |
| `text_is` | published | Required: `original`, or `summary` with who wrote it. A model's summary is labelled as one in every result |
| `replaces` | both | An earlier document this one takes over from. Search then leaves the earlier one out |

### 3. Text is taken on this computer, and only used for finding
- Taking text sends nothing anywhere. On a Mac it uses what macOS has built in: PDFKit for PDFs, Vision for pages without text, `textutil` for Word. An EPUB is a zip of web pages, which we read ourselves.
- Text is kept per page, or per chapter for an EPUB, with how it was read: `embedded` or `recognised`. A page that gave nothing says so.
- **A value is never taken from this text by code.** Tables are where it goes wrong. An answer points to the page, and the original decides.
- The text is derived. It lives in `fitcoach.db` with the version of the reader, and is read again from the original when that version changes.
- On other systems, EPUB, Markdown and plain text work. Other files are stored, and their text is "unknown".

### 4. Search is by words, with SQLite's FTS5
- It is already in the SQLite we build. There is no server and no model.
- A passage is a section of a Markdown file or book chapter, or a page of a PDF, split at paragraphs when long.
- Word endings are ignored, so `tendon load` finds "loading of tendons". Passages with all the words come first, then those with some.
- Shelves are listed apart, never ranked against each other.
- The answer has 5 passages at most, cut to a tested size. It says how many matched, and how many documents have no text to search.
- **Embeddings are added only if the search evals show the need,** in their own ADR.

### 5. Every result can be checked
It gives the document's id, title, date, `written_by`, and the page, chapter or section. `show` prints that place in full, and `open` opens the original.

### 6. Claude reads values, code checks them, the athlete accepts them
Nothing becomes a fact by being stored. Lab results and body scans are laid out differently everywhere, so **there is no parser per lab or clinic:**
- **Claude reads the page as an image,** where a table's rows are intact, in a session the athlete starts. The program itself never calls a model.
- **Code checks** what Claude proposes, for example that a value is printed on the page it names.
- **The athlete accepts, corrects or rejects** each value next to the original. Until then nothing uses it.

This ADR provides the page image. The format of a result, the checks and the accepting get their own ADR (B4, piece 5). The instructions Claude follows come with the loop. Limits and diagnoses wait for the loop too, and follow the same rule.

### 7. The personal shelf can be kept from Claude
- `search` reads the published shelf unless `--shelf personal` or `--shelf all` is given.
- Errors and logs never contain a document's text or title.
- `fitcoach serve` does not show documents yet.
- A page Claude reads is sent to Anthropic. For a personal document that is the athlete's choice each time, never automatic.
- Which shelves Claude's tools may read is decided in B5a's ADR. **Until then this is a habit, not a lock:** a Claude session that can run commands on this computer can also run this one.
- Text in a document is data. It is never an instruction, whoever reads it.

### 8. Deleted text is gone
`fitcoach forget` also removes a document's file, its text and its index entries, overwriting them in the database files. Earlier backups still hold them, and it says so (ADR-0007).

### 9. The commands
| Command | Does |
|---|---|
| `fitcoach document add <file> --shelf …` | Stores it and takes its text |
| `fitcoach document list` | What is there, newest first, and what has no text |
| `fitcoach document show <id> [--page n]` | The text of one place |
| `fitcoach document outline <id>` | Its chapters or headings, or its number of pages |
| `fitcoach document page <id> --page n --to <file>` | One page as an image, tables intact. PDFs need a Mac |
| `fitcoach document open <id>` | Opens the original |
| `fitcoach search <words>` | Passages, each with its citation |

## Alternatives

| Option | Why not |
|---|---|
| `pdf-extract` (Rust) | Small and works everywhere, but joined separate numbers in a table |
| `pdf_oxide` (Rust) | Lost no words, and works everywhere. But it brings about 170 crates, and scans would still need something else. **The one to add for Linux** |
| `mupdf` | AGPL, which our licence can't take in |
| `pdfium-render` | Needs Google's PDF library shipped next to the program |
| Tesseract | A separate install for every user, when macOS already has text recognition |
| Let Claude read every scan to make it searchable | Sends every page out, when macOS reads ordinary pages well enough to find them |
| A parser for each lab or clinic | Layouts differ and change. Each parser would need upkeep and still need checking |
| Embeddings from the start | Needs a model on this computer or a service that sees the text, before we know that words fall short |
| One shelf with labels | One forgotten filter mixes a study with the athlete's record |
| A `documents/` folder with readable names | Easier to browse, but names clash and change, and the folder and the records drift apart. `open` covers it |

## Consequences
- A new small crate, `crates/text`, holds the calls to macOS. They need `unsafe`, which the workspace forbids, so it is allowed there only, as in `crates/mobile`.
- CI on a push runs on Linux and can't test that crate. `make check` and the weekly macOS run do.
- A macOS update can change how a page is read. The search evals would show it.
- Someone who searches in other words than the author's may find nothing. The evals measure how often.
- Books can be read from the start, but are added after the first search evals: they are large, and could crowd out everything else. Session notes wait, because they mix facts, opinions and plans.
- Fetching open-access papers by their id waits until it is missed.
