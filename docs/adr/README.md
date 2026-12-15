# Architecture decision records

One file per decision, numbered. An accepted ADR is never edited: a later one supersedes it and says so.

| ADR | Decides | Status |
|---|---|---|
| [0001](0001-raw-store.md) | Original Garmin and Peloton data: one append-only database, each content stored once | accepted |
| [0002](0002-live-sync.md) | Live sync: resumable, finds where history starts, uses the sibling commands' logins | accepted |
| [0003](0003-clean-records.md) | Clean records: one activity per session and one row per day, rebuilt from the raw store into SQLite | accepted |
