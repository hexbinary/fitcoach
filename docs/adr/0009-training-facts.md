# ADR-0009: Weeks, gaps and recovery are worked out when asked

- **Status:** accepted (2026-12-23)
- **Decides:** how weekly totals, breaks in training and recovery are calculated, and that they are not stored.

## Context

The clean records (ADR-0003) say what happened, one session and one day at a time. The replay, the weekly review and Claude's tools need what it adds up to. Three questions come first, because they need no max heart rate, threshold or load formula:

- How much training was there each week?
- When did it stop, for how long, and how did it start again?
- Are sleep, HRV and resting heart rate usual for this athlete?

The hard part is not the arithmetic. It is telling "did not train" from "we don't know".

## Decision

### 1. Worked out when asked, not stored
Pure functions in `crates/core` take the clean records and today's date. A few thousand rows are quick to go through, so there is no table, no version and nothing that can be out of date. `RULES` stays as it is.

### 2. Every answer says how far it can be trusted
- **`known_through`:** the last day anything is known about: today, or the day a source's list of activities was last read if that is earlier. With two sources, the one read longest ago decides. Nothing after it is counted as "no training". If the last sync of a source did not finish, the answer says so.
- **`watch_days`:** on how many of the days a watch recorded anything. No session on a day with watch data means none was recorded. On a day without, it is unknown.
- Sessions without a time, or with a doubtful one, count as sessions. Their minutes are unknown, and the answer says how many there are.
- Values with an `issue` are left out of recovery. Sessions flagged as possible duplicates are counted, and the answer says how many there are.

### 3. A week is Monday to Sunday
Sessions and minutes by sport, and in total. A session belongs to the day it started, where the athlete was. Minutes are `duration_s`. A week without training is listed with zero, not skipped. A week is complete once `known_through` is past its Sunday. Weeks wholly after it are left out, unless something was logged in them.

### 4. A gap is 7 or more full days in a row without training
- **7 days is only where the list starts.** It is not a claim that fitness is lost: [measurable losses are reported from two to four weeks](https://pubmed.ncbi.nlm.nih.gov/2692122/). The length is always given, and `--min-days` changes it.
- **Walks, yoga, stretching and physio do not end a gap.** They are counted inside it. Everything else ends it. A session logged as physio is physio, also when the watch called it strength.
- **For one sport too:** `--sport run` finds the weeks without running while other training went on.
- **No cause is given.** The records can't tell illness from a holiday.
- A gap that is still open says so. The time before the first session ever is not a gap.

### 5. A return is shown next to what came before
For each gap: sessions and minutes in the 28 days before it, as a weekly average, and in each of the four 7-day blocks from the first session back. A block that has not ended is unknown. So is "before", when the history does not go back 28 days. Nothing says whether the return was too fast.

### 6. Recovery is the last 7 nights next to the 60 before them
For sleep, HRV and resting heart rate, each by itself:

| Value | What | Needs |
|---|---|---|
| Latest | The newest night, with its date | |
| Recent | Median of the last 7 nights | 3 nights: [the least found to be valid for HRV](https://pubmed.ncbi.nlm.nih.gov/24334285/), in trained triathletes |
| Usual | Median of the 60 nights before those, and the range the middle 80% fell in | 30 nights. [40 to 60 days](https://www.hrv4training.com/blog2/the-big-picture) is common for HRV |

With fewer nights the value is unknown, and the number of nights is given either way. The two periods don't overlap, so a bad week can't hide in its own baseline.

The same rules for sleep and resting heart rate are our choice: no source was found for them. All these numbers are defaults.

**There is no label such as "low" or "ready".** Which difference matters is for the coaching method (L2) to decide.

### 7. Three commands
| Command | Answers | Unless asked otherwise |
|---|---|---|
| `fitcoach weeks` | §3 | 8 weeks, newest first |
| `fitcoach gaps` | §4 and §5 | 10 gaps, newest first |
| `fitcoach recovery` | §6 | The latest nights |

All take `--date` to look as of an earlier day. Rounded, with units in the names and a tested size, like the other lists. Claude's tools (B5) will use the same functions.

## Alternatives

| Option | Why not |
|---|---|
| Store them as tables | Needs versions and rebuilds to save milliseconds. v2 did this |
| Count a gap from 14 days | Hides the shorter stops, which the replay needs in order to say which ones matter |
| Any activity ends a gap | One walk would split a month off into two short gaps |
| Compare with the usual by mean and standard deviation | One bad night moves both. Medians hold up better |
| A 28-day baseline | A few poor weeks soon become the usual |
| Do load and zones at the same time | They need confirmed thresholds, and nothing uses them yet |

## Consequences
- Thresholds, zones and load become their own step, with their own ADR.
- A light week is not a gap. It shows in `weeks`.
- After a long illness or without the watch, the usual changes or is unknown for up to two months.
- A new watch can measure differently, which looks like a change in the athlete. This does not detect it.
- Looking at an earlier day uses all that is known now, late uploads included, not what was known then.
