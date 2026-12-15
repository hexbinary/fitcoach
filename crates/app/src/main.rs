//! `fitcoach`: the program that connects everything.
//!
//! Results go to stdout as JSON. Every failure is one JSON object on stderr
//! with a fixed exit code, and nothing ever prompts.

mod fail;
mod paths;

use std::io::Write as _;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use serde_json::{Value, json};

use crate::fail::AppError;

/// A personal endurance and strength coach you run for yourself.
#[derive(Debug, Parser)]
#[command(
    name = "fitcoach",
    version,
    after_help = "Your data is kept in one folder outside this program. Set \
        FITCOACH_HOME to choose another.\n\nExit codes: 0 ok, 1 internal, 2 invalid input."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Show where your data is kept. Changes nothing.
    Status,
}

fn main() -> ExitCode {
    let result = match Cli::try_parse() {
        Ok(cli) => run(&cli.command),
        Err(err) => return fail::from_clap(&err),
    };
    match result.and_then(|value| print(&value)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => err.report(),
    }
}

fn run(command: &Command) -> Result<Value, AppError> {
    match command {
        Command::Status => {
            let folder = paths::data_folder()?;
            Ok(json!({
                "version": env!("CARGO_PKG_VERSION"),
                "data_folder": folder.path().display().to_string(),
                "data_folder_exists": folder.exists(),
            }))
        }
    }
}

fn print(value: &Value) -> Result<(), AppError> {
    writeln!(std::io::stdout().lock(), "{value}")
        .map_err(|err| AppError::internal(format!("writing the result: {err}")))
}
