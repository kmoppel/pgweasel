use chrono::{
    DateTime, Duration, FixedOffset, Local, LocalResult, NaiveDate, NaiveDateTime, NaiveTime,
    Offset, TimeZone,
};
use chrono_tz::Tz;
use regex::Regex;
use std::cell::RefCell;
use std::collections::HashMap;
use std::error::Error;
use std::fmt;
use std::sync::LazyLock;

#[derive(Debug)]
pub enum TimeParseError {
    InvalidFormat(String),
    ParseError(String),
}

impl fmt::Display for TimeParseError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            TimeParseError::InvalidFormat(msg) => write!(f, "Invalid format: {msg}"),
            TimeParseError::ParseError(msg) => write!(f, "Parse error: {msg}"),
        }
    }
}

impl Error for TimeParseError {}

/// A log record's timestamp, both as written in the log and as an instant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogTime {
    /// Wall-clock time as written in the log, in the log's own timezone.
    pub wall: NaiveDateTime,
    /// The same moment converted to local time.
    pub instant: DateTime<Local>,
}

/// A `--begin` / `--end` bound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeBound {
    /// A fixed moment: relative intervals, `today` and timestamps that name a
    /// timezone. Compared with the log record's instant.
    Instant(DateTime<Local>),
    /// A timestamp or date without a timezone. It is read in each log
    /// record's own timezone, so it is compared with the time as written in
    /// the log.
    WallClock(NaiveDateTime),
}

impl TimeBound {
    /// True when `log_time` is earlier than this bound.
    #[must_use]
    pub fn is_after(&self, log_time: &LogTime) -> bool {
        match self {
            TimeBound::Instant(bound) => log_time.instant < *bound,
            TimeBound::WallClock(bound) => log_time.wall < *bound,
        }
    }

    /// True when `log_time` is later than this bound.
    #[must_use]
    pub fn is_before(&self, log_time: &LogTime) -> bool {
        match self {
            TimeBound::Instant(bound) => log_time.instant > *bound,
            TimeBound::WallClock(bound) => log_time.wall > *bound,
        }
    }
}

/// Parses a `--begin` / `--end` value. A timestamp or date without a timezone
/// (e.g. `2025-09-19`, `2025-09-19 15:30`) becomes a [`TimeBound::WallClock`]
/// matched against the times written in the log; anything else is parsed by
/// [`time_or_interval_string_to_time`] into a [`TimeBound::Instant`].
pub fn parse_time_bound(
    human_input: &str,
    reference_time: Option<DateTime<Local>>,
) -> Result<TimeBound, TimeParseError> {
    if let Some(wall) = parse_zoneless_timestamp(human_input.trim()) {
        return Ok(TimeBound::WallClock(wall));
    }
    time_or_interval_string_to_time(human_input, reference_time).map(TimeBound::Instant)
}

/// Parses a date or date-time that carries no timezone.
fn parse_zoneless_timestamp(input: &str) -> Option<NaiveDateTime> {
    const FORMATS: [&str; 4] = [
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M",
        "%Y-%m-%dT%H:%M",
    ];
    for format in FORMATS {
        if let Ok(naive) = NaiveDateTime::parse_from_str(input, format) {
            return Some(naive);
        }
    }
    NaiveDate::parse_from_str(input, "%Y-%m-%d")
        .ok()
        .and_then(|date| date.and_hms_opt(0, 0, 0))
}

/// Parses time interval input like "10min" or full timestamp strings in common formats,
/// and returns a ``DateTime`` struct or an error.
///
/// Supports:
/// - Time intervals: "10min", "2h", "30s", "1d" (relative to ``reference_time``)
/// - Special keywords: "today"
/// - ISO timestamps: "2025-09-19 15:30:00", "2025-09-19T15:30:00Z"
/// - Date only: "2025-09-19" (uses local timezone)
/// - 2006-01-02 15:04:05.000 MST
/// - 2006-01-02 15:04:05 MST
pub fn time_or_interval_string_to_time(
    human_input: &str,
    reference_time: Option<DateTime<Local>>,
) -> Result<DateTime<Local>, TimeParseError> {
    if human_input.is_empty() {
        return Err(TimeParseError::InvalidFormat("Empty input".to_string()));
    }
    let parsed_time = parse_timestamp_from_string(human_input);
    if let Ok(dt) = parsed_time {
        return Ok(dt);
    }

    let reference_time = reference_time.unwrap_or_else(Local::now);

    // Special case for "today"
    if human_input.to_lowercase() == "today" {
        let date = reference_time.date_naive();
        return Local
            .from_local_datetime(&date.and_time(NaiveTime::MIN))
            .earliest()
            .ok_or_else(|| {
                TimeParseError::InvalidFormat(format!("Local midnight does not exist for {date}"))
            });
    }

    // Try parsing time intervals first
    if let Ok(datetime) = parse_time_interval(human_input, reference_time) {
        return Ok(datetime);
    }

    // Try parsing as full timestamp
    if let Ok(datetime) = parse_timestamp(human_input, reference_time) {
        return Ok(datetime);
    }

    Err(TimeParseError::InvalidFormat(format!(
        "Unsupported time delta / timestamp format: {human_input}",
    )))
}

fn parse_time_interval(
    input: &str,
    reference_time: DateTime<Local>,
) -> Result<DateTime<Local>, TimeParseError> {
    // Parse duration using a comprehensive regex approach
    static DURATION_REGEX: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(-?\d+)(ns|us|µs|ms|s|m|min|minutes|h|hours|d|day|days)$")
            .expect("duration regex is valid")
    });

    if let Some(captures) = DURATION_REGEX.captures(input) {
        let value: i64 = captures[1]
            .parse()
            .map_err(|e| TimeParseError::ParseError(format!("Invalid interval value: {e}")))?;
        let unit = &captures[2];

        let duration = match unit {
            "ns" => chrono::Duration::nanoseconds(value),
            "us" | "µs" => chrono::Duration::microseconds(value),
            "ms" => chrono::Duration::milliseconds(value),
            "s" => chrono::Duration::seconds(value),
            "m" | "min" | "minutes" => chrono::Duration::minutes(value),
            "h" | "hours" => chrono::Duration::hours(value),
            "d" | "day" | "days" => chrono::Duration::hours(value * 24),
            _ => {
                return Err(TimeParseError::InvalidFormat(format!(
                    "Unknown unit: {unit}"
                )));
            }
        };

        // For negative intervals (with explicit minus sign), add to reference time (future)
        // For positive intervals (without sign), subtract from reference time (past/"ago")
        let result_time = if input.starts_with('-') {
            reference_time + duration.abs()
        } else {
            reference_time - duration
        };

        return Ok(result_time);
    }

    Err(TimeParseError::InvalidFormat(format!(
        "Not a valid time interval: {input}"
    )))
}

fn parse_timestamp(
    input: &str,
    _reference_time: DateTime<Local>,
) -> Result<DateTime<Local>, TimeParseError> {
    // Common timestamp formats
    let formats = vec![
        "%Y-%m-%d %H:%M:%S%.3f %Z", // 2025-09-19 15:30:00.123 UTC
        "%Y-%m-%d %H:%M:%S %Z",     // 2025-09-19 15:30:00 UTC
        "%Y-%m-%dT%H:%M:%S%.3fZ",   // 2025-09-19T15:30:00.123Z
        "%Y-%m-%dT%H:%M:%SZ",       // 2025-09-19T15:30:00Z
        "%Y-%m-%d %H:%M:%S%.3f",    // 2025-09-19 15:30:00.123 (local)
        "%Y-%m-%d %H:%M:%S",        // 2025-09-19 15:30:00 (local)
        "%Y-%m-%dT%H:%M:%S%.3f",    // 2025-09-19T15:30:00.123 (local)
        "%Y-%m-%dT%H:%M:%S",        // 2025-09-19T15:30:00 (local)
    ];

    // Try parsing with timezone info first
    if let Ok(dt) = DateTime::parse_from_rfc3339(input) {
        return Ok(dt.with_timezone(&Local));
    }
    for format in &formats {
        if let Ok(dt) = DateTime::parse_from_str(input, format) {
            return Ok(dt.with_timezone(&Local));
        }
    }

    // Try parsing as naive datetime (local timezone)
    let naive_formats = vec![
        "%Y-%m-%d %H:%M:%S%.3f",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%dT%H:%M:%S%.3f",
        "%Y-%m-%dT%H:%M:%S",
    ];

    for format in &naive_formats {
        if let Ok(naive_dt) = chrono::NaiveDateTime::parse_from_str(input, format)
            && let Some(local_dt) = Local.from_local_datetime(&naive_dt).single()
        {
            return Ok(local_dt);
        }
    }

    // Handle date-only format (YYYY-MM-DD)
    if input.len() == 10
        && input.chars().nth(4) == Some('-')
        && input.chars().nth(7) == Some('-')
        && let Ok(date) = NaiveDate::parse_from_str(input, "%Y-%m-%d")
        && let Some(datetime) = Local
            .from_local_datetime(&date.and_time(NaiveTime::MIN))
            .single()
    {
        return Ok(datetime);
    }

    Err(TimeParseError::ParseError(format!(
        "Unable to parse timestamp: {input}",
    )))
}

/// Parses the timestamp at the start of a log record without allocating.
///
/// The timestamp occupies the first three whitespace-separated tokens
/// (date, time, timezone), e.g. `2025-08-24 00:05:48.870 CEST`. Rather than
/// re-joining those tokens into a fresh `String` for every record, we slice the
/// contiguous span of the original text covering them and parse that directly.
pub fn parse_log_time_prefix(text: &str) -> Result<LogTime, String> {
    let mut tokens = text.split_whitespace();
    let first = tokens.next().ok_or("Missing timestamp first part")?;
    let second = tokens.next().ok_or("Missing timestamp second part")?;
    let third = tokens.next().ok_or("Missing timestamp third part")?;

    // Fast path: the Postgres prefix is a rigid `YYYY-MM-DD HH:MM:SS[.fff]`
    // followed by a timezone. Parse the date/time bytes directly instead of
    // letting chrono re-parse the format pattern for every record.
    if let Some(naive) = parse_pg_naive_datetime(first, second) {
        return Ok(LogTime {
            wall: naive,
            instant: resolve_zoned(&naive, third),
        });
    }

    // Fall back to the general (slower) parser for non-standard formats.
    // `first` and `third` are sub-slices of `text`, so their pointers fall
    // within `text`'s allocation; the offsets bound the timestamp span.
    let base = text.as_ptr() as usize;
    let start = first.as_ptr() as usize - base;
    let end = third.as_ptr() as usize - base + third.len();
    parse_log_time_from_string(&text[start..end])
}

/// Converts a naive log timestamp to local time using the timezone token that
/// follows it in the log line (`UTC`, `CEST`, `+03`, ...). The token may carry
/// trailing CSV data (`UTC,,,123,...`), which is ignored. When the zone is
/// missing, unknown or ambiguous (e.g. `IST`), the timestamp is taken to be in
/// the local timezone.
fn resolve_zoned(naive: &NaiveDateTime, zone_token: &str) -> DateTime<Local> {
    let zone = zone_token
        .trim_start_matches('"')
        .split([',', '"'])
        .next()
        .unwrap_or_default();
    match zone_offset(zone, naive) {
        Some(offset) => Local.from_utc_datetime(&(*naive - offset)),
        None => local_from_naive(naive),
    }
}

/// Returns the UTC offset of a Postgres timezone token at the given wall time.
fn zone_offset(zone: &str, naive: &NaiveDateTime) -> Option<FixedOffset> {
    if zone.eq_ignore_ascii_case("UTC") || zone.eq_ignore_ascii_case("GMT") || zone == "Z" {
        return FixedOffset::east_opt(0);
    }
    if zone.starts_with(['+', '-']) {
        return parse_numeric_offset(zone);
    }
    if zone.is_empty() || zone.len() > 8 || !zone.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    abbreviation_offset(zone, naive)
}

/// Parses numeric offsets as Postgres prints them for zones without an
/// abbreviation: `+03`, `-0330` or `+05:30`.
fn parse_numeric_offset(zone: &str) -> Option<FixedOffset> {
    let (sign, digits) = zone.split_at(1);
    let digits = digits.replace(':', "");
    let (hours, minutes) = match digits.len() {
        2 => (&digits[..2], "0"),
        4 => (&digits[..2], &digits[2..]),
        _ => return None,
    };
    let seconds = (hours.parse::<i32>().ok()? * 60 + minutes.parse::<i32>().ok()?) * 60;
    FixedOffset::east_opt(if sign == "-" { -seconds } else { seconds })
}

/// Cache key: the abbreviation packed into a `u64` (at most eight ASCII
/// letters, upper-cased) and the hour since the epoch, so lookups in the hot
/// path never allocate.
type AbbreviationKey = (u64, i64);

thread_local! {
    static ABBREVIATION_OFFSETS: RefCell<HashMap<AbbreviationKey, Option<FixedOffset>>> =
        RefCell::new(HashMap::new());
}

/// Resolves a timezone abbreviation such as `CEST` by checking which IANA zones
/// use it at the given wall time. Abbreviations that map to different offsets
/// in different zones (e.g. `IST`) are rejected as ambiguous. Results are
/// cached per thread and per hour, as the full scan is expensive.
pub fn abbreviation_offset(abbreviation: &str, naive: &NaiveDateTime) -> Option<FixedOffset> {
    let packed = abbreviation.bytes().fold(0u64, |acc, b| {
        (acc << 8) | u64::from(b.to_ascii_uppercase())
    });
    let key = (packed, naive.and_utc().timestamp().div_euclid(3600));
    if let Some(cached) = ABBREVIATION_OFFSETS.with_borrow(|cache| cache.get(&key).copied()) {
        return cached;
    }

    let mut matching = None;
    let mut ambiguous = false;
    for zone in chrono_tz::TZ_VARIANTS {
        let mut check = |time: DateTime<Tz>| {
            if time
                .format("%Z")
                .to_string()
                .eq_ignore_ascii_case(abbreviation)
            {
                let offset = time.offset().fix();
                match matching {
                    Some(previous) if previous != offset => ambiguous = true,
                    None => matching = Some(offset),
                    _ => {}
                }
            }
        };
        match zone.from_local_datetime(naive) {
            LocalResult::Single(time) => check(time),
            LocalResult::Ambiguous(first, second) => {
                check(first);
                check(second);
            }
            LocalResult::None => {}
        }
    }

    let result = if ambiguous { None } else { matching };
    ABBREVIATION_OFFSETS.with_borrow_mut(|cache| cache.insert(key, result));
    result
}

/// Interprets a naive timestamp as local time without failing around DST
/// transitions. An ambiguous wall-clock time (the repeated hour when clocks go
/// back) resolves to the earlier instant. A time that does not exist locally
/// (the skipped hour when clocks go forward) is shifted forward by the size of
/// the gap, so log records written during it are not rejected.
fn local_from_naive(naive: &NaiveDateTime) -> DateTime<Local> {
    match Local.from_local_datetime(naive) {
        LocalResult::Single(dt) | LocalResult::Ambiguous(dt, _) => dt,
        LocalResult::None => {
            // The offset just before the gap gives the instant the wall clock
            // "would" have shown, which lands just after the jump.
            let before = *naive - Duration::hours(24);
            let offset = Local
                .offset_from_local_datetime(&before)
                .earliest()
                .unwrap_or_else(|| Local.offset_from_utc_datetime(naive));
            Local.from_utc_datetime(&(*naive - offset.fix()))
        }
    }
}

/// Parses the rigid Postgres date/time tokens without invoking chrono's
/// format-pattern parser. `date` must be `YYYY-MM-DD` and `time` must be
/// `HH:MM:SS` optionally followed by `.` and up to nine fractional-second
/// digits. Returns `None` for anything that does not match exactly, leaving
/// the caller to fall back to a more permissive parser.
fn parse_pg_naive_datetime(date: &str, time: &str) -> Option<NaiveDateTime> {
    let d = date.as_bytes();
    if d.len() != 10 || d[4] != b'-' || d[7] != b'-' {
        return None;
    }
    let year = parse_ascii_u32(&d[0..4])?;
    let month = parse_ascii_u32(&d[5..7])?;
    let day = parse_ascii_u32(&d[8..10])?;

    let t = time.as_bytes();
    if t.len() < 8 || t[2] != b':' || t[5] != b':' {
        return None;
    }
    let hour = parse_ascii_u32(&t[0..2])?;
    let minute = parse_ascii_u32(&t[3..5])?;
    let second = parse_ascii_u32(&t[6..8])?;

    let nanos = if t.len() > 8 {
        if t[8] != b'.' {
            return None;
        }
        let frac = &t[9..];
        if frac.is_empty() || frac.len() > 9 {
            return None;
        }
        let mut value = parse_ascii_u32(frac)?;
        // Scale the fractional part up to nanoseconds (e.g. `.870` -> 870_000_000).
        for _ in 0..(9 - frac.len()) {
            value *= 10;
        }
        value
    } else {
        0
    };

    let date = NaiveDate::from_ymd_opt(i32::try_from(year).ok()?, month, day)?;
    date.and_hms_nano_opt(hour, minute, second, nanos)
}

/// Parses an ASCII byte slice of decimal digits into a `u32`, rejecting any
/// non-digit byte. The slices passed here are short (at most nine digits) so
/// overflow is not a concern.
#[inline]
fn parse_ascii_u32(bytes: &[u8]) -> Option<u32> {
    let mut acc: u32 = 0;
    for &b in bytes {
        if !b.is_ascii_digit() {
            return None;
        }
        acc = acc * 10 + u32::from(b - b'0');
    }
    Some(acc)
}

pub fn parse_timestamp_from_string(input: &str) -> Result<DateTime<Local>, String> {
    parse_log_time_from_string(input).map(|log_time| log_time.instant)
}

fn parse_log_time_from_string(input: &str) -> Result<LogTime, String> {
    let input = input.trim();

    // log_line_prefix formats to try
    // %t	Time stamp without milliseconds 2006-01-02 15:04:05.000 MST
    // %m	Time stamp with milliseconds 2006-01-02 15:04:05 MST
    // %n	Time stamp with milliseconds (as a Unix epoch)  TODO
    let formats = [
        "%Y-%m-%d %H:%M:%S%.3f %Z", // 2025-08-24 00:05:48.870 CEST
        "%Y-%m-%d %H:%M:%S% %Z",
    ];

    // Try parsing with timezone first
    for format in &formats {
        if let Ok(dt) = DateTime::parse_from_str(input, format) {
            return Ok(LogTime {
                wall: dt.naive_local(),
                instant: dt.with_timezone(&Local),
            });
        }
    }

    // Try parsing as naive datetime, resolving the trailing timezone token
    // (chrono cannot parse abbreviations such as `CEST` itself)
    let (datetime, zone) = input.rsplit_once(' ').unwrap_or((input, ""));
    for format in ["%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%d %H:%M:%S"] {
        if let Ok(naive_dt) = NaiveDateTime::parse_from_str(datetime, format) {
            return Ok(LogTime {
                wall: naive_dt,
                instant: resolve_zoned(&naive_dt, zone),
            });
        }
        if let Ok(naive_dt) = NaiveDateTime::parse_from_str(input, format) {
            return Ok(LogTime {
                wall: naive_dt,
                instant: local_from_naive(&naive_dt),
            });
        }
    }

    Err(format!("Unable to parse timestamp: '{input}'"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_timestamp_prefix(text: &str) -> Result<DateTime<Local>, String> {
        parse_log_time_prefix(text).map(|log_time| log_time.instant)
    }

    fn utc(text: &str) -> DateTime<chrono::Utc> {
        NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S%.f")
            .unwrap()
            .and_utc()
    }

    #[test]
    fn test_prefix_honours_utc_zone() {
        let line = "2026-10-25 03:00:42.082 UTC [1]: LOG:  checkpoint starting";
        let parsed = parse_timestamp_prefix(line).unwrap();
        assert_eq!(parsed, utc("2026-10-25 03:00:42.082"));
    }

    #[test]
    fn test_prefix_honours_zone_in_csv_record() {
        let line = "2026-10-25 03:00:42.082 UTC,,,271323,,6ad86c56.423db,2256,,2026-10-21";
        let parsed = parse_timestamp_prefix(line).unwrap();
        assert_eq!(parsed, utc("2026-10-25 03:00:42.082"));
    }

    #[test]
    fn test_prefix_honours_abbreviations() {
        let cest = parse_timestamp_prefix("2025-07-13 12:00:00.000 CEST [1]: LOG: x").unwrap();
        assert_eq!(cest, utc("2025-07-13 10:00:00"));
        let eest = parse_timestamp_prefix("2025-07-13 12:00:00 EEST [1]: LOG: x").unwrap();
        assert_eq!(eest, utc("2025-07-13 09:00:00"));
        let eastern = parse_timestamp_prefix("2025-01-13 12:00:00 EST [1]: LOG: x").unwrap();
        assert_eq!(eastern, utc("2025-01-13 17:00:00"));
    }

    #[test]
    fn test_prefix_honours_numeric_offsets() {
        let plus = parse_timestamp_prefix("2025-07-13 12:00:00 +03 [1]: LOG: x").unwrap();
        assert_eq!(plus, utc("2025-07-13 09:00:00"));
        let minus = parse_timestamp_prefix("2025-07-13 12:00:00 -0330 [1]: LOG: x").unwrap();
        assert_eq!(minus, utc("2025-07-13 15:30:00"));
        let colon = parse_timestamp_prefix("2025-07-13 12:00:00 +05:30 [1]: LOG: x").unwrap();
        assert_eq!(colon, utc("2025-07-13 06:30:00"));
    }

    #[test]
    fn test_unknown_or_ambiguous_zone_falls_back_to_local() {
        let naive =
            NaiveDateTime::parse_from_str("2025-07-13 12:00:00", "%Y-%m-%d %H:%M:%S").unwrap();
        // IST is Indian, Irish and Israel Standard Time.
        assert_eq!(zone_offset("IST", &naive), None);
        assert_eq!(zone_offset("NOPE", &naive), None);
        let parsed = parse_timestamp_prefix("2025-07-13 12:00:00 IST [1]: LOG: x").unwrap();
        assert_eq!(parsed, local_from_naive(&naive));
    }

    #[test]
    fn test_abbreviation_offset_resolves_from_iana_zones() {
        let summer =
            NaiveDateTime::parse_from_str("2025-07-13 12:00:00", "%Y-%m-%d %H:%M:%S").unwrap();
        let offset = |abbr| abbreviation_offset(abbr, &summer).map(|o| o.local_minus_utc());
        assert_eq!(offset("CEST"), Some(7_200));
        assert_eq!(offset("EEST"), Some(10_800));
        // Repeated lookups are served from the cache with the same result.
        assert_eq!(offset("cest"), Some(7_200));
    }

    #[test]
    fn test_from_string_honours_zone() {
        let parsed = parse_timestamp_from_string("2025-09-19 15:30:00 UTC").unwrap();
        assert_eq!(parsed, utc("2025-09-19 15:30:00"));
        let parsed = parse_timestamp_from_string("2025-05-02 18:25:51.151 EEST").unwrap();
        assert_eq!(parsed, utc("2025-05-02 15:25:51.151"));
    }
    use chrono::{Datelike, Local, TimeZone};

    #[test]
    fn test_parse_timestamp_prefix_matches_full_line() {
        // Full log line: the prefix parse must yield the same instant as parsing
        // just the timestamp tokens, ignoring the trailing log message.
        let line = "2025-08-24 00:05:48.870 CEST [123] LOG:  database system is ready";
        let prefix = parse_timestamp_prefix(line).unwrap();
        let expected = parse_timestamp_from_string("2025-08-24 00:05:48.870 CEST").unwrap();
        assert_eq!(prefix, expected);
    }

    #[test]
    fn test_parse_timestamp_prefix_missing_parts() {
        assert!(parse_timestamp_prefix("2025-08-24 00:05:48.870").is_err());
        assert!(parse_timestamp_prefix("").is_err());
    }

    #[test]
    fn test_parse_timestamp_prefix_without_millis() {
        // The fast path must also handle `HH:MM:SS` without a fractional part
        // and agree with the general parser.
        let line = "2025-08-24 00:05:48 CEST [123] LOG:  ready";
        let prefix = parse_timestamp_prefix(line).unwrap();
        let expected = parse_timestamp_from_string("2025-08-24 00:05:48 CEST").unwrap();
        assert_eq!(prefix, expected);
    }

    #[test]
    fn test_parse_pg_naive_datetime_fast_path() {
        use chrono::Timelike;

        let naive = parse_pg_naive_datetime("2025-08-24", "00:05:48.870").unwrap();
        assert_eq!(naive.year(), 2025);
        assert_eq!(naive.month(), 8);
        assert_eq!(naive.day(), 24);
        assert_eq!(naive.hour(), 0);
        assert_eq!(naive.minute(), 5);
        assert_eq!(naive.second(), 48);
        assert_eq!(naive.nanosecond(), 870_000_000);

        // No fractional seconds.
        let naive = parse_pg_naive_datetime("2025-12-31", "23:59:59").unwrap();
        assert_eq!(naive.nanosecond(), 0);
        assert_eq!(naive.hour(), 23);

        // Malformed inputs return None so the caller can fall back.
        assert!(parse_pg_naive_datetime("2025/08/24", "00:05:48").is_none());
        assert!(parse_pg_naive_datetime("2025-08-24", "00-05-48").is_none());
        assert!(parse_pg_naive_datetime("2025-08-24", "00:05:48.").is_none());
        assert!(parse_pg_naive_datetime("2025-08-24", "0a:05:48").is_none());
        assert!(parse_pg_naive_datetime("2025-13-24", "00:05:48").is_none());
    }

    #[test]
    fn test_today() {
        let result = time_or_interval_string_to_time("today", None).unwrap();
        let today = Local::now().date_naive();
        assert_eq!(result.date_naive(), today);
        assert_eq!(
            result.time(),
            chrono::NaiveTime::from_hms_opt(0, 0, 0).unwrap()
        );
    }

    #[test]
    fn test_time_intervals() {
        let reference = Local.with_ymd_and_hms(2025, 9, 19, 15, 30, 0).unwrap();

        // Test minutes ago
        let result = time_or_interval_string_to_time("10m", Some(reference)).unwrap();
        let expected = reference - chrono::Duration::minutes(10);
        assert_eq!(result, expected);

        // Test hours ago
        let result = time_or_interval_string_to_time("2h", Some(reference)).unwrap();
        let expected = reference - chrono::Duration::hours(2);
        assert_eq!(result, expected);

        // Test days (converted to hours)
        let result = time_or_interval_string_to_time("1d", Some(reference)).unwrap();
        let expected = reference - chrono::Duration::hours(24);
        assert_eq!(result, expected);
    }

    #[test]
    fn test_time_intervals_extended() {
        let reference = Local.with_ymd_and_hms(2025, 9, 19, 15, 30, 0).unwrap();

        // Test "min" and "minutes"
        let result = time_or_interval_string_to_time("10min", Some(reference)).unwrap();
        let expected = reference - chrono::Duration::minutes(10);
        assert_eq!(result, expected);

        let result = time_or_interval_string_to_time("5minutes", Some(reference)).unwrap();
        let expected = reference - chrono::Duration::minutes(5);
        assert_eq!(result, expected);

        // Test "hours"
        let result = time_or_interval_string_to_time("2hours", Some(reference)).unwrap();
        let expected = reference - chrono::Duration::hours(2);
        assert_eq!(result, expected);
    }

    #[test]
    fn test_negative_intervals() {
        let reference = Local.with_ymd_and_hms(2025, 9, 19, 15, 30, 0).unwrap();

        // Test negative interval (future)
        let result = time_or_interval_string_to_time("-10m", Some(reference)).unwrap();
        let expected = reference + chrono::Duration::minutes(10);
        assert_eq!(result, expected);
    }

    #[test]
    fn test_date_only() {
        let result = time_or_interval_string_to_time("2025-09-19", None).unwrap();
        assert_eq!(result.date_naive().to_string(), "2025-09-19");
        assert_eq!(
            result.time(),
            chrono::NaiveTime::from_hms_opt(0, 0, 0).unwrap()
        );
    }

    #[test]
    fn test_full_timestamp() {
        let result = time_or_interval_string_to_time("2025-09-19 15:30:00", None).unwrap();
        assert_eq!(result.date_naive().to_string(), "2025-09-19");
        assert_eq!(
            result.time(),
            chrono::NaiveTime::from_hms_opt(15, 30, 0).unwrap()
        );
    }

    #[test]
    fn test_invalid_input() {
        let result = time_or_interval_string_to_time("invalid", None);
        assert!(result.is_err());

        let result = time_or_interval_string_to_time("", None);
        assert!(result.is_err());
    }

    fn naive(text: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S%.f").unwrap()
    }

    #[test]
    fn test_time_bound_without_zone_is_wall_clock() {
        let cases = [
            ("2026-12-02", "2026-12-02 00:00:00"),
            ("2026-12-02 13:45", "2026-12-02 13:45:00"),
            ("2026-12-02 13:45:10", "2026-12-02 13:45:10"),
            ("2026-12-02 13:45:10.250", "2026-12-02 13:45:10.250"),
            ("2026-12-02T13:45:10", "2026-12-02 13:45:10"),
        ];
        for (input, expected) in cases {
            assert_eq!(
                parse_time_bound(input, None).unwrap(),
                TimeBound::WallClock(naive(expected)),
                "{input}"
            );
        }
    }

    #[test]
    fn test_time_bound_with_zone_or_interval_is_instant() {
        let bound = parse_time_bound("2026-12-02 00:00:00 UTC", None).unwrap();
        assert_eq!(
            bound,
            TimeBound::Instant(utc("2026-12-02 00:00:00").with_timezone(&Local))
        );
        let bound = parse_time_bound("2026-12-02T00:00:00Z", None).unwrap();
        assert_eq!(
            bound,
            TimeBound::Instant(utc("2026-12-02 00:00:00").with_timezone(&Local))
        );
        let reference = Local.with_ymd_and_hms(2025, 9, 19, 15, 30, 0).unwrap();
        let bound = parse_time_bound("10m", Some(reference)).unwrap();
        assert_eq!(
            bound,
            TimeBound::Instant(reference - chrono::Duration::minutes(10))
        );
    }

    #[test]
    fn test_wall_clock_bound_uses_log_timezone() {
        let begin = parse_time_bound("2026-12-02", None).unwrap();
        // 22:10 UTC on the 1st is already the 2nd in EET, but as written in
        // the log it is still the 1st.
        let before = parse_log_time_prefix("2026-12-01 22:10:18.333 UTC,x").unwrap();
        let inside = parse_log_time_prefix("2026-12-02 00:00:00.000 UTC,x").unwrap();
        assert!(begin.is_after(&before));
        assert!(!begin.is_after(&inside));

        let end = parse_time_bound("2026-12-02 00:00", None).unwrap();
        assert!(!end.is_before(&inside));
        let later = parse_log_time_prefix("2026-12-02 00:00:00.001 UTC,x").unwrap();
        assert!(end.is_before(&later));
    }

    #[test]
    fn test_instant_bound_compares_instants() {
        let begin = parse_time_bound("2026-12-02 00:00:00 UTC", None).unwrap();
        // 01:30 CET is 00:30 UTC: inside, though the wall clock is in another zone.
        let inside = parse_log_time_prefix("2026-12-02 01:30:00 CET [1]: LOG: x").unwrap();
        let before = parse_log_time_prefix("2026-12-02 00:30:00 CET [1]: LOG: x").unwrap();
        assert!(!begin.is_after(&inside));
        assert!(begin.is_after(&before));
    }

    #[test]
    fn test_parse_timestamp_from_string() {
        let result = parse_timestamp_from_string("2025-05-02 18:25:51.151 EEST").unwrap();
        // println!("Result: {}", result);
        assert_eq!(result.year(), 2025);
        assert_eq!(result.month(), 5);
        let result_no_millis = parse_timestamp_from_string("2025-05-02 18:25:51 EEST").unwrap();
        // println!("Result no millis: {}", result_no_millis);
        assert_eq!(result_no_millis.year(), 2025);
        assert_eq!(result_no_millis.month(), 5);
    }
}
