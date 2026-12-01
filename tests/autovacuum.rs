use std::{io::Write, process::Command};

use assert_cmd::{cargo, prelude::*};

#[test]
fn aggregates_autovacuum_statistics() -> Result<(), Box<dyn std::error::Error>> {
    let mut file = tempfile::Builder::new().suffix(".log").tempfile()?;
    file.write_all(
        br#"2025-08-29 14:42:37.308 CEST [1]: [1-1] db=postgres,user=postgres,host= LOG:  automatic vacuum of table "public.first": index scans: 1
        I/O timings: read: 10.000 ms, write: 20.000 ms
        system usage: CPU: user: 1.00 s, system: 0.50 s, elapsed: 2.000 s
        avg read rate: 2.500 MB/s, avg write rate: 5.000 MB/s
        buffer usage: 100 hits, 20 misses, 5 dirtied
        WAL usage: 12 records, 4 full page images, 1000000 bytes
2025-08-29 14:43:37.308 CEST [2] ERROR:  automatic vacuum of table "public.ignored": index scans: 1
        I/O timings: read: 999.000 ms, write: 999.000 ms
2025-08-29 14:44:37.308 CEST [3] LOG:  automatic analyze of table "public.ignored"
        avg read rate: 999.000 MB/s, avg write rate: 999.000 MB/s
2025-08-29 14:45:37.308 CEST [4] LOG:  automatic vacuum of table "public.second": index scans: 1
        I/O timings: read: 30.000 ms, write: 40.000 ms
        system usage: CPU: user: 2.00 s, system: 0.50 s, elapsed: 4.000 s
        avg read rate: 7.500 MB/s, avg write rate: 15.000 MB/s
        buffer usage: 300 hits, 80 misses, 10 dirtied
        WAL usage: 20 records, 8 full page images, 3000000 bytes
2025-08-29 14:46:37.308 CEST [5] LOG:  automatic vacuum of table "public.third": index scans: 1
        I/O timings: read: 0.000 ms, write: 0.000 ms
        system usage: CPU: user: 0.00 s, system: 0.00 s, elapsed: 0.000 s
        avg read rate: 0.000 MB/s, avg write rate: 0.000 MB/s
        buffer usage: 0 hits, 0 misses, 0 dirtied
        WAL usage: 0 records, 0 full page images, 0 bytes
"#,
    )?;
    file.flush()?;

    Command::new(cargo::cargo_bin!("pgweasel"))
        .arg("av")
        .arg(file.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("Autovacuum records: 3"))
        .stdout(predicates::str::contains(
            "Read: average 13.333 ms, minimum 10.000 ms, maximum 30.000 ms",
        ))
        .stdout(predicates::str::contains(
            "User time: minimum 1.000 s, maximum 2.000 s",
        ))
        .stdout(predicates::str::contains(
            "System time: minimum 0.500 s, maximum 0.500 s",
        ))
        .stdout(predicates::str::contains(
            "Elapsed time: average 2.000 s, maximum 4.000 s",
        ))
        .stdout(predicates::str::contains(
            "Read rate: average 3.333 MB/s, minimum 2.500 MB/s, maximum 7.500 MB/s",
        ))
        .stdout(predicates::str::contains(
            "Hits: average 133.33, minimum 100, maximum 300",
        ))
        .stdout(predicates::str::contains(
            "Full page images: average 4.00, minimum 4, maximum 8",
        ))
        .stdout(predicates::str::contains(
            "Bytes: average 1.333 MB, minimum 1.000 MB, maximum 3.000 MB",
        ));

    Ok(())
}

#[test]
fn reports_no_positive_minimum_when_all_values_are_zero() -> Result<(), Box<dyn std::error::Error>>
{
    let mut file = tempfile::Builder::new().suffix(".log").tempfile()?;
    file.write_all(
        br#"2025-08-29 14:42:37.308 CEST [1] LOG:  automatic vacuum of table "public.items": index scans: 1
        I/O timings: read: 0.000 ms, write: 0.000 ms
"#,
    )?;
    file.flush()?;

    Command::new(cargo::cargo_bin!("pgweasel"))
        .arg("av")
        .arg(file.path())
        .assert()
        .success()
        .stdout(predicates::str::contains(
            "Read: average 0.000 ms, minimum no positive values, maximum 0.000 ms",
        ));

    Ok(())
}

#[test]
fn includes_aggressive_autovacuum_elapsed_time() -> Result<(), Box<dyn std::error::Error>> {
    let mut file = tempfile::Builder::new().suffix(".log").tempfile()?;
    file.write_all(
        br#"2025-08-29 14:42:37.308 CEST [1] LOG:  automatic aggressive vacuum of table "public.items": index scans: 1
        system usage: CPU: user: 55.66 s, system: 24.39 s, elapsed: 287.35 s
"#,
    )?;
    file.flush()?;

    Command::new(cargo::cargo_bin!("pgweasel"))
        .arg("av")
        .arg(file.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("Autovacuum records: 1"))
        .stdout(predicates::str::contains(
            "Elapsed time: average 287.350 s, maximum 287.350 s",
        ));

    Ok(())
}

#[test]
fn handles_records_without_optional_io_timings() -> Result<(), Box<dyn std::error::Error>> {
    let mut file = tempfile::Builder::new().suffix(".log").tempfile()?;
    file.write_all(
        br#"2025-08-29 14:42:37.308 CEST [1] LOG:  automatic vacuum of table "public.items": index scans: 1
        buffer usage: 100 hits, 20 misses, 5 dirtied
"#,
    )?;
    file.flush()?;

    Command::new(cargo::cargo_bin!("pgweasel"))
        .arg("autovacuum")
        .arg(file.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("Autovacuum records: 1"))
        .stdout(predicates::str::contains("Read: no data"))
        .stdout(predicates::str::contains(
            "Hits: average 100.00, minimum 100, maximum 100",
        ));

    Ok(())
}

#[test]
fn aggregates_csv_autovacuum_messages() -> Result<(), Box<dyn std::error::Error>> {
    let mut file = tempfile::Builder::new().suffix(".csv").tempfile()?;
    file.write_all(
        br#"2025-08-29 14:42:37.308 CEST,postgres,postgres,1,,session,1,,2025-08-29 14:42:37 CEST,0/1,0,LOG,00000,"automatic vacuum of table ""public.items"": index scans: 0
avg read rate: 2.000 MB/s, avg write rate: 3.000 MB/s
buffer usage: 10 hits, 2 misses, 1 dirtied
WAL usage: 5 records, 1 full page images, 2000000 bytes",,,,,,,,,,,
"#,
    )?;
    file.flush()?;

    Command::new(cargo::cargo_bin!("pgweasel"))
        .arg("av")
        .arg(file.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("Autovacuum records: 1"))
        .stdout(predicates::str::contains(
            "Read rate: average 2.000 MB/s, minimum 2.000 MB/s, maximum 2.000 MB/s",
        ))
        .stdout(predicates::str::contains(
            "Bytes: average 2.000 MB, minimum 2.000 MB, maximum 2.000 MB",
        ));

    Ok(())
}
