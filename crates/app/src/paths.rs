//! Which data folder to use.

use std::path::{Path, PathBuf};

use fitcoach_store::DataFolder;

use crate::fail::AppError;

/// Development builds get their own folder, so trying something out with
/// `cargo run` never touches a person's real data.
const FOLDER: &str = if cfg!(debug_assertions) {
    "fitcoach-dev"
} else {
    "fitcoach"
};

/// `FITCOACH_HOME` if it is set, otherwise the platform's usual place.
pub(crate) fn data_folder() -> Result<DataFolder, AppError> {
    let path = if let Some(path) = env("FITCOACH_HOME") {
        path
    } else {
        let home = env("HOME")
            .ok_or_else(|| AppError::invalid("neither HOME nor FITCOACH_HOME is set"))?;
        platform(&home).join(FOLDER)
    };
    Ok(DataFolder::at(path)?)
}

fn env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

#[cfg(target_os = "macos")]
fn platform(home: &Path) -> PathBuf {
    home.join("Library/Application Support")
}

#[cfg(not(target_os = "macos"))]
fn platform(home: &Path) -> PathBuf {
    env("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share"))
}
