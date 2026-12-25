//! The athlete's own limits, each with a date and a source (ADR-0014).

use clap::Subcommand;
use fitcoach_api::{Basis, FORMAT, Limit, Threshold, kind, read};
use fitcoach_core::{Sport, threshold};
use fitcoach_store::{Content, DataFolder, RawStore, Source};
use jiff::Timestamp;
use jiff::civil::Date;
use serde_json::{Value, json};

use crate::fail::AppError;
use crate::{Who, by_value, enter, list};

/// What to do with limits.
#[derive(Debug, Subcommand)]
pub(crate) enum Action {
    /// Keep a limit from a day on. Earlier ones still count for the days
    /// before it. The same limit, sport and day again corrects it.
    Set {
        /// `easy_hr` (a range), `max_hr`, `aerobic_hr`, `lactate_hr` or
        /// `ftp_w`.
        #[arg(value_parser = limit)]
        limit: Limit,
        /// Such as `150`, or `120-130` for a range.
        value: String,
        /// The first day it holds.
        #[arg(long, value_name = "YYYY-MM-DD")]
        from: Date,
        /// `test`, `clinician`, `estimate`, `device` or `choice`.
        #[arg(long, value_parser = basis)]
        basis: Basis,
        /// Where it comes from, in words.
        #[arg(long)]
        source: String,
        /// For this sport only.
        #[arg(long, value_parser = list::sport)]
        sport: Option<Sport>,
        #[command(flatten)]
        who: Who,
    },
    /// List the limits, and which of them hold on a day.
    List {
        /// That day. Otherwise today.
        #[arg(long, value_name = "YYYY-MM-DD")]
        date: Option<Date>,
    },
    /// Take back a limit entered by mistake.
    Withdraw {
        /// Its id, as `threshold list` gives it.
        id: String,
        #[command(flatten)]
        who: Who,
    },
}

fn limit(name: &str) -> Result<Limit, String> {
    let found = Limit::ALL.into_iter().find(|l| l.name() == name);
    found.ok_or_else(|| format!("it is one of {}", Limit::ALL.map(Limit::name).join(", ")))
}

fn basis(name: &str) -> Result<Basis, String> {
    let found = Basis::ALL.into_iter().find(|b| b.name() == name);
    found.ok_or_else(|| format!("it is one of {}", Basis::ALL.map(Basis::name).join(", ")))
}

/// Two numbers with a dash between them.
pub(crate) fn range(text: &str) -> Result<(f64, f64), String> {
    let parts = text.split_once('-');
    let numbers = parts.and_then(|(low, high)| Some((number(low)?, number(high)?)));
    numbers
        .filter(|(low, high)| low < high)
        .ok_or_else(|| "it is a range, such as 120-130".to_owned())
}

fn number(text: &str) -> Option<f64> {
    text.trim().parse().ok().filter(|n: &f64| n.is_finite())
}

pub(crate) fn run(folder: &DataFolder, action: Action, today: Date) -> Result<Value, AppError> {
    match action {
        Action::Set {
            limit,
            value,
            from,
            basis,
            source,
            sport,
            who,
        } => {
            let (low, value) = match number(&value) {
                Some(value) => (None, value),
                None => range(&value)
                    .map(|(low, high)| (Some(low), high))
                    .map_err(|_| {
                        AppError::invalid("the value is a number, or a range such as 120-130")
                    })?,
            };
            let entered = Threshold {
                format: FORMAT,
                by: who.by,
                limit,
                sport: sport.map(|sport| sport.name().to_owned()),
                low,
                value,
                from,
                basis,
                source,
                withdrawn: false,
            };
            let entry = enter::Entry {
                command: "threshold set",
                kind: kind::THRESHOLD,
                id: Some(threshold::id(&entered)),
                value: serde_json::to_value(&entered)
                    .map_err(|err| AppError::internal(err.to_string()))?,
                saved_at: Timestamp::now(),
                exists: enter::Exists::Either,
                check: true,
            };
            enter::enter(folder, entry)
        }
        Action::List { date } => {
            let day = date.unwrap_or(today);
            let mut all = match RawStore::open_existing(folder)? {
                Some(raw) => all(&raw)?,
                None => Vec::new(),
            };
            all.retain(|t| !t.withdrawn);
            all.sort_by(|a, b| (a.limit, &a.sport, b.from).cmp(&(b.limit, &b.sport, a.from)));
            let shown = |t: &Threshold| {
                let sport = t.sport.as_deref().and_then(|name| list::sport(name).ok());
                let holds = threshold::in_force(&all, t.limit, sport, day) == Some(t);
                let mut value = told(t);
                value["id"] = json!(threshold::id(t));
                value["holds"] = json!(holds);
                value["by"] = by_value(t.by);
                value
            };
            Ok(json!({ "date": day, "thresholds": all.iter().map(shown).collect::<Vec<_>>() }))
        }
        Action::Withdraw { id, who } => {
            let by = by_value(who.by);
            let now = Timestamp::now();
            enter::amend(
                folder,
                "threshold withdraw",
                kind::THRESHOLD,
                &id,
                now,
                |v| {
                    v["withdrawn"] = true.into();
                    v["by"] = by;
                },
            )
        }
    }
}

/// Every limit as it was last entered.
pub(crate) fn all(raw: &RawStore) -> Result<Vec<Threshold>, AppError> {
    let mut found = Vec::new();
    for (id, content) in raw.latest_all(Source::Entered, kind::THRESHOLD)? {
        if let Content::Json(value) = content {
            let limit = read(&value);
            found.push(limit.map_err(|err| AppError::internal(format!("threshold {id}: {err}")))?);
        }
    }
    Ok(found)
}

/// A limit, with where it comes from.
pub(crate) fn told(threshold: &Threshold) -> Value {
    let mut value = json!({
        "limit": threshold.limit.name(),
        "value": list::rounded(threshold.value, 0),
        "from": threshold.from,
        "basis": threshold.basis.name(),
        "source": threshold.source,
    });
    if let Some(low) = threshold.low {
        value["low"] = list::rounded(low, 0);
    }
    if let Some(sport) = &threshold.sport {
        value["sport"] = json!(sport);
    }
    value
}
