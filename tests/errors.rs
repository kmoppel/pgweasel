use assert_cmd::cargo;
use assert_cmd::prelude::*;
use predicates::prelude::PredicateBooleanExt;
use std::io::Write;
use std::process::Command;
use tempfile::Builder;

#[test]
fn simple_error_filter() {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.args(["err", "./tests/files/csvlog1.csv"])
        .assert()
        .success()
        .stdout(predicates::str::contains("2025-05-08 12:24:37.731 EEST"));
}

#[test]
fn simple_error_filter_for_log() {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.args(["err", "./tests/files/debian_default2.log"])
        .assert()
        .success()
        .stdout(predicates::str::contains("2025-05-22 15:15:09.392"));
}

#[test]
fn errors_can_be_filtered_by_database_substring() -> Result<(), Box<dyn std::error::Error>> {
    let mut file = Builder::new().suffix(".log").tempfile()?;
    writeln!(
        file,
        "2026-12-18 12:00:00.000 UTC [1] app@production ERROR:  production failure"
    )?;
    writeln!(
        file,
        "2026-12-18 12:00:01.000 UTC [2] app@analytics ERROR:  analytics failure"
    )?;
    writeln!(
        file,
        "2026-12-18 12:00:02.000 UTC [3] app@app_metrics ERROR:  metrics failure"
    )?;
    file.flush()?;

    Command::new(cargo::cargo_bin!("pgweasel"))
        .args(["err", "--db", "prod, metrics"])
        .arg(file.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("production failure"))
        .stdout(predicates::str::contains("metrics failure"))
        .stdout(predicates::str::contains("analytics failure").not());

    Ok(())
}

#[test]
fn errors_can_exclude_database_substring() -> Result<(), Box<dyn std::error::Error>> {
    let mut file = Builder::new().suffix(".log").tempfile()?;
    writeln!(
        file,
        "2026-12-18 12:00:00.000 UTC [1] app@production ERROR:  production failure"
    )?;
    writeln!(
        file,
        "2026-12-18 12:00:01.000 UTC [2] app@analytics ERROR:  analytics failure"
    )?;
    writeln!(
        file,
        "2026-12-18 12:00:02.000 UTC [3] ERROR:  database unavailable"
    )?;
    writeln!(
        file,
        "2026-12-18 12:00:03.000 UTC [4] app@app_metrics ERROR:  metrics failure"
    )?;
    file.flush()?;

    Command::new(cargo::cargo_bin!("pgweasel"))
        .args(["err", "--no-db", "prod, metrics"])
        .arg(file.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("production failure").not())
        .stdout(predicates::str::contains("metrics failure").not())
        .stdout(predicates::str::contains("analytics failure"))
        .stdout(predicates::str::contains("database unavailable"));

    Ok(())
}

#[test]
fn db_and_no_db_are_mutually_exclusive() {
    Command::new(cargo::cargo_bin!("pgweasel"))
        .args(["err", "--db", "prod", "--no-db", "analytics"])
        .arg("./tests/files/debian_default2.log")
        .assert()
        .failure()
        .stderr(predicates::str::contains("cannot be used with"));
}

#[test]
fn db_and_no_db_conflict_across_subcommand_boundary() {
    Command::new(cargo::cargo_bin!("pgweasel"))
        .args(["--db", "prod", "err", "--no-db", "analytics"])
        .arg("./tests/files/debian_default2.log")
        .assert()
        .failure()
        .stderr(predicates::str::contains(
            "the argument '--db' cannot be used with '--no-db'",
        ));
}

#[test]
fn user_and_no_user_conflict_across_subcommand_boundary() {
    Command::new(cargo::cargo_bin!("pgweasel"))
        .args(["--user", "admin", "err", "--no-user", "report"])
        .arg("./tests/files/debian_default2.log")
        .assert()
        .failure()
        .stderr(predicates::str::contains(
            "the argument '--user' cannot be used with '--no-user'",
        ));
}

#[test]
fn database_filter_excludes_other_databases_from_context() -> Result<(), Box<dyn std::error::Error>>
{
    let mut file = Builder::new().suffix(".log").tempfile()?;
    writeln!(
        file,
        "2026-12-18 12:00:00.000 UTC [1] app@analytics NOTICE:  analytics notice"
    )?;
    writeln!(
        file,
        "2026-12-18 12:00:01.000 UTC [2] app@production ERROR:  production failure"
    )?;
    writeln!(
        file,
        "2026-12-18 12:00:02.000 UTC [3] app@analytics NOTICE:  another analytics notice"
    )?;
    file.flush()?;

    Command::new(cargo::cargo_bin!("pgweasel"))
        .args(["-C", "1", "err", "--db", "prod"])
        .arg(file.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("production failure"))
        .stdout(predicates::str::contains("analytics notice").not());

    Ok(())
}

#[test]
fn error_top_accepts_database_filter_after_subcommand() -> Result<(), Box<dyn std::error::Error>> {
    let mut file = Builder::new().suffix(".csv").tempfile()?;
    writeln!(
        file,
        "2026-12-18 12:00:00 UTC,app,production,1,,1,1,,2026-12-18 12:00:00 UTC,,0,ERROR,00000,\"production failure\",,,,,,,,,\"\",\"client backend\",,0"
    )?;
    writeln!(
        file,
        "2026-12-18 12:00:01 UTC,app,analytics,2,,1,1,,2026-12-18 12:00:01 UTC,,0,ERROR,00000,\"analytics failure\",,,,,,,,,\"\",\"client backend\",,0"
    )?;
    file.flush()?;

    Command::new(cargo::cargo_bin!("pgweasel"))
        .args(["err", "top", "--db", "prod"])
        .arg(file.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("production failure"))
        .stdout(predicates::str::contains("analytics failure").not());

    Ok(())
}

#[test]
fn error_top_shows_matching_following_statement() -> Result<(), Box<dyn std::error::Error>> {
    let mut file = Builder::new().suffix(".log").tempfile()?;
    writeln!(
        file,
        "2026-12-18 12:00:00.000 UTC [42] app@main ERROR:  value exceeds range"
    )?;
    writeln!(
        file,
        "2026-12-18 12:00:00.000 UTC [42] app@main STATEMENT:  insert into example values ($1)"
    )?;
    writeln!(
        file,
        "2026-12-18 12:00:01.000 UTC [43] app@main ERROR:  value exceeds range"
    )?;
    writeln!(
        file,
        "2026-12-18 12:00:01.000 UTC [44] app@main STATEMENT:  select unrelated"
    )?;
    file.flush()?;

    Command::new(cargo::cargo_bin!("pgweasel"))
        .args(["err", "top"])
        .arg(file.path())
        .assert()
        .success()
        .stdout(concat!(
            "Most frequent error messages:\n",
            "     2  value exceeds range\n",
            "        STATEMENT:  insert into example values ($1)\n"
        ));

    Ok(())
}

#[test]
fn errors_are_read_from_all_gzip_members() -> Result<(), Box<dyn std::error::Error>> {
    let mut file = Builder::new().suffix(".log.gz").tempfile()?;
    for message in [
        b"2025-05-22 15:15:09.392 UTC ERROR:  first gzip error\n".as_slice(),
        b"2025-05-22 15:15:10.392 UTC ERROR:  second gzip error\n".as_slice(),
    ] {
        let mut encoder =
            flate2::write::GzEncoder::new(file.as_file_mut(), flate2::Compression::fast());
        encoder.write_all(message)?;
        encoder.finish()?;
    }

    Command::new(cargo::cargo_bin!("pgweasel"))
        .arg("err")
        .arg(file.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("first gzip error"))
        .stdout(predicates::str::contains("second gzip error"));

    Ok(())
}

#[test]
fn errors_are_read_from_all_zip_members() -> Result<(), Box<dyn std::error::Error>> {
    let mut file = Builder::new().suffix(".zip").tempfile()?;
    {
        let mut archive = zip::ZipWriter::new(file.as_file_mut());
        archive.start_file("first.log", zip::write::SimpleFileOptions::default())?;
        archive.write_all(b"2025-05-22 15:15:09.392 UTC ERROR:  first zip error\n")?;
        archive.start_file("second.log", zip::write::SimpleFileOptions::default())?;
        archive.write_all(b"2025-05-22 15:15:10.392 UTC ERROR:  second zip error\n")?;
        archive.finish()?;
    }

    Command::new(cargo::cargo_bin!("pgweasel"))
        .arg("err")
        .arg(file.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("first zip error"))
        .stdout(predicates::str::contains("second zip error"));

    Ok(())
}

#[test]
fn error_multiline_csv() {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.args(["err", "./tests/files/multiple_lines.csv"])
        .assert()
        .success()
        .stdout(predicates::str::contains("2025-12-15 12:41:20.659"));
}

#[test]
fn multiline_log_with_many_continuation_lines() -> Result<(), Box<dyn std::error::Error>> {
    let mut file = Builder::new().suffix(".log").tempfile()?;
    writeln!(
        file,
        "2025-05-22 15:15:09.392 UTC ERROR:  first multiline error"
    )?;
    for index in 0..2_000 {
        writeln!(file, "continuation line {index}")?;
    }
    writeln!(
        file,
        "2025-05-22 15:15:10.392 UTC ERROR:  second multiline error"
    )?;
    file.flush()?;

    Command::new(cargo::cargo_bin!("pgweasel"))
        .arg("err")
        .arg(file.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("first multiline error"))
        .stdout(predicates::str::contains("second multiline error"));

    Ok(())
}

#[test]
fn simple_error_filter_with_begin_min() -> Result<(), Box<dyn std::error::Error>> {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    let now = chrono::Local::now();
    let now_str = now.format("%Y-%m-%d %H:%M:%S%.3f %Z").to_string();
    let content = format!("{now_str} ERROR:  error message example\n");

    let mut tmp = Builder::new().suffix(".log").tempfile()?;
    write!(tmp, "{content}")?;
    tmp.flush()?;

    cmd.args(["-b", "10m", "err", tmp.path().to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicates::str::contains(
            now.format("%Y-%m-%d %H:%M:%S").to_string(),
        ));

    Ok(())
}

#[test]
fn simple_error_filter_with_begin_end() {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.args([
        "-b",
        "2025-05-08 12:24:37.000 EEST",
        "-e",
        "2025-05-08 12:24:37.999 EEST",
        "err",
        "./tests/files/csvlog1.csv",
    ])
    .assert()
    .success()
    .stdout(predicates::str::contains("2025-05-08 12:24:37.731 EEST"));
}

#[test]
fn simple_error_filter_with_mask() {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.args([
        "-m",
        "2025-05-08 12:24:37",
        "err",
        "./tests/files/csvlog1.csv",
    ])
    .assert()
    .success()
    .stdout(predicates::str::contains("2025-05-08 12:24:37.731 EEST"));
}

#[test]
fn simple_filter_with_list_subcommand() {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.args(["err", "list", "./tests/files/csvlog1.csv"])
        .assert()
        .success()
        .stdout(predicates::str::contains("2025-05-08 12:24:37.731 EEST"));
}

#[test]
fn simple_filter_with_top_subcommand() {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.args(["err", "top", "./tests/files/debian_default2.log"])
        .assert()
        .success()
        .stdout(predicates::str::contains(
            "new row for relation \"pgbench_accounts\" violates check constraint \"posbal\"",
        ));
}

#[test]
fn simple_filter_with_top_max_subcommand() {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.args([
        "err",
        "top",
        "--max",
        "2",
        "./tests/files/debian_default2.log",
    ])
    .assert()
    .success()
    .stdout(
        predicates::str::contains("canceling statement due to user request")
            .not()
            .or(
                predicates::str::contains("terminating connection due to administrator command")
                    .not(),
            ),
    );
}

#[test]
fn simple_filter_with_top_max_subcommand_contains_same_max() {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.args([
        "err",
        "top",
        "--max",
        "2",
        "./tests/files/debian_default2.log",
    ])
    .assert()
    .success()
    .stdout(predicates::str::contains("8  new row for relation"));
}

#[test]
fn top_uses_counts_from_all_parallel_workers() -> Result<(), Box<dyn std::error::Error>> {
    let mut file = Builder::new().suffix(".log").tempfile()?;
    for second in 0..6 {
        writeln!(
            file,
            "2025-05-22 15:15:{second:02}.000 UTC ERROR:  worker-local leader"
        )?;
    }

    writeln!(file, "2025-05-22 15:15:06.000 UTC ERROR:  global leader")?;
    writeln!(file, "2025-05-22 15:15:07.000 UTC ERROR:  global leader")?;
    writeln!(file, "{}", "continuation".repeat(250))?;
    for second in 8..13 {
        writeln!(
            file,
            "2025-05-22 15:15:{second:02}.000 UTC ERROR:  global leader"
        )?;
    }
    file.flush()?;

    Command::new(cargo::cargo_bin!("pgweasel"))
        .env("RAYON_NUM_THREADS", "2")
        .args(["err", "top", "--max", "1"])
        .arg(file.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("7  global leader"))
        .stdout(predicates::str::contains("worker-local leader").not());

    Ok(())
}

#[test]
fn simple_filter_with_hist_subcommand() {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    // The log is in EEST and buckets are printed in local time.
    cmd.env("TZ", "Europe/Riga")
        .args([
            "err",
            "hist",
            "--bucket",
            "1s",
            "-l",
            "debug5",
            "./tests/files/debian_default2.log",
        ])
        .assert()
        .success()
        .stdout(predicates::str::contains(
            "[2025-05-22 15:18:10] ##################################---------------- 11",
        ));
}

#[test]
fn error_output_preserves_file_order_across_workers() -> Result<(), Box<dyn std::error::Error>> {
    let mut file = Builder::new().suffix(".log").tempfile()?;
    writeln!(
        file,
        "2025-05-22 15:15:10.392 UTC ERROR:  first record in file"
    )?;
    writeln!(
        file,
        "2025-05-22 15:15:09.392 UTC ERROR:  second record in file"
    )?;
    file.flush()?;

    let output = Command::new(cargo::cargo_bin!("pgweasel"))
        .env("RAYON_NUM_THREADS", "2")
        .args(["err", file.path().to_str().unwrap()])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let stdout = String::from_utf8(output)?;
    let first = stdout.find("first record in file").unwrap();
    let second = stdout.find("second record in file").unwrap();

    assert!(first < second, "detail output changed file order: {stdout}");
    Ok(())
}

#[test]
fn non_existing_file() {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.args(["err", "list", "./tests/files/csvlog1.csv_non_existing"])
        .assert()
        .failure()
        .stderr(predicates::str::contains("FileDoesNotExist"));
}

#[test]
fn panic_severity_included_in_error_output() -> Result<(), Box<dyn std::error::Error>> {
    // Regression test: PANIC is the most severe level in Postgres, but it was
    // ranked lower than DEBUG5, so `err` (min severity Error) silently dropped
    // every PANIC line.
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    let content = "2025-05-08 12:24:37.731 EEST [12345]:  5.18.4,pgweasel@localhost ERROR:  duplicate key value violates unique constraint \"pgbench_accounts_pkey\"\n2025-05-08 12:24:38.100 EEST [12345]:  5.18.4,pgweasel@localhost PANIC:  could not write to file \"base/16384/16385\"\n2025-05-08 12:24:39.100 EEST [12345]:  5.18.4,pgweasel@localhost FATAL:  terminating connection of process 12345\n";

    let mut tmp = Builder::new().suffix(".log").tempfile()?;
    write!(tmp, "{content}")?;
    tmp.flush()?;

    cmd.args(["err", tmp.path().to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicates::str::contains("PANIC:  could not write to file"))
        .stdout(predicates::str::contains(
            "ERROR:  duplicate key value violates",
        ))
        .stdout(predicates::str::contains(
            "FATAL:  terminating connection of process",
        ));

    Ok(())
}

/// A `--begin`/`--end` without a timezone is read in the log's own timezone,
/// so it matches the times written in the log whatever the local timezone is.
#[test]
fn begin_end_without_zone_match_log_wall_clock() {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    let content = "2026-12-01 22:10:18.333 UTC [1]: [1-1] db=app,user=app ERROR:  day before\n\
                   2026-12-02 08:00:00.000 UTC [1]: [2-1] db=app,user=app ERROR:  inside window\n\
                   2026-12-02 23:30:00.000 UTC [1]: [3-1] db=app,user=app ERROR:  late evening\n\
                   2026-12-03 00:00:00.001 UTC [1]: [4-1] db=app,user=app ERROR:  day after\n";
    let mut tmp = Builder::new().suffix(".log").tempfile().unwrap();
    write!(tmp, "{content}").unwrap();
    tmp.flush().unwrap();

    cmd.env("TZ", "Europe/Riga")
        .args([
            "-b",
            "2026-12-02",
            "-e",
            "2026-12-03",
            "err",
            tmp.path().to_str().unwrap(),
        ])
        .assert()
        .success()
        .stdout(predicates::str::contains("inside window"))
        .stdout(predicates::str::contains("late evening"))
        .stdout(predicates::str::contains("day before").not())
        .stdout(predicates::str::contains("day after").not());
}

/// A `--begin`/`--end` that names a timezone is a fixed moment, compared with
/// each log record's time converted to that moment.
#[test]
fn begin_end_with_zone_compare_instants() {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    let content = "2025-05-08 09:24:37.500 UTC [1]: [1-1] db=app,user=app ERROR:  inside window\n\
                   2025-05-08 12:24:37.500 UTC [1]: [2-1] db=app,user=app ERROR:  outside window\n";
    let mut tmp = Builder::new().suffix(".log").tempfile().unwrap();
    write!(tmp, "{content}").unwrap();
    tmp.flush().unwrap();

    cmd.env("TZ", "UTC")
        .args([
            "-b",
            "2025-05-08 12:24:37.000 EEST",
            "-e",
            "2025-05-08 12:24:37.999 EEST",
            "err",
            tmp.path().to_str().unwrap(),
        ])
        .assert()
        .success()
        .stdout(predicates::str::contains("inside window"))
        .stdout(predicates::str::contains("outside window").not());
}

/// `-m` is the global timestamp mask, also after `err top`; `--max` has no short.
#[test]
fn err_top_mask_flag_after_subcommand() {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.args([
        "err",
        "top",
        "--max",
        "5",
        "-m",
        "2099-01-01",
        "./tests/files/csvlog1.csv",
    ])
    .assert()
    .success()
    .stdout(predicates::str::contains("ERROR").not());
}

#[test]
fn hist_rejects_sub_second_bucket() {
    Command::new(cargo::cargo_bin!("pgweasel"))
        .args([
            "err",
            "hist",
            "--bucket",
            "500ms",
            "./tests/files/debian_default2.log",
        ])
        .assert()
        .failure()
        .stderr(predicates::str::contains(
            "Bucket width must be at least 1s",
        ))
        .stderr(predicates::str::contains("panicked").not());
}

#[test]
fn csv_errors_filtered_by_user() {
    Command::new(cargo::cargo_bin!("pgweasel"))
        .args(["--user", "krl", "err", "list", "./tests/files/csvlog1.csv"])
        .assert()
        .success()
        .stdout(predicates::str::contains("2025-05-08 12:24:37.731 EEST"));

    Command::new(cargo::cargo_bin!("pgweasel"))
        .args([
            "--user",
            "postgres",
            "err",
            "list",
            "./tests/files/csvlog1.csv",
        ])
        .assert()
        .success()
        .stdout(predicates::str::contains("2025-05-08 12:24:37.731 EEST").not());
}

#[test]
fn csv_errors_filtered_by_database() {
    Command::new(cargo::cargo_bin!("pgweasel"))
        .args([
            "--db",
            "postgres",
            "err",
            "list",
            "./tests/files/csvlog1.csv",
        ])
        .assert()
        .success()
        .stdout(predicates::str::contains("2025-05-08 12:24:37.731 EEST"));

    Command::new(cargo::cargo_bin!("pgweasel"))
        .args(["--db", "krl", "err", "list", "./tests/files/csvlog1.csv"])
        .assert()
        .success()
        .stdout(predicates::str::contains("2025-05-08 12:24:37.731 EEST").not());
}

#[test]
fn csv_errors_excluded_by_user_and_database() {
    Command::new(cargo::cargo_bin!("pgweasel"))
        .args([
            "--no-user",
            "krl",
            "err",
            "list",
            "./tests/files/csvlog1.csv",
        ])
        .assert()
        .success()
        .stdout(predicates::str::contains("2025-05-08 12:24:37.731 EEST").not());

    Command::new(cargo::cargo_bin!("pgweasel"))
        .args([
            "--no-db",
            "postgres",
            "err",
            "list",
            "./tests/files/csvlog1.csv",
        ])
        .assert()
        .success()
        .stdout(predicates::str::contains("2025-05-08 12:24:37.731 EEST").not());
}
