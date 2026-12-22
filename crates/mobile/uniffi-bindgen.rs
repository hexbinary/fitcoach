//! Writes the Swift bindings for this crate: `make ios` runs it.

fn main() {
    uniffi::uniffi_bindgen_main();
}
