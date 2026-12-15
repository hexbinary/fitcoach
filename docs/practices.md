# How the code is set up, and why

fitcoach follows [spinstack's practices](https://github.com/hexbinary/spinstack/blob/main/docs/practices.md) for toolchain, formatting, lints, tests, CI and dependencies. Only what differs is here.

- **One program, not a published library.** Crates are split to keep boundaries honest: a crate can only use what its `Cargo.toml` lists. None goes to crates.io.
- **Output is JSON.** Results go to stdout, and each failure is one JSON object on stderr with a fixed exit code.
- **Tests use temporary folders.** They never read or write a real data folder.

## Dependencies
A crate is added only when writing it ourselves would be worse. Versions match spinstack's and connectstack's, so each builds once. `cargo deny` checks licenses, advisories and sources.

| Crate | Used by | Why |
|---|---|---|
| `thiserror` | store | Derives the error types; nothing at runtime |
| `clap` | app | Arguments, subcommands and help from one definition. No colour, no wrapping |
| `serde_json` | app | JSON output |
| `tempfile` | tests | Temporary folders that clean up after themselves |
