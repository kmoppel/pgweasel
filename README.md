# pgweasel

A simple and fast CLI usage oriented PostgreSQL log parser, somewhat similar to [pgBadger](https://github.com/darold/pgbadger)
(the most popular PostgreSQL log parser out there).

pgweasel tries to:

* be an order of magnitude faster than pgBadger
* be way simpler - less flags, operating rather via commands and sub-commands
* focus on CLI interactions only - no html / json output
* be more container and cloud-friendly - no deps, a single binary
* require zero configuration - does its best to guess log_line_prefix and everything else it needs
* be more user-friendly - handles relative time inputs, subcommand aliases, focuses on Pareto needs

## Table of Contents

1. [Status](#status)
2. [Installation](#installation)
3. [Usage](#usage)
4. [Contributing](#contributing)
5. [License](#license)

## Status

This project is in BETA. Command / subcommands "API" might change.

macOS & Linux targets pass tests. Windows - needs testers.

### Supported log formats

* Plain text (stderr) logs - `log_line_prefix` is detected automatically, incl. Debian / RDS / Azure / CloudSQL defaults
* CSV logs (`*.csv`)
* Compressed `*.gz` and `*.zip` files
* Directories - all log files inside are processed

## Installation

### Download latest binaries from GitHub

You can download binaries from [GitHub Releases](https://github.com/kmoppel/pgweasel/releases/tag/latest).

Or run something like (for Linux x86):

```
wget -O ~/.local/bin/pgweasel https://github.com/kmoppel/pgweasel/releases/download/latest/pgweasel-x86_64-unknown-linux-gnu
chmod +x ~/.local/bin/pgweasel
pgweasel -h
```

Or on Apple Silicon Macs:

```
curl -L -o ~/.local/bin/pgweasel https://github.com/kmoppel/pgweasel/releases/download/latest/pgweasel-aarch64-apple-darwin
chmod +x ~/.local/bin/pgweasel
pgweasel -h
```

Prebuilt binaries: x86_64 Linux, x86_64 and arm64 (Apple Silicon) macOS, x86_64 Windows. For other platforms (e.g. aarch64 Linux) install from source.

### Install from source

Make sure you have the Rust toolchain installed (1.92 or newer). Then:

```sh
git clone https://github.com/kmoppel/pgweasel.git
cd pgweasel
cargo build --release
```

The built binary will be in `target/release/pgweasel`.


## Usage

Here is a list of currently implemented commands

### Global options

These filters can be given before or after the subcommand
(`pgweasel -b 1h slow 1s $LOG` and `pgweasel slow 1s -b 1h $LOG` are the same):

| Flag | Short | Description |
|------|-------|-------------|
| `--begin` | `-b` | Show entries from a given time, relative interval or `today` (e.g. `10m`, `2025-05-21 12:00:00`) |
| `--end` | `-e` | Show entries up to a given time, relative interval or `today` |
| `--mask` | `-m` | Timestamp prefix mask – show all events matching the prefix (e.g. `2025-05-21 12:57`) |
| `--db` | | Show records for databases matching any comma-separated substring |
| `--no-db` | | Skip records for databases matching any comma-separated substring |
| `--user` | | Show records for usernames matching any comma-separated substring |
| `--no-user` | | Skip records for usernames matching any comma-separated substring; records without username metadata are retained |

`--db` / `--no-db` and `--user` / `--no-user` are mutually exclusive.

- [x] `pgweasel --db "prod,metrics" errors $LOG(s)` / `pgweasel errors --no-db "prod,metrics" $LOG(s)` - Filter database matches for any subcommand, before or after the subcommand

- [x] `pgweasel --user "admin,report" stats $LOG(s)` / `pgweasel stats --no-user "admin,report" $LOG(s)` - Filter username matches for any subcommand

These flags must be given before the subcommand:

| Flag | Short | Description |
|------|-------|-------------|
| `--debug` | `-d` | Verbose. Show debug information |
| `--context` | `-C` | Show NUM records before **and** after each matching record |
| `--before-context` | `-B` | Show NUM records before each matching record |
| `--after-context` | `-A` | Show NUM records after each matching record |

- [x] `pgweasel -d errors $LOG(s)` - Show errors plus debug info (processed files, read / execution times)

### errors [ error | err ]

`-l` / `--level` sets the minimum severity: `debug5`..`debug1`, `log`, `info`, `notice`, `warning`, `error` (default), `fatal`, `panic`.

- [x] `pgweasel errors $LOG(s)` (same as `errors list`) - Show ERROR+ (by default) log entries "as is"

- [x] `pgweasel errors --begin 10m $LOG(s)` - Show entries from last 10min

- [x] `pgweasel errors -l warning $LOG(s)` - Show WARNING+ entries

- [x] `pgweasel errors top ./tests/files/debian_default2.log` - Show the 20 most frequent ERROR+ messages. Use `--max N` to show more, `-l` to change severity

- [x] `pgweasel plans $LOG(s)` - Show query plans logged by the auto_explain extension (aliases: `plan`, `explain`)

- [x] `pgweasel plans slow 100ms $LOG(s)` - Show auto_explain plans at or above a minimum duration (for example `100ms`, `1s`, or `1 second`)

- [x] `pgweasel plans top --max 10 $LOG(s)` - Show the slowest auto_explain plans (`10` by default)

- [x] `pgweasel -m "2025-05-21 13:00:00" errors -l log testdata/csvlog_pg14.csv` - Show LOG+ entries with timestamp beginning with '2025-05-21 13:00:00'

- [x] `pgweasel -m "2025-05-08 12:25:47" errors -l log testdata/csvlog1.csv.gz` - Show LOG+ entries with timestamp beginning with '2025-05-08 12:25:47'

- [x] `pgweasel errors hist $LOG` (`histogram`) - Show a basic vertical histogram of error counts. Default --bucket=1h

- [x] `pgweasel errors hist --bucket 3m -l debug5 $LOG` - Show a histogram for all events, not only errors, using --bucket=3m

### locks [ loc | lock | deadlock | deadlocks ]

- [x] `pgweasel locks ./tests/files/locking.log` Only show locking entries (incl. deadlocks, recovery conflicts)

### peaks [ peak ]

- [x] `pgweasel peaks $LOG(s)` - Show the "busiest" time periods with most log events, using a 10min bucket by default. Each period also lists its WARNING+ counts.

- [x] `pgweasel peaks --bucket 1m --max 5 $LOG(s)` - Show the 5 busiest 1-minute periods.

### slow

- [x] `pgweasel slow 1s ./testdata/csvlog_pg14.csv` - Show LOG entries that took longer than 1 second. The first argument is a duration threshold, not a time window.

- [x] `pgweasel slow 1s -b 1h $LOG(s)` - Show queries slower than 1 second from the last hour.

- [x] `pgweasel slow 1s -b "2025-05-21 13:00:00" -e "2025-05-21 13:05:00" ./testdata/csvlog_pg14.csv` - Show queries slower than 1 second between 13:00 and 13:05. Begin / end timestamps without a timezone are read in the log's own timezone, so they match the times written in the log. Add a timezone (e.g. `"2025-05-21 13:00:00 UTC"`) to give a fixed moment instead. Relative intervals and `today` use your local clock.

- [x] `pgweasel slow top ./testdata/cloudsql.log` - Show top 10 slowest queries.

- [x] `pgweasel slow agg $LOG(s)` (`aggregate` | `cumulative`) - Summed most time consuming queries - equivalent of pgBadger's "Time consuming queries". Showing the top 10 by total runtime. Use `--max N` to change the limit.

- [x] `pgweasel slow freq --max 20 $LOG(s)` (`frequent`) - Show the most frequently occurring identical and literal-anonymized SQL, ranked by occurrence count. The default limit is 10.

- [x] `pgweasel slow stats $LOG(s)` (`stat`) - Show query count, maximum, mean, p90, and p95 runtimes grouped by SQL command tag.

- [x] `pgweasel slow stats --grep 'items' $LOG(s)` - Limit statistics to log records matching a case-insensitive regular expression.

### temp [ temps | tmp ]

Shows temporary file usage (on-disk sorts, hashes), logged when `log_temp_files` is set. Parts of a parallel query fileset (e.g. `pgsql_tmp245960.0.fileset/o53of64.p0.0`) are summed into one entry per fileset. Sizes use 1024-based units like Postgres (`kB`, `MB`, `GB`).

- [x] `pgweasel temp ./testdata/temp_files.log` - List all temporary files in time order.

- [x] `pgweasel temp --min-size 100MB $LOG(s)` - Only list temporary files of at least 100 MB. Filesets are compared by their summed size.

- [x] `pgweasel temp top $LOG(s)` - Show top 10 biggest temporary files. Use `--max N` to show more.

- [x] `pgweasel temp summary $LOG(s)` (`sum` | `stats` | `stat`) - Show count, total, average and max size of all temporary files, simple files and filesets.

Query text (the following `STATEMENT` line) is not shown yet, see #36. Filesets from parallel workers have no user / database in the log prefix, so `--db` / `--user` filters skip them, see #35.

### stats

- [x] `pgweasel stats $LOG(s)` - Summarize all log records, including:
  - event totals and counts by severity
  - first and last event times and events per minute
  - connections and disconnections
  - query-duration quantiles (0.50, 0.90, and 0.99)
  - timed and forced checkpoints, plus the longest checkpoint
  - autovacuum and autoanalyze counts and longest durations by table

### system [ sys | pg | postgre | postgres ]

- [x] `pgweasel system testdata/debian_default.log` Show lifecycle / Postgres internal events, i.e. autovacuum, replication, extensions, config changes etc

### autovacuum [ av ]

- [x] `pgweasel autovacuum $LOG(s)` - Summarize average, minimum, and maximum I/O timings and rates, buffer usage, and WAL usage for automatic vacuum records.
- [x] `pgweasel autovacuum top [--max N] $LOG(s)` - Show the N (default 10) longest running automatic vacuum and analyze operations by elapsed time, with log time, type, table, CPU user / system time, read / write rates and WAL bytes.

### connections [ conn | conns ]

- [x] `pgweasel connections ./tests/files/azure_connections.log` Show connections counts by total, db, user, application name. Assumes log_connections enabled. Output is sorted by count descending.

### grep

- [x] `pgweasel grep "deadlock" $LOG(s)` Show log records containing the search term (case-insensitive)

- [x] `pgweasel -A 2 grep "deadlock" $LOG(s)` Show matching records plus 2 records after each match

- [x] `pgweasel -B 1 grep "FATAL" $LOG(s)` Show matching records plus 1 record before each match

- [x] `pgweasel -C 2 grep "checkpoint" $LOG(s)` Show matching records plus 2 records on both sides

## Contributing

All kinds of feedback and help (PR-s, co-maintainer) would be much appreciated. Hopefully pgweasel will grow into a community project with rock solid quality.

When creating a PR, make sure these pass:

```sh
cargo test
cargo fmt --all -- --check
cargo clippy --all-targets -- -W clippy::pedantic
```

Have sample log files?
I've scraped the Postgres mailing archives for *.log attachments (in testdata folder), but there are not many sadly... so if you have some real-life logs from busy or somehow "troublesome" instances, not containing secrets - please add one via PR or provide some S3 etc link under issues. Thank you!

### Releasing

Every push to `main` refreshes the rolling [`latest`](https://github.com/kmoppel/pgweasel/releases/tag/latest) release. For a versioned release, set `version` in `Cargo.toml`, merge to `main`, then push a matching tag:

```sh
git tag v0.1.0
git push origin v0.1.0
```

CI fails if the tag does not match the `Cargo.toml` version. Tags with a suffix (e.g. `v0.2.0-rc1`) are published as pre-releases.

## License

pgweasel is free software distributed under the [Apache License](./LICENSE).
