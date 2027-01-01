use std::{any::Any, cmp::Reverse, collections::BinaryHeap, time::Duration};

use chrono::{DateTime, Local};

use crate::{
    aggregators::Aggregator, duration::extract_duration, error::Result, format::Format,
    severity::Severity,
};

#[derive(Clone)]
pub struct TopPlans {
    limit: usize,
    heap: BinaryHeap<Reverse<(Duration, Vec<u8>)>>,
}

impl TopPlans {
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            heap: BinaryHeap::with_capacity(limit),
        }
    }

    fn add(&mut self, duration: Duration, record: &[u8]) {
        if self.heap.len() < self.limit {
            self.heap.push(Reverse((duration, record.to_vec())));
        } else if let Some(Reverse((min, _))) = self.heap.peek()
            && duration > *min
        {
            let Reverse((_, mut buffer)) = self.heap.pop().expect("peek implies non-empty");
            buffer.clear();
            buffer.extend_from_slice(record);
            self.heap.push(Reverse((duration, buffer)));
        }
    }
}

impl Aggregator for TopPlans {
    fn update(
        &mut self,
        record: &[u8],
        _fmt: &Format,
        _severity: Severity,
        _log_time: DateTime<Local>,
    ) -> Result<()> {
        if let Some(duration) = extract_duration(record) {
            self.add(duration, record);
        }
        Ok(())
    }

    fn merge_box(&mut self, other: &dyn Aggregator) {
        let other = other
            .as_any()
            .downcast_ref::<TopPlans>()
            .expect("Aggregator type mismatch");

        for Reverse((duration, record)) in &other.heap {
            self.add(*duration, record);
        }
    }

    fn print(&mut self) {
        let mut plans: Vec<_> = self.heap.drain().map(|Reverse(plan)| plan).collect();
        plans.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

        println!("Top {} slowest plans:\n", plans.len());
        for (duration, record) in plans {
            println!(
                "--- {} ---",
                super::top_slow_query::format_duration(duration)
            );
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

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn keeps_only_slowest_plans() {
        let mut top = TopPlans::new(2);
        let log_time = Local.with_ymd_and_hms(2027, 1, 1, 12, 0, 0).unwrap();

        for (duration, query) in [(10, "ten"), (30, "thirty"), (20, "twenty")] {
            top.update(
                format!("duration: {duration} ms  plan:\n  Query Text: {query}").as_bytes(),
                &Format::Plain,
                Severity::Log,
                log_time,
            )
            .unwrap();
        }

        let plans: Vec<_> = top.heap.iter().map(|entry| entry.0.0).collect();
        assert_eq!(plans.len(), 2);
        assert!(plans.contains(&Duration::from_millis(20)));
        assert!(plans.contains(&Duration::from_millis(30)));
    }
}
