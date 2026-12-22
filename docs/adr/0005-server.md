# ADR-0005: `fitcoach serve` is the one way in for the phone and the browser, reached over Tailscale

- **Status:** accepted (2026-12-22)
- **Decides:** how the phone app and laptop pages reach the data folder, and how they are kept private.

## Context

The data folder stays on the athlete's own computer. Two interfaces need it:
- **A phone app** (ADR-0006), used in the gym and away from home.
- **Pages in a laptop browser**, for reading: history, the week, charts.

The plan names "the phone can't reach a home computer safely" as a risk to test before the loop is designed. The earlier coach served its pages on the home Wi-Fi only, and its phone logger was useless away from home.

## Decision

### 1. One server process, `fitcoach serve`
- It answers **queries** and accepts **commands**: the same ones the CLI and Claude's tools use. The interfaces add no logic of their own.
- Command and answer types live in a new crate, `crates/api`. The server, the phone's Rust core and the pages all use it, so they can't disagree about the data.
- Commands are validated, atomic, safe to retry and audited, as every write is.
- It is built with `axum`. Pages are rendered on the server from Rust templates, with `htmx` for the parts that change. There is no JavaScript build.

### 2. Listening on the computer only; Tailscale for everything else
- The server listens on `127.0.0.1` alone. Nothing on the local network can reach it directly.
- **`tailscale serve`** passes requests from the athlete's own Tailscale network to it, over HTTPS with a real certificate. Only devices signed in to that network can connect, wherever they are.
- **Never `tailscale funnel`**, which would put it on the internet.
- The server checks the Tailscale user header on every request and refuses anyone but the owner, so a shared device on the network is not enough.

### 3. The laptop uses the same server
The browser opens it at `localhost` on the same computer, or by its Tailscale name from another one.

## Alternatives

| Option | Why not |
|---|---|
| Home Wi-Fi only, as the earlier coach | Useless away from home, and anything on the network can reach it |
| Open a port on the router | Puts personal health data on the internet, and needs accounts and passwords of our own |
| A cloud server holding a copy | Personal data leaves the athlete's computer, and the copy can drift |
| The phone holds its own copy and syncs | Two copies of everything, and the merge rules that go with them. Only unsent logs are kept on the phone (ADR-0006) |

## Consequences
- **Tailscale becomes a requirement** for using the phone away from the computer. Its free personal plan covers this. Data travels encrypted between the devices; Tailscale's servers see which devices connect, not what they send.
- The computer must be on and awake for the phone to get answers. Logs made while it isn't are kept on the phone and sent later (ADR-0006).
- New dependencies: `axum`, a template crate, and `htmx` served as a file. Each gets its row in `practices.md` when it is added.
- `fitcoach serve` is a long-running process, started by `launchd` on macOS. Whether it also runs the hourly sync is decided with scheduling.
- Tests call the server's handlers directly. They never need Tailscale.
