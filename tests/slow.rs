use assert_cmd::cargo;
use assert_cmd::prelude::*;
use predicates::prelude::PredicateBooleanExt; // Add methods on commands
use std::process::Command; // Run programs

#[test]
fn simple_csv_slow_filter() {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.args(["slow", "1s", "./tests/files/csvlog_pg14.csv"])
        .assert()
        .success()
        .stdout(predicates::str::contains("duration: 2722.543 ms"));
}

#[test]
fn simple_log_slow_filter() {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.args(["slow", "25ms", "./tests/files/duration.log"])
        .assert()
        .success()
        .stdout(predicates::str::contains("statement: WITH RECURSIVE"));
}

#[test]
fn aggregate_top_slow() {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.args(["slow", "top", "./tests/files/duration.log"])
        .assert()
        .success()
        .stdout(predicates::str::contains("Top 10 slowest queries:\n\n---"))
        .stdout(predicates::str::contains("--- 25.761ms ---"));
}

#[test]
fn aggregate_slow_queries_by_anonymized_sql() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("aggregate.log");
    std::fs::write(
        &file,
        "2025-01-01 00:00:00.000 UTC [1] app@test LOG:  duration: 10.000 ms  statement: DELETE FROM app.\"Account\" WHERE \"Id\" = 250465;\n\
         2025-01-01 00:00:01.000 UTC [1] app@test LOG:  duration: 20.000 ms  statement: DELETE FROM app.\"Account\" WHERE \"Id\" = 261657;\n\
         2025-01-01 00:00:02.000 UTC [1] app@test LOG:  duration: 5.000 ms  statement: SELECT 'one'\n\
         2025-01-01 00:00:03.000 UTC [1] app@test LOG:  duration: 6.000 ms  statement: SELECT 'two'\n",
    )
    .unwrap();

    Command::new(cargo::cargo_bin!("pgweasel"))
        .args(["slow", "aggregate", file.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicates::str::contains("Top 2 queries by total runtime:"))
        .stdout(predicates::str::contains(
            "--- 30ms total, 2 occurrence(s), 15ms average, first occurrence: 2025-01-01 00:00:00.000 UTC ---",
        ))
        .stdout(predicates::str::contains(
            "DELETE FROM app.\"Account\" WHERE \"Id\" = ?;",
        ))
        .stdout(predicates::str::contains("250465").not())
        .stdout(predicates::str::contains("261657").not())
        .stdout(predicates::str::contains(
            "--- 11ms total, 2 occurrence(s), 5.5ms average, first occurrence: 2025-01-01 00:00:02.000 UTC ---",
        ))
        .stdout(predicates::str::contains(
            "DELETE FROM app.\"Account\" WHERE \"Id\" = ?;\n\n--- 11ms",
        ))
        .stdout(predicates::str::contains("SELECT ?"));
}

#[test]
fn aggregate_slow_queries_respects_max() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("aggregate.log");
    std::fs::write(
        &file,
        "2025-01-01 00:00:00.000 UTC [1] app@test LOG:  duration: 20.000 ms  statement: DELETE FROM items WHERE id = 1\n\
         2025-01-01 00:00:01.000 UTC [1] app@test LOG:  duration: 10.000 ms  statement: SELECT 1\n",
    )
    .unwrap();

    Command::new(cargo::cargo_bin!("pgweasel"))
        .args(["slow", "agg", "--max", "1", file.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicates::str::contains("Top 1 queries by total runtime:"))
        .stdout(predicates::str::contains("DELETE FROM items WHERE id = ?"))
        .stdout(predicates::str::contains("SELECT ?").not());
}

#[test]
fn aggregate_slow_queries_supports_agg_alias() {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.args(["slow", "agg", "./tests/files/duration.log"])
        .assert()
        .success()
        .stdout(predicates::str::contains("queries by total runtime"));
}

#[test]
fn aggregate_slow_queries_supports_cumulative_alias() {
    Command::new(cargo::cargo_bin!("pgweasel"))
        .args(["slow", "cumulative", "./tests/files/duration.log"])
        .assert()
        .success()
        .stdout(predicates::str::contains("queries by total runtime"));
}

#[test]
fn frequent_slow_queries_are_ranked_by_occurrence_count() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("frequent.log");
    std::fs::write(
        &file,
        "2025-01-01 00:00:00.000 UTC [1] app@test LOG:  duration: 100.000 ms  statement: DELETE FROM items WHERE id = 1\n\
         2025-01-01 00:00:01.000 UTC [1] app@test LOG:  duration: 1.000 ms  statement: SELECT * FROM items WHERE id = 1\n\
         2025-01-01 00:00:02.000 UTC [1] app@test LOG:  duration: 2.000 ms  statement: SELECT * FROM items WHERE id = 2\n\
         2025-01-01 00:00:03.000 UTC [1] app@test LOG:  duration: 3.000 ms  statement: SELECT * FROM items WHERE id = 3\n",
    )
    .unwrap();

    Command::new(cargo::cargo_bin!("pgweasel"))
        .args(["slow", "frequent", "--max", "1", file.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicates::str::contains(
            "Top 1 queries by occurrence count:",
        ))
        .stdout(predicates::str::contains(
            "--- 6ms total, 3 occurrence(s), 2ms average, first occurrence: 2025-01-01 00:00:01.000 UTC ---\nSELECT * FROM items WHERE id = ?",
        ))
        .stdout(predicates::str::contains("DELETE FROM items").not());
}

#[test]
fn aggregate_top_slow_rounds_and_formats_long_duration_headers() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("slow.log");
    std::fs::write(
        &file,
        "2025-09-11 19:56:08.502 UTC [3972241] postgres@example LOG:  duration: 139934.373 ms  execute <unnamed>: SELECT 1\n\
         2025-09-11 19:56:10.502 UTC [3972241] postgres@example LOG:  duration: 2.123789 s  execute <unnamed>: SELECT 2\n",
    )
    .unwrap();

    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.args(["slow", "top", file.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicates::str::contains("--- 2min19.934s ---"))
        .stdout(predicates::str::contains("--- 2.124s ---"))
        .stdout(predicates::str::contains("139.934373s").not());
}

#[test]
fn aggregate_top_slow_with_filter() {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.args([
        "-m",
        "2025-05-21 11:00:40",
        "slow",
        "top",
        "./tests/files/duration.log",
    ])
    .assert()
    .success()
    .stdout(predicates::str::contains("025-05-21 11:01:10").not());
}

#[test]
fn aggregate_slow_statistics_by_command_tag() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("slow.log");
    std::fs::write(
        &file,
        "2025-01-01 00:00:00.000 UTC [1] app@test LOG:  duration: 10.000 ms  statement: SELECT 1\n\
         2025-01-01 00:00:01.000 UTC [1] app@test LOG:  duration: 20.000 ms  execute P_1: SELECT 2\n\
         2025-01-01 00:00:02.000 UTC [1] app@test LOG:  duration: 30.000 ms  statement: UPDATE items SET value = 1\n\
         2025-01-01 00:00:03.000 UTC [1] app@test LOG:  duration: 40.000 ms  statement: DELETE FROM items\n\
         2025-01-01 00:00:04.000 UTC [1] app@test LOG:  duration: 50.000 ms  statement: INSERT INTO items VALUES (1)\n\
         2025-01-01 00:00:05.000 UTC [1] app@test LOG:  duration: 100.000 ms  parse P_2: SELECT 3\n",
    )
    .unwrap();

    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.args(["slow", "stats", file.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicates::str::contains(
            "SELECT: count=3, max=100.00 ms, mean=43.33 ms, p90=100.00 ms, p95=100.00 ms",
        ))
        .stdout(predicates::str::contains(
            "UPDATE: count=1, max=30.00 ms, mean=30.00 ms, p90=30.00 ms, p95=30.00 ms",
        ))
        .stdout(predicates::str::contains(
            "DELETE: count=1, max=40.00 ms, mean=40.00 ms, p90=40.00 ms, p95=40.00 ms",
        ))
        .stdout(predicates::str::contains(
            "INSERT: count=1, max=50.00 ms, mean=50.00 ms, p90=50.00 ms, p95=50.00 ms",
        ));
}

#[test]
fn counts_with_statements_as_with_command_tag() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("with.log");
    std::fs::write(
        &file,
        "2025-01-01 00:00:00.000 UTC [1] app@test LOG:  duration: 10.000 ms  statement: WITH source AS (SELECT 1) SELECT * FROM source\n\
         2025-01-01 00:00:01.000 UTC [1] app@test LOG:  duration: 20.000 ms  statement: WITH source AS (SELECT 1) INSERT INTO items SELECT * FROM source\n\
         2025-01-01 00:00:02.000 UTC [1] app@test LOG:  duration: 30.000 ms  execute P_1: WITH source AS (SELECT 1) UPDATE items SET value = 1 FROM source\n\
         2025-01-01 00:00:03.000 UTC [1] app@test LOG:  duration: 40.000 ms  statement: WITH source AS (SELECT 1) DELETE FROM items USING source\n",
    )
    .unwrap();

    Command::new(cargo::cargo_bin!("pgweasel"))
        .args(["slow", "stats", file.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicates::str::contains("WITH: count=4"))
        .stdout(predicates::str::contains("SELECT:").not())
        .stdout(predicates::str::contains("INSERT:").not())
        .stdout(predicates::str::contains("UPDATE:").not())
        .stdout(predicates::str::contains("DELETE:").not());
}

#[test]
fn counts_timed_parse_with_statement() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("with.log");
    std::fs::write(
        &file,
        "2025-08-27 01:24:36.774 EEST [3863330] LOG:  duration: 0.215 ms  parse P_1: WITH x as UPDATE pgbench_accounts SET abalance = $1;\n",
    )
    .unwrap();

    Command::new(cargo::cargo_bin!("pgweasel"))
        .args(["slow", "stats", file.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicates::str::contains(
            "WITH: count=1, max=0.21 ms, mean=0.21 ms, p90=0.21 ms, p95=0.21 ms",
        ));
}

#[test]
fn slow_statistics_supports_stat_alias_and_csv_command_tags() {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.args(["slow", "stat", "./tests/files/csvlog_pg14.csv"])
        .assert()
        .success()
        .stdout(predicates::str::contains("UPDATE: count=2, max="))
        .stdout(predicates::str::contains("SELECT: count=2, max="))
        .stdout(predicates::str::contains("COPY: count=2"));
}

#[test]
fn slow_statistics_can_filter_records_with_case_insensitive_regex() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("stats-grep.log");
    std::fs::write(
        &file,
        "2025-01-01 00:00:00.000 UTC [1] app@test LOG:  duration: 10.000 ms  statement: select 1\n\
         2025-01-01 00:00:01.000 UTC [1] app@test LOG:  duration: 20.000 ms  statement: SELECT 2 FROM ImportantTable\n\
         2025-01-01 00:00:02.000 UTC [1] app@test LOG:  duration: 30.000 ms  statement: UPDATE items SET value = 1\n",
    )
    .unwrap();

    Command::new(cargo::cargo_bin!("pgweasel"))
        .args([
            "slow",
            "stats",
            "--grep",
            r"from\s+important",
            file.to_str().unwrap(),
        ])
        .assert()
        .success()
        .stdout(predicates::str::contains("SELECT: count=1"))
        .stdout(predicates::str::contains("20.00 ms"))
        .stdout(predicates::str::contains("UPDATE:").not());
}

#[test]
fn slow_statistics_rejects_invalid_grep_regex() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("stats-grep.log");
    std::fs::write(
        &file,
        "2025-01-01 00:00:00.000 UTC [1] app@test LOG:  duration: 10.000 ms  statement: SELECT 1\n",
    )
    .unwrap();

    Command::new(cargo::cargo_bin!("pgweasel"))
        .args(["slow", "stats", "--grep", "[", file.to_str().unwrap()])
        .assert()
        .failure()
        .stderr(predicates::str::contains("invalid regular expression"));
}

/// Timestamps falling in a DST gap or repeated hour of the local timezone must
/// not abort parsing. Europe/Riga skips 03:00-04:00 on 2026-03-29 and repeats
/// 03:00-04:00 on 2026-10-25.
#[test]
fn slow_survives_dst_transitions() {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.env("TZ", "Europe/Riga")
        .args(["slow", "1s", "./tests/files/dst_transitions.log"])
        .assert()
        .success()
        .stdout(predicates::str::contains("inside spring gap"))
        .stdout(predicates::str::contains("inside autumn repeated hour"))
        .stdout(predicates::str::contains("before spring gap").not());
}

/// Directories may contain non-log files such as macOS `.DS_Store` (binary,
/// not valid UTF-8) and nested folders of logs. Hidden files are skipped and
/// subdirectories are searched.
#[test]
fn slow_directory_skips_hidden_files_and_recurses() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(".DS_Store"),
        b"\0\0\0\x01Bud1\0\0\x10\0\xff\xfe\x80 2026 junk\n2026-01-01 \xff\xfe\n",
    )
    .unwrap();
    let nested = dir.path().join("host1");
    std::fs::create_dir(&nested).unwrap();
    std::fs::copy("./tests/files/duration.log", nested.join("postgresql.log")).unwrap();

    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.args(["slow", "25ms", dir.path().to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicates::str::contains("statement: WITH RECURSIVE"));
}

/// Records containing bytes that are not valid UTF-8 must be handled safely
/// rather than triggering undefined behaviour. The invalid bytes are placed in
/// the timezone token, which the timestamp parser tokenizes, so a debug build
/// of the old unchecked conversion aborts here.
#[test]
fn slow_handles_non_utf8_records() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("latin1.log");
    std::fs::write(
        &file,
        b"2025-05-21 11:00:40.291 UTC\xf7\xbf\xbf\xbf [675]: [1-1] db=app,user=app,host=127.0.0.1 LOG:  duration: 2000.000 ms  statement: SELECT 'r\xe2\xe9\xff\xfe'\n",
    )
    .unwrap();

    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.args(["slow", "1s", file.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicates::str::contains("duration: 2000.000 ms"));
}

/// Time filters are global, so they also work after the subcommand.
#[test]
fn slow_time_window_flags_after_subcommand() {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.env("TZ", "UTC")
        .args([
            "slow",
            "1ms",
            "-b",
            "2025-05-21 11:01:00",
            "-e",
            "2025-05-21 11:02:00",
            "./tests/files/duration.log",
        ])
        .assert()
        .success()
        .stdout(predicates::str::contains("2025-05-21 11:01:10"))
        .stdout(predicates::str::contains("2025-05-21 11:00:40").not());
}

#[test]
fn slow_mask_flag_after_subcommand() {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.args([
        "slow",
        "1ms",
        "-m",
        "2025-05-21 11:00:40",
        "./tests/files/duration.log",
    ])
    .assert()
    .success()
    .stdout(predicates::str::contains("2025-05-21 11:00:40"))
    .stdout(predicates::str::contains("2025-05-21 11:01:10").not());
}
