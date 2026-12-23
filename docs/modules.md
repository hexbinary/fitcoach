# Module inventory

Draft of 2026-12-14, for discussion. The parts list: what the coach could be made of, and what each part owns. Drawn from v1, v2 and v2's independent audit (2026-09-20).

> **[plan.md](plan.md) leads.** It decides what gets built and when. Where the two differ, the plan wins. In particular, it merges the records in group C into nine concepts, drops plan verdicts (C5, E2), replaces experiments and most rulings with findings (C10, C12), and builds check-ins, push and a small phone page with the loop rather than last.

## Shape

Open source, one person per install, runs on their own machine. Claude connects from outside through MCP or the CLI. **Nothing in the core calls a model**, so the core needs no API key and can be tested completely.

```
Garmin, Peloton ─► sync ─► raw store ─► activities, wellness, samples ─► analytics ─► rules ─┐
you, Claude ─────► records (profile, plan, logs, goals, loops, documents, notes) ────────────┤
                                                                                             ▼
                                                             queries and commands (one typed layer)
                                                                  │       │       │        │
                                                                 MCP     CLI     web     push
```

## Principles

1. **Claude never reads or edits a data file.** It asks for a small typed answer, or sends a validated command.
2. **Code computes, Claude judges.** Anything with one right answer is a tested function.
3. **Raw data is immutable.** Everything derived can be rebuilt from it.
4. **Missing is not fine.** Absent, stale or partial data is reported as such, never read as a pass.
5. **A correction reaches everything built on it:** metrics, rules, search results.
6. **Writes are safe to retry:** validated, atomic, idempotent, audited.
7. **Output size is designed and tested.** Short by default, detail on request, paged when long. A committed write never fails because its answer was too long.
8. **General knowledge is in the code, personal facts are in the data folder.** The data folder is never inside a git repository; the app refuses one that is. Development uses a synthetic athlete by default.

Principles 4 to 7 each answer a defect the v2 audit demonstrated.

## Modules

### A · Foundation
| # | Module | Owns | Notes |
|---|---|---|---|
| A1 | Storage | SQLite, migrations, transactions | `fitcoach.db`: calculated results, all rebuilt from `raw.db` |
| A2 | Raw store | Original Garmin and Peloton data and what the athlete enters, append-only | `raw.db`, see [ADR-0001](adr/0001-raw-store.md) and [ADR-0004](adr/0004-entered-data.md) |
| A3 | Time | Time zones, wake dates, training weeks, "today" | An injected clock, so every date rule can be tested |
| A4 | Config and secrets | Paths, settings, credentials | Reuse the stores in spinstack and connectstack |
| A5 | Jobs | Schedule, retries, catch-up after sleep or downtime | One background process |
| A6 | Health and audit | Freshness per source, failures, log of every write | Feeds principle 4 |
| A7 | Backup, export, import | Whole-install backup; portable export; v1/v2 import | Coaching records exist nowhere else |

### B · Sources (your item 1)
| # | Module | Owns | Notes |
|---|---|---|---|
| B1 | Garmin sync | Activities, original FIT, sets, wellness, physiology | On connectstack; polls, with paced backfill |
| B2 | Peloton sync | Workouts, per-second graphs, classes, stack, schedule | On spinstack |
| B3 | Activities | One identity per session, whatever recorded it | Overlapping recordings are merged or flagged, never counted twice |
| B4 | Samples | Time series per activity | Parquet in v2 |
| B5 | Wellness days | One row per wake date | Gaps stay gaps; implausible values are flagged |
| B6 | Outbound writes | Sets and workouts to Garmin; bookmarks, stack, schedule to Peloton | Preview, confirm, read back, undo. After the reads are solid |

### C · Records (your item 6)
| # | Module | Owns | Notes |
|---|---|---|---|
| C1 | Profile | Who the athlete is, preferences, equipment, constraints | v1's was one 159 KB document; split it into typed records |
| C2 | Thresholds | Max HR, aerobic threshold, baselines, targets | Dated rows with source and reason. **Analytics depends on this** |
| C3 | Health | Injuries and their history, labs, body scans, supplements, contacts | Clinician instructions kept separate from coach opinion |
| C4 | Goals | Goals, races, priorities, status | |
| C5 | Plan | Blocks, weeks, slots, planned workouts, amendments, verdicts | The original plan stays visible after changes |
| C6 | Training log | Strength and physio sets, reps, effort, holds | Matched to an activity by identity, never by date alone |
| C7 | Exercise catalog | Exercises, cues, dose types, Garmin names | One map; v1 had two |
| C8 | Check-ins | Feel, pain, symptoms, session grades, nutrition adherence | v1 had no structured home for most of these |
| C9 | Open loops | What is owed, by whom, by when | |
| C10 | Experiments | Hypothesis, observations, verdict | |
| C11 | Events | Illness, travel, medication: context that explains data | |
| C12 | Decisions | Standing rulings, with supersession | |
| C13 | Session notes | What was discussed and decided | Short and structured; searchable |

### D · Analytics (your item 2)
| # | Module | Owns | Notes |
|---|---|---|---|
| D1 | Derivation engine | Versions, input hashes, recompute only what changed | Also handles deleted and corrected inputs |
| D2 | Activity metrics | Zones, smoothed pace and grade, power at a given HR, pace at a given HR, running dynamics, class compliance | |
| D3 | Load and fitness | TRIMP, weekly load, ATL/CTL/TSB | Spec in [training-load.md](training-load.md) |
| D4 | Recovery trends | Sleep, HRV, resting HR, weight | |
| D5 | Strength and physio progress | History per exercise, the heaviest set over time | No streaks: see [plan.md](plan.md#what-were-leaving-out) |

### E · Rules
| # | Module | Owns | Notes |
|---|---|---|---|
| E1 | Readiness | go / caution / rest, or **unknown**, with reasons | |
| E2 | Plan matching | Which activity fulfils which slot | One activity fulfils one slot |
| E3 | Progression | Next strength and physio dose | A default for weights exists ([next-weight.md](next-weight.md)); it does not know about easy weeks yet |
| E4 | Safety gates | Checks that must pass before a session | Set per athlete; a missing check is not a pass |
| E5 | Class vetting | Peloton class against the athlete's constraints | |
| E6 | Due today | Loops, check-ins, verdicts and results that are owed | Feeds the briefing and push |
| E7 | Workout builder | Turns a planned slot into a complete session: strength and physio first, then structured runs and Peloton stacks | See below |

Every rule returns its result, reasons, the data it used and how fresh that was.

**Workout builder.** Claude chooses the intent and the exercises; the code does the rest:
1. Starts from a template or the last similar session.
2. Fills in sets, reps and weight from progression (E3), using the exercise catalog (C7).
3. Checks it against injuries, equipment, readiness and the week's plan, and says what fails and why.
4. Saves it as a planned workout (C5). Any weight that differs from the progression needs a stated reason.

The session is then logged against that plan (C6), which sets the next progression. Sending it to the watch is B6.

### F · Documents and knowledge (your items 3 and 4)
| # | Module | Owns | Notes |
|---|---|---|---|
| F1 | Documents | Originals (PDF, image, Word), hash, type, date, extracted text | The original stays the source of truth |
| F2 | Extraction review | Proposed records waiting for confirmation | See below |
| F3 | Knowledge base | Papers, articles, transcripts: source, summary, sections, citation | Personal records and published evidence stay separate |
| F4 | Search | Search over knowledge, notes and documents | Replaced or deleted text must disappear from results |

**Where Claude fits in.** Reading a scan or summarising a paper needs a model, and the core has none. So the core stores the file and extracts plain text; Claude, in a normal session, reads it and submits typed values; the core validates them and holds them for the user to confirm. No API key needed, and nothing medical is recorded unchecked.

### G · Surfaces
| # | Module | Owns | Notes |
|---|---|---|---|
| G1 | Queries and commands | The one typed layer every surface calls | Rules live below this, never in a surface |
| G2 | Briefing | Compact "where things stand" for opening a session | Replaces v1's ~45k-token boot file |
| G3 | CLI | Everything, scriptable | Same conventions as spinstack |
| G4 | MCP server | A small set of tools for Claude | v2 had 73 tools; tool definitions cost tokens too |
| G5 | Push notifications (your item 5) | Morning plan, due items, sync failures | Deduplicated, quiet hours, **no health details in the message** |
| G6 | Laptop pages | Sessions, exercises with charts, plans | Read only, drawn by `fitcoach serve` ([serve.md](serve.md)) |
| G7 | Coaching skill | Persona and workflows: daily check-in, weekly review, save notes | The only part that is prompt, not code |
| G8 | iPhone app | Logging strength and physio, offline | [ADR-0006](adr/0006-iphone-app.md), [iphone.md](iphone.md) |

## Build order

See [plan.md](plan.md#build-order).

## How it is tested

- **Recorded, scrubbed responses** for each source, including broken and partial ones. No test needs an account.
- **Synthetic athlete:** generated data for demos and end-to-end tests, so no real health data enters the repo.
- **Worked examples** from published sources for every formula that has one.
- **Property tests:** syncing twice changes nothing; rebuilding from raw gives the same result; order of arrival does not matter.
- **The audit's failure cases** as the first rule tests: missing night, failed gate, replaced session, retracted note, retried write.
- **Size tests:** each MCP answer is measured against the synthetic athlete, with a limit.
- **Private comparison with v1 and v2** on real data, run locally and never committed.

## To decide

| # | Question | Leaning |
|---|---|---|
| 1 | Samples: Parquet and DuckDB, or SQLite only? | Decide with a small benchmark. One file and no C++ dependency is worth a lot in an installable app |
| 2 | Search: embeddings, or SQLite full-text search? | Full-text first. The corpus is ~400 chunks, and it avoids Qdrant and a local model server |
| 3 | Import v2's data or start fresh? | Import its raw Garmin and Peloton files, and its coaching records, into the data folder |
| 4 | Push service? | ntfy, as in v1, behind a small interface |
| 5 | Keep `user_id` on every row? | Drop it: one install is one person. This reverses a v2 rule |
| 6 | One crate or several? | A workspace with few crates: core, sources, app. Split further only when needed |
