# Building without Strava

Research of 2026-12-14. Question: can the coach do everything it does today with Garmin and Peloton as the only activity sources?

**Answer: yes.** Almost nothing in use is lost. Two parts get simpler. The two real gaps (training load, and three Strava-computed stream fields) can be filled with our own derivations.

## Where the activities come from

Checked against one athlete's activity history, classified by recording device:

| Origin | Covered without Strava? |
|---|---|
| Garmin watch (most activities) | Yes. connectstack: `activities_between`, `activity_details`, `original_file` (FIT), `exercise_sets` |
| Peloton | Yes. spinstack: `workouts`, `workout`, `performance_graph`. Peloton's API has the full history |
| Strava phone app, Apple, manual entries | **No.** These exist only in Strava |

Users with Strava-only activities can drop them or import them once from Strava's account-archive export. That export is the user's own data download, not API use, so it appears to sit outside the API agreement. Confirm before building on it.

**Peloton rides may exist nowhere else.** If the watch isn't started on the bike, Garmin has no record of the ride. Without Peloton sync the coach would not know it happened.

**Double recording** happens if the watch does run during a ride. An overlapping Garmin indoor ride and Peloton workout are merged or flagged, never counted twice.

## What Strava does today and what replaces it

### 1. Triggering ingest
fitcoach-v2 treats a Strava activity as the event that starts everything (v2 ADR-0002): a webhook fires, then Garmin and Peloton are matched back to it (start time ±5 s and fallback tiers, v2 ADR-0004).

Without Strava: poll Garmin's activity list and Peloton's workout list. Garmin has no webhook for individual users (that needs its partner programme), so poll gently, every 15 to 30 minutes. The matching tiers disappear entirely. Identity becomes `garmin:<id>` and `peloton:<uuid>`.

### 2. Streams
The Garmin FIT file and Peloton's `performance_graph` carry the raw samples: HR, power, cadence, speed, altitude, position. Three fields Strava computes itself must be derived:

| Strava field | Used for | Replacement |
|---|---|---|
| `grade_smooth` | `pace_at_130` (flat-ground filter) | Derive from altitude and distance, smoothed |
| `velocity_smooth` | pace metrics | FIT `enhanced_speed`, smoothed |
| `moving` | moving time, pace | Speed threshold (v2 uses 0.5 m/s) |

Expect small drift against v1's `pace_at_130` and `watts_at_z2` history. Parity needs a tolerance, not an exact match.

### 3. Training load: the one real loss
`suffer_score` is Strava's proprietary Relative Effort. In v2 it drives weekly load and the whole fitness model (CTL/ATL/TSB over daily suffer score).

No coaching rule reads an absolute suffer-score value: rules read week-on-week change and the fitness trend. A replacement only needs to be consistent and well founded. See [training-load.md](training-load.md).

### 4. Strength enrichment gets simpler
v1 and v2 write the logged sets into the Garmin activity, then build an enriched FIT and upload it to Strava as a replacement. That upload is blocked until the watch's original is deleted by hand, so there is a wait state and a push notification. Without Strava, only the Garmin write remains (connectstack `set_exercise_sets`).

### 5. Smaller losses
- Edits made in Strava (titles, descriptions, sport-type fixes, crops) aren't in Garmin. With no crops, a ski day includes the lift queue.
- Strava's elevation correction, segments and kudos. None feed a coaching rule.

## Risks and open questions
- **Garmin becomes the single path for most activities.** Its API is unofficial. With Strava gone there's no buffer: a Garmin outage means no new runs, not just no extra detail. Fixture tests on the adapter matter more.
- **Do Peloton rides reach Garmin Connect** through some users' sync? If so, the overlap rule has to catch them.
