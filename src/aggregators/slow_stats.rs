use std::{any::Any, collections::HashMap, time::Duration};

use chrono::{DateTime, Local};
use memchr::memmem;

use crate::{
    aggregators::Aggregator, duration::extract_duration, error::Result, format::Format,
    severity::Severity,
};

#[derive(Clone, Debug, Default)]
pub struct SlowStatsAggregator {
    durations: HashMap<String, Vec<Duration>>,
}

impl SlowStatsAggregator {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Aggregator for SlowStatsAggregator {
    fn update(
        &mut self,
        record: &[u8],
        fmt: &Format,
        _severity: Severity,
        _log_time: DateTime<Local>,
    ) -> Result<()> {
        let Some(duration) = extract_duration(record) else {
            return Ok(());
        };
        let Some(message) = fmt.message_from_bytes(record) else {
            return Ok(());
        };
        let Some(command_tag) = command_tag(fmt, record, message) else {
            return Ok(());
        };

        self.durations
            .entry(command_tag)
            .or_default()
            .push(duration);
        Ok(())
    }

    fn merge_box(&mut self, other: &dyn Aggregator) {
        let other = other
            .as_any()
            .downcast_ref::<SlowStatsAggregator>()
            .expect("Aggregator type mismatch");

        for (tag, durations) in &other.durations {
            self.durations
                .entry(tag.clone())
                .or_default()
                .extend_from_slice(durations);
        }
    }

    #[allow(clippy::cast_precision_loss)]
    fn print(&mut self) {
        println!("Slow query statistics:");

        let mut groups: Vec<_> = self.durations.iter_mut().collect();
        groups.sort_unstable_by_key(|(tag, _)| *tag);
        for (tag, durations) in groups {
            durations.sort_unstable();
            let total = durations.iter().sum::<Duration>();
            let mean = total.as_secs_f64() * 1_000.0 / durations.len() as f64;
            println!(
                "{}: count={}, max={:.2} ms, mean={:.2} ms, p90={:.2} ms, p95={:.2} ms",
                tag,
                durations.len(),
                duration_ms(durations.last().copied().unwrap_or_default()),
                mean,
                duration_ms(nearest_rank(durations, 9, 10)),
                duration_ms(nearest_rank(durations, 19, 20)),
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

fn command_tag(fmt: &Format, record: &[u8], message: &[u8]) -> Option<String> {
    if let Some(tag) = fmt.command_tag_from_bytes(record)
        && !tag.is_empty()
    {
        return normalize_tag(tag);
    }

    let sql = if let Some(position) = memmem::find(message, b"statement:") {
        &message[position + b"statement:".len()..]
    } else {
        extract_protocol_statement(message)?
    };

    sql_command_tag(sql)
}

fn extract_protocol_statement(message: &[u8]) -> Option<&[u8]> {
    [b"execute".as_slice(), b"parse", b"bind"]
        .into_iter()
        .filter_map(|marker| {
            let position = memmem::find(message, marker)?;
            let statement = &message[position + marker.len()..];
            let colon = memchr::memchr(b':', statement)?;
            Some((position, &statement[colon + 1..]))
        })
        .min_by_key(|(position, _)| *position)
        .map(|(_, statement)| statement)
}

fn normalize_tag(tag: &[u8]) -> Option<String> {
    let tag = tag.trim_ascii();
    if tag.is_empty()
        || tag
            .iter()
            .any(|byte| !byte.is_ascii_alphanumeric() && *byte != b'_')
    {
        return None;
    }
    String::from_utf8(tag.to_ascii_uppercase()).ok()
}

fn sql_command_tag(sql: &[u8]) -> Option<String> {
    let mut offset = 0;

    while offset < sql.len() {
        match sql[offset] {
            b'\'' => offset = skip_quoted(sql, offset, b'\''),
            b'"' => offset = skip_quoted(sql, offset, b'"'),
            byte if byte.is_ascii_alphabetic() || byte == b'_' => {
                let start = offset;
                offset += 1;
                while offset < sql.len()
                    && (sql[offset].is_ascii_alphanumeric()
                        || sql[offset] == b'_'
                        || sql[offset] == b'$')
                {
                    offset += 1;
                }
                return normalize_tag(&sql[start..offset]);
            }
            b'-' if sql.get(offset + 1) == Some(&b'-') => {
                offset += 2;
                while offset < sql.len() && sql[offset] != b'\n' {
                    offset += 1;
                }
            }
            b'/' if sql.get(offset + 1) == Some(&b'*') => {
                offset += 2;
                while offset + 1 < sql.len() && &sql[offset..offset + 2] != b"*/" {
                    offset += 1;
                }
                offset = (offset + 2).min(sql.len());
            }
            _ => offset += 1,
        }
    }

    None
}

fn skip_quoted(input: &[u8], start: usize, quote: u8) -> usize {
    let mut offset = start + 1;
    while offset < input.len() {
        if input[offset] == quote {
            if input.get(offset + 1) == Some(&quote) {
                offset += 2;
            } else {
                return offset + 1;
            }
        } else if input[offset] == b'\\' {
            offset += 2;
        } else {
            offset += 1;
        }
    }
    offset.min(input.len())
}

fn nearest_rank(sorted: &[Duration], numerator: usize, denominator: usize) -> Duration {
    let quotient = sorted.len() / denominator;
    let remainder = sorted.len() % denominator;
    let rank = quotient * numerator + (remainder * numerator).div_ceil(denominator);
    sorted[rank.saturating_sub(1).min(sorted.len().saturating_sub(1))]
}

fn duration_ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1_000.0
}

#[cfg(test)]
mod tests {
    use super::sql_command_tag;

    #[test]
    fn extracts_direct_and_cte_command_tags() {
        assert_eq!(sql_command_tag(b" select 1").as_deref(), Some("SELECT"));
        assert_eq!(
            sql_command_tag(
                b"WITH changed AS (UPDATE items SET active = true RETURNING *) SELECT * FROM changed"
            )
            .as_deref(),
            Some("WITH")
        );
        assert_eq!(
            sql_command_tag(b"WITH source AS (SELECT 1) INSERT INTO items SELECT * FROM source")
                .as_deref(),
            Some("WITH")
        );
        assert_eq!(
            sql_command_tag(b"WITH RECURSIVE source AS (SELECT 1) UPDATE items SET value = 1")
                .as_deref(),
            Some("WITH")
        );
        assert_eq!(
            sql_command_tag(b"WITH source AS (SELECT 1) DELETE FROM items").as_deref(),
            Some("WITH")
        );
    }

    #[test]
    fn skips_comments_and_quoted_command_words() {
        assert_eq!(
            sql_command_tag(b"-- SELECT\n/* UPDATE */ DELETE FROM items WHERE id = 'select'")
                .as_deref(),
            Some("DELETE")
        );
    }
}
