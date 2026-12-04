use std::{any::Any, collections::HashMap, time::Duration};

use chrono::{DateTime, Local, TimeZone};

use crate::{
    aggregators::{Aggregator, stats::is_event_record},
    error::{Error, Result},
    format::Format,
    severity::Severity,
};

/// Counts log events per fixed-width time bucket and prints the busiest ones.
#[derive(Clone)]
pub struct PeaksAggregator {
    bucket_secs: i64,
    limit: usize,
    /// Bucket start (unix seconds) -> event counts per severity.
    buckets: HashMap<i64, [u64; 12]>,
}

impl PeaksAggregator {
    /// Fails when `bucket_width` is shorter than one second.
    pub fn new(bucket_width: Duration, limit: usize) -> Result<Self> {
        let bucket_secs = i64::try_from(bucket_width.as_secs()).unwrap_or(i64::MAX);
        if bucket_secs < 1 {
            return Err(Error::Custom(format!(
                "Bucket width must be at least 1s, got {bucket_width:?}"
            )));
        }
        Ok(Self {
            bucket_secs,
            limit,
            buckets: HashMap::new(),
        })
    }

    fn bucket_start(&self, log_time: DateTime<Local>) -> i64 {
        log_time.timestamp().div_euclid(self.bucket_secs) * self.bucket_secs
    }

    /// Buckets sorted by total events descending, ties broken by earlier time.
    fn top_buckets(&self) -> Vec<(i64, u64, &[u64; 12])> {
        let mut entries: Vec<_> = self
            .buckets
            .iter()
            .map(|(&start, counts)| (start, counts.iter().sum::<u64>(), counts))
            .collect();
        entries.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        entries.truncate(self.limit);
        entries
    }
}

impl Aggregator for PeaksAggregator {
    fn update(
        &mut self,
        record: &[u8],
        fmt: &Format,
        severity: Severity,
        log_time: DateTime<Local>,
    ) -> Result<()> {
        if !is_event_record(record, fmt) {
            return Ok(());
        }
        let start = self.bucket_start(log_time);
        self.buckets.entry(start).or_insert([0; 12])[severity as usize] += 1;
        Ok(())
    }

    fn merge_box(&mut self, other: &dyn Aggregator) {
        let other = other
            .as_any()
            .downcast_ref::<PeaksAggregator>()
            .expect("Aggregator type mismatch");

        for (&start, counts) in &other.buckets {
            let entry = self.buckets.entry(start).or_insert([0; 12]);
            for (total, count) in entry.iter_mut().zip(counts) {
                *total += count;
            }
        }
    }

    fn print(&mut self) {
        if self.buckets.is_empty() {
            println!("No log events found");
            return;
        }

        let width =
            humantime::format_duration(Duration::from_secs(self.bucket_secs.unsigned_abs()));
        let top = self.top_buckets();
        println!(
            "Busiest {width} periods (top {} of {}):",
            top.len(),
            self.buckets.len()
        );

        for (start, total, counts) in top {
            let (Some(from), Some(to)) = (
                Local.timestamp_opt(start, 0).single(),
                Local
                    .timestamp_opt(start.saturating_add(self.bucket_secs), 0)
                    .single(),
            ) else {
                continue;
            };
            let to_fmt = if from.date_naive() == to.date_naive() {
                "%H:%M:%S"
            } else {
                "%Y-%m-%d %H:%M:%S"
            };

            let notable = notable_severities(counts);
            let notable = if notable.is_empty() {
                notable
            } else {
                format!("  ({notable})")
            };
            println!(
                "{} - {}  {total:>8} events{notable}",
                from.format("%Y-%m-%d %H:%M:%S"),
                to.format(to_fmt),
            );
        }
    }

    fn boxed_clone(&self) -> Box<dyn Aggregator> {
        Box::new(self.clone())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Summary of WARNING+ counts in a bucket, most severe first, e.g. "ERROR: 3, WARNING: 1".
fn notable_severities(counts: &[u64; 12]) -> String {
    Severity::ALL
        .iter()
        .rev()
        .filter(|severity| **severity >= Severity::Warning)
        .filter_map(|&severity| {
            let count = counts[severity as usize];
            (count > 0).then(|| format!("{}: {count}", severity.to_string().to_uppercase()))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn aggregator() -> PeaksAggregator {
        PeaksAggregator::new(Duration::from_mins(10), 10).unwrap()
    }

    fn at(ts: i64) -> DateTime<Local> {
        Local.timestamp_opt(ts, 0).unwrap()
    }

    #[test]
    fn rejects_sub_second_bucket() {
        assert!(PeaksAggregator::new(Duration::from_millis(500), 10).is_err());
    }

    #[test]
    fn groups_events_into_buckets() {
        let mut agg = aggregator();
        let rec = b"2025-01-01 00:00:00 UTC [1] LOG:  x";
        for ts in [0, 100, 599, 600, 1300] {
            agg.update(rec, &Format::Plain, Severity::Log, at(ts))
                .unwrap();
        }
        let top = agg.top_buckets();
        let summary: Vec<_> = top.iter().map(|(s, t, _)| (*s, *t)).collect();
        assert_eq!(summary, vec![(0, 3), (600, 1), (1200, 1)]);
    }

    #[test]
    fn skips_non_event_records() {
        let mut agg = aggregator();
        agg.update(
            b"STATEMENT:  select 1",
            &Format::Plain,
            Severity::Log,
            at(0),
        )
        .unwrap();
        assert!(agg.buckets.is_empty());
    }

    #[test]
    fn merge_and_limit() {
        let rec = b"ERROR:  boom";
        let mut a = PeaksAggregator::new(Duration::from_mins(10), 1).unwrap();
        let mut b = a.clone();
        a.update(rec, &Format::Plain, Severity::Error, at(0))
            .unwrap();
        b.update(rec, &Format::Plain, Severity::Error, at(5))
            .unwrap();
        b.update(rec, &Format::Plain, Severity::Error, at(700))
            .unwrap();
        a.merge_box(&b);
        let top = a.top_buckets();
        assert_eq!(top.len(), 1);
        assert_eq!((top[0].0, top[0].1), (0, 2));
        assert_eq!(notable_severities(top[0].2), "ERROR: 2");
    }
}
