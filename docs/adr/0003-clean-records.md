# ADR-0003: Clean records are rebuilt from the raw store into SQLite

- **Status:** accepted (2026-12-15)
- **Decides:** how raw Garmin and Peloton data becomes one activity per session and one row per day, and where that is kept.

## Context

The raw store (ADR-0001) holds answers in each source's own words. Everything after it needs one list of what happened. Reading a real account's raw data showed:

- **The same session can be in both sources**, with starts up to a minute apart. A watch recording is often longer than the class it covers.
- **One source can count twice by itself.** An activity can be the total of several others: it spans them, and its distance is their sum.
- **Zero often means "not measured".** Garmin gives 0 steps and 0 seconds of sleep for days when the watch was not worn, and 0 distance for indoor sessions.
- **Long outings make elapsed time useless as training time.** A recording paused overnight spans days.

## Decision

### 1. Two layers, not one
| Layer | Question | Rebuilt when |
|---|---|---|
| **Clean records** (B3a, this ADR) | What happened? | New raw data, or a better rule |
| **Analytics** (B3b, its own decision) | What does it add up to? | Also when a threshold or formula changes |

Clean records never depend on the athlete's thresholds.

### 2. SQLite, in `fitcoach.db`
- A few thousand rows need nothing bigger, and it adds no dependency.
- It is a separate file from `raw.db`, so a mistake here cannot damage original data.
- DuckDB and Parquet suit many millions of rows. Only second-by-second samples come near that. They get **no stored copy for now**: they are read from the raw store one activity at a time.

### 3. Five tables, and a note of the build
| Table | One row per |
|---|---|
| `activity` | Real session |
| `recording` | Garmin activity or Peloton workout, with the activity it belongs to and why |
| `day` | Date Garmin was asked about |
| `weigh_in` | Measurement |
| `issue` | Doubtful value or possible duplicate |
| `build` | Only one: when, from how much raw data, and by which version of the rules |

The columns are in `crates/store/src/records.rs`. `duration_s` is the time the recording ran and is the one to use as training time; `elapsed_s` includes pauses.

### 4. Ids come from the sources
A recording is `garmin:<id>` or `peloton:<id>`. An activity has the id of its main recording. **Anything a person enters later points to a recording, never to an activity:** recordings keep their id when the merge rule changes, activities may not.

### 5. When recordings are one session
- **Merged:** one is from Garmin and one from Peloton, the sports are compatible, and they overlap for at least 80% of the shorter one. One watch recording can cover several classes.
- **A total:** a recording that spans two or more others from the same source, and either has their summed distance (within 1%) or is marked by Garmin as a multisport parent. It belongs to no activity, so nothing counts twice.
- **Without time:** a workout that ended the moment it started. It is kept as a recording, and belongs to no activity.
- **Flagged, not merged:** any other overlap of at least half the shorter one. Both stay, each with an `issue`.

The longest recording is the main one. What it lacks is taken from the others, and `hr_from` and `power_from` say which.

### 6. Unknown is empty, doubtful is flagged
- Zeros that mean "not measured" become empty.
- An implausible value is kept, with a row in `issue`. Calculations skip it.
- Raw data that cannot be read gets an `issue` and is listed by the command. The rest is still built.

### 7. A rebuild replaces everything, or nothing
`fitcoach rebuild` drops and makes these tables again in one transaction. A change to them therefore never needs a migration. A sync ends with a rebuild. Tables holding what the athlete enters will live in the same file, and a rebuild will not touch them.

The rules are pure functions in `crates/core`, which has no access to files, network or clock.

## Alternatives

| Option | Why not |
|---|---|
| Update only what changed | Faster, but a missed case leaves wrong rows behind. A full rebuild is cheap at this size |
| Merge on start time and date alone | Misses classes inside a longer recording, and joins back-to-back sessions |
| Drop doubtful values | Hides the problem, and the rule may be wrong |

## Consequences
- An activity's id can change when a second recording of it arrives. Nothing may store one for long.
- An activity deleted at the source stays, because the raw store keeps everything. Handling that needs its own rule.
- Stress, Body Battery, sets, laps and positions are left out until something uses them. Adding them takes a rebuild, not a download.
