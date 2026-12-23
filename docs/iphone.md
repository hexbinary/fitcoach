# The iPhone app

SwiftUI screens over the Rust core in `crates/mobile` (ADR-0006).

## Building

1. Install Xcode, XcodeGen (`brew install xcodegen`) and Rust's iOS targets:
   `rustup target add aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios`.
2. Copy `ios/Local.xcconfig.template` to `ios/Local.xcconfig` and fill in
   your team id and a bundle id prefix. Git ignores it.
3. Sign in to your Apple account in Xcode, under Settings > Accounts.
4. `make ios` builds the core, writes the Swift bindings and generates
   `ios/FitCoach.xcodeproj`. `make ios-sim` builds for the simulator.

## Installing, and again every week

With a free Apple account an install lasts 7 days. Either:
- open `ios/FitCoach.xcodeproj` in Xcode, pick your phone and press Run; or
- run `make ios-install` in Terminal, with the phone unlocked on the same
  Wi-Fi.

Signing needs your keychain, so it must run in your own session: Xcode, or
your own Terminal. Signing from an agent's shell fails with
`errSecInternalComponent`.

The first install, the phone may not trust the developer yet: Settings >
General > VPN & Device Management, then your Apple ID, then Trust.

## Connecting

In the app's Settings, enter the address `tailscale serve status` shows for
`fitcoach serve` (see `serve.md`) and tap Check.

## When it doesn't install

- **Xcode seems stuck copying from the phone.** After an iOS update it first
  copies several GB of system files, once per version. Leave it, with the
  phone unlocked; a cable is faster.
- **The phone shows as "unavailable" over Wi-Fi.** Use a cable. If only this
  Mac cannot reach the phone (`ping` fails, but works from another
  computer), restart the Mac before touching the router.

## Older installs and newer servers

An installed app is often older than the server. It refuses fields it does
not know inside an exercise, so anything new in `/api/today` goes under its
own top-level name, as `next` does.
