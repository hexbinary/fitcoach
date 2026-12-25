//! What fitcoach's commands take and give.
//!
//! The formats of what a person enters (ADR-0004): exercises, planned
//! sessions, strength and physio logs, media and settings. Each is kept in
//! the raw store as it was accepted, so every format version must stay
//! readable for ever: a change that is not just a new optional field is a
//! new `format`.
//!
//! This crate only describes. Checking that a value makes sense is
//! `fitcoach-core`'s job.

use std::collections::BTreeMap;

use jiff::Timestamp;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The format version every type here has as `format`.
pub const FORMAT: u32 = 1;

/// The raw store's `kind` for each type.
pub mod kind {
    /// [`super::Exercise`], by its id.
    pub const EXERCISE: &str = "exercise";
    /// [`super::PlannedSession`], by its id.
    pub const PLANNED_SESSION: &str = "planned_session";
    /// [`super::StrengthLog`], by its id.
    pub const STRENGTH_LOG: &str = "strength_log";
    /// [`super::Media`], by the file's checksum.
    pub const MEDIA: &str = "media";
    /// [`super::Document`], by the checksum of its files.
    pub const DOCUMENT: &str = "document";
    /// [`super::TestResult`], by an id made from where it is printed.
    pub const RESULT: &str = "result";
    /// [`super::Threshold`], by its limit, sport and day.
    pub const THRESHOLD: &str = "threshold";
    /// [`super::Settings`], always the item [`super::SETTINGS_ITEM`].
    pub const SETTINGS: &str = "settings";
}

/// The one item settings are kept under.
pub const SETTINGS_ITEM: &str = "athlete";

/// Who entered a version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    /// The athlete.
    Athlete,
    /// Claude, through a command.
    Claude,
}

/// How an exercise is measured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Repetitions, usually with a weight and reps in reserve.
    Reps,
    /// A timed hold, in seconds.
    Hold,
    /// Repetitions until the target muscle fatigues.
    ToFatigue,
}

/// How the weight of an exercise is counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Load {
    /// The weight in one hand, such as one dumbbell of a pair.
    PerHand,
    /// Everything lifted together, such as a barbell with its plates.
    Total,
    /// The body's own weight, and the weight added to it.
    BodyweightPlus,
    /// No weight: bands, holds, stretches.
    None,
}

/// Left or right, for exercises done one side at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// The left side.
    Left,
    /// The right side.
    Right,
}

/// A unit of weight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    /// Pounds.
    Lb,
    /// Kilograms.
    Kg,
}

impl Unit {
    /// Kilograms in one of this unit. The pound is defined as exactly
    /// 0.45359237 kg.
    #[must_use]
    pub const fn kg(self) -> f64 {
        match self {
            Self::Lb => 0.453_592_37,
            Self::Kg => 1.0,
        }
    }

    /// The name used in the formats.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Lb => "lb",
            Self::Kg => "kg",
        }
    }
}

/// What a session is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Strength training.
    #[default]
    Strength,
    /// A physio or home exercise programme.
    Physio,
}

/// What a set was for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SetKind {
    /// A lighter set before the working ones.
    Warmup,
    /// A set that counts.
    #[default]
    Working,
    /// A lighter set straight after another.
    Dropset,
    /// A set taken to failure.
    Failure,
}

/// Whether the target muscle fatigued.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fatigue {
    /// Not at all.
    None,
    /// Somewhat.
    Some,
    /// Fatigued.
    Fatigued,
    /// Form was lost before it fatigued.
    FormLost,
}

/// What an attached image or video is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// How the exercise is done.
    Demonstration,
    /// The setup: equipment, angles, positions.
    Setup,
    /// A clinician's handout.
    Handout,
    /// The athlete doing it, to check form.
    FormCheck,
}

/// A file attached to something, by its checksum.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MediaRef {
    /// The file's SHA-256, in lowercase hex: a [`Media`] item.
    pub media: String,
    /// What it is for.
    pub role: Role,
}

/// A clinician's instruction, kept word for word.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clinician {
    /// Their words.
    pub text: String,
    /// Who gave it.
    pub who: String,
    /// When.
    pub date: Date,
}

/// One exercise in the catalog. Its id is the item it is kept under, and
/// never changes; everything here can.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Exercise {
    /// [`FORMAT`].
    pub format: u32,
    /// Who entered this version.
    pub by: By,
    /// Its name.
    pub name: String,
    /// How it is measured.
    pub mode: Mode,
    /// How its weight is counted.
    pub load: Load,
    /// Done one side at a time.
    pub unilateral: bool,
    /// The side to start with, for physio.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_side: Option<Side>,
    /// Its id in other databases, by database: `garmin` is
    /// `CATEGORY/NAME` or `CATEGORY`, as Garmin's exercise list names it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ids: BTreeMap<String, String>,
    /// The usual setup.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup: Option<String>,
    /// The coach's cues.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cues: Vec<String>,
    /// A clinician's instruction, apart from the coach's cues.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clinician: Option<Clinician>,
    /// Images and videos.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub media: Vec<MediaRef>,
    /// No longer offered; old logs still name it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub retired: bool,
}

/// A session planned ahead.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlannedSession {
    /// [`FORMAT`].
    pub format: u32,
    /// Who entered this version.
    pub by: By,
    /// The day it is for.
    pub date: Date,
    /// Its name, such as "Upper A".
    pub name: String,
    /// Strength or physio.
    #[serde(default)]
    pub kind: Kind,
    /// Seconds of rest between sets, unless an exercise says otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rest_s: Option<u32>,
    /// Why, or anything to know first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// What to do, in order.
    pub exercises: Vec<PlannedExercise>,
    /// Taken back: it no longer counts.
    #[serde(default, skip_serializing_if = "is_false")]
    pub withdrawn: bool,
}

/// One exercise of a planned session. The amount lives here, not in the
/// catalog.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlannedExercise {
    /// A catalog id.
    pub exercise: String,
    /// How many sets; per side for unilateral exercises.
    pub sets: u32,
    /// Repetitions per set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reps: Option<u32>,
    /// The weight to start at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight: Option<f64>,
    /// The weight's unit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<Unit>,
    /// Seconds to hold, for holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold_s: Option<u32>,
    /// Seconds of rest between its sets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rest_s: Option<u32>,
    /// A note for this exercise today.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// A strength or physio session as it was done: the sets, each with its own
/// time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StrengthLog {
    /// [`FORMAT`].
    pub format: u32,
    /// Who entered this version.
    pub by: By,
    /// Strength or physio.
    #[serde(default)]
    pub kind: Kind,
    /// Local time minus UTC where it was done, in seconds.
    pub utc_offset_s: i32,
    /// The planned session it came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub planned: Option<String>,
    /// The recording it belongs to, when the athlete says so: always wins
    /// (ADR-0004 §4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recording: Option<String>,
    /// Notes for the coach.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// Images and videos of the whole session.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub media: Vec<MediaRef>,
    /// What was done, in order.
    pub exercises: Vec<LoggedExercise>,
    /// Entered by mistake: it no longer counts.
    #[serde(default, skip_serializing_if = "is_false")]
    pub withdrawn: bool,
}

/// One exercise of a log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoggedExercise {
    /// A catalog id.
    pub exercise: String,
    /// The setup today, if not the usual one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup: Option<String>,
    /// Images and videos of this exercise.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub media: Vec<MediaRef>,
    /// The sets.
    pub sets: Vec<LoggedSet>,
}

/// One set as done. Empty means not measured, never zero.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoggedSet {
    /// When it was logged.
    pub at: Timestamp,
    /// The side, for unilateral exercises.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<Side>,
    /// What it was for.
    #[serde(default, skip_serializing_if = "is_working")]
    pub kind: SetKind,
    /// The weight, counted as the exercise says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight: Option<f64>,
    /// The weight's unit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<Unit>,
    /// Repetitions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reps: Option<u32>,
    /// Reps in reserve: 0 to 5; 3 means 3 or more where only that is asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rir: Option<u8>,
    /// Seconds held.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold_s: Option<u32>,
    /// Whether the target muscle fatigued.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fatigue: Option<Fatigue>,
    /// Images and videos of this set.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub media: Vec<MediaRef>,
}

/// An image or a video.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaType {
    /// A still image.
    Image,
    /// A video.
    Video,
}

/// Whether the athlete made a file, or it came from elsewhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// The athlete made it.
    Own,
    /// From elsewhere: licence, author and source are needed.
    Elsewhere,
}

/// What a stored file is (ADR-0007 §2). Its item is the file's checksum.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Media {
    /// [`FORMAT`].
    pub format: u32,
    /// Who added it.
    pub by: By,
    /// Image or video.
    #[serde(rename = "type")]
    pub media_type: MediaType,
    /// The file's extension, lowercase: `jpg`, `heic`, `png`, `mp4`, `mov`.
    pub ext: String,
    /// Bytes.
    pub size: u64,
    /// Who made it.
    pub origin: Origin,
    /// Pixels across.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    /// Pixels down.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// A video's length in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_s: Option<f64>,
    /// When it was taken.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taken_at: Option<Timestamp>,
    /// Its licence, such as `CC-BY-4.0`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub licence: Option<String>,
    /// Who made it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// Where it came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// Which kind of text a document is. They are searched apart, so a study's
/// finding never reads like a fact about the athlete (ADR-0010).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shelf {
    /// The athlete's own records.
    Personal,
    /// What was published for anyone.
    Published,
}

impl Shelf {
    /// Both shelves.
    pub const ALL: [Self; 2] = [Self::Personal, Self::Published];

    /// The name used in the formats.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Personal => "personal",
            Self::Published => "published",
        }
    }
}

/// What a document is. The first eight are for the personal shelf, the rest
/// for the published one; `other` is for both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocumentType {
    /// Results from a laboratory.
    LabResults,
    /// A body composition scan.
    BodyScan,
    /// A report on an X-ray, MRI, CT or ultrasound.
    Imaging,
    /// A clinician's report on a visit.
    VisitReport,
    /// Exercises or advice a clinician gave.
    Handout,
    /// A prescription, or a list of medication.
    Medication,
    /// Fitness or performance tested by someone, such as a treadmill test.
    FitnessTest,
    /// Notes and thoughts, such as questions for a visit.
    Notes,
    /// A scientific paper.
    Paper,
    /// An article.
    Article,
    /// A video or podcast.
    Video,
    /// A book.
    Book,
    /// The coaching method.
    Method,
    /// Anything else.
    Other,
}

impl DocumentType {
    /// Every type.
    pub const ALL: [Self; 14] = [
        Self::LabResults,
        Self::BodyScan,
        Self::Imaging,
        Self::VisitReport,
        Self::Handout,
        Self::Medication,
        Self::FitnessTest,
        Self::Notes,
        Self::Paper,
        Self::Article,
        Self::Video,
        Self::Book,
        Self::Method,
        Self::Other,
    ];

    /// The name used in the formats.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::LabResults => "lab_results",
            Self::BodyScan => "body_scan",
            Self::Imaging => "imaging",
            Self::VisitReport => "visit_report",
            Self::Handout => "handout",
            Self::Medication => "medication",
            Self::FitnessTest => "fitness_test",
            Self::Notes => "notes",
            Self::Paper => "paper",
            Self::Article => "article",
            Self::Video => "video",
            Self::Book => "book",
            Self::Method => "method",
            Self::Other => "other",
        }
    }

    /// Whether a document of this type can stand on a shelf.
    #[must_use]
    pub const fn fits(self, on: Shelf) -> bool {
        match self {
            Self::LabResults
            | Self::BodyScan
            | Self::Imaging
            | Self::VisitReport
            | Self::Handout
            | Self::Medication
            | Self::FitnessTest
            | Self::Notes => matches!(on, Shelf::Personal),
            Self::Paper | Self::Article | Self::Video | Self::Book | Self::Method => {
                matches!(on, Shelf::Published)
            }
            Self::Other => true,
        }
    }
}

/// Who wrote a document, so a theory never reads like a diagnosis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WrittenBy {
    /// A clinician, a laboratory or a clinic.
    Clinician,
    /// The athlete.
    Athlete,
    /// A coach, a person or a program.
    Coach,
    /// Whoever published it.
    Publisher,
    /// Someone else.
    Other,
}

impl WrittenBy {
    /// Everyone.
    pub const ALL: [Self; 5] = [
        Self::Clinician,
        Self::Athlete,
        Self::Coach,
        Self::Publisher,
        Self::Other,
    ];

    /// The name used in the formats.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Clinician => "clinician",
            Self::Athlete => "athlete",
            Self::Coach => "coach",
            Self::Publisher => "publisher",
            Self::Other => "other",
        }
    }
}

/// Whether a published document is the work itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextIs {
    /// The work itself.
    Original,
    /// Someone's summary of it.
    Summary,
}

impl TextIs {
    /// The name used in the formats.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Original => "original",
            Self::Summary => "summary",
        }
    }
}

/// One file of a document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentFile {
    /// Its SHA-256, in lowercase hex.
    pub file: String,
    /// Its extension, lowercase.
    pub ext: String,
    /// Bytes.
    pub size: u64,
    /// What it was called when it was added.
    pub name: String,
}

/// A document (ADR-0010 §2). Its item is the checksum of its file, or of the
/// list of its files' checksums when there are several.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Document {
    /// [`FORMAT`].
    pub format: u32,
    /// Who added it.
    pub by: By,
    /// Which shelf it stands on.
    pub shelf: Shelf,
    /// Its title.
    pub title: String,
    /// Its own date, as exactly as it is known: `YYYY-MM-DD`, `YYYY-MM`,
    /// `YYYY` or `unknown`.
    pub date: String,
    /// What it is.
    #[serde(rename = "type")]
    pub document_type: DocumentType,
    /// Who wrote it.
    pub written_by: WrittenBy,
    /// Its files, in reading order. Nearly always one.
    pub files: Vec<DocumentFile>,
    /// Where it was published: an address, or a book's publisher.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// How to cite it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub citation: Option<String>,
    /// The published work itself, or a summary of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_is: Option<TextIs>,
    /// Who summarised it, such as the name of a model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary_by: Option<String>,
    /// The documents this one takes over from.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replaces: Vec<String>,
}

/// How a result stands (ADR-0011 §2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    /// Read from a document, and waiting for the athlete.
    Proposed,
    /// The athlete says it is right.
    Accepted,
    /// The athlete says it is not.
    Rejected,
}

impl Standing {
    /// All of them.
    pub const ALL: [Self; 3] = [Self::Proposed, Self::Accepted, Self::Rejected];

    /// The name used in the formats.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Proposed => "proposed",
            Self::Accepted => "accepted",
            Self::Rejected => "rejected",
        }
    }
}

/// One result of a laboratory test or a body scan, as it is printed
/// (ADR-0011).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TestResult {
    /// [`FORMAT`].
    pub format: u32,
    /// Who entered this version.
    pub by: By,
    /// The test's name.
    pub test: String,
    /// The value, such as `5.60`, `<5` or `Negative`.
    pub value: String,
    /// The unit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// The laboratory's reference range, such as `4.0-11.0` or `>59`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<String>,
    /// The laboratory's own mark, such as `H`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flag: Option<String>,
    /// When it was measured: `YYYY-MM-DD`, `YYYY-MM`, `YYYY` or `unknown`.
    pub date: String,
    /// The document it is printed in: a [`Document`] item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document: Option<String>,
    /// The page of that document, from 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<u32>,
    /// How it stands.
    pub standing: Standing,
}

/// The athlete's settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// [`FORMAT`].
    pub format: u32,
    /// Who entered this version.
    pub by: By,
    /// The unit weights are shown in. Kilograms until set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight_unit: Option<Unit>,
}

/// A limit of the athlete's own (ADR-0014).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Limit {
    /// The heart rates easy sessions should be in: a range.
    EasyHr,
    /// The highest heart rate.
    MaxHr,
    /// Heart rate at the aerobic threshold.
    AerobicHr,
    /// Heart rate at the lactate threshold.
    LactateHr,
    /// The power that can be held for about an hour, in watts.
    FtpW,
}

impl Limit {
    /// Every limit there is.
    pub const ALL: [Self; 5] = [
        Self::EasyHr,
        Self::MaxHr,
        Self::AerobicHr,
        Self::LactateHr,
        Self::FtpW,
    ];

    /// The name used in the format.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::EasyHr => "easy_hr",
            Self::MaxHr => "max_hr",
            Self::AerobicHr => "aerobic_hr",
            Self::LactateHr => "lactate_hr",
            Self::FtpW => "ftp_w",
        }
    }
}

/// What a limit rests on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Basis {
    /// It was measured in a test.
    Test,
    /// A clinician said so.
    Clinician,
    /// It was worked out or guessed.
    Estimate,
    /// A device said so.
    Device,
    /// The athlete chose it.
    Choice,
}

impl Basis {
    /// Every basis there is.
    pub const ALL: [Self; 5] = [
        Self::Test,
        Self::Clinician,
        Self::Estimate,
        Self::Device,
        Self::Choice,
    ];

    /// The name used in the format.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Test => "test",
            Self::Clinician => "clinician",
            Self::Estimate => "estimate",
            Self::Device => "device",
            Self::Choice => "choice",
        }
    }
}

/// A limit and the day it holds from. A later one takes over; this one
/// keeps counting for the days before.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Threshold {
    /// [`FORMAT`].
    pub format: u32,
    /// Who entered this version.
    pub by: By,
    /// Which limit.
    pub limit: Limit,
    /// For this sport only, by its name in the records.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sport: Option<String>,
    /// The low end, for a range.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub low: Option<f64>,
    /// The value, or the high end of a range.
    pub value: f64,
    /// The first day it holds.
    pub from: Date,
    /// What it rests on.
    pub basis: Basis,
    /// Where it comes from, in words.
    pub source: String,
    /// Taken back: entered by mistake.
    #[serde(default, skip_serializing_if = "is_false")]
    pub withdrawn: bool,
}

/// Why a value could not be read as a format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreadable(pub String);

impl std::fmt::Display for Unreadable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Unreadable {}

/// Reads a value as one of these formats, after checking its `format`.
///
/// # Errors
///
/// If `format` is missing or one this version does not know, or a field is
/// missing, unknown or of the wrong type.
pub fn read<T: serde::de::DeserializeOwned>(value: &Value) -> Result<T, Unreadable> {
    match value.get("format").and_then(Value::as_u64) {
        Some(1) => {}
        Some(other) => return Err(Unreadable(format!("format {other} is not known here"))),
        None => return Err(Unreadable("it has no format".to_owned())),
    }
    T::deserialize(value).map_err(|err| Unreadable(err.to_string()))
}

/// The value as it is kept: fields left at their default are left out, so
/// the same thing sent twice is the same content.
///
/// # Errors
///
/// Never for these types; kept for types that might.
pub fn kept<T: Serialize>(value: &T) -> Result<Value, Unreadable> {
    serde_json::to_value(value).map_err(|err| Unreadable(err.to_string()))
}

// Takes a reference because serde's `skip_serializing_if` passes one.
#[allow(clippy::trivially_copy_pass_by_ref)]
const fn is_false(value: &bool) -> bool {
    !*value
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_working(kind: &SetKind) -> bool {
    *kind == SetKind::Working
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn log() -> Value {
        json!({
            "format": 1,
            "by": "athlete",
            "utc_offset_s": -25200,
            "exercises": [{
                "exercise": "db-bench-press",
                "sets": [
                    { "at": "2030-03-04T18:05:00Z", "weight": 40.0, "unit": "lb", "reps": 10, "rir": 2 },
                    { "at": "2030-03-04T18:08:00Z", "kind": "warmup", "weight": 20.0, "unit": "lb", "reps": 10 },
                ],
            }],
        })
    }

    #[test]
    fn a_log_reads_and_is_kept_without_its_defaults() {
        let first: StrengthLog = read(&log()).unwrap();
        assert_eq!(first.kind, Kind::Strength);
        assert_eq!(first.exercises[0].sets[0].kind, SetKind::Working);
        let kept = kept(&first).unwrap();
        assert_eq!(kept.get("kind"), Some(&json!("strength")));
        assert_eq!(kept["exercises"][0]["sets"][0].get("kind"), None);
        assert_eq!(kept["exercises"][0]["sets"][1]["kind"], "warmup");
        assert_eq!(kept.get("withdrawn"), None);
        assert_eq!(read::<StrengthLog>(&kept).unwrap(), first);
    }

    #[test]
    fn an_unknown_field_or_format_is_refused() {
        let mut typo = log();
        typo["exercises"][0]["sets"][0]["rpe"] = json!(8);
        assert!(read::<StrengthLog>(&typo).unwrap_err().0.contains("rpe"));
        let mut newer = log();
        newer["format"] = json!(2);
        assert_eq!(
            read::<StrengthLog>(&newer).unwrap_err().0,
            "format 2 is not known here"
        );
        let mut none = log();
        none.as_object_mut().unwrap().remove("format");
        assert!(read::<StrengthLog>(&none).is_err());
    }

    #[test]
    fn an_exercise_keeps_its_ids_and_clinician_apart() {
        let value = json!({
            "format": 1, "by": "claude", "name": "Side plank", "mode": "hold", "load": "none",
            "unilateral": true, "start_side": "right",
            "ids": { "garmin": "PLANK/SIDE_PLANK" },
            "cues": ["Hips high"],
            "clinician": { "text": "Hold 20 seconds.", "who": "the physio", "date": "2030-01-05" },
        });
        let exercise: Exercise = read(&value).unwrap();
        assert_eq!(exercise.ids["garmin"], "PLANK/SIDE_PLANK");
        assert_eq!(kept(&exercise).unwrap(), value);
    }

    #[test]
    fn a_pound_is_exact() {
        assert!((Unit::Lb.kg() * 100.0 - 45.359_237).abs() < 1e-12);
    }
}
