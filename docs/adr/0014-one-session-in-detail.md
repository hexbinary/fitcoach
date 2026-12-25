# ADR-0014: One session in detail, and trends at the same effort

- **Status:** proposed (2026-12-25)
- **Decides:** how fitcoach looks inside a session, compares sessions at the same heart rate, and keeps the athlete's own limits, before Claude's first tools.
- **Builds on:** ADR-0003 (samples are read one activity at a time), ADR-0004 (entered data), ADR-0009 (worked out when asked, no verdicts).

## Context

A review of an earlier coach's conversations showed which numbers it had to work out by hand, with a new script each time. The most common were about **the inside of one session**: intervals, walk breaks, time above a heart-rate limit, whether the second half was harder, a Peloton ride against its class. Next came **progress at the same effort**, then 7-day weight and steps. fitcoach has the data for all of them and answered none. Without these tools Claude would improvise the same scripts, or guess.

## Decision

### 1. Four commands, worked out when asked
| Command | Answers |
|---|---|
| `fitcoach session` | One session in detail: the newest, or by id, day or sport |
| `fitcoach effort` | Pace or power at the same heart rate, session by session |
| `fitcoach body` | Weight and steps as 7-day averages, with the number of days in each |
| `fitcoach threshold` | The athlete's limits, each with a date and a source |

`weeks` also gives Garmin's moving time. Nothing calculated is stored. Every answer has a tested size limit, and says how many rows it left out.

### 2. Samples come from the original files
- **Garmin:** the activity's FIT file, with a small reader of our own. We need about a dozen numbers from three kinds of message; a library would bring far more, and one that was tried failed on good files.
- **Peloton:** the workout's performance graph.
- **Both:** the watch's samples, with the bike's power, cadence and resistance added by time.

**A sample counts for the time until the next one**, up to 30 seconds and never across a pause. Some recordings have a sample each second, others up to ten seconds apart, so counting samples would be wrong.

### 3. What `session` tells
- **Heart rate:** minutes below, in and above a range, the longest stretch above it, and how much of the session has a heart rate at all.
- **Thirds:** the first, second and last third side by side, with climbing, because a hill looks like fatigue. For runs and rides also how much pace or power per heartbeat changed.
- **Running and walking,** told apart by cadence: 140 steps a minute or more is running. Speed can't do it: a slow jog can be slower than a fast walk. Stretches under 15 seconds join the one before.
- **Laps,** with the workout step's kind if there was one.
- **Running form,** only from the parts that were run.
- **The Peloton class:** share of time in the class's cadence and resistance ranges, and each block with what was done. Class times start with a lead-in, usually 60 seconds, that is taken off. The shares then match Peloton's own, except for a ride that stopped early: ours are of the time ridden. Power-zone targets are not compared, and the answer says so.

### 4. Same effort, and whether it can be compared
`effort` takes the seconds with a heart rate in the range, and gives the average pace (run, walk) or power (ride) in them. Runs count only flat ground, within 3%, unless indoors.

A session is **comparable** with 5 minutes or more in the range, and at least a tenth of the session. On foot, the stretches must also average a minute or more, which leaves out runs mixed with walking. Others are shown and marked, and left out of the medians. The answer has the median of the last 28 days and of the 28 before, each from at least 3 sessions, otherwise unknown. For runs it gives the share that was run, not walked.

These rules come from the earlier coach. They are defaults, not research.

### 5. Limits are entered, dated, and have a source
- **Names:** `easy_hr` (a range), `max_hr`, `aerobic_hr`, `lactate_hr`, `ftp_w`, for all sports or one.
- **Each has** the day it holds from, what it rests on (`test`, `clinician`, `estimate`, `device` or `choice`), and a source in words.
- **A new value never changes an old one.** A session is read with the limits of its own day; one for the sport goes before a general one.
- **`session` and `effort` use `easy_hr`** when no range is given. Without one, `session` leaves that part out and `effort` asks for a range. Nothing is taken from the watch's settings.

### 6. Moving time is Garmin's, and labelled so
It leaves out lifts and breaks, but also slow climbing. So `weeks` shows it next to the recorded time and never in place of it.

## Alternatives

| Option | Why not |
|---|---|
| Give Claude the samples | Tens of thousands of numbers a session, and arithmetic is what models do badly |
| Store samples in tables | Millions of rows for questions about one session at a time |
| Garmin's zones and scores | They rest on device settings the athlete may never have checked |
| Wait until Claude's first tools show the need | The earlier coach's conversations already show it |

## Consequences
- Dated thresholds move here from step B3c. Load and zones stay there.
- Samples from other makers need their own reader.
- Positions, Body Battery and other scale values are still left out.
