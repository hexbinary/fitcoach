# Architecture decision records

One file per decision, numbered. An accepted ADR is never edited: a later one supersedes it and says so.

| ADR | Decides | Status |
|---|---|---|
| [0001](0001-raw-store.md) | Original Garmin and Peloton data: one append-only database, each content stored once | accepted |
| [0002](0002-live-sync.md) | Live sync: resumable, finds where history starts, uses the sibling commands' logins | accepted; 0008 changes when a day is final |
| [0003](0003-clean-records.md) | Clean records: one activity per session and one row per day, rebuilt from the raw store into SQLite | accepted |
| [0004](0004-entered-data.md) | What a person enters is original data in the raw store; a strength log joins a recording by its sets' times | accepted |
| [0005](0005-server.md) | `fitcoach serve` is the one way in for the phone and the browser, reached over Tailscale | accepted |
| [0006](0006-iphone-app.md) | The iPhone app is SwiftUI on a Rust core, free-signed to start | accepted |
| [0007](0007-media-and-deletion.md) | Images and videos are files kept by checksum; deleting on purpose is one audited command | accepted |
| [0008](0008-late-watch-uploads.md) | A day is final once it was read after a later day had data, so a late watch upload fills every day | accepted |
| [0009](0009-training-facts.md) | Weekly totals, gaps and recovery are worked out when asked, and say how complete they are | accepted |
| [0010](0010-documents-and-search.md) | Documents and published knowledge: originals as files on two separate shelves, text taken on this computer, searched by words | accepted |
| [0011](0011-results.md) | Lab results and body scans: copied as printed, checked against the page, used once the athlete accepts them | accepted |
| [0012](0012-search-by-meaning.md) | Search by words and by meaning, with a small model to put results in order, all on this computer. Replaces part of 0010 | accepted |
| [0013](0013-minimum-rust.md) | fitcoach needs Rust 1.94, for a repaired dependency | accepted |
| [0014](0014-one-session-in-detail.md) | One session in detail, pace or power at the same heart rate, weight and steps, and the athlete's own dated limits | proposed |
