use assert_cmd::cargo;
use assert_cmd::prelude::*;
use predicates::prelude::PredicateBooleanExt;
use std::process::Command;

fn checkpoint_log() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().expect("create temp dir");
    let path = dir.path().join("checkpoints.log");
    std::fs::write(
        &path,
        "2027-01-01 20:50:21.768 EET [1] LOG:  checkpoint complete: write=4.951 s, sync=5.294 s, total=10.349 s\n\
         2027-01-01 20:50:22.768 EET [1] LOG:  checkpoints are occurring too frequently (1 second apart)\n\
         2027-01-01 20:50:22.768 EET [1] HINT:  Consider increasing max_wal_size\n\
         2027-01-01 20:50:23.768 EET [1] LOG:  checkpoint starting: wal\n\
         2027-01-01 20:50:24.768 EET [1] WARNING:  checkpoint complete: total=999.000 s\n\
         2027-01-01 20:50:25.768 EET [1] LOG:  checkpoint complete: shutdown fast: total=4.745 s\n\
         2027-01-01 20:50:26.768 EET [1] LOG:  unrelated checkpoint complete: total=888.000 s\n",
    )
    .expect("write log file");
    (dir, path)
}

#[test]
fn lists_only_log_records_starting_with_checkpoint() {
    let (_dir, path) = checkpoint_log();

    Command::new(cargo::cargo_bin!("pgweasel"))
        .args(["checkpoints", path.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicates::str::contains("checkpoint complete: write"))
        .stdout(predicates::str::contains(
            "checkpoints are occurring too frequently",
        ))
        .stdout(predicates::str::contains("checkpoint starting: wal"))
        .stdout(predicates::str::contains("HINT:").not())
        .stdout(predicates::str::contains("WARNING:").not())
        .stdout(predicates::str::contains("unrelated checkpoint").not());
}

#[test]
fn top_lists_completed_checkpoints_by_total_duration() {
    let (_dir, path) = checkpoint_log();

    Command::new(cargo::cargo_bin!("pgweasel"))
        .args(["checkpoints", "top", path.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicates::str::contains(
            "Top 2 slowest checkpoints:\n\n--- 10.349s ---",
        ))
        .stdout(predicates::str::contains("--- 4.745s ---"))
        .stdout(predicates::str::contains("999.000").not())
        .stdout(predicates::str::contains("888.000").not())
        .stdout(predicates::str::contains("checkpoint starting").not());
}

#[test]
fn checkpoints_supports_short_aliases() {
    let (_dir, path) = checkpoint_log();

    for alias in ["cp", "check"] {
        Command::new(cargo::cargo_bin!("pgweasel"))
            .args([alias, path.to_str().unwrap()])
            .assert()
            .success()
            .stdout(predicates::str::contains("checkpoint starting: wal"));
    }
}

#[test]
fn separates_records_with_different_timestamps() {
    let output = Command::new(cargo::cargo_bin!("pgweasel"))
        .args(["cp", "./tests/files/debian_default2.log"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();

    assert!(stdout.contains("checkpoint starting: time\n\n2025-05-18 14:43:19.470"));
    assert!(stdout.contains("14:43:19.470 EEST [3807] LOG:  checkpoint complete:"));
    assert!(
        stdout.contains(
            "distance=0 kB, estimate=0 kB; lsn=0/1CDE420, redo lsn=0/1CDE3C8\n\n2025-05-19"
        )
    );
    assert!(stdout.contains(
        "checkpoint starting: end-of-recovery immediate wait\n\n2025-05-19 09:27:35.944"
    ));
}

#[test]
fn top_separates_entries_with_a_newline() {
    let output = Command::new(cargo::cargo_bin!("pgweasel"))
        .args(["cp", "top", "./tests/files/debian_default2.log"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();

    assert!(stdout.contains("redo lsn=0/1CDE3C8\n\n--- 15ms ---"));
}

#[test]
fn summarizes_checkpoint_metrics_and_types() {
    let dir = tempfile::tempdir().expect("create temp dir");
    let path = dir.path().join("checkpoint-stats.log");
    std::fs::write(
        &path,
        "2027-01-01 20:50:00.000 EET [1] LOG:  checkpoint starting: time\n\
         2027-01-01 20:50:10.000 EET [1] LOG:  checkpoint complete: wrote 256 buffers (1.5%); write=2.000 s, sync=1.000 s, total=3.000 s\n\
         2027-01-01 20:50:20.000 EET [1] LOG:  checkpoint starting: immediate force wait\n\
         2027-01-01 20:50:30.000 EET [1] LOG:  checkpoint complete: wrote 512 buffers (3.0%); write=4.000 s, sync=2.000 s, total=6.000 s\n",
    )
    .unwrap();

    Command::new(cargo::cargo_bin!("pgweasel"))
        .args(["cp", "stats", path.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicates::str::contains(
            "Checkpoint statistics: 2 completed",
        ))
        .stdout(predicates::str::contains(
            "Bytes written: avg 3.000 MiB, max 4.000 MiB",
        ))
        .stdout(predicates::str::contains(
            "Buffers checkpointed: avg 2.250%, max 3.000%",
        ))
        .stdout(predicates::str::contains(
            "Write time: avg 3.000 s, max 4.000 s",
        ))
        .stdout(predicates::str::contains(
            "Sync time: avg 1.500 s, max 2.000 s",
        ))
        .stdout(predicates::str::contains(
            "Total time: avg 4.500 s, max 6.000 s",
        ))
        .stdout(predicates::str::contains(
            "Average interval between completed checkpoints: 20.000 s",
        ))
        .stdout(predicates::str::contains(
            "Checkpoint counts by type:\n  immediate force wait: 1\n  time: 1",
        ));
}
