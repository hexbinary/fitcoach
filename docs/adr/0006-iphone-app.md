# ADR-0006: The iPhone app is SwiftUI on a Rust core

- **Status:** accepted (2026-12-22)
- **Decides:** how the phone app is built, signed and installed, and what it keeps on the phone.

## Context

The phone is where training happens: logging sets, today's session, check-ins. Logging needs things a web page on an iPhone can't do well:
- **A rest timer and a hold timer that buzz** with the screen locked. iOS does not let web pages vibrate.
- **Working with no signal**, in a gym or on a trail.
- **Notifications** for check-ins and today's session.

Rust toolkits for phone screens were checked in December 2026:

| Option | State on iOS |
|---|---|
| GPUI | Community ports only; Zed closed its iOS issue as not planned |
| Dioxus 0.7 | Mobile apps are web pages; the native renderer is experimental, and 0.8 brings breaking changes |
| Slint | Runs on iOS since 1.12, drawing its own widgets, so it doesn't look or behave like iOS |
| Makepad, egui | Weak documentation, or no real iOS support |
| **SwiftUI with UniFFI** | Native screens; UniFFI (Mozilla) generates Swift bindings for Rust, including async functions, and is actively maintained |

## Decision

### 1. SwiftUI screens on a Rust core
- **Screens in Swift,** as little logic as possible.
- **A Rust crate, `crates/mobile`,** compiled for iOS and exposed to Swift with UniFFI. It holds the `crates/api` types (ADR-0005), validation, the client for `fitcoach serve`, and the queue of unsent logs.
- What can be tested is in Rust and tested with the rest. The Swift side is tested by using it.

### 2. The phone keeps only what it hasn't sent
- A log in progress is saved after every change, so a crash or a closed app loses nothing.
- Finished logs wait in a small SQLite queue until the server answers. Each has its id and version time from the phone (ADR-0004), so sending one twice is harmless.
- Everything else is asked of the server. There is no second copy of the records to keep in step.

### 3. Free signing to start
- The app is signed with a free Apple account. **An install expires after 7 days,** so a weekly job on the computer installs it again over Wi-Fi.
- A free account can't receive Apple's push notifications. **Local notifications** (timers, reminders the app sets itself) work. Messages from the server need another channel, decided with the loop.
- The paid account ($99 a year) is worth it if the weekly install fails in practice, or when push from the server matters.

### 4. Nothing personal in the repository
- The Xcode project is generated from a text spec with XcodeGen, so changes to it can be reviewed.
- The signing team and bundle id prefix come from a local settings file that git ignores. A template is committed in their place.

### 5. Built on the development Mac
Tested on 2026-12-22: Xcode 26.6 on an Intel Mac builds a free-signed app that installs and runs on an iPhone with iOS 27. Xcode 27 needs Apple silicon, so a future Xcode may need another Mac. Rust gets the iOS targets for the phone and for the simulator on both Intel and Apple silicon.

## Alternatives

| Option | Why not |
|---|---|
| A web page saved to the home screen | No vibration, so timers can't buzz; weaker offline. It stays the fallback, sharing the laptop pages |
| A web page in an app shell (Tauri 2 mobile) | One set of screens, but the same limits on timers and notifications |
| A Rust UI toolkit | None is both native and stable on iOS yet (see above). Worth checking again in a year |

## Consequences
- **Two languages in the repository.** Swift is kept to screens; anything with one right answer is Rust.
- `make check` stays free of Xcode. Building the app is a separate target, so CI and contributors without a Mac are not blocked.
- New dependencies: `uniffi` and XcodeGen. Each gets its row in `practices.md` when added.
- Android is not planned. The Rust core would serve it, with screens in Kotlin.
