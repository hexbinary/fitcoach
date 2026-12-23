//! Failures: one JSON object on stderr and a fixed exit code.

use std::io::Write as _;
use std::process::ExitCode;

use fitcoach_store::{FolderError, RawError, RecordError};
use serde_json::{Value, json};

const INTERNAL: u8 = 1;
const INVALID_INPUT: u8 = 2;

/// What a failed command reports.
#[derive(Debug)]
pub(crate) struct AppError {
    exit: u8,
    kind: &'static str,
    message: String,
    problems: Vec<String>,
}

impl AppError {
    pub(crate) fn internal(message: impl Into<String>) -> Self {
        Self {
            exit: INTERNAL,
            kind: "internal",
            message: message.into(),
            problems: Vec::new(),
        }
    }

    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self {
            exit: INVALID_INPUT,
            kind: "invalid_input",
            message: message.into(),
            problems: Vec::new(),
        }
    }

    /// Refused, with every problem found, each naming its field.
    pub(crate) fn refused(message: impl Into<String>, problems: Vec<String>) -> Self {
        Self {
            problems,
            ..Self::invalid(message)
        }
    }

    /// A failure of the program, not of what was asked.
    pub(crate) const fn is_internal(&self) -> bool {
        self.exit == INTERNAL
    }

    /// What went wrong, in a sentence.
    pub(crate) fn message(&self) -> &str {
        &self.message
    }

    /// What is printed, for a result that goes on despite it.
    pub(crate) fn object(&self) -> Value {
        let mut object = json!({ "error": self.kind, "message": self.message });
        if !self.problems.is_empty() {
            object["problems"] = json!(self.problems);
        }
        object
    }

    /// Prints the JSON object on stderr and returns the exit code.
    pub(crate) fn report(self) -> ExitCode {
        let object = self.object();
        // Nothing useful is left to do if stderr is closed.
        let _ = writeln!(std::io::stderr().lock(), "{object}");
        ExitCode::from(self.exit)
    }
}

impl From<FolderError> for AppError {
    fn from(err: FolderError) -> Self {
        match err {
            FolderError::Io { .. } => Self::internal(err.to_string()),
            _ => Self::invalid(err.to_string()),
        }
    }
}

impl From<RawError> for AppError {
    fn from(err: RawError) -> Self {
        match err {
            RawError::BackupExists(_) | RawError::Newer { .. } | RawError::NeedsUpgrade { .. } => {
                Self::invalid(err.to_string())
            }
            _ => Self::internal(err.to_string()),
        }
    }
}

impl From<RecordError> for AppError {
    fn from(err: RecordError) -> Self {
        match err {
            RecordError::Newer { .. } => Self::invalid(err.to_string()),
            _ => Self::internal(err.to_string()),
        }
    }
}

/// Help and version print normally; anything else clap refuses is an
/// `invalid_input` error.
pub(crate) fn from_clap(err: &clap::Error) -> ExitCode {
    use clap::error::ErrorKind;
    match err.kind() {
        ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => {
            let _ = write!(std::io::stdout().lock(), "{err}");
            ExitCode::SUCCESS
        }
        ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand | ErrorKind::MissingSubcommand => {
            AppError::invalid("a command is needed: see `fitcoach --help`").report()
        }
        _ => {
            let text = err.to_string();
            let first = text.lines().next().unwrap_or("invalid command line");
            AppError::invalid(first.trim_start_matches("error: ")).report()
        }
    }
}
