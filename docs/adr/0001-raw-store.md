# ADR-0001: The raw store is one append-only database

- **Status:** accepted (2026-12-14)
- **Decides:** how original Garmin and Peloton data is kept.

## Context

Everything the app calculates is rebuilt from the original data, so this is the one part that must never lose or alter anything. It is also costly to change once years of data are in it.

v2 kept each response as its own compressed file, with a separate index in its main database. Measured on a real v2 store (Garmin and Peloton only), against a test copy in a single SQLite file:

| | v2: one file per response | One database |
|---|---|---|
| Responses recorded | ~77,000 | ~77,000 |
| Contents stored | ~77,000 | ~24,000 |
| Space on disk | 373 MB | 63 MB |
| Read and decompress everything stored | 9.5 s | 0.3 s |
| Verify every checksum | not measured | 0.8 s |
| Consistent backup | not measured | 0.2 s |

Two causes:
- **Most responses are repeats.** A sync re-reads recent days, and usually nothing has changed.
- **Most are tiny.** The median is under 300 bytes compressed, but each file takes at least 4 KB on disk.

v2's audit also found that ids used as folder names could escape the folder, and an index kept apart from its files can disagree with them.

## Decision

### 1. One SQLite file, `raw.db`, in the data folder
It is separate from `fitcoach.db`, which holds calculated results and what the athlete enters. The raw store then has one job and few reasons ever to change.

### 2. Two tables: what we got, and when we got it

**`payload`**: each distinct content once.

| Column | Holds |
|---|---|
| `hash` | SHA-256 of the content. The key |
| `format` | `json` or `fit` |
| `size` | Length before compression |
| `body` | The content, compressed with zstd |

**`fetch`**: every time something was fetched.

| Column | Holds |
|---|---|
| `source` | `garmin` or `peloton` |
| `kind` | What it is, such as `sleep` or `activity_details` |
| `item` | The source's own id, or the date |
| `fetched_at` | UTC, to the millisecond |
| `hash` | The content |

`source`, `kind`, `item` and `fetched_at` together are unique. Fetching the same content again adds one small `fetch` row and no content, so we still know when each thing was last checked.

### 3. Nothing is changed or removed
- Database triggers refuse any update or delete on both tables.
- Recording the same fetch twice does nothing. The same fetch with different content is an error.
- Deleting a source on purpose is a separate, explicit operation, to be designed when it is needed.

### 4. JSON keeps its values, not its exact bytes
JSON is stored with sorted keys and no extra spaces. Without this, the same answer with its fields in another order would count as new: v2's files and our libraries order fields differently. Every field and value is kept, including ones the app doesn't use.

- The code that reads JSON must preserve decimal numbers exactly (`serde_json`'s `float_roundtrip` feature).
- Raw Peloton data is fetched as plain JSON. spinstack's typed values could change how a number is written. connectstack already keeps Garmin's JSON as it came.
- FIT files are stored byte for byte.

### 5. An empty answer is data
"Asked, and there was nothing" is stored like any other answer. It is different from never having asked. Failed requests are not stored here; they belong to sync health.

### 6. Checked, and backed up as a whole
- Reading a payload checks its size and hash. A mismatch is an error naming the item, never silently skipped.
- `fitcoach` gets a command that verifies the whole store.
- Backups use SQLite's own backup method. Copying the file while it is in use can produce a broken copy.

### Importing from v2
- Only Garmin and Peloton are read. **Strava is never opened.**
- Fetch times come from the file names, so history is kept.
- The import ends with a count: files found, fetches recorded, new contents, repeats, and anything refused. The numbers must add up.
- v2's files are only read. Importing again changes nothing.

## Alternatives

| Option | Why not |
|---|---|
| One file per response, as v2 | Six times the space, slower, and an index that can drift. Its advantage is being able to browse the files; an export command can offer that |
| Files named by their hash, plus an index | Removes repeats, but keeps the tiny-file waste and the separate index |
| Everything in `fitcoach.db` | Mixes what can be rebuilt with what can't, so every change to the app's tables would put the raw data at risk |

## Consequences
- One damaged file could affect everything, where v2 would lose one response. Checksums and backups are therefore part of this decision, not extras. Garmin and Peloton data can usually be fetched again, though slowly.
- Looking inside needs `fitcoach` or a SQLite tool.
- New dependencies: `rusqlite` with SQLite built in, `zstd`, `sha2` and `jiff`. SQLite and zstd are C code, so building needs a C compiler.
- Uploaded documents are not covered. They stay ordinary files, because people want to open them.
- Second-by-second samples are not covered either. They are extracted from this store, and get their own decision.
