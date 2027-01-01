use std::any::Any;

use chrono::{DateTime, Local};

use crate::{aggregators::Aggregator, error::Result, format::Format, severity::Severity};

#[derive(Clone, Default)]
pub struct CheckpointsAggregator {
    records: Vec<Vec<u8>>,
}

impl CheckpointsAggregator {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Aggregator for CheckpointsAggregator {
    fn update(
        &mut self,
        record: &[u8],
        _fmt: &Format,
        _severity: Severity,
        _log_time: DateTime<Local>,
    ) -> Result<()> {
        self.records.push(record.to_vec());
        Ok(())
    }

    fn merge_box(&mut self, other: &dyn Aggregator) {
        let other = other
            .as_any()
            .downcast_ref::<CheckpointsAggregator>()
            .expect("Aggregator type mismatch");
        self.records.extend(other.records.clone());
    }

    fn print(&mut self) {
        let mut previous_timestamp = None;
        for record in &self.records {
            let timestamp = timestamp_prefix(record);
            if previous_timestamp.is_some_and(|previous| previous != timestamp) {
                println!();
            }
            let text = String::from_utf8_lossy(record);
            println!("{}", text.trim_end_matches(['\r', '\n']));
            previous_timestamp = Some(timestamp);
        }
    }

    fn boxed_clone(&self) -> Box<dyn Aggregator> {
        Box::new(Self::default())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn timestamp_prefix(record: &[u8]) -> &[u8] {
    let with_milliseconds = record.get(19) == Some(&b'.');
    &record[..record.len().min(if with_milliseconds { 23 } else { 19 })]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_timestamp_without_timezone() {
        assert_eq!(
            timestamp_prefix(b"2027-01-01 20:50:21.768 EET [1] LOG: checkpoint"),
            b"2027-01-01 20:50:21.768"
        );
        assert_eq!(
            timestamp_prefix(b"2027-01-01 20:50:21 UTC [1] LOG: checkpoint"),
            b"2027-01-01 20:50:21"
        );
    }
}
