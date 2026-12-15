# ADR-0002: One resumable sync fills the raw store

- **Status:** accepted (2026-12-15)
- **Decides:** how Garmin and Peloton data gets into the raw store, the first time and after.

## Context

The store should be filled from the sources themselves. Importing v2's files stays possible, but is a shortcut only a v2 user has. Garmin has years of daily data, mostly served one day at a time. It also blocks accounts that log in too often, so the sync must be careful with both requests and logins.

Read-only checks against a real account, and v2's saved answers, showed:
- **Where history starts can be found.** Garmin lists the day each device was registered, and gives weekly step totals for a year in one request. Both activity lists can be read to their end.
- **Some daily data is served by the month or more:** body battery (a month works, three are refused), HRV summaries, training readiness, VO2 max and weigh-ins.
- **The daily summary says what else a day has.** Days it marks as having no wellness data had nothing else of use, and days without sleep or heart rate in the summary never had the detail either. Stress could not be predicted this way.

## Decision

### 1. The first sync and the hourly one are the same
`fitcoach sync` works out what is missing **from the raw store**. There is no separate bookmark to disagree with it. It can stop at any moment, and the next one carries on.

| Data | Asked for again |
|---|---|
| Never fetched | Always |
| Today and yesterday | After 10 minutes |
| Up to 7 days old | After 12 hours: a watch can sync late, an activity can be edited |
| Older | Once after it has settled, then never |

It goes from the newest month to the oldest, so recent data is usable first.

### 2. It uses the logins the `connectstack` and `spinstack` commands keep
- A person logs in once with each command. Their stores are made to be shared between programs.
- fitcoach never reads the remembered password, so **it cannot log in**. When a session ends it says which command a person should run.
- The app identifiers stay in those commands' settings and never enter this repository.

### 3. The start is found, not asked for
- **Daily data:** from the day the oldest device was registered. Then it looks further back, a year at a time, until three years in a row have no steps. That finds a watch since removed from the account.
- **Activities and workouts:** the list is read to its end once. After that, until a page holds only known ones.
- `--since` limits a sync. It does not change what a later one finds.

### 4. It asks only for what can exist
- By the month where Garmin allows it, under kinds ending in `_month`.
- By the day for the rest, and only when the daily summary says there can be something. A summary without the field at all counts as "maybe", so we ask.
- The FIT file is the record of an activity. Garmin's own samples are fetched only when there is none.
- A Peloton class is fetched once, however often it was taken.

### 5. It stops rather than pushes
- **Asked to slow down, or a login is needed:** it stops at once.
- **One failure:** reported, and asked for again next time. **Five in a row:** it stops.
- "Not found" is an answer, and is stored as one (ADR-0001 §5).
- Two syncs of one source never run at the same time. The last result is kept for `status`.

### 6. Peloton's profile is never fetched
Its answer can hold tokens for other services, and the raw store never deletes anything.

## Alternatives

| Option | Why not |
|---|---|
| Ask for a start date | People don't know it, and the sources do |
| Run the two commands as programs | No pacing between runs, and they don't cover what is served by the month |
| A login of fitcoach's own | One more place for secrets, and more logins on an account that can be blocked for them |
| Keep a bookmark of the last day synced | Hides gaps: a day that failed behind it is never looked at again |

## Consequences
- The first Garmin sync takes hours, and later ones seconds to minutes.
- It relies on the settings files of two sibling projects. A change to those needs a change here.
- An activity edited more than a week later keeps its old version here.
- Data from a removed device is missed if more than three empty years separate it from the rest.
