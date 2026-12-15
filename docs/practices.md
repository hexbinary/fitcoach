# How the code is set up, and why

fitcoach follows [spinstack's practices](https://github.com/hexbinary/spinstack/blob/main/docs/practices.md) for toolchain, formatting, lints, tests, CI and dependencies. Only what differs is here.

- **One program, not a published library.** Crates are split to keep boundaries honest: a crate can only use what its `Cargo.toml` lists. None goes to crates.io.
- **Output is JSON.** Results go to stdout, and each failure is one JSON object on stderr with a fixed exit code. A command that finishes but finds problems lists them in its result and exits with 3.
- **Tests use temporary folders.** They never read or write a real data folder.

## Dependencies
A crate is added only when writing it ourselves would be worse. Versions match spinstack's and connectstack's, so each builds once. SQLite and zstd are C code, so building needs a C compiler. `cargo deny` checks licenses, advisories and sources.

| Crate | Used by | Why |
|---|---|---|
| `rusqlite` | store | SQLite, built in (`bundled`), so every install has the same version. `cache` reuses prepared statements; `fallible_uint` stores unsigned sizes with a range check |
| `zstd` | store, app | Compresses the original data; reads v2's files |
| `sha2` | store | Checksums of the original data. The same crate spinstack uses |
| `jiff` | store, app | Times. The same crate spinstack and connectstack use |
| `thiserror` | store | Derives the error types; nothing at runtime |
| `clap` | app | Arguments, subcommands and help from one definition. No colour, no wrapping |
| `serde_json` | store, app | Garmin and Peloton's JSON, and the program's output. `float_roundtrip` reads decimals exactly (ADR-0001) |
| `tempfile` | tests | Temporary folders that clean up after themselves |
