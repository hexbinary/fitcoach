//! Where fitcoach keeps a person's data.
//!
//! Everything personal lives in one [`DataFolder`], outside any git
//! repository. This crate knows how to save and find things; it knows
//! nothing about Garmin, Peloton or Claude.

mod folder;

pub use folder::{DataFolder, FolderError};
