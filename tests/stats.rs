use std::{io::Write, process::Command};

use assert_cmd::cargo;
use assert_cmd::prelude::*;

#[test]
fn reports_log_statistics() -> Result<(), Box<dyn std::error::Error>> {
    let mut file = tempfile::Builder::new().suffix(".log").tempfile()?;
    file.write_all(
        br#"2025-01-01 00:00:00.000 UTC [1] LOG:  connection received: host=127.0.0.1 port=5432
2025-01-01 00:00:10.000 UTC [1] LOG:  duration: 1000.000 ms  statement: select 1
2025-01-01 00:00:20.000 UTC [2] ERROR:  syntax error
2025-01-01 00:00:20.000 UTC [2] STATEMENT:  select nope
2025-01-01 00:00:30.000 UTC [3] LOG:  checkpoint starting: time
2025-01-01 00:00:40.000 UTC [3] LOG:  checkpoint complete: write=0.1 s, total=0.25 s
2025-01-01 00:00:50.000 UTC [4] LOG:  checkpoint starting: wal
2025-01-01 00:01:00.000 UTC [5] LOG:  automatic vacuum of table "db.public.items": index scans: 1
system usage: CPU: user: 0.10 s, system: 0.00 s, elapsed: 2.50 s
2025-01-01 00:01:10.000 UTC [5] LOG:  automatic analyze of table "db.public.users"
system usage: CPU: user: 0.01 s, system: 0.00 s, elapsed: 1.25 s
2025-01-01 00:01:20.000 UTC [5] LOG:  disconnection: session time: 0:01:20
"#,
    )?;
    file.flush()?;

    Command::new(cargo::cargo_bin!("pgweasel"))
        .arg("stats")
        .arg(file.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("Total events: 9"))
        .stdout(predicates::str::contains("LOG events: 8 (88.9%)"))
        .stdout(predicates::str::contains("ERROR events: 1 (11.1%)"))
        .stdout(predicates::str::contains("Total connections: 1"))
        .stdout(predicates::str::contains("Total disconnections: 1"))
        .stdout(predicates::str::contains("0.50 quantile: 1000.00 ms"))
        .stdout(predicates::str::contains("Query durations records: 1"))
        .stdout(predicates::str::contains("Checkpoints timed: 1"))
        .stdout(predicates::str::contains("Checkpoints forced: 1"))
        .stdout(predicates::str::contains(
            "Longest checkpoint duration: 0.2 s",
        ))
        .stdout(predicates::str::contains("Autovacuums: 1"))
        .stdout(predicates::str::contains(
            "Longest autovacuum duration: 2.5 s (on table \"db.public.items\")",
        ))
        .stdout(predicates::str::contains("Autoanalyzes: 1"))
        .stdout(predicates::str::contains(
            "Longest autoanalyze duration: 1.2 s (on table \"db.public.users\")",
        ));

    Ok(())
}

#[test]
fn counts_each_file_once_when_given_several() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    for name in ["a.log", "b.log", "c.log"] {
        std::fs::write(
            dir.path().join(name),
            "2025-01-01 00:00:00.000 UTC [1] LOG:  one\n2025-01-01 00:00:01.000 UTC [1] ERROR:  two\n",
        )?;
    }

    Command::new(cargo::cargo_bin!("pgweasel"))
        .arg("stats")
        .arg(dir.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("Total events: 6 "))
        .stdout(predicates::str::contains("ERROR events: 3 "));

    Ok(())
}
