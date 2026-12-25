# fitcoach

A personal endurance and strength coach you run for yourself, written in Rust. It keeps your training data on your own machine, runs the daily loop in plain code, and works with your own Claude for the conversations.

Status: early. It syncs Garmin and Peloton, keeps clean records, and logs strength and physio from an iPhone app, with pages for a laptop. The coaching itself isn't built yet: see [where it stands](docs/plan.md#where-it-stands).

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

## Working on it
Needs stable Rust. `make tools` installs the two extra cargo commands, and `make check` runs everything CI does.

| Crate | Role |
|---|---|
| `crates/store` | Where a person's data is kept |
| `crates/sources` | Brings in data from Garmin and Peloton |
| `crates/api` | The formats of what a person enters |
| `crates/core` | What is worked out from that data |
| `crates/text` | Takes the text out of documents |
| `crates/meaning` | Runs the two small models that search by meaning |
| `crates/app` | The `fitcoach` program, with its server and laptop pages |
| `crates/mobile` | The iPhone app's Rust core |
| `ios/` | The iPhone app's screens |

What the program can do so far:

```sh
fitcoach status                  # where your data is, and how much
fitcoach sync                    # bring in what is new from Garmin and Peloton
fitcoach activities --sport run  # your latest activities, of one sport or all
fitcoach days --since 2030-01-01 # sleep, HRV, resting heart rate and weight by day
fitcoach weeks                   # sessions and minutes by sport, week by week
fitcoach gaps                    # breaks in training, and the weeks before and after
fitcoach recovery                # sleep, HRV and resting heart rate next to your usual
fitcoach session --sport run     # one session in detail: heart rate, running and walking, laps, class
fitcoach effort --sport ride --hr 120-130  # power or pace at the same heart rate, over time
fitcoach body                    # weight and steps as 7-day averages
fitcoach threshold list          # your own limits, each with a date and a source
fitcoach exercise list           # your exercise catalog
fitcoach strength                # strength and physio sessions, set by set
fitcoach progress                # a suggested next weight per exercise, with the reason
fitcoach document add <file> ...  # keep a report, paper or book (docs/documents.md)
fitcoach models get               # once, about 230 MB: search by meaning too, on this computer
fitcoach search tendon loading   # find passages in them, each with its source
fitcoach result history ferritin # one lab test over time, once you accepted the values
fitcoach serve --owner <login>   # answer your phone and laptop (docs/serve.md)
fitcoach rebuild                 # make the activities and days again from the original data
fitcoach import-v2 <folder>      # bring in raw files kept by fitcoach-v2
fitcoach verify                  # check that the original data is undamaged
fitcoach backup --to <folder>    # write a complete, checked copy, with images, videos and documents
```

`fitcoach --help` lists the rest. A backup belongs on another disk: what you enter exists nowhere else.

Your data is in `~/Library/Application Support/fitcoach` on macOS and `~/.local/share/fitcoach` on Linux. `FITCOACH_HOME` chooses another folder. Development builds use `fitcoach-dev` instead, so they never touch real data.

## Docs
| Doc | What it holds |
|---|---|
| [docs/plan.md](docs/plan.md) | **Start here.** What makes it an effective coach, the design decisions, the build order and how we'll know it works |
| [docs/adr/](docs/adr/README.md) | Decisions, one file each |
| [docs/serve.md](docs/serve.md) | Running the server, the laptop pages and the API |
| [docs/documents.md](docs/documents.md) | Keeping documents, and searching them |
| [docs/iphone.md](docs/iphone.md) | Building and installing the iPhone app |
| [docs/next-weight.md](docs/next-weight.md) | How the suggested next weight is worked out |
| [docs/practices.md](docs/practices.md) | How the code is set up, and why each dependency is here |
| [docs/modules.md](docs/modules.md) | Parts list: the modules, how they are tested, and what is still to decide |
| [docs/prior-work.md](docs/prior-work.md) | The two earlier versions, and what they taught |
| [docs/training-load.md](docs/training-load.md) | Training load from heart rate: formula research and proposed spec |
| [docs/strava-removal.md](docs/strava-removal.md) | Working without Strava: where activities come from and what replaces it |
| [docs/strava-terms.md](docs/strava-terms.md) | What the Strava API terms (June 2026) allow |
| [docs/storage-v2.md](docs/storage-v2.md) | How v2 stored data, and what to keep, change or drop |

## License
MIT or Apache-2.0, at your option.
