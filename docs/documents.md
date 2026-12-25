# Documents and search

How to keep reports, papers and books, and find things in them. Why it works this way: [ADR-0010](adr/0010-documents-and-search.md) and, for search by meaning, [ADR-0012](adr/0012-search-by-meaning.md).

## Adding
Every document goes on one of two shelves, and there is no default:

```sh
# Your own records
fitcoach document add visit.pdf --shelf personal --type visit_report \
  --title "Knee visit" --date 2030-02-03 --written-by clinician

# Something published: also where, and whether it is the work itself
fitcoach document add paper.md --shelf published --type paper \
  --title "Slow loading for sore tendons" --date 2029 --written-by publisher \
  --source https://example.org/paper --text-is summary --summary-by "a model"
```

| Shelf | Types |
|---|---|
| `personal` | `lab_results`, `body_scan`, `imaging`, `visit_report`, `handout`, `medication`, `fitness_test`, `notes`, `other` |
| `published` | `paper`, `article`, `video`, `book`, `method`, `other` |

- **`--written-by`** keeps a theory apart from a diagnosis: `clinician`, `athlete`, `coach`, `publisher` or `other`.
- **A mistake** is corrected by adding the same file again with the right details.
- **A newer version** names the old one with `--replaces <id>`. The old one is kept, but no longer searched.
- **A book in several files**, or photos of several pages, are one document: name a folder, or the files in order.

Files can be PDF, JPEG, PNG, HEIC, Word, EPUB, Markdown or plain text. Without a Mac, only the last three are read; the rest are kept and listed as having no text.

## Finding
```sh
fitcoach models get                              # once, for search by meaning
fitcoach search tendon loading                   # published knowledge
fitcoach search why are my thighs sore after going downhill
fitcoach search knee pain --shelf personal       # your own records
fitcoach document show 3f9a21c07b4e --page 2     # the whole page, chapter or section
fitcoach document page 3f9a21c07b4e --page 2 --to page.png
fitcoach document open 3f9a21c07b4e              # the original
```

- **`models get`** fetches two small models, about 230 MB, and checks them. They run on your computer, and nothing of yours is sent. After that, search also finds other words for the same thing.
- **Without them, search goes by words.** Their endings don't matter, but another word for the same thing is not found. `searched_by` says which it was.
- **These are the closest passages, not always an answer.** `"match": "close"` is on the subject. `"loose"` may not be: try the words an expert would use. What is far off is left out, so an empty list means nothing was found, not that nothing exists.
- A long book takes a minute or more to make ready, once, when it is added.
- Each result says its shelf, who wrote it, and the page, chapter or section to open.
- `"read": "recognised"` means the text came from a scan, so letters can be wrong.
- **The text is for finding a page, not for reading a number.** Extraction mixes up the rows of a table. Look at the page itself with `page` or `open`.

## Lab results and body scans
Values are copied from a page as they are printed, and count only once you accept them ([ADR-0011](adr/0011-results.md)). Claude can read a page and propose them, or you type them in:

```json
{
  "document": "3f9a21c07b4e",
  "date": "2030-02-03",
  "results": [
    { "page": 1, "test": "Ferritin", "value": "55", "unit": "ug/L", "range": "30-400" }
  ]
}
```

```sh
fitcoach result propose --by claude --file rows.json   # kept, and compared with the page
fitcoach result list --standing proposed               # what waits for you
fitcoach result accept --document 3f9a21c07b4e --by athlete
fitcoach result correct r-0a1b2c3d4e5f --value 65 --by athlete
fitcoach result history ferritin                       # over time, in one unit
```

- **Compare each value with the original before you accept.** The check finds a number that is not on the page. It can't see a right number beside the wrong test.
- Accepting a whole document takes only what was found on its page. The rest you decide one by one.
- `result add` keeps what you type in yourself; `document` and `page` can be left out.
- A test is followed under its usual names, and units are converted when that is safe. Otherwise it says so.

## Privacy
- **A page that Claude reads is sent to Anthropic.** For your own records, decide that each time.
- Text is taken on your computer, and search runs on it. Nothing is sent anywhere.
- `search` leaves your own records out unless you ask for them. That is a habit, not a lock: a Claude session that can run commands here can ask too.
- `fitcoach serve` does not show documents.
- `document page` refuses to write into a git repository.
- `fitcoach forget entered --kind document --item <id> --reason …` deletes a document for good: file, text, index and what the models made of it. Backups made earlier still hold it.
