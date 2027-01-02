use std::{any::Any, cmp::Ordering, fmt::Write};

use chrono::{DateTime, Local};
use memchr::memmem;

use crate::{
    aggregators::{
        Aggregator,
        autovacuum::{
            is_autoanalyze_message, is_autovacuum_message, line_containing, number_after,
            number_before, record_message,
        },
    },
    error::Result,
    format::Format,
    severity::Severity,
};

/// Longest running automatic vacuum and analyze operations, by the
/// `elapsed:` value of their `system usage:` line.
#[derive(Clone, Debug)]
pub struct TopAutovacuum {
    limit: usize,
    entries: Vec<AutovacuumRun>,
}

#[derive(Clone, Debug, PartialEq)]
struct AutovacuumRun {
    elapsed_seconds: f64,
    log_time: DateTime<Local>,
    kind: &'static str,
    table: String,
    user_seconds: Option<f64>,
    system_seconds: Option<f64>,
    read_rate: Option<f64>,
    write_rate: Option<f64>,
    wal_bytes_mb: Option<f64>,
}

impl TopAutovacuum {
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            entries: Vec::new(),
        }
    }

    /// Keep at most `limit` longest entries. Pruning only once the buffer holds
    /// twice the limit keeps the per-record cost amortized.
    fn push(&mut self, run: AutovacuumRun) {
        self.entries.push(run);
        if self.entries.len() >= self.limit.saturating_mul(2).max(1) {
            self.prune();
        }
    }

    fn prune(&mut self) {
        self.entries.sort_by(compare_runs);
        self.entries.truncate(self.limit);
    }
}

impl Aggregator for TopAutovacuum {
    fn update(
        &mut self,
        record: &[u8],
        fmt: &Format,
        severity: Severity,
        log_time: DateTime<Local>,
    ) -> Result<()> {
        if severity != Severity::Log || self.limit == 0 {
            return Ok(());
        }
        if let Some(run) = parse_run(record, fmt, log_time) {
            self.push(run);
        }
        Ok(())
    }

    fn merge_box(&mut self, other: &dyn Aggregator) {
        let other = other
            .as_any()
            .downcast_ref::<TopAutovacuum>()
            .expect("Aggregator type mismatch");

        for run in &other.entries {
            self.push(run.clone());
        }
    }

    fn print(&mut self) {
        self.prune();

        println!(
            "Top {} longest autovacuum / autoanalyze runs:\n",
            self.entries.len()
        );
        if self.entries.is_empty() {
            return;
        }

        let rows: Vec<[String; 9]> = self.entries.iter().map(format_row).collect();
        let header = [
            "Elapsed",
            "Time",
            "Type",
            "Table",
            "CPU user",
            "CPU system",
            "Read rate",
            "Write rate",
            "WAL",
        ];
        let mut widths = header.map(str::len);
        for row in &rows {
            for (width, cell) in widths.iter_mut().zip(row) {
                *width = (*width).max(cell.len());
            }
        }

        print_row(&header.map(str::to_owned), &widths);
        for row in &rows {
            print_row(row, &widths);
        }
    }

    fn boxed_clone(&self) -> Box<dyn Aggregator> {
        Box::new(self.clone())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Longest first; ties by earliest log time, then table name.
fn compare_runs(a: &AutovacuumRun, b: &AutovacuumRun) -> Ordering {
    b.elapsed_seconds
        .total_cmp(&a.elapsed_seconds)
        .then_with(|| a.log_time.cmp(&b.log_time))
        .then_with(|| a.table.cmp(&b.table))
}

fn parse_run(record: &[u8], fmt: &Format, log_time: DateTime<Local>) -> Option<AutovacuumRun> {
    let message = record_message(record, fmt)?;
    let (kind, marker): (&'static str, &[u8]) = if is_autoanalyze_message(message) {
        ("analyze", b"automatic analyze of table ")
    } else if is_autovacuum_message(message) {
        if message.starts_with(b"automatic aggressive vacuum") {
            (
                "aggressive vacuum",
                b"automatic aggressive vacuum of table ",
            )
        } else {
            ("vacuum", b"automatic vacuum of table ")
        }
    } else {
        return None;
    };

    let usage = line_containing(message, b"system usage:")?;
    let elapsed_seconds = number_after(usage, b"elapsed:")?;

    let rate = |marker: &[u8]| {
        line_containing(message, marker).and_then(|line| number_after(line, marker))
    };
    Some(AutovacuumRun {
        elapsed_seconds,
        log_time,
        kind,
        table: table_name(&message[marker.len()..]),
        user_seconds: number_after(usage, b"user:"),
        system_seconds: number_after(usage, b"system:"),
        read_rate: rate(b"avg read rate:"),
        write_rate: rate(b"avg write rate:"),
        wal_bytes_mb: line_containing(message, b"WAL usage:")
            .and_then(|line| number_before(line, b" bytes"))
            .map(|bytes| bytes / 1_000_000.0),
    })
}

/// Quoted table name at the start of `text`. csvlog doubles the quotes.
fn table_name(text: &[u8]) -> String {
    let start = text.iter().take_while(|byte| **byte == b'"').count();
    let end = memmem::find(&text[start..], b"\"")
        .or_else(|| memchr::memchr(b'\n', &text[start..]))
        .map_or(text.len(), |offset| start + offset);
    String::from_utf8_lossy(&text[start..end]).into_owned()
}

fn format_row(run: &AutovacuumRun) -> [String; 9] {
    let optional = |value: Option<f64>, unit: &str| {
        value.map_or_else(|| "-".to_owned(), |value| format!("{value:.3} {unit}"))
    };
    [
        format!("{:.3} s", run.elapsed_seconds),
        run.log_time.format("%Y-%m-%d %H:%M:%S%.3f").to_string(),
        run.kind.to_owned(),
        run.table.clone(),
        optional(run.user_seconds, "s"),
        optional(run.system_seconds, "s"),
        optional(run.read_rate, "MB/s"),
        optional(run.write_rate, "MB/s"),
        optional(run.wal_bytes_mb, "MB"),
    ]
}

fn print_row(row: &[String; 9], widths: &[usize; 9]) {
    let mut line = String::new();
    for (index, (cell, width)) in row.iter().zip(widths).enumerate() {
        if index > 0 {
            line.push_str("  ");
        }
        // Text columns left-aligned, numeric columns right-aligned.
        let _ = if (1..=3).contains(&index) {
            write!(line, "{cell:<width$}")
        } else {
            write!(line, "{cell:>width$}")
        };
    }
    println!("{}", line.trim_end());
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    fn time(second: u32) -> DateTime<Local> {
        Local
            .with_ymd_and_hms(2027, 1, 1, 12, 0, second)
            .single()
            .expect("valid time")
    }

    #[test]
    fn parses_vacuum_run_columns() {
        let record = br#"2027-01-01 12:00:00.000 UTC [1] LOG:  automatic vacuum of table "db.public.items": index scans: 1
	  I/O timings: read: 10.000 ms, write: 20.000 ms
	  avg read rate: 37.299 MB/s, avg write rate: 26.553 MB/s
	  WAL usage: 4 records, 1 full page images, 2000000 bytes
	  system usage: CPU: user: 34.17 s, system: 68.14 s, elapsed: 816.10 s"#;

        let run = parse_run(record, &Format::Plain, time(0)).expect("vacuum run");
        assert_eq!(run.kind, "vacuum");
        assert_eq!(run.table, "db.public.items");
        assert!((run.elapsed_seconds - 816.10).abs() < f64::EPSILON);
        assert_eq!(run.user_seconds, Some(34.17));
        assert_eq!(run.system_seconds, Some(68.14));
        assert_eq!(run.read_rate, Some(37.299));
        assert_eq!(run.write_rate, Some(26.553));
        assert_eq!(run.wal_bytes_mb, Some(2.0));
    }

    #[test]
    fn parses_single_line_analyze_run() {
        let record = br#"2027-01-01 12:00:00.000 UTC [1] LOG:  automatic analyze of table "db.public.items" system usage: CPU: user: 0.01 s, system: 0.00 s, elapsed: 0.05 s"#;

        let run = parse_run(record, &Format::Plain, time(0)).expect("analyze run");
        assert_eq!(run.kind, "analyze");
        assert_eq!(run.table, "db.public.items");
        assert_eq!(run.wal_bytes_mb, None);
    }

    #[test]
    fn skips_runs_without_elapsed_time() {
        let record = br#"2027-01-01 12:00:00.000 UTC [1] LOG:  automatic vacuum of table "db.public.items": index scans: 1"#;
        assert_eq!(parse_run(record, &Format::Plain, time(0)), None);
    }

    #[test]
    fn keeps_longest_runs_across_merges() {
        let run = |elapsed: f64, second: u32| AutovacuumRun {
            elapsed_seconds: elapsed,
            log_time: time(second),
            kind: "vacuum",
            table: format!("t{second}"),
            user_seconds: None,
            system_seconds: None,
            read_rate: None,
            write_rate: None,
            wal_bytes_mb: None,
        };

        let mut left = TopAutovacuum::new(2);
        let mut right = TopAutovacuum::new(2);
        for (elapsed, second) in [(1.0, 1), (5.0, 2), (3.0, 3)] {
            left.push(run(elapsed, second));
        }
        for (elapsed, second) in [(4.0, 4), (0.5, 5), (5.0, 6)] {
            right.push(run(elapsed, second));
        }
        left.merge_box(&right);
        left.prune();

        let tables: Vec<_> = left.entries.iter().map(|run| run.table.as_str()).collect();
        assert_eq!(tables, ["t2", "t6"]);
    }
}
