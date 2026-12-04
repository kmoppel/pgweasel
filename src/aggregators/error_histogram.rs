use std::{any::Any, collections::BTreeMap, time::Duration};

use chrono::{DateTime, Local, TimeZone};

use crate::{
    aggregators::Aggregator,
    error::{Error, Result},
    format::Format,
    severity::Severity,
};

#[derive(Clone)]
pub struct ErrorHistogramAggregator {
    bucket_secs: i64,
    buckets: BTreeMap<i64, usize>,
}

impl ErrorHistogramAggregator {
    /// Fails when `bucket_width` is shorter than one second.
    pub fn new(bucket_width: Duration) -> Result<Self> {
        let bucket_secs = i64::try_from(bucket_width.as_secs()).unwrap_or(i64::MAX);
        if bucket_secs < 1 {
            return Err(Error::Custom(format!(
                "Bucket width must be at least 1s, got {bucket_width:?}"
            )));
        }
        Ok(Self {
            bucket_secs,
            buckets: BTreeMap::new(),
        })
    }

    fn bucket(&self, log_time: DateTime<Local>) -> i64 {
        log_time.timestamp().div_euclid(self.bucket_secs) * self.bucket_secs
    }
}

impl Aggregator for ErrorHistogramAggregator {
    fn update(
        &mut self,
        _record: &[u8],
        _fmt: &Format,
        _severity: Severity,
        log_time: DateTime<Local>,
    ) -> Result<()> {
        let bucket = self.bucket(log_time);
        *self.buckets.entry(bucket).or_insert(0) += 1;

        Ok(())
    }

    fn merge_box(&mut self, other: &dyn Aggregator) {
        let other = other
            .as_any()
            .downcast_ref::<ErrorHistogramAggregator>()
            .expect("Aggregator type mismatch");

        for (&bucket, &count) in &other.buckets {
            *self.buckets.entry(bucket).or_insert(0) += count;
        }
    }

    fn print(&mut self) {
        const BAR_WIDTH: usize = 50;

        let max_count = self.buckets.values().copied().max().unwrap_or(0);
        if max_count == 0 {
            return;
        }

        for (&bucket, &count) in &self.buckets {
            // Integer rounding of `count / max_count * BAR_WIDTH`. Since
            // `count <= max_count`, `filled` is always within `[0, BAR_WIDTH]`.
            let filled = (count * BAR_WIDTH + max_count / 2) / max_count;
            let empty = BAR_WIDTH - filled;

            let time = Local.timestamp_opt(bucket, 0).single();
            if let Some(time) = time {
                println!(
                    "[{}] {}{} {}",
                    time.format("%Y-%m-%d %H:%M:%S"),
                    "#".repeat(filled),
                    "-".repeat(empty),
                    count
                );
            }
        }
    }

    fn boxed_clone(&self) -> Box<dyn Aggregator> {
        Box::new(self.clone())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_sub_second_bucket() {
        assert!(ErrorHistogramAggregator::new(Duration::from_millis(500)).is_err());
        assert!(ErrorHistogramAggregator::new(Duration::ZERO).is_err());
    }

    #[test]
    fn buckets_align_to_width() {
        let agg = ErrorHistogramAggregator::new(Duration::from_mins(1)).unwrap();
        let time = Local.timestamp_opt(125, 0).unwrap();
        assert_eq!(agg.bucket(time), 120);
    }
}
