use std::{any::Any, collections::HashMap, time::Duration};

use chrono::{DateTime, Local};
use memchr::memmem;

use crate::{
    aggregators::Aggregator, duration::extract_duration, error::Result, format::Format,
    severity::Severity,
};

#[derive(Clone, Default, Debug, PartialEq, Eq)]
struct QueryTotal {
    duration: Duration,
    count: usize,
    first: Option<(DateTime<Local>, Vec<u8>)>,
}

#[derive(Clone, Debug, Default)]
pub struct SlowQueryTotalAggregator {
    limit: usize,
    by_frequency: bool,
    queries: HashMap<Vec<u8>, QueryTotal>,
}

impl SlowQueryTotalAggregator {
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            by_frequency: false,
            queries: HashMap::new(),
        }
    }

    pub fn by_frequency(limit: usize) -> Self {
        Self {
            limit,
            by_frequency: true,
            queries: HashMap::new(),
        }
    }
}

impl Aggregator for SlowQueryTotalAggregator {
    fn update(
        &mut self,
        record: &[u8],
        fmt: &Format,
        _severity: Severity,
        log_time: DateTime<Local>,
    ) -> Result<()> {
        let Some(duration) = extract_duration(record) else {
            return Ok(());
        };
        let Some(query) = extract_query(record, fmt) else {
            return Ok(());
        };
        let normalized = anonymize_literals(&query);
        if normalized.is_empty() {
            return Ok(());
        }

        let total = self.queries.entry(normalized).or_default();
        total.duration = total.duration.saturating_add(duration);
        total.count = total.count.saturating_add(1);
        update_first(total, log_time, record_timestamp(record));
        Ok(())
    }

    fn merge_box(&mut self, other: &dyn Aggregator) {
        let other = other
            .as_any()
            .downcast_ref::<SlowQueryTotalAggregator>()
            .expect("Aggregator type mismatch");

        for (query, other_total) in &other.queries {
            let total = self.queries.entry(query.clone()).or_default();
            total.duration = total.duration.saturating_add(other_total.duration);
            total.count = total.count.saturating_add(other_total.count);
            if let Some((time, text)) = &other_total.first {
                update_first(total, *time, Some(text.clone()));
            }
        }
    }

    fn print(&mut self) {
        let mut groups: Vec<_> = self.queries.drain().collect();
        groups.sort_unstable_by(|(query_a, total_a), (query_b, total_b)| {
            let order = if self.by_frequency {
                total_b
                    .count
                    .cmp(&total_a.count)
                    .then_with(|| total_b.duration.cmp(&total_a.duration))
            } else {
                total_b.duration.cmp(&total_a.duration)
            };
            order.then_with(|| query_a.cmp(query_b))
        });
        groups.truncate(self.limit);

        let ranking = if self.by_frequency {
            "occurrence count"
        } else {
            "total runtime"
        };
        println!("Top {} queries by {ranking}:\n", groups.len());
        for (index, (query, total)) in groups.iter().enumerate() {
            println!(
                "--- {} total, {} occurrence(s), {} average, first occurrence: {} ---",
                super::top_slow_query::format_duration(total.duration),
                total.count,
                super::top_slow_query::format_duration(divide_duration(
                    total.duration,
                    total.count,
                )),
                total
                    .first
                    .as_ref()
                    .map_or_else(|| "-".into(), |(_, text)| String::from_utf8_lossy(text)),
            );
            println!("{}", String::from_utf8_lossy(query));
            if index + 1 < groups.len() {
                println!();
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

fn update_first(total: &mut QueryTotal, time: DateTime<Local>, text: Option<Vec<u8>>) {
    let Some(text) = text else {
        return;
    };
    if total
        .first
        .as_ref()
        .is_none_or(|(first_time, _)| time < *first_time)
    {
        total.first = Some((time, text));
    }
}

fn record_timestamp(record: &[u8]) -> Option<Vec<u8>> {
    let tokens = record.split(u8::is_ascii_whitespace);
    let mut tokens = tokens.filter(|token| !token.is_empty());
    let date = tokens.next()?;
    let time = tokens.next()?;
    let zone = tokens.next()?;
    let zone_end = zone
        .iter()
        .position(|byte| matches!(byte, b',' | b'"'))
        .unwrap_or(zone.len());
    let zone = &zone[..zone_end];
    if date.is_empty() || time.is_empty() || zone.is_empty() {
        return None;
    }

    let mut timestamp = Vec::with_capacity(date.len() + time.len() + zone.len() + 2);
    timestamp.extend_from_slice(date);
    timestamp.push(b' ');
    timestamp.extend_from_slice(time);
    timestamp.push(b' ');
    timestamp.extend_from_slice(zone);
    Some(timestamp)
}

fn extract_query(record: &[u8], fmt: &Format) -> Option<Vec<u8>> {
    match fmt {
        Format::Csv => fmt
            .query_from_bytes(record)
            .map(decode_csv_field)
            .or_else(|| {
                fmt.message_from_bytes(record)
                    .map(decode_csv_field)
                    .and_then(|message| extract_sql_from_message(&message).map(<[u8]>::to_vec))
            }),
        Format::Plain => {
            let message = fmt.message_from_bytes(record)?;
            let offset = message.as_ptr() as usize - record.as_ptr() as usize;
            extract_sql_from_message(&record[offset..]).map(<[u8]>::to_vec)
        }
    }
}

fn decode_csv_field(field: &[u8]) -> Vec<u8> {
    let mut decoded = Vec::with_capacity(field.len());
    let mut offset = 0;
    while offset < field.len() {
        if field[offset] == b'"' && field.get(offset + 1) == Some(&b'"') {
            decoded.push(b'"');
            offset += 2;
        } else {
            decoded.push(field[offset]);
            offset += 1;
        }
    }
    decoded
}

fn extract_sql_from_message(message: &[u8]) -> Option<&[u8]> {
    if let Some(position) = memmem::find(message, b"statement:") {
        return Some(message[position + b"statement:".len()..].trim_ascii());
    }

    [b"execute".as_slice(), b"parse", b"bind"]
        .into_iter()
        .filter_map(|marker| {
            let position = memmem::find(message, marker)?;
            let statement = &message[position + marker.len()..];
            let colon = memchr::memchr(b':', statement)?;
            Some((position, statement[colon + 1..].trim_ascii()))
        })
        .min_by_key(|(position, _)| *position)
        .map(|(_, statement)| statement)
}

fn anonymize_literals(sql: &[u8]) -> Vec<u8> {
    let sql = sql.trim_ascii();
    let mut normalized = Vec::with_capacity(sql.len());
    let mut offset = 0;

    while offset < sql.len() {
        if sql[offset] == b'-' && sql.get(offset + 1) == Some(&b'-') {
            let end =
                memchr::memchr(b'\n', &sql[offset..]).map_or(sql.len(), |newline| offset + newline);
            normalized.extend_from_slice(&sql[offset..end]);
            offset = end;
            continue;
        }
        if sql[offset] == b'/' && sql.get(offset + 1) == Some(&b'*') {
            let end = block_comment_end(sql, offset);
            normalized.extend_from_slice(&sql[offset..end]);
            offset = end;
            continue;
        }
        if sql[offset] == b'"' {
            let end = quoted_end(sql, offset, b'"');
            normalized.extend_from_slice(&sql[offset..end]);
            offset = end;
            continue;
        }
        if let Some(end) = string_literal_end(sql, offset) {
            normalized.push(b'?');
            offset = end;
            continue;
        }
        if sql[offset] == b'$'
            && let Some(end) = dollar_quoted_end(sql, offset)
        {
            normalized.push(b'?');
            offset = end;
            continue;
        }
        if sql[offset].is_ascii_alphabetic() || sql[offset] == b'_' {
            let end = word_end(sql, offset);
            let word = &sql[offset..end];
            if word.eq_ignore_ascii_case(b"true")
                || word.eq_ignore_ascii_case(b"false")
                || word.eq_ignore_ascii_case(b"null")
            {
                normalized.push(b'?');
            } else {
                normalized.extend_from_slice(word);
            }
            offset = end;
            continue;
        }
        if is_numeric_start(sql, offset) {
            let end = numeric_end(sql, offset);
            normalized.push(b'?');
            offset = end;
            continue;
        }
        if (sql[offset] == b'+' || sql[offset] == b'-')
            && is_unary_sign(sql, offset)
            && is_numeric_start(sql, offset + 1)
        {
            normalized.push(b'?');
            offset = numeric_end(sql, offset + 1);
            continue;
        }

        normalized.push(sql[offset]);
        offset += 1;
    }

    normalized
}

fn string_literal_end(input: &[u8], start: usize) -> Option<usize> {
    let quote = match input[start] {
        b'\'' => start,
        prefix
            if prefix.eq_ignore_ascii_case(&b'b')
                || prefix.eq_ignore_ascii_case(&b'e')
                || prefix.eq_ignore_ascii_case(&b'n')
                || prefix.eq_ignore_ascii_case(&b'x') =>
        {
            if input.get(start + 1) != Some(&b'\'')
                || (start > 0 && is_identifier_byte(input[start - 1]))
            {
                return None;
            }
            start + 1
        }
        prefix
            if prefix.eq_ignore_ascii_case(&b'u')
                && input.get(start + 1) == Some(&b'&')
                && input.get(start + 2) == Some(&b'\'')
                && (start == 0 || !is_identifier_byte(input[start - 1])) =>
        {
            start + 2
        }
        _ => return None,
    };
    Some(quoted_end(input, quote, b'\''))
}

fn dollar_quoted_end(input: &[u8], start: usize) -> Option<usize> {
    let mut delimiter_end = start + 1;
    while delimiter_end < input.len()
        && (input[delimiter_end].is_ascii_alphanumeric() || input[delimiter_end] == b'_')
    {
        delimiter_end += 1;
    }
    if input.get(delimiter_end) != Some(&b'$')
        || (start > 0 && is_identifier_byte(input[start - 1]))
    {
        return None;
    }
    let delimiter = &input[start..=delimiter_end];
    let content_start = delimiter_end + 1;
    let close = memmem::find(&input[content_start..], delimiter)?;
    Some(content_start + close + delimiter.len())
}

fn quoted_end(input: &[u8], quote: usize, delimiter: u8) -> usize {
    let mut offset = quote + 1;
    while offset < input.len() {
        if input[offset] == delimiter {
            if input.get(offset + 1) == Some(&delimiter) {
                offset += 2;
                continue;
            }
            return offset + 1;
        }
        if input[offset] == b'\\' && delimiter == b'\'' {
            offset = (offset + 2).min(input.len());
        } else {
            offset += 1;
        }
    }
    input.len()
}

fn block_comment_end(input: &[u8], start: usize) -> usize {
    let mut depth = 1;
    let mut offset = start + 2;
    while offset + 1 < input.len() {
        if &input[offset..offset + 2] == b"/*" {
            depth += 1;
            offset += 2;
        } else if &input[offset..offset + 2] == b"*/" {
            depth -= 1;
            offset += 2;
            if depth == 0 {
                break;
            }
        } else {
            offset += 1;
        }
    }
    offset
}

fn word_end(input: &[u8], start: usize) -> usize {
    let mut offset = start + 1;
    while offset < input.len() && is_identifier_byte(input[offset]) {
        offset += 1;
    }
    offset
}

fn is_identifier_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$' || byte >= 0x80
}

fn is_numeric_start(input: &[u8], start: usize) -> bool {
    (start == 0 || input[start - 1] != b'$')
        && (input.get(start).is_some_and(u8::is_ascii_digit)
            || (input.get(start) == Some(&b'.')
                && input.get(start + 1).is_some_and(u8::is_ascii_digit)))
}

fn numeric_end(input: &[u8], start: usize) -> usize {
    let mut offset = start;
    let mut saw_dot = false;
    while offset < input.len() {
        match input[offset] {
            digit if digit.is_ascii_digit() => offset += 1,
            b'.' if !saw_dot => {
                saw_dot = true;
                offset += 1;
            }
            b'e' | b'E' if offset > start => {
                offset += 1;
                if input.get(offset).is_some_and(|b| *b == b'+' || *b == b'-') {
                    offset += 1;
                }
                while input.get(offset).is_some_and(u8::is_ascii_digit) {
                    offset += 1;
                }
                break;
            }
            _ => break,
        }
    }
    offset
}

fn is_unary_sign(input: &[u8], sign: usize) -> bool {
    input[..sign]
        .iter()
        .rev()
        .find(|byte| !byte.is_ascii_whitespace())
        .is_none_or(|previous| {
            matches!(
                previous,
                b'=' | b'(' | b',' | b'[' | b'+' | b'-' | b'*' | b'/' | b'%' | b'<' | b'>'
            )
        })
}

fn divide_duration(duration: Duration, divisor: usize) -> Duration {
    let nanos = duration.as_nanos() / u128::try_from(divisor).unwrap_or(u128::MAX);
    let seconds = u64::try_from(nanos / 1_000_000_000).unwrap_or(u64::MAX);
    let subsecond_nanos = u32::try_from(nanos % 1_000_000_000)
        .expect("a nanosecond remainder is less than one second");
    Duration::new(seconds, subsecond_nanos)
}

#[cfg(test)]
mod tests {
    use super::{SlowQueryTotalAggregator, anonymize_literals, record_timestamp};

    #[test]
    fn anonymizes_literals_without_changing_quoted_identifiers() {
        assert_eq!(
            anonymize_literals(
                br#"DELETE FROM app."Account" WHERE "Id" = 250465 AND note = 'one';"#
            ),
            br#"DELETE FROM app."Account" WHERE "Id" = ? AND note = ?;"#
        );
        assert_eq!(
            anonymize_literals(
                br"select * from things where id in (-12, 3.5, 2e3) and active = true"
            ),
            br"select * from things where id in (?, ?, ?) and active = ?"
        );
    }

    #[test]
    fn anonymizes_escaped_and_dollar_quoted_strings() {
        assert_eq!(
            anonymize_literals(br"SELECT E'it\'s 1', $$body 2$$, $tag$x'test'$tag$"),
            br"SELECT ?, ?, ?"
        );
    }

    #[test]
    fn preserves_literals_inside_comments_and_identifiers() {
        assert_eq!(
            anonymize_literals(br"SELECT table_123, 12 /* 34 */, value -- 56"),
            br"SELECT table_123, ? /* 34 */, value -- 56"
        );
        assert_eq!(
            anonymize_literals(br"UPDATE items SET value = $1 WHERE id = 42"),
            br"UPDATE items SET value = $1 WHERE id = ?"
        );
    }

    #[test]
    fn cloned_aggregator_starts_empty() {
        let aggregator = SlowQueryTotalAggregator::new(10);
        assert!(aggregator.queries.is_empty());
    }

    #[test]
    fn extracts_verbatim_log_timestamp() {
        assert_eq!(
            record_timestamp(
                b"2025-08-24 00:05:48.8701 +03:30 [1] LOG: duration: 1 ms statement: SELECT 1"
            )
            .as_deref(),
            Some(b"2025-08-24 00:05:48.8701 +03:30".as_slice())
        );
        assert_eq!(
            record_timestamp(b"2025-05-21 12:00:00.418 EEST,\"krl\",\"postgres\",321 LOG")
                .as_deref(),
            Some(b"2025-05-21 12:00:00.418 EEST".as_slice())
        );
    }
}
