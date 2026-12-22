# ADR-0004: What a person enters is original data, kept in the raw store

- **Status:** accepted (2026-12-22)
- **Decides:** where strength and physio logs, planned sessions and the exercise catalog are kept, and how a log joins the watch's recording.
- **Supersedes:** the part of ADR-0001 §1 and ADR-0003 §7 that puts what the athlete enters in `fitcoach.db`.

## Context

Strength comes before analytics in the plan. Its data has to come from the athlete:
- **The watch alone records little of a lift.** In an earlier coach's history, most watch-recorded sets had no exercise name and no weight. The months with a phone logger had every set complete. Without a logger, there was no usable strength history.
- **A log cannot be fetched again.** Garmin and Peloton data can, slowly. A lost or silently changed log is gone. That makes it the most precious data the app holds.
- **The earlier coach matched a log to an activity by date.** A physio log on the same day as a lift was written over the lift's sets.
- **The time a page was open is not the session's time.** The sets' own times matched the session; the page's open and submit times ranged from minutes to days.

## Decision

### 1. Entered data goes in `raw.db`, under the source `entered`
It gets everything ADR-0001 gives Garmin and Peloton data: append-only, each content once, checksums, one backup. Calculated records are rebuilt from it in the same way.

| Column (ADR-0001) | For entered data |
|---|---|
| `source` | `entered` |
| `kind` | `strength_log`, `planned_session` or `exercise` |
| `item` | An id made by the device that created it, so a retry names the same thing |
| `fetched_at` | When this version was saved on the device, sent with it |
| body | The validated content, including who entered it: the athlete, or Claude |

Sending the same version twice therefore changes nothing (ADR-0001 §3), which makes an offline queue safe.

### 2. A correction is a new version, never an edit
- Saving an item again adds a version. Records are built from the newest one; older ones stay.
- Removing a log entered by mistake is a version that says `withdrawn`.
- Deleting for good is ADR-0001's explicit operation, still to be designed.

### 3. The log format
A strength log holds the sets as done, each with its own time:

- Per exercise: the catalog id, unilateral or not, and an optional setup note.
- Per set: side (left, right or none), weight with its unit, reps, and the dose mode's measure. The modes are **reps** (with reps in reserve 0, 1, 2 or 3+), **hold** (seconds) and **to fatigue** (did the target muscle fatigue: none, some, fatigued, form lost).
- Per session: the planned session it came from, if any; notes for the coach.

An unrated effort is empty, never zero. The format is validated in `crates/core` and its types live in `crates/api` (ADR-0005).

### 4. A log joins a recording by the times of its sets
At rebuild, in `crates/core`:
- **One strength recording overlaps** the span from the first set to the last: the log belongs to it. The activity gets heart rate and duration from the recording, and sets from the log.
- **Several overlap,** or the span is implausible (sets entered after the fact): no guess. The log gets an `issue` and stands as its own activity until the athlete chooses.
- **None overlaps:** the log is its own activity, as with physio done without a watch.
- **The athlete can name the recording,** in a new version of the log. That always wins.

A log points to a recording, never to an activity (ADR-0003 §4). Date alone never joins anything.

### 5. One exercise catalog
Each exercise has one entry: an id, a name, its dose mode, unilateral or not, cues, and a clinician's words kept separately and verbatim. Garmin's exercise names map to it in one place, so sets recorded on the watch can be read too. Entries are entered data like the rest.

## Alternatives

| Option | Why not |
|---|---|
| Tables in `fitcoach.db` that are edited in place | The earlier coach's history could change silently. Raw data that can't be fetched again needs the strongest protection the app has |
| Write the sets into Garmin, as the earlier coach did | Most of its complexity, and every write to Garmin needs the owner's approval. Garmin's copy would also not be the original |
| Join by date, or by the page's open and submit times | Both have already joined the wrong session |

## Consequences
- `fitcoach rebuild` reads entered data too. Records stay fully rebuildable from `raw.db` alone.
- Ids for entered data are made on the device, never by the database, so the phone can work offline.
- Planned sessions are entered data, so they can be written before the plan module exists: by Claude through a validated command, or by the athlete.
- Whether goals, limits and the rest of what the athlete enters follow this ADR is decided when they are built. This one covers strength and physio.
