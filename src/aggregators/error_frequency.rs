use std::{any::Any, collections::HashMap};

use chrono::{DateTime, Local};

use crate::{aggregators::Aggregator, error::Result, format::Format, severity::Severity};

#[derive(Clone, Default)]
pub struct ErrorFrequencyAggregator {
    // TODO: Check ablity to store u8 arrays directly to avoid UTF-8 conversion overhead
    counts: HashMap<String, u64>,
    limit: usize,
}

impl ErrorFrequencyAggregator {
    pub fn new(limit: usize) -> Self {
        Self {
            counts: HashMap::new(),
            limit,
        }
    }

    fn top_entries(&self) -> Vec<(&str, u64)> {
        let mut entries: Vec<_> = self
            .counts
            .iter()
            .map(|(message, count)| (message.as_str(), *count))
            .collect();
        entries.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        entries.truncate(self.limit);
        entries
    }
}

impl Aggregator for ErrorFrequencyAggregator {
    fn update(
        &mut self,
        record: &[u8],
        fmt: &Format,
        _severity: Severity,
        _log_time: DateTime<Local>,
    ) -> Result<()> {
        let message =
            fmt.message_from_bytes(record)
                .ok_or(crate::Error::NotAbleToExtractMessage {
                    record: String::from_utf8(record.to_vec()).unwrap(),
                })?;
        let message = String::from_utf8_lossy(message).to_string();

        *self.counts.entry(message).or_insert(0) += 1;
        //// This code is executed in threads, so we cannot apply here the top-N logic directly
        //// Instead, we will do it in the merge_box method
        Ok(())
    }

    fn merge_box(&mut self, other: &dyn Aggregator) {
        let other = other
            .as_any()
            .downcast_ref::<ErrorFrequencyAggregator>()
            .expect("Aggregator type mismatch");

        for (msg, count) in &other.counts {
            *self.counts.entry(msg.clone()).or_insert(0) += count;
        }
    }

    fn print(&mut self) {
        println!("Most frequent error messages:");
        for (msg, count) in self.top_entries() {
            println!("{count:>6}  {msg}");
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
    fn merge_preserves_counts_for_global_top_n() {
        let mut aggregate = ErrorFrequencyAggregator::new(1);
        let first_worker = ErrorFrequencyAggregator {
            counts: HashMap::from([
                ("global winner".to_string(), 2),
                ("local leader".to_string(), 4),
            ]),
            limit: 1,
        };
        let second_worker = ErrorFrequencyAggregator {
            counts: HashMap::from([("global winner".to_string(), 3)]),
            limit: 1,
        };

        aggregate.merge_box(&first_worker);
        aggregate.merge_box(&second_worker);

        assert_eq!(
            aggregate.counts.get("global winner"),
            Some(&5),
            "counts from separate workers must be merged before trimming"
        );
        assert_eq!(aggregate.top_entries(), vec![("global winner", 5)]);
    }

    #[test]
    fn merge_keeps_high_cardinality_counts_untrimmed() {
        let mut aggregate = ErrorFrequencyAggregator::new(2);
        let worker = ErrorFrequencyAggregator {
            counts: (0..10_000)
                .map(|index| (format!("message {index}"), 1))
                .collect(),
            limit: 2,
        };

        aggregate.merge_box(&worker);

        assert_eq!(aggregate.counts.len(), 10_000);
        assert_eq!(aggregate.top_entries().len(), 2);
    }
}
