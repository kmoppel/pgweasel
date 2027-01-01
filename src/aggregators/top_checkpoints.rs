use std::{any::Any, cmp::Reverse, collections::BinaryHeap, time::Duration};

use chrono::{DateTime, Local};
use memchr::memmem;

use crate::{
    aggregators::{Aggregator, top_slow_query::format_duration},
    error::Result,
    format::Format,
    severity::Severity,
};

#[derive(Clone)]
pub struct TopCheckpoints {
    limit: usize,
    heap: BinaryHeap<Reverse<(Duration, Vec<u8>)>>,
}

impl TopCheckpoints {
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            heap: BinaryHeap::with_capacity(limit),
        }
    }
}

impl Aggregator for TopCheckpoints {
    fn update(
        &mut self,
        record: &[u8],
        fmt: &Format,
        _severity: Severity,
        _log_time: DateTime<Local>,
    ) -> Result<()> {
        let Some(duration) = checkpoint_duration(record, fmt) else {
            return Ok(());
        };

        if self.heap.len() < self.limit {
            self.heap.push(Reverse((duration, record.to_vec())));
        } else if self
            .heap
            .peek()
            .is_some_and(|Reverse((minimum, _))| duration > *minimum)
        {
            let Reverse((_, mut buffer)) = self.heap.pop().expect("peek implies non-empty");
            buffer.clear();
            buffer.extend_from_slice(record);
            self.heap.push(Reverse((duration, buffer)));
        }
        Ok(())
    }

    fn merge_box(&mut self, other: &dyn Aggregator) {
        let other = other
            .as_any()
            .downcast_ref::<TopCheckpoints>()
            .expect("Aggregator type mismatch");

        for Reverse((duration, record)) in &other.heap {
            if self.heap.len() < self.limit {
                self.heap.push(Reverse((*duration, record.clone())));
            } else if self
                .heap
                .peek()
                .is_some_and(|Reverse((minimum, _))| *duration > *minimum)
            {
                self.heap.pop();
                self.heap.push(Reverse((*duration, record.clone())));
            }
        }
    }

    fn print(&mut self) {
        let mut items: Vec<_> = self.heap.drain().collect();
        items.sort_by_key(|Reverse((duration, _))| Reverse(*duration));

        println!("Top {} slowest checkpoints:\n", items.len());
        for (index, Reverse((duration, record))) in items.into_iter().enumerate() {
            if index > 0 {
                println!();
            }
            println!("--- {} ---", format_duration(duration));
            println!(
                "{}",
                String::from_utf8_lossy(&record).trim_end_matches(['\r', '\n'])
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

fn checkpoint_duration(record: &[u8], fmt: &Format) -> Option<Duration> {
    let message = fmt.message_from_bytes(record)?;
    if memmem::find(message, b"checkpoint complete") != Some(0) {
        return None;
    }

    let start = memmem::find(message, b"total=")? + b"total=".len();
    let end = start
        + message[start..]
            .iter()
            .take_while(|byte| byte.is_ascii_digit() || **byte == b'.')
            .count();
    if end == start || message[end..].trim_ascii_start().first() != Some(&b's') {
        return None;
    }
    let seconds = std::str::from_utf8(&message[start..end])
        .ok()?
        .parse()
        .ok()?;
    Duration::try_from_secs_f64(seconds).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_completed_checkpoint_total_duration() {
        let record = b"2027-01-01 20:50:21.768 EET [1] LOG:  checkpoint complete: write=1.000 s, total=275.685 s; distance=1 kB";
        assert_eq!(
            checkpoint_duration(record, &Format::Plain),
            Some(Duration::from_secs_f64(275.685))
        );
    }

    #[test]
    fn ignores_non_complete_checkpoint_records() {
        let record = b"2027-01-01 20:50:21.768 EET [1] LOG:  checkpoint starting: total=275.685 s";
        assert_eq!(checkpoint_duration(record, &Format::Plain), None);
    }
}
