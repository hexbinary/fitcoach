# ADR-0013: fitcoach needs Rust 1.94

- **Status:** accepted (2026-12-24)
- **Decides:** the oldest Rust that builds fitcoach. It was 1.89, the same as connectstack and spinstack.

## Context

Search by meaning (ADR-0012) runs its models with `candle`. Its version 0.11.0 builds with Rust 1.89, but brings a version of the `zip` package with eight published vulnerabilities. Version 0.11.1 has a repaired one, and needs Rust 1.94.

## Decision

Use `candle` 0.11.1 and raise the minimum to 1.94. connectstack and spinstack stay at 1.89: they are libraries that others build on, and fitcoach is a program.

## Alternatives

| Option | Why not |
|---|---|
| Keep 1.89, and have `cargo deny` ignore the eight | fitcoach never opens a zip file through `candle`, so none can be reached. But eight silenced warnings hide the ninth, and someone has to remember them |

## Consequences
- Someone with an older Rust has to update it first: `rustup update`.
