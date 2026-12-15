# The plan

Draft of 2026-12-14, for discussion. What makes this an effective coach, and the order to build it in. [modules.md](modules.md) is the parts list; this document decides which parts matter and when.

## The idea

**Build a coach around a loop, not around data.** Everything in the app exists to run this loop, and to keep it running when life gets in the way:

```
      ┌──────────────────────────────────────────────────────┐
      ▼                                                      │
    Aim ──► Plan ──► Today ──► Do ──► How did it go? ──► Adapt and learn
  goals,    this     one       the    effort, pain,      next week, and
  limits    week     session   work   what was done      what works for you
```

A module earns its place by making one of these steps better. If it doesn't, it waits.

## What the earlier versions taught

| Seen | Lesson |
|---|---|
| When life was normal, the detailed plan was followed almost completely | Structure and continuity work. Keep them |
| When training was interrupted, completion collapsed while plan changes and bookkeeping multiplied | The plan needs an easy way to shrink, pause and restart |
| Resting for a good reason was marked as a failure if it wasn't reported in time | Never grade the athlete. Record what happened |
| When the athlete went quiet, so did the coach | The coach has to notice silence and reach out |
| Coaching needed a laptop, a sync command and a weekly ritual. Skipping the ritual meant no plan | The daily loop must run by itself, on the phone |
| v2 built 58 tables and 73 tools and never coached anyone | Complete one thin loop first, then thicken it |

## What the evidence supports

- **Tracking plus goals, feedback and review works better than other approaches.** In a [meta-regression of 122 evaluations](https://pubmed.ncbi.nlm.nih.gov/19916637/), self-monitoring combined with at least one of these had an effect of 0.42, against 0.26 for the rest. That combination is the loop above.
- **How you feel is at least as informative as what the watch says.** A [review of 56 studies](https://pubmed.ncbi.nlm.nih.gov/26423706/) found self-reports often reflected training response more sensitively and consistently than common objective measures.
- **Effort × duration is a usable load measure.** [Session RPE](https://www.ncbi.nlm.nih.gov/pmc/articles/PMC5673663/) has been checked across many sports. It also covers strength work and sessions without heart rate, which a heart-rate formula can't.
- **Popular rules are weaker than they sound.** The 10% rule did not reduce injuries in a [trial of 532 novice runners](https://pubmed.ncbi.nlm.nih.gov/17940147/). Rules like it are defaults the athlete can change, not safety guarantees.

## Six design decisions

### 1. The athlete is always in one mode
| Mode | When | What the week expects |
|---|---|---|
| **Building** | Normal training | Key sessions, plus extras |
| **Holding** | Busy, travelling, tired | Only the minimum |
| **Paused** | Ill, injured, away | Nothing. Nothing is missed, nothing is owed |
| **Returning** | Coming back after a break | A short ramp, where each step depends on how the last one felt |

One tap changes mode. The coach can suggest a change; the athlete decides. Restarting never resumes the old plan where it stopped.

### 2. A week is a few key sessions and a floor
- **Key sessions:** the two or three that matter most this week, and why.
- **Floor:** the least that still makes it a good week.
- **Extras:** welcome, never owed.

Each key session is planned with **three versions: full, short and minimum**. On a bad day the code can offer the short one at once, without a model. A missed session is moved or dropped, and never becomes debt.

### 3. One session, one record
What was planned, what the watch recorded, the sets lifted and how it felt all belong to the same session. v1 and v2 spread these over several files or tables and spent much of their logic matching them up.

### 4. The coach reaches out
- **Morning:** today's session, in one line.
- **After a session:** two taps, for effort and pain.
- **After a few quiet days:** "Busy, ill, away, or fine?" One tap answers it and sets the mode.
- **If it stays quiet:** less often, not more. No guilt, no streaks lost.

All of this is plain code and costs no tokens.

### 5. Limits have an owner
| Source | Strength |
|---|---|
| Clinician's instruction | Hard limit. Kept word for word, with a review date |
| Athlete's own rule or preference | Followed until the athlete changes it |
| General training guidance | A default, with its evidence. Can be overridden |
| Coach's theory about the athlete | Labelled as a theory |

The coach answers "what does this mean for training?" and "is it time to call someone?" It does not diagnose. Missing information means "unknown", never "fine".

### 6. It learns what works for this person
Advice that matters is saved with what it was expected to do, and later with what happened. Reviews turn these into short **findings**, each with its evidence and how sure we are: "two lifts a week hold up when done straight after a run". Findings shape the next plan, and can be overturned.

This is what a generic app or a fresh chat can't offer, so it's the long-term value of the project.

## Who does what

| | Code | Claude | Athlete |
|---|---|---|---|
| **Daily** | Syncs, picks today's version, sends it, records the answer | Nothing, unless asked | Trains, two taps |
| **Weekly, ~10 min** | Prepares the facts, checks the new plan against limits | Discusses the week, proposes the next one | Decides |
| **Every 4–6 weeks** | Shows progress towards goals | Reviews what worked, proposes the next block | Decides |
| **Any time** | Answers with facts | Talks through questions, symptoms, research, changes | Asks |

Claude is used where judgement helps, a few conversations a week, which suits a subscription with limits. If Claude isn't available, the daily loop still runs.

## Nine concepts, not dozens of tables

| Concept | Holds |
|---|---|
| **Athlete** | Profile, equipment, limits, dated thresholds, current mode |
| **Goal** | Outcome, why it matters, priority, date, how progress is measured |
| **Plan** | Season, block and week, each a few lines |
| **Session** | Planned, done and felt, in one record |
| **Daily state** | Sleep, HRV, resting HR, weight, morning check-in, with coverage |
| **Timeline** | Illness, injury, medication, travel, appointments, decisions |
| **Follow-up** | One thing owed, by whom, by when. Expires or is dropped if it stops mattering |
| **Finding** | What works for this person, with evidence. Replaces experiments and most rulings |
| **Library** | Documents and knowledge, with sources |

## Build order

Each phase is a coach that can be used, and is used for two weeks before the next one starts.

### Phase 0 · Agree on paper
The nine concepts in detail, the ten scenarios below written as tests, and two short experiments: how the phone reaches the app safely, and how workout samples are stored.

### Phase 1 · The thin loop
Garmin and Peloton sync: workouts from both, and wellness from Garmin. Athlete, goals and modes. A week with key sessions and a floor. A small phone page for today and check-ins. Morning, after-session and quiet-days messages. Claude connected, for planning the week and questions.

Peloton belongs here because its rides may not exist in Garmin. Without them the coach would miss real training, get the week wrong, and ask why the athlete has gone quiet. Two sources from the start also keep the session model from being shaped around one.

**Done when:** it runs two weeks without a laptop ritual, and pausing and returning both work.

### Phase 2 · Strength
Exercise catalog, workout builder, set logging on the phone, progression, physio.

**Done when:** strength is planned, logged and progressed without Claude doing arithmetic. **v1 can be retired here.**

### Phase 3 · Deeper analysis
Peloton class checks, targets and per-second analysis. Heart-rate load next to effort-based load. Fitness and recovery trends. Progress towards each goal.

**Done when:** the block review can say, with evidence, whether training is working.

### Phase 4 · Learning and library
Findings. Document upload with confirmation. Knowledge base and search.

**Done when:** a new plan cites findings about the athlete, not just general advice.

### Phase 5 · Reach
Sending workouts to the watch and classes to Peloton. Full dashboard. Claude's phone app as a surface. Installer and guide for other people.

Reliability is built in from phase 1: immutable raw data, safe retries, honest gaps, backup, and tests that need no account. Thin means fewer features, not weaker ones.

## Ten scenarios it must handle

These are written first, as end-to-end tests on a synthetic athlete.

1. **Normal week:** the plan is clear, and little is asked.
2. **Bad night, feels fine:** the session goes ahead, perhaps shorter, with the reason.
3. **Good numbers, feels awful:** the athlete's report wins.
4. **Watch not worn:** still useful. Asks, and doesn't invent.
5. **Ill midweek:** one tap. The week empties and nothing is marked missed.
6. **Goes quiet:** one gentle question after a few days, then fewer.
7. **Back after three weeks:** a ramp, not the old plan.
8. **New or worsening pain:** checks the limits, changes the session, says when to call someone.
9. **Sync breaks:** says so, and carries on with what it knows.
10. **Goals compete:** names the trade-off and asks, instead of quietly picking.

## How we'll know it works

| Question | Measure |
|---|---|
| Is training consistent? | Weeks at or above the floor, outside pauses. **The main number** |
| Does it survive disruption? | Days from a break ending to the first session back |
| Is it helping? | Progress on each goal's own measure |
| Is it light? | About a minute a day, ten a week, within a Pro plan |
| Is the advice good? | How often it was followed, and how that turned out |

## What we're leaving out

- Compliance verdicts, grades and streaks.
- A single readiness score that looks more certain than it is.
- A built-in model, agent loop or router.
- Diagnosis, or managing medical care beyond what training needs.
- A native desktop app.

## Risks

| Risk | Response |
|---|---|
| Garmin's or Peloton's private API breaks | Check-ins keep the loop running without it; sync health is always visible |
| Messages become nagging | A daily limit, quiet hours, and backing off when ignored |
| Return ramps and limits are guesses | Each rule lists its source and how strong it is; the athlete can change it |
| The phone can't reach a home computer safely | Settled in phase 0, before anything depends on it |
| Scope grows again | No module is built before the loop needs it |
