use std::{
    any::Any,
    collections::{HashMap, HashSet},
    sync::Arc,
};

use chrono::{DateTime, Local};

use crate::{aggregators::Aggregator, error::Result, format::Format, severity::Severity};

type Pid = Option<u32>;

#[derive(Clone, Default)]
struct ErrorCount {
    count: u64,
    statement: Option<String>,
}

#[derive(Clone)]
struct PendingError {
    message: Arc<str>,
    log_time: DateTime<Local>,
}

#[derive(Clone, Default)]
pub struct ErrorFrequencyAggregator {
    // Keys are shared with `pending` so repeated messages never allocate.
    counts: HashMap<Arc<str>, ErrorCount>,
    limit: usize,
    pending: HashMap<Pid, PendingError>,
    leading: HashMap<Pid, (DateTime<Local>, String)>,
    seen: HashSet<Pid>,
}

impl ErrorFrequencyAggregator {
    pub fn new(limit: usize) -> Self {
        Self {
            counts: HashMap::new(),
            limit,
            pending: HashMap::new(),
            leading: HashMap::new(),
            seen: HashSet::new(),
        }
    }

    fn top_entries(&self) -> Vec<(&str, &ErrorCount)> {
        let mut entries: Vec<_> = self
            .counts
            .iter()
            .map(|(message, entry)| (message.as_ref(), entry))
            .collect();
        entries.sort_unstable_by(|a, b| b.1.count.cmp(&a.1.count).then_with(|| a.0.cmp(b.0)));
        entries.truncate(self.limit);
        entries
    }

    fn add_error(
        &mut self,
        record: &[u8],
        fmt: &Format,
        message: &[u8],
        log_time: DateTime<Local>,
    ) {
        // Borrowed when the bytes are valid UTF-8, so lookups of known messages do not allocate.
        let message = String::from_utf8_lossy(message);
        let message: &str = &message;
        if let Some(entry) = self.counts.get_mut(message) {
            entry.count += 1;
        } else {
            self.counts.insert(
                Arc::from(message),
                ErrorCount {
                    count: 1,
                    statement: None,
                },
            );
        }

        if matches!(fmt, Format::Plain) {
            let pid = fmt.pid_from_bytes(record);
            self.seen.insert(pid);
            let (key, _) = self
                .counts
                .get_key_value(message)
                .expect("message was counted above");
            self.pending.insert(
                pid,
                PendingError {
                    message: Arc::clone(key),
                    log_time,
                },
            );
        }
    }

    fn add_statement(
        &mut self,
        record: &[u8],
        fmt: &Format,
        statement: &[u8],
        log_time: DateTime<Local>,
    ) {
        let pid = fmt.pid_from_bytes(record);
        let first_for_pid = self.seen.insert(pid);
        // Convert only when the statement is actually stored.
        if let Some(pending) = self.pending.remove(&pid) {
            if pending.log_time == log_time
                && let Some(entry) = self.counts.get_mut(&*pending.message)
                && entry.statement.is_none()
            {
                entry.statement = Some(String::from_utf8_lossy(statement).into_owned());
            }
        } else if first_for_pid {
            self.leading.insert(
                pid,
                (log_time, String::from_utf8_lossy(statement).into_owned()),
            );
        }
    }
}

impl Aggregator for ErrorFrequencyAggregator {
    fn accepts_context_record(&self, record: &[u8], fmt: &Format) -> bool {
        fmt.statement_from_bytes(record).is_some()
    }

    fn update(
        &mut self,
        record: &[u8],
        fmt: &Format,
        _severity: Severity,
        log_time: DateTime<Local>,
    ) -> Result<()> {
        if let Some(statement) = fmt.statement_from_bytes(record) {
            self.add_statement(record, fmt, statement, log_time);
            return Ok(());
        }

        let message =
            fmt.message_from_bytes(record)
                .ok_or(crate::Error::NotAbleToExtractMessage {
                    record: String::from_utf8_lossy(record).into_owned(),
                })?;
        self.add_error(record, fmt, message, log_time);
        //// This code is executed in threads, so we cannot apply here the top-N logic directly
        //// Instead, we will do it in the merge_box method
        Ok(())
    }

    fn merge_box(&mut self, other: &dyn Aggregator) {
        let other = other
            .as_any()
            .downcast_ref::<ErrorFrequencyAggregator>()
            .expect("Aggregator type mismatch");

        for (message, other_entry) in &other.counts {
            let entry = self.counts.entry(Arc::clone(message)).or_default();
            entry.count += other_entry.count;
            if entry.statement.is_none() {
                entry.statement.clone_from(&other_entry.statement);
            }
        }

        for (pid, (log_time, statement)) in &other.leading {
            if let Some(pending) = self.pending.remove(pid)
                && pending.log_time == *log_time
                && let Some(entry) = self.counts.get_mut(&*pending.message)
                && entry.statement.is_none()
            {
                entry.statement = Some(statement.clone());
            }
        }

        for pid in self.pending.keys().copied().collect::<Vec<_>>() {
            if other.seen.contains(&pid) {
                self.pending.remove(&pid);
            }
        }
        for (pid, pending) in &other.pending {
            self.pending.insert(*pid, pending.clone());
        }
    }

    fn print(&mut self) {
        println!("Most frequent error messages:");
        for (message, entry) in self.top_entries() {
            println!("{:>6}  {message}", entry.count);
            if let Some(statement) = &entry.statement {
                println!("        STATEMENT:  {statement}");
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
    use chrono::TimeZone;

    #[test]
    fn merge_preserves_counts_for_global_top_n() {
        let mut aggregate = ErrorFrequencyAggregator::new(1);
        let first_worker = ErrorFrequencyAggregator {
            counts: HashMap::from([
                (
                    "global winner".into(),
                    ErrorCount {
                        count: 2,
                        statement: None,
                    },
                ),
                (
                    "local leader".into(),
                    ErrorCount {
                        count: 4,
                        statement: None,
                    },
                ),
            ]),
            limit: 1,
            ..Default::default()
        };
        let second_worker = ErrorFrequencyAggregator {
            counts: HashMap::from([(
                "global winner".into(),
                ErrorCount {
                    count: 3,
                    statement: None,
                },
            )]),
            limit: 1,
            ..Default::default()
        };

        aggregate.merge_box(&first_worker);
        aggregate.merge_box(&second_worker);

        assert_eq!(
            aggregate
                .counts
                .get("global winner")
                .map(|entry| entry.count),
            Some(5),
            "counts from separate workers must be merged before trimming"
        );
        assert_eq!(
            aggregate
                .top_entries()
                .into_iter()
                .map(|(message, entry)| (message, entry.count))
                .collect::<Vec<_>>(),
            vec![("global winner", 5)]
        );
    }

    #[test]
    fn merge_keeps_high_cardinality_counts_untrimmed() {
        let mut aggregate = ErrorFrequencyAggregator::new(2);
        let worker = ErrorFrequencyAggregator {
            counts: (0..10_000)
                .map(|index| (format!("message {index}").into(), ErrorCount::default()))
                .collect(),
            limit: 2,
            ..Default::default()
        };

        aggregate.merge_box(&worker);

        assert_eq!(aggregate.counts.len(), 10_000);
        assert_eq!(aggregate.top_entries().len(), 2);
    }

    #[test]
    fn statement_in_next_chunk_completes_pending_error() {
        let log_time = Local.with_ymd_and_hms(2026, 12, 18, 12, 0, 0).unwrap();
        let mut aggregate = ErrorFrequencyAggregator::new(20);
        let mut first_worker = ErrorFrequencyAggregator::new(20);
        let mut second_worker = ErrorFrequencyAggregator::new(20);

        first_worker
            .update(
                b"2026-12-18 12:00:00.000 UTC [42] app@main ERROR:  failure",
                &Format::Plain,
                Severity::Error,
                log_time,
            )
            .unwrap();
        second_worker
            .update(
                b"2026-12-18 12:00:00.000 UTC [42] app@main STATEMENT:  select 1",
                &Format::Plain,
                Severity::Log,
                log_time,
            )
            .unwrap();

        aggregate.merge_box(&first_worker);
        aggregate.merge_box(&second_worker);

        assert_eq!(
            aggregate.counts["failure"].statement.as_deref(),
            Some("select 1")
        );
    }

    #[test]
    fn repeated_message_reuses_stored_key() {
        let log_time = Local.with_ymd_and_hms(2026, 12, 18, 12, 0, 0).unwrap();
        let mut aggregator = ErrorFrequencyAggregator::new(20);

        for pid in [1, 2, 3] {
            let record = format!("2026-12-18 12:00:00.000 UTC [{pid}] app@main ERROR:  failure");
            aggregator
                .update(record.as_bytes(), &Format::Plain, Severity::Error, log_time)
                .unwrap();
        }

        assert_eq!(aggregator.counts.len(), 1);
        assert_eq!(aggregator.counts["failure"].count, 3);
        let (key, _) = aggregator.counts.get_key_value("failure").unwrap();
        for pending in aggregator.pending.values() {
            assert!(
                Arc::ptr_eq(key, &pending.message),
                "pending errors must share the counted key instead of copying it"
            );
        }
    }

    #[test]
    fn invalid_utf8_messages_are_counted_lossily() {
        let log_time = Local.with_ymd_and_hms(2026, 12, 18, 12, 0, 0).unwrap();
        let mut aggregator = ErrorFrequencyAggregator::new(20);
        let record = b"2026-12-18 12:00:00.000 UTC [1] app@main ERROR:  bad \xff byte";

        for _ in 0..2 {
            aggregator
                .update(record, &Format::Plain, Severity::Error, log_time)
                .unwrap();
        }

        assert_eq!(aggregator.counts["bad \u{fffd} byte"].count, 2);
    }
}
