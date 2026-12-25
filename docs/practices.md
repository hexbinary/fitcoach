# How the code is set up, and why

fitcoach follows [spinstack's practices](https://github.com/hexbinary/spinstack/blob/main/docs/practices.md) for toolchain, formatting, lints, tests, CI and dependencies. Only what differs is here.

- **One program, not a published library.** Crates are split to keep boundaries honest: a crate can only use what its `Cargo.toml` lists. None goes to crates.io.
- **Output is JSON.** Results go to stdout, and each failure is one JSON object on stderr with a fixed exit code. A command that finishes but finds problems lists them in its result and exits with 3. A sync has two more codes: 4 when a person has to log in, 5 when it stopped early and should be tried later.
- **Lists are short.** Newest first, with a limit and the number that matched. Values are rounded, units are in the names, and `null` means unknown. Tests hold the size of the default answers.
- **Tests use temporary folders.** They never read or write a real data folder.
- **Entered data is refused whole.** A command that enters data names every problem it finds, each by its field, under `problems` in the error, and keeps nothing.
- **The real models are not part of `make check`.** Its tests use tiny invented ones. Run `make search-eval` after changing search, the models or how text is cut: it holds the public questions to the real models, and fetches those once.
- **CI on a push is Linux only.** `make check` covers macOS before each commit, and `macos.yml` repeats its lints and tests weekly at night, or when asked with `gh workflow run macos.yml`. GitHub can take too long to supply a macOS machine for a push to wait on one.

## Dependencies
A crate is added only when writing it ourselves would be worse. Versions match spinstack's and connectstack's, so each builds once. SQLite and zstd are C code, so building needs a C compiler. `cargo deny` checks licenses, advisories and sources.

| Crate | Used by | Why |
|---|---|---|
| `rusqlite` | store, mobile | SQLite, built in (`bundled`), so every install has the same version. `cache` reuses prepared statements; `fallible_uint` stores unsigned sizes with a range check |
| `zstd` | store, app | Compresses the original data; reads v2's files |
| `sha2` | store, app, mobile | Checksums of the original data and media files; ids made from what was entered. The same crate spinstack uses |
| `jiff` | all | Times. The same crate spinstack and connectstack use. The app also turns on the system's time zone, to know which day it is; `api` turns on `serde`, for times in entered data; `core` builds in the time zone database (`tzdb-bundle-always`), so a Peloton workout's zone name gives its offset without reading files |
| `connectstack` | sources | Garmin. Ours |
| `spinstack` | sources | Peloton. Ours |
| `tokio` | app, tests | Runs the two libraries, which are async, and `fitcoach serve`. One thread; reads and writes of the data folder run on its blocking pool |
| `askama` | app | The laptop pages (ADR-0005): templates checked when the program is built, with HTML escaped by default. Without its config file support |
| `axum` | app | `fitcoach serve` (ADR-0005). HTTP/1 only, without its JSON and form extras: bodies are read as bytes and checked like any entered data |
| `miniz_oxide` | text | Unpacks e-books, which are zip files (ADR-0010). Already built for connectstack |
| `objc2` and its `objc2-*` framework crates | text, macOS only | Call what macOS has built in (ADR-0010): PDFKit reads and draws PDFs, Vision recognises text in scans, ImageIO reads photos and writes PNG. The alternatives were a much larger PDF library or a separate install |
| `candle-core`, `candle-nn`, `candle-transformers` | meaning | Run the two small models that search by meaning (ADR-0012), in Rust, on the processor. They set the oldest Rust that builds fitcoach, 1.94 (ADR-0013). The alternatives no longer have builds for Intel Macs |
| `tokenizers` | meaning | Cuts text into the pieces those models read. `candle` uses it already |
| `rayon` | meaning | Holds each of several texts read at once to one thread, which is three times as fast. `candle` uses it already |
| `reqwest` | app | Fetches the models, only for `fitcoach models get` (ADR-0012). Already built for connectstack |
| `uniffi` | mobile | Swift bindings for the phone's Rust core (ADR-0006), from Mozilla. MPL-2.0, used unmodified. Its `cli` feature builds `uniffi-bindgen`, which only `make ios` runs |
| `tower` | tests | Calls the server's routes directly, with no network |
| `serde` | sources, api, app, mobile | Reads the settings of the `connectstack` and `spinstack` commands, and the formats of entered data |
| `thiserror` | store, sources, mobile | Derives the error types; nothing at runtime |
| `clap` | app | Arguments, subcommands and help from one definition. No colour, no wrapping |
| `serde_json` | all | Garmin and Peloton's JSON, and the program's output. `float_roundtrip` reads decimals exactly (ADR-0001) |
| `tempfile` | tests | Temporary folders that clean up after themselves |
