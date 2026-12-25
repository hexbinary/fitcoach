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

# The public search eval with the real models (ADR-0012). Not part of
# `check`: the first run fetches 230 MB, and keeps it outside the repository.
.PHONY: search-eval
EVAL_HOME ?= $(HOME)/.cache/fitcoach-search-eval
search-eval:
	mkdir -p $(EVAL_HOME)
	FITCOACH_HOME=$(EVAL_HOME) cargo run --release -q -p fitcoach -- models get
	FITCOACH_EVAL_MODELS=$(EVAL_HOME)/models cargo test --release -p fitcoach --test search_eval -- --include-ignored --nocapture

# One-time install of the cargo subcommands `check` uses.
tools:
	cargo install --locked cargo-nextest cargo-deny

# The iPhone app (ADR-0006). Not part of `check`: it needs a Mac with Xcode.
# `make ios` builds the Rust core for the phone and the simulators, writes
# the Swift bindings and generates the Xcode project from ios/project.yml.
.PHONY: ios ios-sim ios-install

IOS_GEN = ios/Generated
IOS_LIB = libfitcoach_mobile.a
IOS_TARGETS = aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios
# The phone, as `xcrun devicectl list devices` names it.
IOS_DEVICE ?= $(shell xcrun devicectl list devices 2>/dev/null | grep iPhone | grep -oE '[0-9A-F]{8}(-[0-9A-F]{4}){3}-[0-9A-F]{12}' | head -1)

# The app supports iOS 17; C code in the core (SQLite) is built for it too.
ios: export IPHONEOS_DEPLOYMENT_TARGET = 17.0
ios:
	@test -f ios/Local.xcconfig || { echo "copy ios/Local.xcconfig.template to ios/Local.xcconfig first"; exit 1; }
	for t in $(IOS_TARGETS); do cargo build -p fitcoach-mobile --lib --release --target $$t || exit 1; done
	# Release builds drop the symbols uniffi-bindgen reads: it reads a debug build.
	cargo build -p fitcoach-mobile --lib
	rm -rf $(IOS_GEN) && mkdir -p $(IOS_GEN)/headers target/ios
	cargo run -p fitcoach-mobile --features bindgen --bin uniffi-bindgen -- generate \
		--library target/debug/libfitcoach_mobile.dylib --language swift --out-dir $(IOS_GEN)
	mv $(IOS_GEN)/fitcoach_mobileFFI.h $(IOS_GEN)/headers/
	mv $(IOS_GEN)/fitcoach_mobileFFI.modulemap $(IOS_GEN)/headers/module.modulemap
	lipo -create target/aarch64-apple-ios-sim/release/$(IOS_LIB) target/x86_64-apple-ios/release/$(IOS_LIB) \
		-output target/ios/$(IOS_LIB)
	xcodebuild -create-xcframework \
		-library target/aarch64-apple-ios/release/$(IOS_LIB) -headers $(IOS_GEN)/headers \
		-library target/ios/$(IOS_LIB) -headers $(IOS_GEN)/headers \
		-output $(IOS_GEN)/FitcoachMobile.xcframework
	cd ios && xcodegen generate

# Builds for the simulator, to try the screens without the phone.
ios-sim: ios
	xcodebuild -project ios/FitCoach.xcodeproj -scheme FitCoach -configuration Debug \
		-destination 'generic/platform=iOS Simulator' -derivedDataPath ios/build build

# Builds, signs and installs on the phone over Wi-Fi or USB. With a free
# Apple account the install lasts 7 days: run this once a week.
ios-install: ios
	@test -n "$(IOS_DEVICE)" || { echo "no iPhone found: is it on the same Wi-Fi, or plugged in?"; exit 1; }
	xcodebuild -project ios/FitCoach.xcodeproj -scheme FitCoach -configuration Release \
		-destination 'generic/platform=iOS' -derivedDataPath ios/build -allowProvisioningUpdates build
	xcrun devicectl device install app --device $(IOS_DEVICE) ios/build/Build/Products/Release-iphoneos/FitCoach.app
