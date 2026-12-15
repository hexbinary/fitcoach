# Storage in fitcoach-v2 (starting point)

Snapshot of 2026-12-14, from fitcoach-v2's `docs/architecture.md`, `docs/schema.md`, ADR-0006, ADR-0007, and the migrations. It describes what exists so the Rust design starts from something concrete. The last section lists what to keep, change or drop.

## Shape

```
connectors ─► landing zone (raw, immutable) ─► loaders ─► SQLite rows + Parquet samples ─► derivations ─► tools ─► agent
                zstd JSON files                            ▲                                  │
                                                           └──────── DuckDB reads both ◄───────┘
Qdrant (separate service): knowledge base and session-notes embeddings
macOS Keychain: one key, which encrypts the credentials table
```

Four places hold data and one engine queries them:

| Layer | Technology | Path | Role |
|---|---|---|---|
| 1 · Landing zone | zstd-compressed JSON files | `data/landing/` | Every raw API response, written once, never edited or deleted |
| 2 · Row store | SQLite, WAL mode | `data/fitcoach.sqlite` | All normalised and derived state the tools read and write |
| 3 · Samples | Parquet, one file per activity | `data/samples/<user>/<activity_id>.parquet` | Time series for each activity |
| Vectors | Qdrant | external service | Knowledge-base and session-note embeddings |
| Query engine | DuckDB | none (in-process) | Reads the Parquet files and attaches SQLite; each derived metric is one SQL query over all history |

## The rules that shaped it

From v2's binding design rules, the ones that are about storage:
- **Raw is immutable (rule 5).** Landing payloads are never edited; everything else can be rebuilt from them.
- **Derive at write time, not read time (rule 3).** Metrics, progression, compliance and the athlete card are computed when data lands, then stored with a version. Reads are lookups.
- **One activity, one identity (rule 6).** Every source's view of one session maps to one `activity_identity` row; double counting is a constraint violation.
- **Canonical numbers are versioned rows (rule 7).** A threshold change is a new row with `valid_from`, never an edit.
- **`user_id` on every row (rule 8).**
- **Secrets never touch the repo or the data tree (rule 9).**

## Layer 1 · Landing zone

```
data/landing/<source>/<endpoint>/<external_id>/<fetched_at>.json.zst
e.g. data/landing/garmin/activity_details/<id>/2026-01-01T00-00-00.000Z.json.zst
```

- `endpoint` is a logical name, not a URL (`activity`, `activity_details`, `performance_graph`, `sleep`, …).
- `external_id` is the source's own id, or `self` for account-level data, or `page-<n>` for list pages.
- `fetched_at` is UTC with milliseconds, made safe for file names.
- Payload is the unmodified response body at zstd level 9. Files are created with `O_EXCL`: a re-fetch is a new file, never an overwrite.
- Our own **writes are landed too** (request and response): `garmin/write_exercise_sets`, `peloton/write_stack`, `peloton/write_schedule`, `peloton/write_favorite`, and the raw logger document for each strength session.
- **`landing_index`** (SQLite) mirrors the tree, so loaders find the latest payload without walking directories:
  `landing_index(user_id, source, endpoint, external_id, fetched_at, path, bytes, sha256)`, primary key on all but the last three.

Endpoints landed today:
- **Garmin:** `activity`, `activity_details`, `activity_splits`, `activity_fit` (original FIT), `exercise_sets`, `sleep`, `heart_rate` (daily series), `training_readiness`, `hr_zones`, `device_settings`, plus writes.
- **Peloton:** `workout`, `workout_list`, `performance_graph`, `ride_details`, `me`, `user_stack`, `user_schedule`, plus writes.
- **Strava:** `activity`, `streams`, `activity_list`, `athlete`, `athlete_stats`, `athlete_zones`, `webhook_event`. Not carried forward (see [strava-terms.md](strava-terms.md)).

Why it matters: any metric can be recomputed over full history when its definition changes, with no API calls. Bumping a loader version and re-running rebuilds every row from here.

## Layer 2 · Row store (SQLite)

SQLite in WAL mode; the plan was Postgres later, swapping only this layer. Schema by numbered SQL migrations (`0001_strava_slice.sql` to `0014_coach_sessions.sql`, tracked in `schema_migrations`).

Tables by area:

| Area | Tables |
|---|---|
| Platform | `users`, `credentials` (encrypted), `connector_state` (cursor, quota and health per source), `landing_index`, `write_audit`, `admin_notices`, `schema_migrations` |
| Activities | `activities`, `activity_identity`, `laps`, `garmin_activities`, `garmin_laps`, `webhook_events`, `webhook_subscriptions` |
| Peloton | `peloton_workouts`, `peloton_rides` (classes, with vetting stamps), `peloton_instructors`, `peloton_planned`, `peloton_planned_rides`, `peloton_profile_observations` |
| Wellness and physiology | `wellness_days` (one row per wake date with sleep, HRV, body battery, steps, resting HR, stress, weight), `physiology` (VO2max, lactate threshold HR as Garmin reports them) |
| Strength and physio | `strength_sessions` (with the enrichment state machine), `strength_session_exercises`, `strength_sets`, `exercise_catalog`, `planned_workouts`, `planned_exercises` |
| Plan | `blocks`, `block_weeks`, `block_annotations`, `weeks`, `slots`, `slot_verdict_events`, `amendments` |
| Coaching state | `canonical_values` (append-only with `valid_from` / `valid_to`), `goals`, `experiments`, `experiment_observations`, `loops`, `loop_events`, `events`, `decisions` (with `supersedes`), `checkins`, `assessments` |
| Medical | `athlete_profile`, `injuries`, `injury_events`, `medical_documents`, `dexa_scans`, `lab_results`, `supplements`, `contacts` |
| Derived | `derived`, `derivation_runs` |
| Agent | `session_notes`, `knowledge_sources`, `reads` (cached analysis outputs), `token_ledger`, `coach_sessions`, `coach_turns` |

### Credentials
`credentials(user_id, source, kind, ciphertext, expires_at, updated_at)`. `kind` is `oauth`, `di_oauth`, `password` or `client`. Encrypted with Fernet. The key is the **only** macOS Keychain item (`fitcoach/credentials.key`). 1Password is where the values are kept by hand; the service never calls it at runtime. A `SecretStore` protocol keeps the key's home swappable.

### Derived metrics and versioning (ADR-0006)
- Every derived row carries a **`definition_version`** (an integer for each family: activity, weekly, fitness, wellness) and an **`inputs_hash`** (sha256 prefix over the canonical values it read plus every other input).
- A row is current when both match. `derive run` skips current rows; `--force` ignores the check.
- **Canonical values resolve by date:** `canonical.get(key, on_date)` returns the row valid on that day. A threshold change applies forward unless explicitly backdated, and it recomputes only the rows whose resolved value changed.
- **Hashes cover their full scope:** a week hashes every activity in it and in the previous week; fitness-load days use a chained hash (a change on day X invalidates X and everything after).
- **Triggers recompute only the affected keys:** an activity, its week and the next, fitness from that day.
- Every run leaves a `derivation_runs` row.

## Layer 3 · Samples (Parquet)

One file per activity: `data/samples/<user>/<activity_id>.parquet`, today keyed `strava:<id>`. Rows are keyed on `t`, elapsed seconds (sparse, as the source sends them; making them dense per second is a derivation, not storage).

| Group | Columns |
|---|---|
| Base (from Strava streams) | `t`, `distance_m`, `lat`, `lng`, `altitude_m`, `speed_mps` (Strava `velocity_smooth`), `hr`, `cadence`, `watts`, `temp_c`, `moving` (Strava), `grade_pct` (Strava `grade_smooth`) |
| Garmin running dynamics | `gct_ms`, `gcb_left_pct`, `vo_cm`, `vr_pct`, `stride_cm`, `garmin_cadence` (joined by absolute time) |
| Peloton | `peloton_output_w`, `peloton_cadence_rpm`, `peloton_resistance_pct`, `peloton_hr`, `target_cadence_lo/hi`, `target_resistance_lo/hi`, segment name (joined on the shared start) |

- Compact column types (int16 HR, float32 speed); every column present in every file, all-null when a stream is missing.
- File metadata: `activity_id`, `stream_keys_present`, `original_size`, `loader_version`.
- Written atomically (temp file, then rename). Older files lacking newer columns are read with nulls, so a schema version never needs a bulk rewrite.

DuckDB example from v2's architecture doc:
```sql
select activity_id, avg(watts) as watts_at_z2
from read_parquet('samples/*/*.parquet')
where hr between 120 and 132 and moving
group by activity_id having count(*) >= 300;
```

## Vectors (Qdrant, ADR-0007)
- Collections `v2_fitness_coaching` (summarised videos and papers, one point per section) and `v2_session_notes` (one point per note section).
- Point ids are `uuid5(doc_id#chunk)`, so re-ingest overwrites.
- A metadata point records the embedding model and dimension; search with a different model is refused.
- Embeddings from Qwen3-Embedding-4B on a local oMLX server. When it's down, search returns `unavailable` rather than an error.

## For the Rust version

### Keep
- **The immutable landing zone** with its index. It is what makes "change a formula, recompute history" cheap. It also suits the move from Strava, since the Garmin and Peloton payloads are already landed.
- **Versioned derivations with inputs hashes** and date-resolved canonical values. The training-load replacement ([training-load.md](training-load.md)) depends on exactly this: a new definition version, recomputed over full history.
- **Landing our own writes** plus `write_audit`.
- **One encrypted credentials table with a single key outside the data tree.**
- **`user_id` everywhere.**

### Change
- **Samples are shaped around Strava.** The key (`strava:<id>`) and the base columns (`velocity_smooth`, `grade_smooth`, `moving`) come from Strava streams. Redesign around the Garmin FIT file and Peloton's graph: key by `garmin:<id>` / `peloton:<uuid>`, store raw FIT fields, and derive smoothed speed, grade and moving as versioned derivations.
- **`activity_identity`** becomes simpler: no Strava id, no matching tiers. It only guards against a Garmin and a Peloton recording of the same session.
- **The landing zone should hold the original FIT file** for every Garmin activity. It's the most complete raw source, and Garmin's JSON details are down-sampled.

### Drop
- All Strava tables and endpoints, webhooks (`webhook_events`, `webhook_subscriptions`), the Strava quota columns in `connector_state`, and the Strava replacement-upload fields on `strength_sessions`.

### Rust crates for each layer (to evaluate)
| Layer | Options |
|---|---|
| Landing | `zstd`, `serde_json`, `sha2` |
| Rows | `rusqlite` (bundled SQLite) or `sqlx`; migrations with `refinery` or embedded SQL |
| Samples | `arrow` + `parquet`; FIT decoding with `fitparser` |
| Query | `duckdb` crate (bundled), or `datafusion` (pure Rust) |
| Vectors | `qdrant-client`, or embedded: `sqlite-vec`, `lancedb` |
| Secrets | `keyring` (macOS Keychain), an AEAD cipher (e.g. `chacha20poly1305`) instead of Fernet |

### Open questions
- Keep Qdrant as a separate service, or embed vectors in SQLite (`sqlite-vec`) for a single-file install? That matters more for an open-source app.
- DuckDB (C++, bundled, mature SQL) or DataFusion (pure Rust, smaller)? Either reads Parquet; only DuckDB attaches SQLite directly.
- Migrating v2's data: import v2's landing zone (Garmin and Peloton only) and rebuild everything, or start fresh? The first is free given immutable raw payloads.
- Coaching state that has no source API (plan, decisions, injuries, medical, goals) exists only in v2's SQLite. It needs an export/import path, not a connector.
