# The plan

Draft of 2026-12-14, for discussion; strength moved earlier on 2026-12-22. What makes this an effective coach, and the order to build it in. [modules.md](modules.md) is the parts list; this document decides which parts matter and when.

## The idea

**Build a coach around a loop, not around data.** Everything in the app exists to run this loop, and to keep it running when life gets in the way:

```
      ┌──────────────────────────────────────────────────────┐
      ▼                                                      │
    Aim ──► Plan ──► Today ──► Do ──► How did it go? ──► Adapt and learn
  goals,    this     one       the    effort, pain,      next week, and
  limits    week     session   work   what was done      what works for you
```

A module earns its place by making one of these steps better, or by being needed whatever the loop turns out to look like. If it's neither, it waits.

## What the earlier versions taught

| Seen | Lesson |
|---|---|
| When life was normal, the detailed plan was followed almost completely | Structure and continuity work. Keep them |
| When training was interrupted, completion collapsed while plan changes and bookkeeping multiplied | The plan needs an easy way to shrink, pause and restart |
| Resting for a good reason was marked as a failure if it wasn't reported in time | Never grade the athlete. Record what happened |
| When the athlete went quiet, so did the coach | The coach has to notice silence and reach out |
| Coaching needed a laptop, a sync command and a weekly ritual. Skipping the ritual meant no plan | The daily loop must run by itself, on the phone |
| v2 built 58 tables and 73 tools and never coached anyone | Build foundations in small pieces, and use each one soon after it's built |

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

## Four kinds of knowledge

| Kind | Example | Where it comes from |
|---|---|---|
| **General exercise science** | How an aerobic base is built | Claude, plus research it looks up |
| **Coaching method** | How load progresses, how to return after a break, how to space strength and endurance | 20 to 30 principles written for this project. Each has its source, how strong the evidence is, and when it doesn't apply |
| **About the athlete** | Limits, goals, equipment, what worked before | Their own records |
| **Library** | Papers, articles and transcripts the athlete saved | The knowledge base |

Knowledge is used mainly when planning a week and building a session. The daily messages carry out choices already made, so they can be plain code. The method keeps advice consistent between conversations and lets anyone check why the coach said something.

## Nine concepts, not dozens of tables

A working draft. The trial decides the details of Plan, modes, Follow-up and Finding.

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

Two tracks run side by side, then meet. The build track makes what is needed however the coach ends up working. The learn track finds out what can't be decided on paper.

### What can be built now
The test: **would we need this whatever the loop looks like?** Everything on the left keeps the original data or can be rebuilt from it, so a wrong early choice is cheap to fix.

| Build now | Wait for the method and the trial |
|---|---|
| Garmin and Peloton sync | Plan and week structure |
| Raw storage | Modes and return ramps |
| Activities, wellness days, workout samples | Readiness and progression rules |
| Standard calculations | Message timing and wording |
| Documents: storage, text extraction, and a checked place for results | Which other facts are taken from each document |
| Knowledge base: add, search, cite | Findings |
| Read-only tools for Claude | Tools that change the plan |
| Exercise catalog, strength and physio logs, the logging screen | Progression beyond a labelled default |
| The server and the phone app around logging | The phone app's daily screens and messages |

### Where it stands
As of 2026-12-25. Update this with every step.

| Step | State |
|---|---|
| B1, B2, B3a, S1 | Done |
| S2 · Logging on the phone | Built. Done once a real session has been logged in the gym and joined its watch recording |
| S3 · Strength history | Built: suggested next weight, laptop pages with a chart per exercise |
| Late watch uploads | Built, outside the steps: a gap of any length fills in ([ADR-0008](adr/0008-late-watch-uploads.md)), and the pages and `status` say when watch data has stopped |
| Hourly sync | Not set up. `fitcoach sync` is run by hand |
| B3b · Training facts | Done: weeks, gaps and recovery ([ADR-0009](adr/0009-training-facts.md)) |
| B4 · Documents and knowledge base | Pieces 1 to 3 are built ([documents.md](documents.md)). Piece 4 has its public eval, and waits for the owner's documents and questions. Piece 5 is built ([ADR-0011](adr/0011-results.md)). Piece 6 is built ([ADR-0012](adr/0012-search-by-meaning.md)): 37 of the 40 private trial questions |
| B3d · One session and trends | Built ([ADR-0014](adr/0014-one-session-in-detail.md), waiting to be accepted). The athlete's own limits are still to be entered |
| B5a, B3c, B5b, L1 to L3 | Not started. L1 can start |

### Build track
Each step is small, tested, and used by an eval or the learn track before the next one grows.

**Strength comes before analytics** (2026-12-22). A watch records little of a lift: an earlier coach's watch-only months gave sets mostly without exercise or weight, and its phone logger gave complete ones. Strength is half of what this coach is for, and without logging there is no strength data for the replay or the method to use. So steps S1 to S3 come before B3b.

**Analytics is split** (2026-12-23). Weeks, gaps and recovery need no thresholds, and are enough for the replay. Documents come next, then Claude's first tools, so those can search the documents from the start. Load and zones wait until something asks for them.

**One session in detail comes before Claude's tools** (2026-12-25). It was to follow them. A review of an earlier coach's conversations showed it is what that coach most often had to work out by hand.

| Step | What | Checked by |
|---|---|---|
| **B1 · Storage and import** | Workspace, raw store, import of raw Garmin and Peloton files already downloaded | Importing twice changes nothing; every file accounted for |
| **B2 · Live sync** | Both sources, backfill, sync health. Peloton is here from the start because its rides may not exist in Garmin | Data evals |
| **B3a · Clean records** | What happened: one record per activity whatever recorded it, days, weigh-ins, doubtful values flagged ([ADR-0003](adr/0003-clean-records.md)) | Data evals; two rebuilds give the same |
| **S1 · Strength records** | The exercise catalog; strength and physio logs as original data, joined to the watch's recording by the sets' times ([ADR-0004](adr/0004-entered-data.md)); planned sessions written by a validated command | Rebuild evals; join tests, including the earlier coach's wrong-day case |
| **S2 · Logging on the phone** | `fitcoach serve` over Tailscale ([ADR-0005](adr/0005-server.md)) and the iPhone app's logging screen ([ADR-0006](adr/0006-iphone-app.md)): filled in from the plan, one tap per set, timers, drafts, works offline | Real sessions logged in the gym; a log sent twice is stored once |
| **S3 · Strength history** | History per exercise and a suggested next weight, from the earlier coach's rule, labelled as a default with its source. Laptop pages to read it | Worked examples; the replay |
| **B3b · Training facts** | What it adds up to, without thresholds: time and count by sport per week, gaps and returns, and recovery against the athlete's own usual, each with how complete it is ([ADR-0009](adr/0009-training-facts.md)) | Data evals, worked examples |
| **B4 · Documents and knowledge base** | Store, extract text, add, search, cite, with personal records and published knowledge kept apart ([ADR-0010](adr/0010-documents-and-search.md)). Its first content is saved paper and video summaries and the athlete's medical records; the coaching method joins when L2 has written it | Search evals |
| **B3d · One session and trends** | One session in detail, pace or power at the same heart rate, 7-day weight and steps, and dated limits ([ADR-0014](adr/0014-one-session-in-detail.md)) | Garmin's and Peloton's own totals; worked examples |
| **B5a · First tools for Claude** | The facts of B3b and B3d, the lists that exist and the document search of B4, read-only over MCP. Nothing else | The first coach evals |
| **B3c · Load** | Heart-rate zones and per-sample load. Only when the replay or the weekly review needs them. ATL/CTL/TSB and per-sport metrics wait until something uses them | Published worked examples |
| **B5b · The rest of the tools** | What B5a turns out to lack | Coach evals |

**B3b in pieces**, each with its command, tests and a check on real data kept private:
1. **Weeks**, with `known_through` and `watch_days`, which the others use too. Check: all weeks add up to every session and minute in the records.
2. **Gaps and returns.** Check: the breaks the athlete remembers are found, and no others are unexplained.
3. **Recovery.** Check: worked by hand for a few days, some with nights missing.

After piece 2 the replay (L1) can start.

**B4 in pieces**, each with its command and tests. Real documents stay in the data folder, and checks on them stay private:
1. **Store.** `document add`, `list` and `open`, for single files and a book in several files, with `verify`, `backup` and `forget` covering documents. Check: the same file added twice is stored once; a damaged file is found; a restored backup has every document.
2. **Text and pages.** Text from PDF, scans, Word, EPUB and Markdown, by page or chapter; `document outline`; and `document page`, a page as an image. Check: every page of the real files has text or is listed as having none; a sample is compared with the originals by eye; generated files, one of them a scan, do the same in public.
3. **Search and cite.** `search` and `document show`. Check: each result opens at the place it names; the shelves never mix; replaced and forgotten text is in no result, and forgotten text is in no file of the data folder outside `backups`; answers stay within their size.
4. **Real content and the search evals.** Check: about 30 real questions, written before piece 3 and without looking at the documents, each with the document that answers it. If the right one is in the first five for at least 27, words are enough. If not, the misses decide what to add. (A trial already showed that everyday questions need more than words: piece 6.) A smaller public set uses invented documents. Books are added after this.
5. **Results.** One format for lab results and body scans, typed in or proposed by Claude, checked by code and accepted by the athlete; one test's history over time ([ADR-0011](adr/0011-results.md)). Check: a value that is not on its page is caught; nothing unaccepted is used; names and units from different labs join correctly in worked examples.
6. **Search by meaning.** A question in everyday words finds a passage in scientific ones, with models that run on this computer ([ADR-0012](adr/0012-search-by-meaning.md)). It comes before B5a, so Claude's first tools use it. Check: at least 36 of the 40 private trial questions have the right document in the first five; without the models, search works as before and says so; the shelves never mix; a forgotten document leaves no vector.

Claude reads the documents, so there is no parser per lab or clinic. The instructions it follows are written with the loop.

### Learn track

| Step | What | Gives us |
|---|---|---|
| **L1 · Replay** | Compare real past plans, breaks and returns with the ideas in this plan | Which ideas survive contact with history |
| **L2 · Coaching method** | Draft the principles, checking each against research | What Claude plans from |
| **L3 · Trial** | Two weeks of the loop run by hand: a simple week, a morning message, effort and pain after each session | What is useful, ignored or annoying |

The replay shows what happened under an earlier coach, not what would have happened under this one. The trial is short and has one athlete: it can show that the loop is pleasant to use, not that it improves fitness. Anything personal from this track stays out of this repository.

### Where they meet · The loop
With the tools working and the trial done, design and build Athlete, Goal, Plan, Session and modes; the phone app's daily screens; check-ins; and the messages. Only what is costly to reverse is fixed up front. The rest starts as a default the athlete can change.

**Done when:** it runs two weeks without a laptop ritual, and pausing and returning both work.

### After the loop
1. **Strength:** workout builder and progression rules from the coaching method, on top of S1 to S3. **The earlier coach can be retired here.**
2. **Deeper analysis:** Peloton class checks and targets, effort-based next to heart-rate load, progress towards each goal.
3. **Learning:** findings, and confirmed facts from documents.
4. **Reach:** sending workouts to the watch and classes to Peloton, full dashboard, Claude's phone app as a surface, installer and guide for other people.

Reliability is built in from B1: immutable raw data, safe retries, honest gaps, backup, and tests that need no account.

## Evals

Built alongside each step, not at the end.

| Eval | Question | How |
|---|---|---|
| **Data** | Is it complete and correct? | Compare with the source's own totals; rebuild from raw and compare |
| **Search** | Does it find the right source? | Real questions with known answers. Decides full-text search or embeddings |
| **Coach** | Is the answer correct, grounded, honest about gaps and short? | A frozen snapshot of data plus a question, with the facts it must use and the mistakes it must not make |

Code checks whatever it can: numbers, sources used, answer size. A model or a person judges the rest, and a safety failure is never averaged away.

There are two sets. The **public** one uses the synthetic athlete and runs for anyone. A **private** one uses the owner's data and real past questions, and stays outside this repository. Coach evals use Claude, so they run on demand and not in CI.

## Ten scenarios it must handle

These become coach evals as soon as the read-only tools exist, and end-to-end tests when the loop is built. Both use a synthetic athlete.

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
- A native desktop app. The laptop uses pages in the browser; only the phone app is native.

## Risks

| Risk | Response |
|---|---|
| Garmin's or Peloton's private API breaks | Check-ins keep the loop running without it; sync health is always visible |
| Messages become nagging | A daily limit, quiet hours, and backing off when ignored |
| Return ramps and limits are guesses | Each rule lists its source and how strong it is; the athlete can change it |
| The phone can't reach a home computer safely | Tested by S2, the logging screen, before the loop is designed |
| Scope grows again | Only what any coach would need is built early, and each piece is used before it grows |
