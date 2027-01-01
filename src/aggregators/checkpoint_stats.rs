use std::{any::Any, collections::HashMap, time::Duration};

use chrono::{DateTime, Local};

use crate::{aggregators::Aggregator, error::Result, format::Format, severity::Severity};

#[derive(Clone, Debug, Default)]
struct Metric {
    count: f64,
    sum: f64,
    max: f64,
}

impl Metric {
    fn add(&mut self, value: f64) {
        self.count += 1.0;
        self.sum += value;
        self.max = self.max.max(value);
    }

    fn merge(&mut self, other: &Self) {
        self.count += other.count;
        self.sum += other.sum;
        self.max = self.max.max(other.max);
    }

    fn average(&self) -> Option<f64> {
        (self.count > 0.0).then_some(self.sum / self.count)
    }
}

#[derive(Clone, Debug, Default)]
pub struct CheckpointStatsAggregator {
    completed: u64,
    bytes_mib: Metric,
    buffer_percent: Metric,
    write_seconds: Metric,
    sync_seconds: Metric,
    total_seconds: Metric,
    completion_times: Vec<DateTime<Local>>,
    types: HashMap<String, u64>,
}

impl CheckpointStatsAggregator {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Aggregator for CheckpointStatsAggregator {
    fn update(
        &mut self,
        record: &[u8],
        fmt: &Format,
        _severity: Severity,
        log_time: DateTime<Local>,
    ) -> Result<()> {
        let Some(message) = fmt.message_from_bytes(record) else {
            return Ok(());
        };

        if let Some(checkpoint_type) = message.strip_prefix(b"checkpoint starting:") {
            let checkpoint_type =
                String::from_utf8_lossy(checkpoint_type.trim_ascii()).into_owned();
            if !checkpoint_type.is_empty() {
                *self.types.entry(checkpoint_type).or_default() += 1;
            }
            return Ok(());
        }

        if !message.starts_with(b"checkpoint complete:") {
            return Ok(());
        }

        self.completed += 1;
        self.completion_times.push(log_time);

        if let Some((buffers, percentage)) = buffer_metrics(message) {
            self.bytes_mib
                .add(f64::from(buffers) * 8_192.0 / 1_048_576.0);
            self.buffer_percent.add(percentage);
        }
        if let Some(value) = duration_value(message, b"write=") {
            self.write_seconds.add(value);
        }
        if let Some(value) = duration_value(message, b"sync=") {
            self.sync_seconds.add(value);
        }
        if let Some(value) = duration_value(message, b"total=") {
            self.total_seconds.add(value);
        }

        Ok(())
    }

    fn merge_box(&mut self, other: &dyn Aggregator) {
        let other = other
            .as_any()
            .downcast_ref::<CheckpointStatsAggregator>()
            .expect("Aggregator type mismatch");

        self.completed += other.completed;
        self.bytes_mib.merge(&other.bytes_mib);
        self.buffer_percent.merge(&other.buffer_percent);
        self.write_seconds.merge(&other.write_seconds);
        self.sync_seconds.merge(&other.sync_seconds);
        self.total_seconds.merge(&other.total_seconds);
        self.completion_times
            .extend_from_slice(&other.completion_times);
        for (checkpoint_type, count) in &other.types {
            *self.types.entry(checkpoint_type.clone()).or_default() += count;
        }
    }

    fn print(&mut self) {
        println!("Checkpoint statistics: {} completed\n", self.completed);
        print_metric("Bytes written", &self.bytes_mib, "MiB");
        print_metric("Buffers checkpointed", &self.buffer_percent, "%");
        print_metric("Write time", &self.write_seconds, "s");
        print_metric("Sync time", &self.sync_seconds, "s");
        print_metric("Total time", &self.total_seconds, "s");

        println!(
            "\nAverage interval between completed checkpoints: {}",
            self.average_interval().map_or_else(
                || "n/a".to_string(),
                |duration| { format!("{:.3} s", duration.as_secs_f64()) }
            )
        );

        println!("\nCheckpoint counts by type:");
        if self.types.is_empty() {
            println!("  n/a");
            return;
        }
        let mut types: Vec<_> = self.types.iter().collect();
        types.sort_by(|(left, left_count), (right, right_count)| {
            right_count.cmp(left_count).then_with(|| left.cmp(right))
        });
        for (checkpoint_type, count) in types {
            println!("  {checkpoint_type}: {count}");
        }
    }

    fn boxed_clone(&self) -> Box<dyn Aggregator> {
        Box::new(Self::default())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl CheckpointStatsAggregator {
    fn average_interval(&mut self) -> Option<Duration> {
        if self.completion_times.len() < 2 {
            return None;
        }
        self.completion_times.sort_unstable();
        let span_millis = (*self.completion_times.last()? - *self.completion_times.first()?)
            .num_milliseconds()
            .max(0);
        let intervals = u32::try_from(self.completion_times.len() - 1).ok()?;
        Some(Duration::from_millis(u64::try_from(span_millis).ok()?) / intervals)
    }
}

fn print_metric(label: &str, metric: &Metric, unit: &str) {
    if let Some(average) = metric.average() {
        let separator = if unit == "%" { "" } else { " " };
        println!(
            "{label}: avg {average:.3}{separator}{unit}, max {:.3}{separator}{unit}",
            metric.max
        );
    } else {
        println!("{label}: n/a");
    }
}

fn buffer_metrics(message: &[u8]) -> Option<(u32, f64)> {
    let marker = b"wrote ";
    let start = memchr::memmem::find(message, marker)? + marker.len();
    let (buffers, end) = unsigned_number(message, start)?;
    let percentage_start =
        memchr::memmem::find(&message[end..], b"buffers (")? + end + b"buffers (".len();
    let percentage = float_number(message, percentage_start)?;
    Some((buffers, percentage.0))
}

fn duration_value(message: &[u8], marker: &[u8]) -> Option<f64> {
    let start = memchr::memmem::find(message, marker)? + marker.len();
    let (value, end) = float_number(message, start)?;
    (message[end..].starts_with(b" s")).then_some(value)
}

fn unsigned_number(bytes: &[u8], start: usize) -> Option<(u32, usize)> {
    let length = bytes[start..]
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    if length == 0 {
        return None;
    }
    let end = start + length;
    std::str::from_utf8(&bytes[start..end])
        .ok()?
        .parse()
        .ok()
        .map(|value| (value, end))
}

fn float_number(bytes: &[u8], start: usize) -> Option<(f64, usize)> {
    let length = bytes[start..]
        .iter()
        .take_while(|byte| byte.is_ascii_digit() || **byte == b'.')
        .count();
    if length == 0 {
        return None;
    }
    let end = start + length;
    std::str::from_utf8(&bytes[start..end])
        .ok()?
        .parse()
        .ok()
        .map(|value| (value, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_checkpoint_metrics() {
        let message = b"checkpoint complete: wrote 300 buffers (1.8%); write=4.951 s, sync=5.294 s, total=10.349 s";
        assert_eq!(buffer_metrics(message), Some((300, 1.8)));
        assert_eq!(duration_value(message, b"write="), Some(4.951));
        assert_eq!(duration_value(message, b"sync="), Some(5.294));
        assert_eq!(duration_value(message, b"total="), Some(10.349));
    }
}
