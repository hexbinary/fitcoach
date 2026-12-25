//! Where fitcoach keeps a person's data.
//!
//! Everything personal lives in one [`DataFolder`], outside any git
//! repository. [`RawStore`] keeps the original Garmin and Peloton data in
//! it, [`MediaStore`] files, and [`RecordStore`] what is worked out from
//! both. This crate knows how to save and find things; how to talk to Garmin
//! or Peloton, and what the data means, is not its business.

mod folder;
mod library;
mod lists;
mod media;
mod raw;
mod records;

pub use folder::{DataFolder, FolderError};
pub use library::{
    DocumentRow, FoundPassage, LAYOUT, PartRow, PassageRow, ReadCounts, Search, Shown, ToRead,
};
pub use lists::{
    ActivityRow, DayRow, ExerciseRow, Listed, NightRow, Range, SessionRow, SetRow, StrengthRow,
};
pub use media::{MediaError, MediaStore, Stored, checksum_of};
pub use raw::{
    Batch, Content, Counts, Fetch, Fetched, Forget, Forgot, Problem, RawError, RawStore, Recorded,
    Source, SourceCounts, Upgraded, Verified,
};
pub use records::{Audit, Built, Rebuild, RecordError, RecordReader, RecordStore};
