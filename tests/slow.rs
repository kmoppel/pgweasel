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
