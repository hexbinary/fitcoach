# fitcoach: project instructions

A personal endurance and strength coach that each person runs for
themselves, open source, in Rust. Early stage. Read `docs/plan.md` before
proposing or building anything: it decides what gets built and when.
`docs/modules.md` is the parts list.

Siblings: `../spinstack` (Peloton) and `../connectstack` (Garmin). Follow
their conventions (toolchain, lints, tests, CI, dependency policy, agent-first
CLI) unless an ADR here says otherwise.

## Personal data never enters this repository
It is public, at github.com/hexbinary/fitcoach: a push cannot be taken back.
This covers code, tests, docs, examples and commit messages.
- No real training numbers, dates of real workouts, health details, names,
  account ids or locations. Use the synthetic athlete or invented values.
- Write up findings from real data in general terms. The numbers go in the
  owner's private repository, `../fitcoach-private`, if it exists here.
- The app's live data goes in its data folder, never inside a git repository.
- Fixtures are synthetic, in `tests/fixtures/`. Never commit a captured
  response from a real account.
- The pre-commit hook checks file types, not text: read the diff for personal
  details before every commit. Never bypass the hook. If `git config
  core.hooksPath` is not `.githooks`, set it.
- Before a push, check every commit in it the same way, messages included.

## What we are building
- **A loop, not a data platform:** aim, plan, today, do, how did it go, adapt.
  Build early only what is needed however the loop ends up working (the table
  in `docs/plan.md`), in small pieces that an eval or the trial uses soon
  after. v2 built a whole platform first and never coached anyone.
- **Code computes, Claude judges.** Anything with one right answer is a tested
  function. The app never calls a model: Claude connects from outside, and the
  daily loop runs without it.
- **Claude never reads or edits data files.** It gets small typed answers and
  sends validated commands. Answer size is designed and tested.
- **Missing is "unknown", never "fine".** Stale or partial data says so.
- **Never grade the athlete.** Record what happened. No verdicts, streaks or
  debt, and nothing is owed while training is paused.
- **Limits have an owner:** a clinician's instruction is a hard limit, general
  guidance is a default with its source, a theory is labelled as one. The app
  does not diagnose.
- **v1 and v2 are evidence, not a spec.** Don't port something because it
  existed; say which step of the loop it serves.

## Engineering rules
- Raw source data is immutable. Everything derived can be rebuilt from it, and
  a correction reaches everything built on it.
- Writes are validated, atomic, safe to retry and audited.
- Time comes from an injected clock, never read directly in logic.
- Write the scenario or test first. The ten scenarios in `docs/plan.md` are
  the end-to-end tests.
- Tests never reach Garmin, Peloton or a push service.
- Each build step comes with its eval. Public evals use the synthetic athlete;
  evals on real data stay in the private repository.
- **Live accounts:** read-only checks need the owner's go-ahead. Never loop a
  login: repeated attempts get a Garmin account blocked. Anything that writes
  to Garmin or Peloton needs explicit approval each time.
- No Strava data or connector, and never calibrate against Strava's numbers
  (`docs/strava-terms.md`).
- No Peloton or Garmin client ids, tokens or app identifiers in the repo.

## Layout
One program, `fitcoach`, from a workspace of small crates:
- `crates/store`: the data folder, `raw.db` with the original data (what
  was entered too, ADR-0004), `media/` with images, videos (ADR-0007) and
  documents (ADR-0010), and `fitcoach.db` with the records. Knows nothing about what Garmin's and
  Peloton's data means, or about Claude.
- `crates/api`: the formats of what a person enters, shared with the server
  and the phone (ADR-0005). Describes only; checks are in `core`.
- `crates/core`: what is worked out from the data, such as merging recordings
  (ADR-0003). It does no I/O: no files, database, network or clock. Raise
  `RULES` when the same raw data would give other records. What happened
  inside a session is worked out from its samples when asked (ADR-0014).
- `crates/text`: takes the text out of documents, page by page, and draws a
  page (ADR-0010). `mac.rs` calls Apple's frameworks and is the only code
  here with `unsafe`. The text is for finding a place, never for values.
- `crates/meaning`: runs the two small models that search by meaning
  (ADR-0012), on this computer. Text in, numbers out; it knows nothing about
  documents or where the models come from.
- `crates/app`: the program. Connects the others; no calculations in it.
  `fitcoach serve` is part of it (ADR-0005): the phone and the browser
  call the same functions as the commands. The laptop pages are drawn here
  from `templates/` with askama: read only, no scripts, nothing from other
  sites.
- `crates/mobile`: the phone app's Rust core (ADR-0006): the session being
  logged, the queue of unsent logs, and the client for `fitcoach serve`.
- `ios/`: the iPhone app's SwiftUI screens and its XcodeGen spec. Kept out
  of `make check`; built with `make ios`, checked with `make ios-sim`.
  Installing needs the owner: signing fails from an agent's shell.
- `crates/sources`: live sync from Garmin and Peloton into the raw store
  (ADR-0002). Only reads, and cannot log in.

Debug builds default to the `fitcoach-dev` data folder. Never point
`FITCOACH_HOME` at the real one from a development build without asking.

## Working here
- Decisions go in `docs/adr/` as numbered ADRs, starting with the first one
  made; never edit an accepted one. When a decision changes the plan, update
  `docs/plan.md` in the same commit.
- When a step is finished, update "Where it stands" in `docs/plan.md` and
  what the README says the program can do, in the same commit.
- The phone's installed app may be older than the server: never add a field
  inside an exercise in `/api/today` (`docs/iphone.md`).
- Commit by hand with clear messages; no autocommit. Push only when asked.
- `make check` (fmt, clippy with `-D warnings`, nextest and doctests,
  `cargo doc`, `cargo deny`) must pass before a commit.
- A new dependency gets a row in `docs/practices.md` with the reason.
- Docs are short and in plain language.
