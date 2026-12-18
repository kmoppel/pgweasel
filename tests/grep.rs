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
