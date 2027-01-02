use assert_cmd::cargo;
use assert_cmd::prelude::*;
use predicates::prelude::PredicateBooleanExt;
use std::{fmt::Write as _, process::Command};

const PLAN_LOG: &str = "\
2026-12-29 16:38:09.429 EET [851906] krl@postgres LOG:  duration: 0.003 ms  plan:
          Query Text: INSERT INTO example (value) VALUES (1);
          Insert on example  (cost=0.00..0.01 rows=0 width=0)
            ->  Result  (cost=0.00..0.01 rows=1 width=4)
2026-12-29 16:38:10.000 EET [851906] krl@postgres LOG:  ordinary log record
";

fn write_log(contents: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().expect("create temp dir");
    let file = dir.path().join("plans.log");
    std::fs::write(&file, contents).expect("write log file");
    (dir, file)
}

#[test]
fn plans_lists_complete_auto_explain_records() {
    let (_dir, file) = write_log(PLAN_LOG);

    Command::new(cargo::cargo_bin!("pgweasel"))
        .arg("plans")
        .arg(&file)
        .assert()
        .success()
        .stdout(concat!(
            "2026-12-29 16:38:09.429 EET [851906] krl@postgres LOG:  duration: 0.003 ms  plan:\n",
            "          Query Text: INSERT INTO example (value) VALUES (1);\n",
            "          Insert on example  (cost=0.00..0.01 rows=0 width=0)\n",
            "            ->  Result  (cost=0.00..0.01 rows=1 width=4)\n"
        ));
}

#[test]
fn plan_and_explain_are_aliases() {
    let (_dir, file) = write_log(PLAN_LOG);

    for command in ["plan", "explain"] {
        Command::new(cargo::cargo_bin!("pgweasel"))
            .arg(command)
            .arg(&file)
            .assert()
            .success()
            .stdout(predicates::str::contains("Query Text: INSERT INTO example"));
    }
}

#[test]
fn plans_slow_filters_by_millisecond_and_second_thresholds() {
    let log = "\
2026-12-29 16:38:09.429 EET [1] app@main LOG:  duration: 99.999 ms  plan:
  Query Text: select 1
2026-12-29 16:38:10.000 EET [2] app@main LOG:  duration: 100.000 ms  plan:
  Query Text: select 2
2026-12-29 16:38:11.000 EET [3] app@main LOG:  duration: 1.250 s  plan:
  Query Text: select 3
";
    let (_dir, file) = write_log(log);

    Command::new(cargo::cargo_bin!("pgweasel"))
        .args(["plan", "slow", "100ms"])
        .arg(&file)
        .assert()
        .success()
        .stdout(predicates::str::contains("select 1").not())
        .stdout(predicates::str::contains("select 2"))
        .stdout(predicates::str::contains("select 3"));

    Command::new(cargo::cargo_bin!("pgweasel"))
        .args(["explain", "slow", "1 second"])
        .arg(&file)
        .assert()
        .success()
        .stdout(predicates::str::contains("select 2").not())
        .stdout(predicates::str::contains("select 3"));
}

#[test]
fn plans_top_sorts_by_duration_and_honors_max() {
    let log = "\
2026-12-29 16:38:09.000 EET [1] app@main LOG:  duration: 100 ms  plan:
  Query Text: select slow
2026-12-29 16:38:10.000 EET [2] app@main LOG:  duration: 1 s  plan:
  Query Text: select slowest
2026-12-29 16:38:11.000 EET [3] app@main LOG:  duration: 250 ms  plan:
  Query Text: select slower
2026-12-29 16:38:12.000 EET [4] app@main LOG:  duration: 2 s  ordinary record
";
    let (_dir, file) = write_log(log);

    let output = Command::new(cargo::cargo_bin!("pgweasel"))
        .args(["plan", "top", "--max", "2"])
        .arg(&file)
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();

    assert!(stdout.contains("Top 2 slowest plans:"));
    assert!(stdout.contains("select slowest"));
    assert!(stdout.contains("select slower"));
    assert!(!stdout.contains("Query Text: select slow\n"));
    assert!(stdout.find("select slowest").unwrap() < stdout.find("select slower").unwrap());
}

#[test]
fn plans_top_defaults_to_ten_entries() {
    let mut log = String::new();
    for index in 1..=11 {
        write!(
            log,
            "2026-12-29 16:38:{index:02}.000 EET [{index}] app@main LOG:  duration: {index} ms  plan:\n\
             \tQuery Text: select {index}\n",
        )
        .unwrap();
    }
    let (_dir, file) = write_log(&log);

    let output = Command::new(cargo::cargo_bin!("pgweasel"))
        .args(["plans", "top"])
        .arg(&file)
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();

    assert!(stdout.contains("Top 10 slowest plans:"));
    assert_eq!(stdout.matches("Query Text:").count(), 10);
    assert!(stdout.contains("Query Text: select 11"));
    assert!(!stdout.contains("Query Text: select 1\n"));
}
