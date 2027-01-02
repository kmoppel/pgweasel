use std::any::Any;

use chrono::{DateTime, Local};
use memchr::memmem;

use crate::{aggregators::Aggregator, error::Result, format::Format, severity::Severity};

#[derive(Clone, Debug, Default)]
pub struct AutovacuumAggregator {
    records: u64,
    io_read_ms: RunningStat,
    io_write_ms: RunningStat,
    user_seconds: RunningStat,
    system_seconds: RunningStat,
    elapsed_seconds: RunningStat,
    read_rate: RunningStat,
    write_rate: RunningStat,
    buffer_hits: RunningStat,
    buffer_misses: RunningStat,
    wal_full_page_images: RunningStat,
    wal_bytes_mb: RunningStat,
}

impl AutovacuumAggregator {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Aggregator for AutovacuumAggregator {
    fn update(
        &mut self,
        record: &[u8],
        fmt: &Format,
        severity: Severity,
        _log_time: DateTime<Local>,
    ) -> Result<()> {
        if severity != Severity::Log || !is_autovacuum_record(record, fmt) {
            return Ok(());
        }

        self.records += 1;

        if let Some(line) = line_containing(record, b"I/O timings:") {
            self.io_read_ms.add(number_after(line, b"read:"));
            self.io_write_ms.add(number_after(line, b"write:"));
        }

        if let Some(line) = line_containing(record, b"system usage:") {
            self.user_seconds.add(number_after(line, b"user:"));
            self.system_seconds.add(number_after(line, b"system:"));
            self.elapsed_seconds.add(number_after(line, b"elapsed:"));
        }

        if let Some(line) = line_containing(record, b"avg read rate:") {
            self.read_rate.add(number_after(line, b"avg read rate:"));
        }
        if let Some(line) = line_containing(record, b"avg write rate:") {
            self.write_rate.add(number_after(line, b"avg write rate:"));
        }

        if let Some(line) = line_containing(record, b"buffer usage:") {
            self.buffer_hits.add(number_before(line, b" hits"));
            self.buffer_misses.add(number_before(line, b" misses"));
        }

        if let Some(line) = line_containing(record, b"WAL usage:") {
            self.wal_full_page_images
                .add(number_before(line, b" full page images"));
            self.wal_bytes_mb
                .add(number_before(line, b" bytes").map(|bytes| bytes / 1_000_000.0));
        }

        Ok(())
    }

    fn merge_box(&mut self, other: &dyn Aggregator) {
        let other = other
            .as_any()
            .downcast_ref::<AutovacuumAggregator>()
            .expect("Aggregator type mismatch");

        self.records += other.records;
        self.io_read_ms.merge(other.io_read_ms);
        self.io_write_ms.merge(other.io_write_ms);
        self.user_seconds.merge(other.user_seconds);
        self.system_seconds.merge(other.system_seconds);
        self.elapsed_seconds.merge(other.elapsed_seconds);
        self.read_rate.merge(other.read_rate);
        self.write_rate.merge(other.write_rate);
        self.buffer_hits.merge(other.buffer_hits);
        self.buffer_misses.merge(other.buffer_misses);
        self.wal_full_page_images.merge(other.wal_full_page_images);
        self.wal_bytes_mb.merge(other.wal_bytes_mb);
    }

    fn print(&mut self) {
        println!("Autovacuum records: {}", self.records);
        println!("I/O timings:");
        self.io_read_ms.print("Read", "ms", 3, 3);
        self.io_write_ms.print("Write", "ms", 3, 3);
        println!("System timings:");
        self.user_seconds.print_minimum_maximum("User time", "s", 3);
        self.system_seconds
            .print_minimum_maximum("System time", "s", 3);
        self.elapsed_seconds
            .print_average_maximum("Elapsed time", "s", 3, 3);
        println!("Read/write rates:");
        self.read_rate.print("Read rate", "MB/s", 3, 3);
        self.write_rate.print("Write rate", "MB/s", 3, 3);
        println!("Buffer usage:");
        self.buffer_hits.print("Hits", "", 2, 0);
        self.buffer_misses.print("Misses", "", 2, 0);
        println!("WAL usage:");
        self.wal_full_page_images
            .print("Full page images", "", 2, 0);
        self.wal_bytes_mb.print("Bytes", "MB", 3, 3);
    }

    fn boxed_clone(&self) -> Box<dyn Aggregator> {
        Box::new(self.clone())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn is_autovacuum_record(record: &[u8], fmt: &Format) -> bool {
    record_message(record, fmt).is_some_and(is_autovacuum_message)
}

/// Message text of a record, including continuation lines. Plain logs whose
/// prefix the format parser cannot split fall back to the text after the last
/// `LOG:` on the first line.
pub(super) fn record_message<'a>(record: &'a [u8], fmt: &Format) -> Option<&'a [u8]> {
    let Format::Plain = fmt else {
        return fmt.message_from_bytes(record);
    };

    // The plain parser returns a suffix of the first line; widen it to the
    // whole record so continuation lines stay attached.
    let first_line_end = memchr::memchr(b'\n', record).unwrap_or(record.len());
    if let Some(message) = fmt.message_from_bytes(record)
        && (is_autovacuum_message(message) || is_autoanalyze_message(message))
    {
        return Some(&record[first_line_end - message.len()..]);
    }

    let first_line = &record[..first_line_end];
    let level = first_line.windows(4).rposition(|bytes| bytes == b"LOG:")?;
    Some(record[level + 4..].trim_ascii_start())
}

pub(super) fn is_autoanalyze_message(message: &[u8]) -> bool {
    message.starts_with(b"automatic analyze of table ")
}

pub(super) fn is_autovacuum_message(message: &[u8]) -> bool {
    message.starts_with(b"automatic vacuum of table ")
        || message.starts_with(b"automatic aggressive vacuum of table ")
}

#[derive(Clone, Copy, Debug, Default)]
struct RunningStat {
    count: u64,
    sum: f64,
    minimum: Option<f64>,
    maximum: f64,
}

impl RunningStat {
    fn add(&mut self, value: Option<f64>) {
        let Some(value) = value.filter(|value| value.is_finite()) else {
            return;
        };

        if value > 0.0 {
            self.minimum = Some(self.minimum.map_or(value, |minimum| minimum.min(value)));
        }
        if self.count == 0 {
            self.maximum = value;
        } else {
            self.maximum = self.maximum.max(value);
        }
        self.count += 1;
        self.sum += value;
    }

    fn merge(&mut self, other: Self) {
        if other.count == 0 {
            return;
        }
        if self.count == 0 {
            *self = other;
            return;
        }

        self.minimum = match (self.minimum, other.minimum) {
            (Some(current), Some(other)) => Some(current.min(other)),
            (None, other) => other,
            (current, None) => current,
        };
        self.maximum = self.maximum.max(other.maximum);
        self.sum += other.sum;
        self.count += other.count;
    }

    #[allow(clippy::cast_precision_loss)]
    fn print(&self, label: &str, unit: &str, average_precision: usize, extrema_precision: usize) {
        if self.count == 0 {
            println!("  {label}: no data");
            return;
        }

        let average = self.sum / self.count as f64;
        let suffix = if unit.is_empty() {
            String::new()
        } else {
            format!(" {unit}")
        };
        let minimum = self.minimum.map_or_else(
            || "no positive values".to_owned(),
            |minimum| format!("{minimum:.extrema_precision$}{suffix}"),
        );
        println!(
            "  {label}: average {average:.*}{suffix}, minimum {minimum}, maximum {maximum:.*}{suffix}",
            average_precision,
            extrema_precision,
            maximum = self.maximum
        );
    }

    #[allow(clippy::cast_precision_loss)]
    fn print_minimum_maximum(&self, label: &str, unit: &str, precision: usize) {
        if self.count == 0 {
            println!("  {label}: no data");
            return;
        }

        let minimum = self.minimum.map_or_else(
            || "no positive values".to_owned(),
            |minimum| format!("{minimum:.precision$} {unit}"),
        );
        println!(
            "  {label}: minimum {minimum}, maximum {maximum:.precision$} {unit}",
            maximum = self.maximum
        );
    }

    #[allow(clippy::cast_precision_loss)]
    fn print_average_maximum(
        &self,
        label: &str,
        unit: &str,
        average_precision: usize,
        maximum_precision: usize,
    ) {
        if self.count == 0 {
            println!("  {label}: no data");
            return;
        }

        let average = self.sum / self.count as f64;
        println!(
            "  {label}: average {average:.average_precision$} {unit}, maximum {maximum:.maximum_precision$} {unit}",
            maximum = self.maximum
        );
    }
}

pub(super) fn line_containing<'a>(record: &'a [u8], marker: &[u8]) -> Option<&'a [u8]> {
    let start = memmem::find(record, marker)?;
    let line_start = record[..start]
        .iter()
        .rposition(|byte| *byte == b'\n')
        .map_or(0, |position| position + 1);
    let line_end =
        memmem::find(&record[start..], b"\n").map_or(record.len(), |offset| start + offset);
    Some(&record[line_start..line_end])
}

pub(super) fn number_after(text: &[u8], marker: &[u8]) -> Option<f64> {
    let start = memmem::find(text, marker)? + marker.len();
    number_from_start(&text[start..])
}

pub(super) fn number_before(text: &[u8], marker: &[u8]) -> Option<f64> {
    let end = memmem::find(text, marker)?;
    let mut start = end;
    while start > 0 && is_number_byte(text[start - 1]) {
        start -= 1;
    }
    parse_number(&text[start..end])
}

fn number_from_start(text: &[u8]) -> Option<f64> {
    let start = text.iter().position(|byte| !byte.is_ascii_whitespace())?;
    let end = text[start..]
        .iter()
        .position(|byte| !is_number_byte(*byte))
        .map_or(text.len(), |offset| start + offset);
    parse_number(&text[start..end])
}

fn is_number_byte(byte: u8) -> bool {
    byte.is_ascii_digit() || byte == b'.' || byte == b'-' || byte == b'+'
}

fn parse_number(number: &[u8]) -> Option<f64> {
    std::str::from_utf8(number)
        .ok()?
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_metrics_from_vacuum_continuation_lines() {
        let record = br#"automatic vacuum of table "public.items": index scans: 1
I/O timings: read: 190.767 ms, write: 276.860 ms
avg read rate: 17.471 MB/s, avg write rate: 22.133 MB/s
buffer usage: 146321 hits, 48617 misses, 61587 dirtied
WAL usage: 112985 records, 60107 full page images, 132813577 bytes"#;

        assert_eq!(
            number_after(line_containing(record, b"I/O timings:").unwrap(), b"read:"),
            Some(190.767)
        );
        assert_eq!(
            number_before(line_containing(record, b"buffer usage:").unwrap(), b" hits"),
            Some(146_321.0)
        );
        assert_eq!(
            number_before(line_containing(record, b"WAL usage:").unwrap(), b" bytes"),
            Some(132_813_577.0)
        );
    }
}
