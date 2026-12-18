use assert_cmd::cargo;
use assert_cmd::prelude::*;
use predicates::prelude::PredicateBooleanExt;
use std::io::Write;
use std::process::Command;
use tempfile::Builder;

#[test]
fn grep_finds_matching_lines() {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.args(["grep", "dadasd", "./tests/files/debian_default.log"])
        .assert()
        .success()
        .stdout(predicates::str::contains("dasda"));
}

#[test]
fn grep_is_case_insensitive() {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.args(["grep", "DADASD", "./tests/files/debian_default.log"])
        .assert()
        .success()
        .stdout(predicates::str::contains("dasda"));
}

#[test]
fn grep_after_context() {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.args([
        "-A",
        "1",
        "grep",
        "dadasd",
        "./tests/files/debian_default.log",
    ])
    .assert()
    .success()
    .stdout(predicates::str::contains("terminating background worker"));
}

#[test]
fn grep_before_context() {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.args([
        "-B",
        "1",
        "grep",
        "dadasd",
        "./tests/files/debian_default.log",
    ])
    .assert()
    .success()
    .stdout(predicates::str::contains("syntax error"));
}

#[test]
fn global_database_filter_applies_to_other_subcommands() -> Result<(), Box<dyn std::error::Error>> {
    let mut file = Builder::new().suffix(".log").tempfile()?;
    writeln!(
        file,
        "2026-12-18 12:00:00.000 UTC [1] app@production LOG:  shared marker"
    )?;
    writeln!(
        file,
        "2026-12-18 12:00:01.000 UTC [2] app@analytics LOG:  shared marker"
    )?;
    file.flush()?;

    Command::new(cargo::cargo_bin!("pgweasel"))
        .args(["grep", "--db", "prod", "shared"])
        .arg(file.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("app@production"))
        .stdout(predicates::str::contains("app@analytics").not());

    Ok(())
}

#[test]
fn global_user_filters_handle_multiple_names_and_missing_metadata()
-> Result<(), Box<dyn std::error::Error>> {
    let mut file = Builder::new().suffix(".log").tempfile()?;
    writeln!(
        file,
        "2026-12-18 12:00:00.000 UTC [1] admin@production LOG:  admin marker"
    )?;
    writeln!(
        file,
        "2026-12-18 12:00:01.000 UTC [2] reporter@production LOG:  reporter marker"
    )?;
    writeln!(
        file,
        "2026-12-18 12:00:02.000 UTC [3] application@production LOG:  application marker"
    )?;
    writeln!(
        file,
        "2026-12-18 12:00:03.000 UTC [4] LOG:  marker without user"
    )?;
    file.flush()?;

    Command::new(cargo::cargo_bin!("pgweasel"))
        .args(["grep", "--user", "admin,report", "marker"])
        .arg(file.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("admin marker"))
        .stdout(predicates::str::contains("reporter marker"))
        .stdout(predicates::str::contains("application marker").not())
        .stdout(predicates::str::contains("without user").not());

    Command::new(cargo::cargo_bin!("pgweasel"))
        .args(["--no-user", "admin,report", "grep", "marker"])
        .arg(file.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("admin marker").not())
        .stdout(predicates::str::contains("reporter marker").not())
        .stdout(predicates::str::contains("application marker"))
        .stdout(predicates::str::contains("without user"));

    Ok(())
}

#[test]
fn user_and_no_user_are_mutually_exclusive() {
    Command::new(cargo::cargo_bin!("pgweasel"))
        .args(["grep", "--user", "admin", "--no-user", "report", "marker"])
        .arg("./tests/files/debian_default2.log")
        .assert()
        .failure()
        .stderr(predicates::str::contains("cannot be used with"));
}
