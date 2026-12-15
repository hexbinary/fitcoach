# fitcoach

A personal endurance and strength coach you run for yourself, written in Rust. It keeps your training data on your own machine, runs the daily loop in plain code, and works with your own Claude for the conversations.

Status: planning. No code yet.

## Sources
- **Garmin** through [connectstack](https://github.com/hexbinary/connectstack)
- **Peloton** through [spinstack](https://github.com/hexbinary/spinstack)
- **Not Strava.** Its API terms rule out this project (see [docs/strava-terms.md](docs/strava-terms.md))

Both libraries are unofficial and not affiliated with Garmin or Peloton.

## Your data stays out of this repository
The code lives here. Everything about a person (database, raw downloads, documents, backups) lives in a separate data folder on their own machine. Tests, examples and docs use a synthetic athlete.

After cloning, turn on the check that blocks data files from being committed:

```sh
git config core.hooksPath .githooks
```

## Docs
| Doc | What it holds |
|---|---|
| [docs/plan.md](docs/plan.md) | **Start here.** What makes it an effective coach, the design decisions, the build order and how we'll know it works |
| [docs/modules.md](docs/modules.md) | Parts list: the modules, how they are tested, and what is still to decide |
| [docs/prior-work.md](docs/prior-work.md) | The two earlier versions, and what they taught |
| [docs/training-load.md](docs/training-load.md) | Training load from heart rate: formula research and proposed spec |
| [docs/strava-removal.md](docs/strava-removal.md) | Working without Strava: where activities come from and what replaces it |
| [docs/strava-terms.md](docs/strava-terms.md) | What the Strava API terms (June 2026) allow |
| [docs/storage-v2.md](docs/storage-v2.md) | How v2 stored data, and what to keep, change or drop |
