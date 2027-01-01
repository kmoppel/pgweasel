use assert_cmd::cargo;
use assert_cmd::prelude::*; // Add methods on commands
use std::process::Command; // Run programs

#[test]
fn base_help_with_options() {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.arg("--help")
        .assert()
        .success()
        .stdout(predicates::str::contains("pgweasel [OPTIONS] <COMMAND>"));
}

#[test]
fn errors_command_help() {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.args(["errors", "--help"])
        .assert()
        .success()
        .stdout(predicates::str::contains(
            "pgweasel errors [OPTIONS] <PATH>...",
        ));
}

#[test]
fn errors_command_with_sub_command_help() {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.args(["errors", "list", "--help"])
        .assert()
        .success()
        .stdout(predicates::str::contains(
            "pgweasel errors list [OPTIONS] <PATH>...",
        ));
}

#[test]
fn slow_command_help_contains_threshold() {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.args(["slow", "--help"])
        .assert()
        .success()
        .stdout(predicates::str::contains("slow [OPTIONS] <THRESHOLD>"))
        .stdout(predicates::str::contains("--begin <BEGIN>"))
        .stdout(predicates::str::contains("relative interval"));
}

#[test]
fn slow_command_help_contains_subcommand_top() {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.args(["slow", "--help"])
        .assert()
        .success()
        .stdout(predicates::str::contains("top"));
}

#[test]
fn slow_command_help_lists_subcommand_aliases() {
    Command::new(cargo::cargo_bin!("pgweasel"))
        .args(["slow", "--help"])
        .assert()
        .success()
        .stdout(predicates::str::contains(
            "agg".to_owned() + &" ".repeat(4) + "Sum runtimes",
        ))
        .stdout(predicates::str::contains(
            "(aliases: aggregate, cumulative)",
        ))
        .stdout(predicates::str::contains("(alias: frequent)"))
        .stdout(predicates::str::contains("(alias: stat)"));
}

#[test]
fn version_matches_cargo_package_version() {
    let mut cmd = Command::new(cargo::cargo_bin!("pgweasel"));

    cmd.arg("--version")
        .assert()
        .success()
        .stdout(format!("pgweasel {}\n", env!("CARGO_PKG_VERSION")));
}

#[test]
fn slow_top_help_has_description() {
    Command::new(cargo::cargo_bin!("pgweasel"))
        .args(["slow", "--help"])
        .assert()
        .success()
        .stdout(predicates::str::contains("top"))
        .stdout(predicates::str::contains("Show top 10 slowest queries"));
}
