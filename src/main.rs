//! # pgweasel
//!
//! A simple CLI usage oriented ``PostgreSQL`` log parser, to complement pgBadger.
//!
//! pgweasel tries to:
//!  - be an order of magnitude faster than pgBadger
//!  - way simpler, with less flags, operating rather via commands and sub-commands
//!  - focus on CLI interactions only - no html / json
//!  - more cloud-friendly - no deps, a single binary
//!  - zero config - not dependent on Postgres ``log_line_prefix``
//!  - be more user-friendly - handle relative time inputs, auto-detect log files, subcommand aliases
//!
//! # Features
//!
//!  - errors
//!    - [x] list
//!    - [x] top
//!    - [x] histogram
//!  - [x] locks
//!  - [x] plans
//!  - [x] peaks
//!  - [x] slow
//!   - [x] filter by threshold
//!   - [x] top slow queries
//!   - [ ] stat
//!  - [x] temp
//!   - [x] list with --min-size
//!   - [x] top
//!   - [x] summary
//!  - [ ] stats
//!  - [x] system
//!  - [ ] connections

// Uncomment the following line to enable all clippy lints & pedantic mode
// #![warn(clippy::all, clippy::pedantic)]

// TODO: make sure no unwrap/expect/panic are not used in the code
// #![deny(
//     clippy::unwrap_used,
// clippy::expect_used,
// clippy::panic
// )]

use std::time::Duration;

use humantime::parse_duration;
use log::{debug, error};

use crate::{
    aggregators::{
        Aggregator, AutovacuumAggregator, CheckpointStatsAggregator, CheckpointsAggregator,
        ConnectionsAggregator, ErrorFrequencyAggregator, ErrorHistogramAggregator, PeaksAggregator,
        SlowQueryTotalAggregator, SlowStatsAggregator, StatsAggregator, TempFilesAggregator,
        TempFilesMode, TopAutovacuum, TopCheckpoints, TopPlans, TopSlowQueries,
    },
    convert_args::ConvertedArgs,
    filters::{Filter, FilterSlow},
    output_results::output_results,
    severity::Severity,
};

mod aggregators;
mod cli;
mod convert_args;
mod duration;
mod error;
mod filters;
mod format;
mod output_results;
mod severity;
mod size;
mod util;

pub use self::error::{Error, Result};

#[cfg(feature = "dhat-heap")]
#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

fn main() -> Result<()> {
    #[cfg(feature = "dhat-heap")]
    let _profiler = dhat::Profiler::new_heap();

    let cli = cli::cli();
    let matches = cli.clone().get_matches();
    reject_split_global_conflicts(&cli, &matches);

    let mut converted_args: ConvertedArgs = ConvertedArgs::parse_from_matches(matches.clone())?;
    converted_args = converted_args.expand_dirs()?;

    let mut aggregators: Vec<Box<dyn Aggregator>> = Vec::new();
    let mut filters = global_filters(&matches);

    match matches.subcommand() {
        Some(("errors", sub_matches)) => {
            handle_errors_command(sub_matches, converted_args, &mut aggregators, &filters)?;
        }
        Some(("locks", _)) => {
            filters.push(Box::new(crate::filters::LockingFilter::new()));
            output_results(&converted_args, Severity::Log, &mut aggregators, &filters)?;
        }
        Some(("plans", sub_matches)) => {
            if let Some(("top", top_matches)) = sub_matches.subcommand() {
                let limit = *top_matches.get_one::<usize>("max").unwrap_or(&10);
                aggregators.push(Box::new(TopPlans::new(limit)));
                converted_args.print_details = false;
            }
            let plan_filter = if let Some(("slow", slow_matches)) = sub_matches.subcommand() {
                let threshold = slow_matches
                    .get_one::<String>("THRESHOLD")
                    .map_or(Ok(Duration::ZERO), |threshold| parse_duration(threshold))?;
                crate::filters::PlanFilter::with_min_duration(threshold)
            } else {
                crate::filters::PlanFilter::new()
            };
            filters.push(Box::new(plan_filter));
            output_results(&converted_args, Severity::Log, &mut aggregators, &filters)?;
        }
        Some(("system", _)) => {
            filters.push(Box::new(crate::filters::SystemFilter::new()));
            output_results(&converted_args, Severity::Log, &mut aggregators, &filters)?;
        }
        Some(("checkpoints", sub_matches)) => {
            filters.push(Box::new(crate::filters::CheckpointFilter::new()));
            match sub_matches.subcommand_name() {
                Some("top") => aggregators.push(Box::new(TopCheckpoints::new(10))),
                Some("stat") => aggregators.push(Box::new(CheckpointStatsAggregator::new())),
                _ => aggregators.push(Box::new(CheckpointsAggregator::new())),
            }
            converted_args.print_details = false;
            output_results(&converted_args, Severity::Log, &mut aggregators, &filters)?;
        }
        Some(("connections", _)) => {
            aggregators.push(Box::new(ConnectionsAggregator::new()));
            converted_args.print_details = false;
            output_results(&converted_args, Severity::Log, &mut aggregators, &filters)?;
        }
        Some(("autovacuum", sub_matches)) => {
            handle_autovacuum_command(sub_matches, converted_args, &mut aggregators, &filters)?;
        }
        Some(("grep", sub_matches)) => {
            let term = sub_matches
                .get_one::<String>("TERM")
                .expect("TERM is required");
            filters.push(Box::new(crate::filters::FilterContainsCi::new(term)));
            output_results(&converted_args, Severity::Log, &mut aggregators, &filters)?;
        }
        Some(("stats", _)) => {
            aggregators.push(Box::new(StatsAggregator::new()));
            converted_args.print_details = false;
            output_results(
                &converted_args,
                Severity::Debug5,
                &mut aggregators,
                &filters,
            )?;
        }
        Some(("peaks", sub_matches)) => {
            let bucket = sub_matches
                .get_one::<String>("bucket")
                .map_or(Ok(Duration::from_mins(10)), |s| parse_duration(s))?;
            let limit = *sub_matches.get_one::<usize>("max").unwrap_or(&10);
            aggregators.push(Box::new(PeaksAggregator::new(bucket, limit)?));
            converted_args.print_details = false;
            output_results(
                &converted_args,
                Severity::Debug5,
                &mut aggregators,
                &filters,
            )?;
        }
        Some(("slow", sub_matches)) => {
            handle_slow_command(sub_matches, converted_args, &mut aggregators, &mut filters)?;
        }
        Some(("temp", sub_matches)) => {
            handle_temp_command(sub_matches, converted_args, &mut aggregators, &mut filters)?;
        }
        _ => error!("command not found"),
    }

    Ok(())
}

fn handle_autovacuum_command(
    matches: &clap::ArgMatches,
    mut converted_args: ConvertedArgs,
    aggregators: &mut Vec<Box<dyn Aggregator>>,
    filters: &Vec<Box<dyn Filter>>,
) -> Result<()> {
    if let Some(("top", top_matches)) = matches.subcommand() {
        let limit = *top_matches.get_one::<usize>("max").unwrap_or(&10);
        aggregators.push(Box::new(TopAutovacuum::new(limit)));
    } else {
        aggregators.push(Box::new(AutovacuumAggregator::new()));
    }
    converted_args.print_details = false;
    output_results(&converted_args, Severity::Log, aggregators, filters)
}

fn handle_slow_command(
    matches: &clap::ArgMatches,
    mut converted_args: ConvertedArgs,
    aggregators: &mut Vec<Box<dyn Aggregator>>,
    filters: &mut Vec<Box<dyn Filter>>,
) -> Result<()> {
    if let Some(("top", _)) = matches.subcommand() {
        debug!("Using TopSlowQueryAggregator");
        aggregators.push(Box::new(TopSlowQueries::new(10)));
        converted_args.print_details = false;
        return output_results(&converted_args, Severity::Log, aggregators, filters);
    }

    if let Some(("agg", aggregate_matches)) = matches.subcommand() {
        debug!("Using SlowQueryTotalAggregator");
        let limit = *aggregate_matches.get_one::<usize>("max").unwrap_or(&10);
        aggregators.push(Box::new(SlowQueryTotalAggregator::new(limit)));
        converted_args.print_details = false;
        return output_results(&converted_args, Severity::Log, aggregators, filters);
    }

    if let Some(("freq", frequency_matches)) = matches.subcommand() {
        debug!("Using SlowQueryTotalAggregator by frequency");
        let limit = *frequency_matches.get_one::<usize>("max").unwrap_or(&10);
        aggregators.push(Box::new(SlowQueryTotalAggregator::by_frequency(limit)));
        converted_args.print_details = false;
        return output_results(&converted_args, Severity::Log, aggregators, filters);
    }

    if let Some(("stats", stats_matches)) = matches.subcommand() {
        debug!("Using SlowStatsAggregator");
        if let Some(pattern) = stats_matches.get_one::<String>("grep") {
            filters.push(Box::new(crate::filters::FilterRegexCi::new(pattern)?));
        }
        aggregators.push(Box::new(SlowStatsAggregator::new()));
        converted_args.print_details = false;
        return output_results(&converted_args, Severity::Log, aggregators, filters);
    }

    let threshold = matches
        .get_one::<String>("THRESHOLD")
        .map_or(Ok(Duration::from_secs(3)), |threshold| {
            parse_duration(threshold)
        })?;
    filters.push(Box::new(FilterSlow::new(threshold)));
    debug!("Using FilterSlow with threshold {threshold:?}");
    output_results(&converted_args, Severity::Log, aggregators, filters)
}

/// Clap's `conflicts_with` does not catch a global flag given before the
/// subcommand and its counterpart given after it (e.g. `--db a err --no-db b`),
/// so check the merged values here.
fn reject_split_global_conflicts(cli: &clap::Command, matches: &clap::ArgMatches) {
    for (include, exclude) in [("db", "no-db"), ("user", "no-user")] {
        if matches.get_one::<String>(include).is_some()
            && matches.get_one::<String>(exclude).is_some()
        {
            cli.clone()
                .error(
                    clap::error::ErrorKind::ArgumentConflict,
                    format!("the argument '--{include}' cannot be used with '--{exclude}'"),
                )
                .exit();
        }
    }
}

/// Filters given as global options (`--db`, `--no-db`, `--user`, `--no-user`).
fn global_filters(matches: &clap::ArgMatches) -> Vec<Box<dyn Filter>> {
    let mut filters: Vec<Box<dyn Filter>> = Vec::new();

    if let Some(database) = matches.get_one::<String>("db") {
        filters.push(Box::new(crate::filters::DatabaseFilter::new(database)));
    } else if let Some(database) = matches.get_one::<String>("no-db") {
        filters.push(Box::new(crate::filters::DatabaseFilter::new_excluding(
            database,
        )));
    }
    if let Some(username) = matches.get_one::<String>("user") {
        filters.push(Box::new(crate::filters::UserFilter::new(username)));
    } else if let Some(username) = matches.get_one::<String>("no-user") {
        filters.push(Box::new(crate::filters::UserFilter::new_excluding(
            username,
        )));
    }
    filters
}

fn handle_temp_command(
    sub_matches: &clap::ArgMatches,
    mut converted_args: ConvertedArgs,
    aggregators: &mut Vec<Box<dyn Aggregator>>,
    filters: &mut Vec<Box<dyn Filter>>,
) -> Result<()> {
    let mode = match sub_matches.subcommand() {
        Some(("top", top_matches)) => TempFilesMode::Top {
            limit: *top_matches.get_one::<usize>("max").unwrap_or(&10),
        },
        Some(("summary", _)) => TempFilesMode::Summary,
        _ => TempFilesMode::List {
            min_size: *sub_matches.get_one::<u64>("min-size").unwrap_or(&0),
        },
    };
    debug!("Using TempFilesAggregator in mode {mode:?}");
    filters.push(Box::new(crate::filters::TempFileFilter::new()));
    aggregators.push(Box::new(TempFilesAggregator::new(mode)));
    converted_args.print_details = false;
    output_results(&converted_args, Severity::Log, aggregators, filters)
}

fn handle_errors_command(
    sub_matches: &clap::ArgMatches,
    mut converted_args: ConvertedArgs,
    aggregators: &mut Vec<Box<dyn Aggregator>>,
    filters: &Vec<Box<dyn Filter>>,
) -> Result<()> {
    let error_command = sub_matches.subcommand().unwrap_or(("list", sub_matches));
    match error_command {
        ("list", list_subcommand) => {
            output_results(
                &converted_args,
                *list_subcommand
                    .get_one::<Severity>("level")
                    .unwrap_or(&Severity::Error),
                aggregators,
                filters,
            )?;
        }
        ("top", top_subcommand) => {
            let limit = *top_subcommand.get_one::<usize>("max").unwrap_or(&20);
            aggregators.push(Box::new(ErrorFrequencyAggregator::new(limit)));
            converted_args.print_details = false;
            output_results(
                &converted_args,
                *top_subcommand
                    .get_one::<Severity>("level")
                    .unwrap_or(&Severity::Error),
                aggregators,
                filters,
            )?;
        }
        ("hist", hist_subcommand) => {
            converted_args.print_details = false;
            let mut interval = Duration::from_hours(1);
            if let Some(interval_str) = hist_subcommand.get_one::<String>("bucket") {
                interval = parse_duration(interval_str)?;
            }
            aggregators.push(Box::new(ErrorHistogramAggregator::new(interval)?));
            debug!(
                "Histogram severity: {:?}",
                hist_subcommand
                    .get_one::<Severity>("level")
                    .unwrap_or(&Severity::Error)
            );
            debug!("Histogram interval: {interval:?}");
            output_results(
                &converted_args,
                *hist_subcommand
                    .get_one::<Severity>("level")
                    .unwrap_or(&Severity::Error),
                aggregators,
                filters,
            )?;
        }
        (name, _) => {
            error!("Unsupported subcommand `{name}`");
        }
    }
    Ok(())
}
