use std::{io::Write, process::Command};

use assert_cmd::cargo;
use assert_cmd::prelude::*;
use predicates::prelude::*;

fn log_file() -> Result<tempfile::NamedTempFile, Box<dyn std::error::Error>> {
    let mut file = tempfile::Builder::new().suffix(".log").tempfile()?;
    file.write_all(
        br"2025-01-01 00:01:00.000 UTC [1] LOG:  connection received: host=127.0.0.1 port=5432
2025-01-01 00:15:00.000 UTC [1] LOG:  checkpoint starting: time
2025-01-01 00:16:00.000 UTC [2] ERROR:  syntax error
2025-01-01 00:16:00.000 UTC [2] STATEMENT:  select nope
2025-01-01 00:17:00.000 UTC [3] WARNING:  something odd
2025-01-01 00:18:00.000 UTC [4] LOG:  checkpoint complete
2025-01-01 00:25:00.000 UTC [5] LOG:  disconnection: session time: 0:01:20
2025-01-01 00:26:00.000 UTC [5] LOG:  connection received: host=127.0.0.1 port=5432
",
    )?;
    file.flush()?;
    Ok(file)
}

#[test]
fn shows_busiest_periods_with_default_bucket() -> Result<(), Box<dyn std::error::Error>> {
    let file = log_file()?;

    Command::new(cargo::cargo_bin!("pgweasel"))
        .env("TZ", "UTC")
        .arg("peaks")
        .arg(file.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("Busiest 10m periods (top 3 of 3):"))
        .stdout(predicates::str::is_match(
            r"(?s)2025-01-01 00:10:00 - 00:20:00 +4 events  \(ERROR: 1, WARNING: 1\)\n2025-01-01 00:20:00 - 00:30:00 +2 events\n2025-01-01 00:00:00 - 00:10:00 +1 events\n",
        )?);

    Ok(())
}

#[test]
fn respects_bucket_and_max() -> Result<(), Box<dyn std::error::Error>> {
    let file = log_file()?;

    Command::new(cargo::cargo_bin!("pgweasel"))
        .env("TZ", "UTC")
        .args(["peaks", "--bucket", "1h", "--max", "1"])
        .arg(file.path())
        .assert()
        .success()
        .stdout(predicates::str::contains(
            "Busiest 1h periods (top 1 of 1):",
        ))
        .stdout(predicates::str::contains(
            "2025-01-01 00:00:00 - 01:00:00         7 events  (ERROR: 1, WARNING: 1)",
        ));

    Ok(())
}

#[test]
fn honours_begin_end_window() -> Result<(), Box<dyn std::error::Error>> {
    let file = log_file()?;

    Command::new(cargo::cargo_bin!("pgweasel"))
        .env("TZ", "UTC")
        .args([
            "peaks",
            "-b",
            "2025-01-01 00:20:00",
            "-e",
            "2025-01-01 00:59:00",
        ])
        .arg(file.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("(top 1 of 1)"))
        .stdout(predicates::str::contains("2025-01-01 00:20:00 - 00:30:00"))
        .stdout(predicates::str::contains("00:10:00 - 00:20:00").not());

    Ok(())
}

#[test]
fn rejects_sub_second_bucket() -> Result<(), Box<dyn std::error::Error>> {
    let file = log_file()?;

    Command::new(cargo::cargo_bin!("pgweasel"))
        .args(["peaks", "--bucket", "100ms"])
        .arg(file.path())
        .assert()
        .failure()
        .stderr(predicates::str::contains(
            "Bucket width must be at least 1s",
        ));

    Ok(())
}

#[test]
fn works_with_csv_logs() {
    Command::new(cargo::cargo_bin!("pgweasel"))
        .env("TZ", "UTC")
        .args(["peaks", "./tests/files/csvlog1.csv"])
        .assert()
        .success()
        .stdout(predicates::str::contains(
            "2025-05-08 09:20:00 - 09:30:00        20 events  (ERROR: 1)",
        ));
}

#[test]
fn counts_each_file_once_when_given_several() -> Result<(), Box<dyn std::error::Error>> {
    let first = log_file()?;
    let second = log_file()?;

    Command::new(cargo::cargo_bin!("pgweasel"))
        .env("TZ", "UTC")
        .args(["peaks", "--bucket", "1h"])
        .arg(first.path())
        .arg(second.path())
        .assert()
        .success()
        .stdout(predicates::str::contains(
            "2025-01-01 00:00:00 - 01:00:00        14 events  (ERROR: 2, WARNING: 2)",
        ));

    Ok(())
}
