use std::{any::Any, cmp::Reverse, collections::BinaryHeap, time::Duration};

use chrono::{DateTime, Local};

use crate::{
    aggregators::Aggregator, duration::extract_duration, error::Result, format::Format,
    severity::Severity,
};

#[derive(Clone)]
pub struct TopSlowQueries {
    limit: usize,
    heap: BinaryHeap<Reverse<(Duration, Vec<u8>)>>,
}

impl TopSlowQueries {
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            heap: BinaryHeap::with_capacity(limit),
        }
    }
}

impl Aggregator for TopSlowQueries {
    fn update(
        &mut self,
        record: &[u8],
        _fmt: &Format,
        _severity: Severity,
        _log_time: DateTime<Local>,
    ) -> Result<()> {
        let Some(duration) = extract_duration(record) else {
            return Ok(());
        };

        if self.heap.len() < self.limit {
            self.heap.push(Reverse((duration, record.to_vec())));
            return Ok(());
        }

        if let Some(Reverse((min, _))) = self.heap.peek()
            && duration > *min
        {
            // Reuse the evicted entry's buffer instead of freeing it and
            // allocating a fresh Vec for every faster query we encounter.
            let Reverse((_, mut buf)) = self.heap.pop().expect("peek implies non-empty");
            buf.clear();
            buf.extend_from_slice(record);
            self.heap.push(Reverse((duration, buf)));
        }
        Ok(())
    }

    fn merge_box(&mut self, other: &dyn Aggregator) {
        let other = other
            .as_any()
            .downcast_ref::<TopSlowQueries>()
            .expect("Aggregator type mismatch");

        for Reverse((duration, record)) in &other.heap {
            if self.heap.len() < self.limit {
                self.heap.push(Reverse((*duration, record.clone())));
            } else if let Some(Reverse((min, _))) = self.heap.peek()
                && *duration > *min
            {
                self.heap.pop();
                self.heap.push(Reverse((*duration, record.clone())));
            }
        }
    }

    fn print(&mut self) {
        let mut items: Vec<_> = self.heap.drain().collect();
        items.sort_by_key(|Reverse((d, _))| *d);

        println!("Top {} slowest queries:\n", items.len());
        for Reverse((duration, record)) in items.into_iter().rev() {
            println!("--- {} ---", format_duration(duration));
            println!("{}", String::from_utf8_lossy(&record));
        }
    }

    fn boxed_clone(&self) -> Box<dyn Aggregator> {
        Box::new(self.clone())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

pub(super) fn format_duration(duration: Duration) -> String {
    let nanos = duration.as_nanos();
    let millis = (nanos + 500_000) / 1_000_000;
    if millis >= 60_000 {
        let minutes = millis / 60_000;
        let seconds = millis % 60_000;
        return format!("{minutes}min{}s", format_thousandths(seconds));
    }
    if millis >= 1_000 {
        return format!("{}s", format_thousandths(millis));
    }

    let micros = (nanos + 500) / 1_000;
    if micros >= 1_000 {
        return format!("{}ms", format_thousandths(micros));
    }
    if nanos >= 1_000 {
        return format!("{}us", format_thousandths(nanos));
    }

    format!("{nanos}ns")
}

fn format_thousandths(value: u128) -> String {
    let whole = value / 1_000;
    let fraction = value % 1_000;
    if fraction == 0 {
        whole.to_string()
    } else {
        format!("{whole}.{fraction:03}")
            .trim_end_matches('0')
            .to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::format_duration;
    use std::time::Duration;

    #[test]
    fn formats_duration_headers_with_at_most_three_fractional_digits() {
        assert_eq!(
            format_duration(Duration::from_millis(25) + Duration::from_micros(761)),
            "25.761ms"
        );
        assert_eq!(
            format_duration(Duration::from_secs(2) + Duration::from_micros(123_456)),
            "2.123s"
        );
        assert_eq!(
            format_duration(Duration::from_secs(2) + Duration::from_micros(123_789)),
            "2.124s"
        );
    }

    #[test]
    fn formats_long_duration_headers_as_minutes_and_seconds() {
        assert_eq!(format_duration(Duration::from_mins(2)), "2min0s");
        assert_eq!(
            format_duration(Duration::from_secs(139) + Duration::from_millis(934)),
            "2min19.934s"
        );
        assert_eq!(format_duration(Duration::from_mins(1)), "1min0s");
    }
}
