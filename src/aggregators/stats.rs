use std::{
    any::Any,
    collections::HashMap,
    sync::{LazyLock, Mutex},
    time::Duration,
};

use chrono::{
    DateTime, Datelike, FixedOffset, Local, LocalResult, NaiveDateTime, Offset, TimeZone, Timelike,
};
use chrono_tz::Tz;
use memchr::memmem;

use crate::{
    aggregators::Aggregator, duration::extract_duration, error::Result, format::Format,
    severity::Severity,
};

type OffsetCacheKey = (String, i32, u32, u32, u32);
static TIMEZONE_OFFSETS: LazyLock<Mutex<HashMap<OffsetCacheKey, Option<i32>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

#[derive(Clone, Debug, Default)]
pub struct StatsAggregator {
    total_events: u64,
    events_by_severity: [u64; 12],
    first_event_time: Option<DateTime<Local>>,
    last_event_time: Option<DateTime<Local>>,
    connections: u64,
    disconnections: u64,
    query_durations: Vec<Duration>,
    checkpoints_timed: u64,
    checkpoints_forced: u64,
    longest_checkpoint: Duration,
    autovacuums: u64,
    longest_autovacuum: (Duration, String),
    autoanalyzes: u64,
    longest_autoanalyze: (Duration, String),
}

impl StatsAggregator {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Aggregator for StatsAggregator {
    fn update(
        &mut self,
        record: &[u8],
        fmt: &Format,
        severity: Severity,
        log_time: DateTime<Local>,
    ) -> Result<()> {
        if is_event_record(record, fmt) {
            let log_time = event_time(record, log_time);
            self.total_events += 1;
            self.events_by_severity[severity_index(severity)] += 1;

            if self.first_event_time.is_none_or(|time| log_time < time) {
                self.first_event_time = Some(log_time);
            }
            if self.last_event_time.is_none_or(|time| log_time > time) {
                self.last_event_time = Some(log_time);
            }
        }

        let Some(message) = fmt.message_from_bytes(record) else {
            return Ok(());
        };

        if message.starts_with(b"connection received:") {
            self.connections += 1;
        } else if message.starts_with(b"disconnection:") {
            self.disconnections += 1;
        }

        if severity == Severity::Log
            && memmem::find(message, b"duration:").is_some()
            && memmem::find(message, b" ms").is_some()
            && memmem::find(message, b" bind ").is_none()
            && memmem::find(message, b" parse ").is_none()
            && let Some(duration) = extract_duration(record)
            && !duration.is_zero()
        {
            self.query_durations.push(duration);
        }

        if message.starts_with(b"checkpoint starting:") {
            let reason = &message[b"checkpoint starting:".len()..];
            if reason.trim_ascii_start().starts_with(b"time") {
                self.checkpoints_timed += 1;
            } else {
                self.checkpoints_forced += 1;
            }
        } else if message.starts_with(b"checkpoint complete:")
            && let Some(duration) = duration_after(record, b"total=")
            && duration > self.longest_checkpoint
        {
            self.longest_checkpoint = duration;
        }

        if message.starts_with(b"automatic vacuum of table ") {
            self.autovacuums += 1;
            if let Some(duration) = duration_after(record, b"elapsed:") {
                update_longest(
                    &mut self.longest_autovacuum,
                    duration,
                    table_name(message, b"automatic vacuum of table "),
                );
            }
        } else if message.starts_with(b"automatic analyze of table ") {
            self.autoanalyzes += 1;
            if let Some(duration) = duration_after(record, b"elapsed:") {
                update_longest(
                    &mut self.longest_autoanalyze,
                    duration,
                    table_name(message, b"automatic analyze of table "),
                );
            }
        }

        Ok(())
    }

    fn merge_box(&mut self, other: &dyn Aggregator) {
        let other = other
            .as_any()
            .downcast_ref::<StatsAggregator>()
            .expect("Aggregator type mismatch");

        self.total_events += other.total_events;
        for (total, count) in self
            .events_by_severity
            .iter_mut()
            .zip(other.events_by_severity)
        {
            *total += count;
        }
        self.connections += other.connections;
        self.disconnections += other.disconnections;
        self.query_durations
            .extend_from_slice(&other.query_durations);
        self.checkpoints_timed += other.checkpoints_timed;
        self.checkpoints_forced += other.checkpoints_forced;
        self.longest_checkpoint = self.longest_checkpoint.max(other.longest_checkpoint);
        self.autovacuums += other.autovacuums;
        self.autoanalyzes += other.autoanalyzes;

        if let Some(other_time) = other.first_event_time
            && self.first_event_time.is_none_or(|time| other_time < time)
        {
            self.first_event_time = Some(other_time);
        }
        if let Some(other_time) = other.last_event_time
            && self.last_event_time.is_none_or(|time| other_time > time)
        {
            self.last_event_time = Some(other_time);
        }
        if other.longest_autovacuum.0 > self.longest_autovacuum.0 {
            self.longest_autovacuum
                .clone_from(&other.longest_autovacuum);
        }
        if other.longest_autoanalyze.0 > self.longest_autoanalyze.0 {
            self.longest_autoanalyze
                .clone_from(&other.longest_autoanalyze);
        }
    }

    #[allow(clippy::cast_precision_loss)]
    fn print(&mut self) {
        let elapsed_minutes = self
            .first_event_time
            .zip(self.last_event_time)
            .map_or(0.0, |(first, last)| {
                (last - first).num_milliseconds().max(0) as f64 / 60_000.0
            });

        println!(
            "Total events: {} ({:.2} events/minute)",
            self.total_events,
            per_minute(self.total_events, elapsed_minutes)
        );
        for (severity, count) in Severity::ALL
            .iter()
            .map(|severity| {
                (
                    *severity,
                    self.events_by_severity[severity_index(*severity)],
                )
            })
            .filter(|(_, count)| *count > 0)
        {
            println!(
                "{} events: {count} ({:.1}%)",
                severity.to_string().to_uppercase(),
                percentage(count, self.total_events)
            );
        }
        println!(
            "First event time: {}",
            self.first_event_time
                .map_or_else(|| "N/A".to_owned(), format_timestamp)
        );
        println!(
            "Last event time: {}",
            self.last_event_time
                .map_or_else(|| "N/A".to_owned(), format_timestamp)
        );
        println!(
            "Total connections: {} ({:.2} connections/minute)",
            self.connections,
            per_minute(self.connections, elapsed_minutes)
        );
        println!("Total disconnections: {}", self.disconnections);

        println!("Query times histogram:");
        let mut quantiles = QuantileStream::new_targeted();
        for duration in &self.query_durations {
            quantiles.insert(duration.as_secs_f64() * 1000.0);
        }
        for quantile in [0.50, 0.90, 0.99] {
            println!(
                "  {quantile:.2} quantile: {:.2} ms",
                quantiles.query(quantile)
            );
        }
        println!(
            "Query durations records: {} ({:.2} slow queries/minute)",
            self.query_durations.len(),
            per_minute(self.query_durations.len() as u64, elapsed_minutes)
        );
        println!("Checkpoints timed: {}", self.checkpoints_timed);
        println!("Checkpoints forced: {}", self.checkpoints_forced);
        println!(
            "Longest checkpoint duration: {:.1} s",
            self.longest_checkpoint.as_secs_f64()
        );
        println!("Autovacuums: {}", self.autovacuums);
        println!(
            "Longest autovacuum duration: {:.1} s (on table \"{}\")",
            self.longest_autovacuum.0.as_secs_f64(),
            self.longest_autovacuum.1
        );
        println!("Autoanalyzes: {}", self.autoanalyzes);
        println!(
            "Longest autoanalyze duration: {:.1} s (on table \"{}\")",
            self.longest_autoanalyze.0.as_secs_f64(),
            self.longest_autoanalyze.1
        );
    }

    fn boxed_clone(&self) -> Box<dyn Aggregator> {
        Box::new(self.clone())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn is_event_record(record: &[u8], fmt: &Format) -> bool {
    const LEVELS: [&[u8]; 12] = [
        b"DEBUG5:",
        b"DEBUG4:",
        b"DEBUG3:",
        b"DEBUG2:",
        b"DEBUG1:",
        b"LOG:",
        b"INFO:",
        b"NOTICE:",
        b"WARNING:",
        b"ERROR:",
        b"FATAL:",
        b"PANIC:",
    ];

    if matches!(fmt, Format::Csv) {
        const CSV_LEVELS: [&[u8]; 12] = [
            b",DEBUG5,",
            b",DEBUG4,",
            b",DEBUG3,",
            b",DEBUG2,",
            b",DEBUG1,",
            b",LOG,",
            b",INFO,",
            b",NOTICE,",
            b",WARNING,",
            b",ERROR,",
            b",FATAL,",
            b",PANIC,",
        ];
        return CSV_LEVELS
            .iter()
            .any(|level| memmem::find(record, level).is_some());
    }

    LEVELS
        .iter()
        .any(|level| memmem::find(record, level).is_some())
}

fn duration_after(record: &[u8], marker: &[u8]) -> Option<Duration> {
    let mut start = memmem::find(record, marker)? + marker.len();
    while start < record.len() && record[start].is_ascii_whitespace() {
        start += 1;
    }
    let mut end = start;
    while end < record.len() && (record[end].is_ascii_digit() || record[end] == b'.') {
        end += 1;
    }
    let value = std::str::from_utf8(&record[start..end])
        .ok()?
        .parse()
        .ok()?;
    Some(Duration::from_secs_f64(value))
}

fn table_name(message: &[u8], marker: &[u8]) -> String {
    let start = memmem::find(message, marker).map_or(0, |index| index + marker.len());
    let start = message[start..]
        .iter()
        .position(|byte| *byte != b'"')
        .map_or(start, |offset| start + offset);
    let end = memmem::find(&message[start..], b"\"").map_or(message.len(), |offset| start + offset);
    String::from_utf8_lossy(&message[start..end]).into_owned()
}

fn update_longest(longest: &mut (Duration, String), duration: Duration, table: String) {
    if longest.0 == Duration::ZERO || duration > longest.0 {
        *longest = (duration, table);
    }
}

fn severity_index(severity: Severity) -> usize {
    match severity {
        Severity::Debug5 => 0,
        Severity::Debug4 => 1,
        Severity::Debug3 => 2,
        Severity::Debug2 => 3,
        Severity::Debug1 => 4,
        Severity::Log => 5,
        Severity::Info => 6,
        Severity::Notice => 7,
        Severity::Warning => 8,
        Severity::Error => 9,
        Severity::Fatal => 10,
        Severity::Panic => 11,
    }
}

#[allow(clippy::cast_precision_loss)]
fn per_minute(count: u64, elapsed_minutes: f64) -> f64 {
    if elapsed_minutes > 0.0 {
        count as f64 / elapsed_minutes
    } else {
        0.0
    }
}

#[allow(clippy::cast_precision_loss)]
fn percentage(count: u64, total: u64) -> f64 {
    if total == 0 {
        0.0
    } else {
        count as f64 * 100.0 / total as f64
    }
}

fn format_timestamp(time: DateTime<Local>) -> String {
    let abbreviation = local_timezone_abbreviation(time);
    let formatted = time.format("%Y-%m-%d %H:%M:%S%.3f %z");
    abbreviation.map_or_else(
        || formatted.to_string(),
        |abbreviation| format!("{formatted} {abbreviation}"),
    )
}

fn event_time(record: &[u8], fallback: DateTime<Local>) -> DateTime<Local> {
    let text = String::from_utf8_lossy(record);
    let mut tokens = text.split_whitespace();
    let Some(date) = tokens.next() else {
        return fallback;
    };
    let Some(time) = tokens.next() else {
        return fallback;
    };
    let Some(zone) = tokens.next() else {
        return fallback;
    };

    let date = date.trim_matches('"');
    let zone = zone
        .trim_matches(|character: char| character == '"' || character == ',' || character == ':')
        .split(['-', '+'])
        .next()
        .unwrap_or(zone);
    let Ok(naive) =
        NaiveDateTime::parse_from_str(&format!("{date} {time}"), "%Y-%m-%d %H:%M:%S%.f")
    else {
        return fallback;
    };
    let Some(offset_seconds) = timezone_offset_seconds(zone, naive) else {
        return fallback;
    };
    let Some(offset) = FixedOffset::east_opt(offset_seconds) else {
        return fallback;
    };

    offset
        .from_local_datetime(&naive)
        .single()
        .map_or(fallback, |timestamp| timestamp.with_timezone(&Local))
}

fn timezone_offset_seconds(abbreviation: &str, local_time: NaiveDateTime) -> Option<i32> {
    let cache_key = (
        abbreviation.to_ascii_uppercase(),
        local_time.year(),
        local_time.month(),
        local_time.day(),
        local_time.hour(),
    );
    let mut cache = TIMEZONE_OFFSETS
        .lock()
        .expect("timezone offset cache poisoned");
    if let Some(offset) = cache.get(&cache_key) {
        return *offset;
    }

    let mut matching_offset = None;
    let mut ambiguous = false;
    for zone in chrono_tz::TZ_VARIANTS {
        let mut check_offset = |time: DateTime<Tz>| {
            if time
                .format("%Z")
                .to_string()
                .eq_ignore_ascii_case(abbreviation)
            {
                let offset = time.offset().fix().local_minus_utc();
                match matching_offset {
                    Some(previous) if previous != offset => ambiguous = true,
                    None => matching_offset = Some(offset),
                    _ => {}
                }
            }
        };
        match zone.from_local_datetime(&local_time) {
            LocalResult::Single(time) => check_offset(time),
            LocalResult::Ambiguous(first, second) => {
                check_offset(first);
                check_offset(second);
            }
            LocalResult::None => {}
        }
    }

    let result = if ambiguous { None } else { matching_offset };
    cache.insert(cache_key, result);
    result
}

fn local_timezone_abbreviation(time: DateTime<Local>) -> Option<String> {
    let zone_name = iana_time_zone::get_timezone().ok()?;
    let zone: Tz = zone_name.parse().ok()?;
    Some(time.with_timezone(&zone).format("%Z").to_string())
}

#[derive(Clone, Copy)]
struct QuantileSample {
    value: f64,
    width: f64,
    delta: f64,
}

struct QuantileStream {
    count: f64,
    samples: Vec<QuantileSample>,
    buffer: Vec<QuantileSample>,
}

impl QuantileStream {
    const BUFFER_CAPACITY: usize = 500;
    const TARGETS: [(f64, f64); 3] = [(0.50, 0.001), (0.90, 0.001), (0.99, 0.001)];

    fn new_targeted() -> Self {
        Self {
            count: 0.0,
            samples: Vec::new(),
            buffer: Vec::with_capacity(Self::BUFFER_CAPACITY),
        }
    }

    fn insert(&mut self, value: f64) {
        self.buffer.push(QuantileSample {
            value,
            width: 1.0,
            delta: 0.0,
        });
        if self.buffer.len() == Self::BUFFER_CAPACITY {
            self.flush();
        }
    }

    fn query(&mut self, quantile: f64) -> f64 {
        if self.samples.is_empty() {
            if self.buffer.is_empty() {
                return 0.0;
            }
            self.buffer
                .sort_unstable_by(|a, b| a.value.total_cmp(&b.value));
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_precision_loss,
                clippy::cast_sign_loss
            )]
            let index = (self.buffer.len() as f64 * quantile).ceil() as usize;
            return self.buffer[index.saturating_sub(1)].value;
        }

        self.flush();
        let rank_target = (quantile * self.count).ceil();
        let target = rank_target + (self.invariant(rank_target) / 2.0).ceil();
        let mut rank = 0.0;
        let mut previous = self.samples[0];
        for sample in &self.samples[1..] {
            rank += previous.width;
            if rank + sample.width + sample.delta > target {
                return previous.value;
            }
            previous = *sample;
        }
        previous.value
    }

    fn flush(&mut self) {
        if self.buffer.is_empty() {
            return;
        }
        self.buffer
            .sort_unstable_by(|a, b| a.value.total_cmp(&b.value));
        let mut buffered = std::mem::take(&mut self.buffer);
        self.buffer = Vec::with_capacity(Self::BUFFER_CAPACITY);

        let mut rank = 0.0;
        let mut index = 0;
        for sample in buffered.drain(..) {
            while index < self.samples.len() {
                let current = self.samples[index];
                if current.value > sample.value {
                    let delta = (self.invariant(rank).floor() - 1.0).max(sample.delta);
                    self.samples
                        .insert(index, QuantileSample { delta, ..sample });
                    index += 1;
                    break;
                }
                rank += current.width;
                index += 1;
            }
            if index == self.samples.len() {
                self.samples.push(sample);
                index += 1;
            }
            self.count += sample.width;
            rank += sample.width;
        }
        self.compress();
    }

    fn compress(&mut self) {
        if self.samples.len() < 2 {
            return;
        }
        let mut next_index = self.samples.len() - 1;
        let mut next = self.samples[next_index];
        let mut rank = self.count - 1.0 - next.width;

        for index in (0..self.samples.len() - 1).rev() {
            let sample = self.samples[index];
            if sample.width + next.width + next.delta <= self.invariant(rank) {
                next.width += sample.width;
                self.samples[next_index] = next;
                self.samples.remove(index);
                next_index -= 1;
            } else {
                next = sample;
                next_index = index;
            }
            rank -= sample.width;
        }
    }

    fn invariant(&self, rank: f64) -> f64 {
        Self::TARGETS
            .iter()
            .map(|(quantile, epsilon)| {
                if quantile * self.count <= rank {
                    2.0 * epsilon * rank / quantile
                } else {
                    2.0 * epsilon * (self.count - rank) / (1.0 - quantile)
                }
            })
            .fold(f64::INFINITY, f64::min)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_maintenance_durations_and_tables() {
        let record = b"automatic vacuum of table \"db.public.items\": index scans: 1\nsystem usage: CPU: user: 0.01 s, system: 0.00 s, elapsed: 2.50 s";

        assert_eq!(
            duration_after(record, b"elapsed:"),
            Some(Duration::from_secs_f64(2.5))
        );
        assert_eq!(
            table_name(record, b"automatic vacuum of table "),
            "db.public.items"
        );
    }

    #[test]
    fn resolves_abbreviation_from_iana_timezones() {
        let summer = NaiveDateTime::new(
            chrono::NaiveDate::from_ymd_opt(2025, 7, 13).unwrap(),
            chrono::NaiveTime::from_hms_opt(12, 0, 0).unwrap(),
        );

        assert_eq!(timezone_offset_seconds("CEST", summer), Some(7_200));
        assert_eq!(timezone_offset_seconds("EEST", summer), Some(10_800));
    }

    #[test]
    fn quantile_uses_nearest_rank_for_small_inputs() {
        let mut stream = QuantileStream::new_targeted();
        for value in [1.0, 2.0, 3.0, 4.0] {
            stream.insert(value);
        }

        assert!((stream.query(0.5) - 2.0).abs() < f64::EPSILON);
        assert!((stream.query(0.9) - 4.0).abs() < f64::EPSILON);
        assert!(QuantileStream::new_targeted().query(0.9).abs() < f64::EPSILON);
    }
}
