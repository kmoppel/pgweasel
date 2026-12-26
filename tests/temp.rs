use assert_cmd::cargo;
use assert_cmd::prelude::*;
use predicates::prelude::PredicateBooleanExt;
use std::process::Command;

const TEMP_LOG: &str = "./tests/files/temp_files.log";

fn pgweasel() -> Command {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));
    // Entry timestamps are printed in local time
    cmd.env("TZ", "UTC");
    cmd
}

#[test]
fn temp_lists_all_entries_with_filesets_summed() {
    let output = pgweasel().args(["temp", TEMP_LOG]).output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();

    // 22 simple temp files + 1 fileset made of 381 parts
    assert_eq!(stdout.lines().count(), 23);
    assert!(stdout.contains(
        "2026-12-14 20:51:51.554    75.1 MB  postgres@postgres  base/pgsql_tmp/pgsql_tmp245788.9\n"
    ));
    assert!(stdout.contains(
        "2026-12-14 20:59:39.419    49.6 MB  -  base/pgsql_tmp/pgsql_tmp245960.0.fileset (381 parts)\n"
    ));
    assert!(!stdout.contains("o53of64"));
}

#[test]
fn temp_list_is_chronological() {
    let output = pgweasel().args(["temp", TEMP_LOG]).output().unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let times: Vec<&str> = stdout.lines().map(|line| &line[..23]).collect();
    let mut sorted = times.clone();
    sorted.sort_unstable();
    assert_eq!(times, sorted);
}

#[test]
fn temp_min_size_filters_simple_files() {
    let output = pgweasel()
        .args(["temp", "--min-size", "100MB", TEMP_LOG])
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();

    assert_eq!(stdout.lines().count(), 6);
    assert!(stdout.contains("129.4 MB  postgres@postgres  base/pgsql_tmp/pgsql_tmp245788.0"));
    assert!(!stdout.contains("fileset"));
}

#[test]
fn temp_min_size_compares_filesets_by_summed_size() {
    // Each fileset part is at most 192 kB, but the fileset sums to 49.6 MB
    pgweasel()
        .args(["temp", "--min-size", "40MB", TEMP_LOG])
        .assert()
        .success()
        .stdout(predicates::str::contains(
            "pgsql_tmp245960.0.fileset (381 parts)",
        ));

    pgweasel()
        .args(["temp", "--min-size", "50MB", TEMP_LOG])
        .assert()
        .success()
        .stdout(predicates::str::contains("fileset").not());
}

#[test]
fn temp_min_size_accepts_raw_bytes() {
    let output = pgweasel()
        .args(["temp", "--min-size", "135663794", TEMP_LOG])
        .output()
        .unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(stdout.lines().count(), 1);
    assert!(stdout.contains("pgsql_tmp245788.0"));
}

#[test]
fn temp_min_size_rejects_unknown_unit() {
    pgweasel()
        .args(["temp", "--min-size", "10XB", TEMP_LOG])
        .assert()
        .failure()
        .stderr(predicates::str::contains("unknown size unit `XB`"));
}

#[test]
fn temp_top_shows_biggest_first() {
    let output = pgweasel()
        .args(["temp", "top", "--max", "3", TEMP_LOG])
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<&str> = stdout.lines().collect();

    assert_eq!(lines[0], "Top 3 temporary files by size:");
    assert!(lines[2].contains("129.4 MB") && lines[2].contains("pgsql_tmp245788.0"));
    assert!(lines[3].contains("121.1 MB") && lines[3].contains("pgsql_tmp245788.5"));
    assert!(lines[4].contains("110.2 MB") && lines[4].contains("pgsql_tmp245748.7"));
    assert_eq!(lines.len(), 5);
}

#[test]
fn temp_top_includes_summed_fileset() {
    pgweasel()
        .args(["temp", "top", "--max", "30", TEMP_LOG])
        .assert()
        .success()
        .stdout(predicates::str::contains("Top 23 temporary files by size:"))
        .stdout(predicates::str::contains(
            "49.6 MB  -  base/pgsql_tmp/pgsql_tmp245960.0.fileset (381 parts)",
        ));
}

#[test]
fn temp_summary_counts_fileset_once() {
    pgweasel()
        .args(["temp", "summary", TEMP_LOG])
        .assert()
        .success()
        .stdout(predicates::str::contains("Temporary files summary:"))
        .stdout(predicates::str::contains(
            "All:      count=23, total=1.4 GB, avg=61.8 MB, max=129.4 MB",
        ))
        .stdout(predicates::str::contains(
            "Files:    count=22, total=1.3 GB, avg=62.3 MB, max=129.4 MB",
        ))
        .stdout(predicates::str::contains(
            "Filesets: count=1, total=49.6 MB, avg=49.6 MB, max=49.6 MB, parts=381",
        ));
}

#[test]
fn temp_summary_alias_stats() {
    pgweasel()
        .args(["tmp", "stats", TEMP_LOG])
        .assert()
        .success()
        .stdout(predicates::str::contains("Temporary files summary:"));
}

#[test]
fn temp_reads_csvlog() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("temp.csv");
    std::fs::write(
        &file,
        "2026-12-14 20:51:51.554 UTC,\"postgres\",\"postgres\",245788,\"[local]\",abc,1,\"SELECT\",2026-12-14 20:51:40 UTC,3/2,0,LOG,00000,\"temporary file: path \"\"base/pgsql_tmp/pgsql_tmp245788.9\"\", size 78744442\",,,,,,\"select 1\",,,\"psql\",\"client backend\",,0\n\
         2026-12-14 20:51:52.554 UTC,,,245790,,abd,1,,2026-12-14 20:51:40 UTC,4/2,0,LOG,00000,\"temporary file: path \"\"base/pgsql_tmp/pgsql_tmp245789.0.fileset/o1of4.p0.0\"\", size 1024\",,,,,,,,,\"\",\"parallel worker\",,0\n\
         2026-12-14 20:51:52.554 UTC,,,245791,,abe,1,,2026-12-14 20:51:40 UTC,5/2,0,LOG,00000,\"temporary file: path \"\"base/pgsql_tmp/pgsql_tmp245789.0.fileset/o2of4.p0.0\"\", size 2048\",,,,,,,,,\"\",\"parallel worker\",,0\n",
    )
    .unwrap();

    pgweasel()
        .args(["temp", file.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicates::str::contains(
            "75.1 MB  postgres@postgres  base/pgsql_tmp/pgsql_tmp245788.9\n",
        ))
        .stdout(predicates::str::contains(
            "3.0 kB  -  base/pgsql_tmp/pgsql_tmp245789.0.fileset (2 parts)\n",
        ));
}

#[test]
fn temp_without_temp_records() {
    pgweasel()
        .args(["temp", "./tests/files/duration.log"])
        .assert()
        .success()
        .stdout("No temporary files found\n");
}

#[test]
fn temp_respects_time_filters() {
    pgweasel()
        .args(["temp", "-b", "2026-12-14 20:55:00", TEMP_LOG])
        .assert()
        .success()
        .stdout(predicates::str::contains(
            "pgsql_tmp245960.0.fileset (381 parts)",
        ))
        .stdout(predicates::str::contains("pgsql_tmp245788").not());
}
