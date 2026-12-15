# Prior work

What came before this project, and what it taught. Context, not a spec: [plan.md](plan.md) decides what the new coach does.

| Project | What it is | State |
|---|---|---|
| **v1** | A Claude Code project: a Markdown persona, scripts, JSON files, a local dashboard | Used as a real coach for months |
| **v2** | A Python rebuild as a service: SQLite, Parquet, DuckDB, typed tools | Data platform built; the coach itself was never deployed |
| **[spinstack](https://github.com/hexbinary/spinstack)** | Rust client and CLI for Peloton | Released |
| **[connectstack](https://github.com/hexbinary/connectstack)** | Rust client and CLI for Garmin Connect | Released |

Both client libraries are unofficial and not affiliated with Peloton or Garmin.

## v1
Opening Claude Code in the project made Claude the coach. A hook loaded the athlete's state at the start of each session, commands covered syncing, weekly planning and notes, and the repository itself was the database.

**Worked**
- The coaching, thanks to continuity: session notes, recorded decisions and one agreed set of numbers.
- A weekly plan that was reviewed and adjusted in conversation.
- Running on a Claude subscription, with no API bill.

**Didn't work**
- ~45k tokens of context loaded before a word was said, growing with the data.
- The model edited JSON files directly, so rules were re-applied by hand and history could change silently.
- Records matched by date alone once wrote one session's sets onto another.
- Daily use depended on a laptop and a weekly ritual. When either lapsed, so did the plan.
- Personal data and code shared one repository.

## v2
Kept v1's rules and replaced its plumbing.

**Worth keeping**
- Immutable raw data, with everything else rebuilt from it.
- Versioned calculations and dated thresholds.
- Facts reach the model through small typed tools, never files.
- Rules as tested functions.

**Didn't work**
- It built the whole platform first: 58 tables and 73 tools, with no coach in use.
- It added a custom agent loop, router and API billing, which a subscription made unnecessary.
- An independent audit found missing data treated as a pass, corrections that didn't reach derived results, and writes that reported failure after succeeding.
- Its activity model was built on Strava (see [strava-removal.md](strava-removal.md)).
