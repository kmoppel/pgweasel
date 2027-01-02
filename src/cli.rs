use std::path::PathBuf;

use clap::{Arg, ArgAction, Command, arg, value_parser};

use crate::Severity;

pub fn cli() -> Command {
    Command::new("pgweasel")
        .about("A PostgreSQL log parser")
        .version(env!("CARGO_PKG_VERSION"))
        .arg(arg!(--debug <DEBUG>).short('d').help("Verbose. Show debug information").action(ArgAction::SetTrue))
        .arg(arg!(--mask <MASK>).short('m').global(true).help("Postgres log timestamp mask (e.g. \"2025-05-21 12:57\" - will show all events at 12:57)"))
        .arg(arg!(--begin <BEGIN>).short('b').global(true).help("Show events from this time: a timestamp (e.g. \"2025-05-21 12:00\"), a relative interval (e.g. 10m, 2h) or \"today\". A timestamp without a timezone is read in the log's own timezone; add one (e.g. \"2025-05-21 12:00:00 UTC\") for a fixed moment"))
        .arg(arg!(--end <END>).short('e').global(true).help("Show events up to this time: a timestamp, a relative interval or \"today\""))
        .arg(
            arg!(--db <DATABASE>)
                .global(true)
                .conflicts_with("no-db")
                .help("Only show records for databases containing any comma-separated substring"),
        )
        .arg(
            arg!(--"no-db" <DATABASE>)
                .global(true)
                .help("Skip records for databases containing any comma-separated substring"),
        )
        .arg(
            arg!(--user <USERNAME>)
                .global(true)
                .conflicts_with("no-user")
                .help("Only show records for usernames containing any comma-separated substring"),
        )
        .arg(
            arg!(--"no-user" <USERNAME>)
                .global(true)
                .help("Skip records for usernames containing any comma-separated substring"),
        )
        .arg(
            arg!(--context <NUM>)
                .short('C')
                .help("Show NUM records before and after each match")
                .value_parser(value_parser!(usize)),
        )
        .arg(
            arg!(--"before-context" <NUM>)
                .short('B')
                .help("Show NUM records before each match")
                .value_parser(value_parser!(usize)),
        )
        .arg(
            arg!(--"after-context" <NUM>)
                .short('A')
                .help("Show NUM records after each match")
                .value_parser(value_parser!(usize)),
        )
        .subcommand_required(true)
        .subcommand(errors_command())
        .subcommand(
            Command::new("locks")
                .alias("loc")
                .alias("lock")
                .alias("deadlock")
                .alias("deadlocks")
                .about("Only show locking (incl. deadlocks, recovery conflicts) entries")
                .args(filelist_args())
                .args_conflicts_with_subcommands(true)
        )
        .subcommand(peaks_command())
        .subcommand(plans_command())
        .subcommand(checkpoints_command())
        .subcommand(slow_command())
        .subcommand(temp_command())
        .subcommand(
            Command::new("system")
                .args_conflicts_with_subcommands(true)
                .about("Show lifecycle / Postgres internal events, i.e. autovacuum, replication, extensions, config changes etc")
                .alias("sys")
                .alias("pg")
                .alias("postgre")
                .alias("postgres")
                .args(filelist_args())
                .args_conflicts_with_subcommands(true)
        )
        .subcommand(
            Command::new("connections")
                .args_conflicts_with_subcommands(true)
                .about("Show connections counts by total, db, user, application name. Assumes log_connections enabled")
                .alias("conns")
                .alias("conn")
                .args(filelist_args())
                .args_conflicts_with_subcommands(true)
        )
        .subcommand(autovacuum_command())
        .subcommand(
            Command::new("stats")
                .about("Summary of log events - counts / frequency of errors, connections, checkpoints, autovacuums")
                .args_conflicts_with_subcommands(true)
                .args(filelist_args())
        )
        .subcommand(grep_command())
}

fn grep_command() -> Command {
    Command::new("grep")
        .about("Show log lines containing the given search term")
        .arg(arg!(<TERM>).help("Search term to look for in log lines"))
        .args(filelist_args())
}

fn plans_command() -> Command {
    Command::new("plans")
        .alias("plan")
        .alias("explain")
        .about("Show auto_explain query plans")
        .subcommand(
            Command::new("slow")
                .about("Show auto_explain plans with at least the given duration")
                .arg(arg!(<THRESHOLD>).help("Minimum duration, e.g. 100ms, 1s, or 2 seconds"))
                .args(filelist_args()),
        )
        .subcommand(
            Command::new("top")
                .about("Show the slowest auto_explain query plans")
                .arg(
                    arg!(--max <MAX>)
                        .help("Max number of plans to show (default 10)")
                        .value_parser(value_parser!(usize))
                        .default_value("10"),
                )
                .args(filelist_args()),
        )
        .args(filelist_args())
        .args_conflicts_with_subcommands(true)
}

fn autovacuum_command() -> Command {
    Command::new("autovacuum")
        .alias("av")
        .about("Summarize I/O, buffer, and WAL statistics from automatic vacuum records")
        .subcommand(
            Command::new("top")
                .about("Show the longest running automatic vacuum and analyze operations")
                .arg(
                    arg!(--max <MAX>)
                        .help("Max number of runs to show (default 10)")
                        .value_parser(value_parser!(usize))
                        .default_value("10"),
                )
                .args(filelist_args()),
        )
        .args(filelist_args())
        .args_conflicts_with_subcommands(true)
}

fn checkpoints_command() -> Command {
    Command::new("checkpoints")
        .alias("cp")
        .alias("check")
        .about("Show entries generated by the PostgreSQL checkpointer process")
        .subcommand(
            Command::new("top")
                .about("Show the 10 slowest completed checkpoints")
                .args(filelist_args()),
        )
        .subcommand(
            Command::new("stat")
                .alias("stats")
                .about("Summarize completed checkpoints and checkpoint types")
                .args(filelist_args()),
        )
        .args_conflicts_with_subcommands(true)
        .args(filelist_args())
}

fn peaks_command() -> Command {
    Command::new("peaks")
        .alias("peak")
        .about("Show the \"busiest\" time periods with most log events")
        .arg(
            arg!(--bucket <INTERVAL>)
                .help("Length of a time period, e.g. 1m, 10m, 1h. Defaults to 10m")
                .value_parser(value_parser!(String))
                .default_value("10m"),
        )
        .arg(
            arg!(--max <MAX>)
                .help("Max number of busiest periods to show (default 10)")
                .value_parser(value_parser!(usize))
                .default_value("10"),
        )
        .args(filelist_args())
        .args_conflicts_with_subcommands(true)
}

fn slow_command() -> Command {
    Command::new("slow")
        .subcommand(
            Command::new("top")
                .about("Show top 10 slowest queries")
                .args(filelist_args()),
        )
        .subcommand(
            Command::new("agg")
                .alias("aggregate")
                .alias("cumulative")
                .about(
                    "Sum runtimes of identical or literal-anonymized queries and show the top results (aliases: aggregate, cumulative)",
                )
                .arg(
                    arg!(--max <MAX>)
                        .help("Max number of aggregated queries to show (default 10)")
                        .value_parser(value_parser!(usize))
                        .default_value("10"),
                )
                .args(filelist_args()),
        )
        .subcommand(
            Command::new("freq")
                .alias("frequent")
                .about(
                    "Show the most frequent identical or literal-anonymized queries (alias: frequent)",
                )
                .arg(
                    arg!(--max <MAX>)
                        .help("Max number of frequent queries to show (default 10)")
                        .value_parser(value_parser!(usize))
                        .default_value("10"),
                )
                .args(filelist_args()),
        )
        .subcommand(
            Command::new("stats")
                .alias("stat")
                .about("Show runtime statistics grouped by SQL command tag (alias: stat)")
                .arg(
                    arg!(--grep <REGEX>)
                        .help("Only include records matching this case-insensitive regular expression"),
                )
                .args(filelist_args()),
        )
        .args_conflicts_with_subcommands(true)
        .about("Show queries taking longer than given threshold")
        .arg(
            arg!(<THRESHOLD>)
                .help("Duration threshold, e.g. 10s, 500ms. Queries running longer are shown"),
        )
        .args(filelist_args())
}

fn temp_command() -> Command {
    Command::new("temp")
        .alias("temps")
        .alias("tmp")
        .about("Show temporary file usage (on-disk sorts, hashes). Assumes log_temp_files enabled. Parallel query fileset parts are summed into one entry")
        .subcommand(
            Command::new("top")
                .about("Show biggest temporary files by size")
                .arg(
                    arg!(--max <MAX>)
                        .help("Max number of temporary files to show (default 10)")
                        .value_parser(value_parser!(usize))
                        .default_value("10"),
                )
                .args(filelist_args()),
        )
        .subcommand(
            Command::new("summary")
                .alias("sum")
                .alias("stats")
                .alias("stat")
                .about("Show count, total, average and max temporary file sizes")
                .args(filelist_args()),
        )
        .args_conflicts_with_subcommands(true)
        .arg(
            arg!(--"min-size" <SIZE>)
                .help("Only show temporary files at least this large, e.g. 10MB, 512kB, 1GB (1024-based). Filesets are compared by summed size")
                .value_parser(crate::size::parse_size),
        )
        .args(filelist_args())
}

fn errors_command() -> Command {
    Command::new("errors")
        .about("Show or summarize error messages")
        .alias("error")
        .alias("err")
        .args_conflicts_with_subcommands(true)
        .args(level_args())
        .args(filelist_args())
        .subcommand(
            Command::new("list")
                .about("Default subcommand of error. Show error messages")
                .args(level_args())
                .args(filelist_args()),
        )
        .subcommand(
            Command::new("top")
                .about("Shows top most frequent error messages")
                .args(level_args())
                .arg(
                    arg!(--max <MAX>)
                        .help("Max number of top errors to show (default 20)")
                        .value_parser(value_parser!(usize))
                        .default_value("20"),
                )
                .args(filelist_args()),
        )
        .subcommand(
            Command::new("hist")
                .about("Show histogram of error occurrences over time")
                .alias("histogram")
                .args(level_args())
                .arg(
                    arg!(--bucket <INTERVAL>)
                        .help("Interval for histogram buckets, e.g. 10s, 1m, 1h. Defaults to 1h")
                        .value_parser(value_parser!(String))
                        .default_value("1h"),
                )
                .args(filelist_args()),
        )
}

fn level_args() -> Vec<Arg> {
    vec![
        arg!(--level <SEVERITY>)
            .short('l')
            .value_parser(value_parser!(Severity)),
    ]
}

fn filelist_args() -> Vec<Arg> {
    vec![arg!(<PATH> ..."Log files to analyze").value_parser(clap::value_parser!(PathBuf))]
}
