# `make check` is what CI runs, minus the MSRV job. Nothing merges red.

.PHONY: check fmt fmt-check lint test doc deny tools

check: fmt-check lint test doc deny

fmt:
	cargo fmt --all

fmt-check:
	cargo fmt --all --check

lint:
	cargo clippy --workspace --all-targets --all-features -- -D warnings

test:
	cargo nextest run --workspace --all-features
	cargo test --workspace --all-features --doc

doc:
	RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features

deny:
	cargo deny check

# One-time install of the cargo subcommands `check` uses.
tools:
	cargo install --locked cargo-nextest cargo-deny
