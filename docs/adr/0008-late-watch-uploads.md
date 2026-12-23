# ADR-0008: A day is final once it was read after a later day had data

- **Status:** proposed (2026-12-23)
- **Decides:** when the sync stops asking Garmin about a day.
- **Changes:** ADR-0002 §1, which stopped asking once an answer came more than 7 days after the day. The rest of it stands.

## Context

A watch can go longer than a week without uploading, for example when its connection to the phone is lost. A sync during that time gets empty answers. After 7 days those counted as final, so the days stayed empty for good even after the watch uploaded them. The last day before the gap stayed partly filled in the same way.

## Decision

A watch uploads in order. So **once a later day has watch data, everything before it has been uploaded**, and an answer from before that moment may be incomplete.

- A day's summary, sleep, HRV, heart rate, stress and training status are asked for again, however old the day is, if the last answer came before data for any later day was first seen. The monthly lists follow the same rule.
- One answer after that is enough. The waiting times and the 7 days of ADR-0002 still apply too, for data Garmin itself changes.
- When data was first seen comes from the raw store, so there is still no separate bookmark.

## Consequences

- A gap of any length fills in at the first sync after the watch uploads, even if that sync is stopped and started again.
- In normal use, each day is asked for once more after the next day has data. That costs about six reads a day.
- History already fetched newest first is not asked for again.
- It relies on the order of uploads. Two watches worn in turns, one of them uploading late, could still leave days empty.
- A day without the watch is still empty. Saying when the watch last uploaded, so that a stuck watch is noticed, is a separate step.
