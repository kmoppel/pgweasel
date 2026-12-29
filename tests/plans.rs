use assert_cmd::cargo;
use assert_cmd::prelude::*;
use std::process::Command;

const PLAN_LOG: &str = "\
2026-12-29 16:38:09.429 EET [851906] krl@postgres LOG:  duration: 0.003 ms  plan:
          Query Text: INSERT INTO example (value) VALUES (1);
          Insert on example  (cost=0.00..0.01 rows=0 width=0)
            ->  Result  (cost=0.00..0.01 rows=1 width=4)
2026-12-29 16:38:10.000 EET [851906] krl@postgres LOG:  ordinary log record
";

fn write_log(contents: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("plans.log");
    std::fs::write(&file, contents).unwrap();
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
