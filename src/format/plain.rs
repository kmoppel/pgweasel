use crate::severity::Severity;

const SEVERITY_MARKERS: [&[u8]; 12] = [
    b"LOG:",
    b"ERROR:",
    b"FATAL:",
    b"PANIC:",
    b"WARNING:",
    b"NOTICE:",
    b"INFO:",
    b"DEBUG1:",
    b"DEBUG2:",
    b"DEBUG3:",
    b"DEBUG4:",
    b"DEBUG5:",
];

pub fn severity(record: &[u8]) -> Option<Severity> {
    let marker = &first_line(record)[severity_marker_start(first_line(record))?..];
    [
        (b"LOG:".as_slice(), Severity::Log),
        (b"ERROR:", Severity::Error),
        (b"FATAL:", Severity::Fatal),
        (b"PANIC:", Severity::Panic),
        (b"WARNING:", Severity::Warning),
        (b"NOTICE:", Severity::Notice),
        (b"INFO:", Severity::Info),
        (b"DEBUG1:", Severity::Debug1),
        (b"DEBUG2:", Severity::Debug2),
        (b"DEBUG3:", Severity::Debug3),
        (b"DEBUG4:", Severity::Debug4),
        (b"DEBUG5:", Severity::Debug5),
    ]
    .into_iter()
    .find_map(|(prefix, severity)| marker.starts_with(prefix).then_some(severity))
}

/// Extracts the message text of a plain (stderr) log record.
///
/// The message starts after the severity marker (e.g. `LOG:  `). Anchoring on the
/// marker rather than on the first `": "` matters because many `log_line_prefix`
/// settings contain `": "` themselves (e.g. `%t [%p]: db=%d,user=%u `).
#[inline]
pub fn message(record: &[u8]) -> Option<&[u8]> {
    let first_line = record
        .iter()
        .position(|&b| b == b'\n')
        .map_or(record, |p| &record[..p]);

    let start = severity_marker_end(first_line).or_else(|| first_colon_space_end(first_line))?;
    let mut start = start;
    while start < first_line.len() && first_line[start] == b' ' {
        start += 1;
    }
    Some(&first_line[start..])
}

pub fn database(record: &[u8]) -> Option<&[u8]> {
    let first_line = record
        .iter()
        .position(|&byte| byte == b'\n')
        .map_or(record, |position| &record[..position]);
    let prefix = first_line[..prefix_end(first_line)?].trim_ascii_end();
    if let Some(database) = super::extract_after_needle(prefix, b"db=") {
        return Some(database);
    }

    let token_start = prefix
        .iter()
        .rposition(u8::is_ascii_whitespace)
        .map_or(0, |position| position + 1);
    let token = &prefix[token_start..];
    let database_start = memchr::memrchr(b'@', token)? + 1;

    Some(&token[database_start..])
}

pub fn username(record: &[u8]) -> Option<&[u8]> {
    let first_line = record
        .iter()
        .position(|&byte| byte == b'\n')
        .map_or(record, |position| &record[..position]);
    let prefix = first_line[..prefix_end(first_line)?].trim_ascii_end();
    if let Some(username) = super::extract_after_needle(prefix, b"user=") {
        return Some(username);
    }

    let token_start = prefix
        .iter()
        .rposition(u8::is_ascii_whitespace)
        .map_or(0, |position| position + 1);
    let token = &prefix[token_start..];
    let username_end = memchr::memchr(b'@', token)?;

    Some(&token[..username_end])
}

/// `STATEMENT:` line that Postgres writes after a message when
/// `log_min_error_statement` allows it. Not a severity, but it ends the prefix.
const STATEMENT_MARKER: &[u8] = b"STATEMENT:";

/// Query text of a `STATEMENT:  ...` record, or `None` for any other record.
pub fn statement(record: &[u8]) -> Option<&[u8]> {
    let first_line = first_line(record);
    let start = marker_start(first_line, STATEMENT_MARKER)?;
    if severity_marker_start(first_line).is_some_and(|severity| severity < start) {
        return None;
    }
    Some(record[start + STATEMENT_MARKER.len()..].trim_ascii())
}

/// Backend PID from the record prefix: `[1234]` (`%p` in brackets) or `pid=1234`.
pub fn pid(record: &[u8]) -> Option<u32> {
    let first_line = first_line(record);
    let prefix = &first_line[..prefix_end(first_line)?];
    let digits_at = |start: usize| {
        let digits = prefix[start..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        (digits > 0).then(|| (&prefix[start..start + digits], start + digits))
    };
    let parse = |digits: &[u8]| std::str::from_utf8(digits).ok()?.parse().ok();

    for open in memchr::memchr_iter(b'[', prefix) {
        if let Some((digits, end)) = digits_at(open + 1)
            && prefix.get(end) == Some(&b']')
        {
            return parse(digits);
        }
    }
    let start = memchr::memmem::find(prefix, b"pid=")? + b"pid=".len();
    parse(digits_at(start)?.0)
}

fn first_line(record: &[u8]) -> &[u8] {
    memchr::memchr(b'\n', record).map_or(record, |position| &record[..position])
}

/// Start of the severity (or `STATEMENT:`) marker, i.e. the end of the prefix.
fn prefix_end(line: &[u8]) -> Option<usize> {
    match (
        severity_marker_start(line),
        marker_start(line, STATEMENT_MARKER),
    ) {
        (Some(severity), Some(statement)) => Some(severity.min(statement)),
        (severity, statement) => severity.or(statement),
    }
}

/// Position right after the earliest severity marker that is followed by a space
/// and preceded by a non-alphanumeric byte (or the start of the line).
fn severity_marker_end(line: &[u8]) -> Option<usize> {
    severity_marker_start(line).map(|start| {
        let marker_len = SEVERITY_MARKERS
            .iter()
            .find(|marker| line[start..].starts_with(marker))
            .expect("severity marker exists")
            .len();
        start + marker_len
    })
}

fn severity_marker_start(line: &[u8]) -> Option<usize> {
    SEVERITY_MARKERS
        .iter()
        .filter_map(|marker| marker_start(line, marker))
        .min()
}

/// First position of `marker` that is followed by a space and preceded by a
/// non-alphanumeric byte (or the start of the line).
fn marker_start(line: &[u8], marker: &[u8]) -> Option<usize> {
    memchr::memmem::find_iter(line, marker).find(|pos| {
        let end = pos + marker.len();
        let followed_by_space = line.get(end) == Some(&b' ');
        let word_start = *pos == 0 || !line[pos - 1].is_ascii_alphanumeric();
        followed_by_space && word_start
    })
}

fn first_colon_space_end(line: &[u8]) -> Option<usize> {
    memchr::memmem::find(line, b": ").map(|pos| pos + 1)
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn plain_message() {
        let line = b"2025-01-01 UTC [1] ERROR: bad thing happened\nError details...";
        assert_eq!(Some(b"bad thing happened".as_slice()), message(line));

        let line = b"2025-08-27 17:35:28.619 EEST [275518] sitt@postgres FATAL:  password authentication failed for user \"sitt\"";
        assert_eq!(
            Some(b"password authentication failed for user \"sitt\"".as_slice()),
            message(line)
        );

        let line = b"2025-05-21 11:01:20 UTC-682db26c.535-LOG:  disconnection: session time: 0:00:20.034 user=azuresu database=azure_maintenance host=127.0.0.1 port=55304";
        assert_eq!(
            Some(b"disconnection: session time: 0:00:20.034 user=azuresu database=azure_maintenance host=127.0.0.1 port=55304".as_slice()),
            message(line)
        );
    }

    #[test]
    fn plain_message_prefix_with_colon() {
        let line = b"2021-02-14 01:34:02 CET [30291]: db=template1,user=postgres,app=[unknown],client=[local] LOG:  connection authorized: user=postgres database=template1";
        assert_eq!(
            Some(b"connection authorized: user=postgres database=template1".as_slice()),
            message(line)
        );

        let line =
            b"2025-05-21 11:00:00 UTC-682db013.35b-LOG:  [pg-availability]: current_lsn: 0/8023A90";
        assert_eq!(
            Some(b"[pg-availability]: current_lsn: 0/8023A90".as_slice()),
            message(line)
        );
    }

    #[test]
    fn extracts_plain_database() {
        assert_eq!(
            database(b"2026-12-18 12:00:00 UTC [1]: db=production,user=app ERROR:  failure"),
            Some(b"production".as_slice())
        );
        assert_eq!(
            database(b"2026-12-18 12:00:00 UTC [1] app@production ERROR:  failure"),
            Some(b"production".as_slice())
        );
    }

    #[test]
    fn extracts_plain_username() {
        assert_eq!(
            username(b"2026-12-18 12:00:00 UTC [1]: db=production,user=app ERROR:  failure"),
            Some(b"app".as_slice())
        );
        assert_eq!(
            username(b"2026-12-18 12:00:00 UTC [1] app@production ERROR:  failure"),
            Some(b"app".as_slice())
        );
    }

    #[test]
    fn extracts_statement_text() {
        assert_eq!(
            statement(
                b"2026-12-14 20:51:51.554 UTC [245788] postgres@postgres STATEMENT:  select 1 ;\n"
            ),
            Some(b"select 1 ;".as_slice())
        );
        assert_eq!(
            statement(b"2026-12-14 20:51:51.554 UTC [1] a@b STATEMENT:  select\n  2\n"),
            Some(b"select\n  2".as_slice())
        );
        assert_eq!(
            statement(b"2026-12-14 20:51:51.554 UTC [1] a@b ERROR:  bad STATEMENT:  x"),
            None
        );
        assert_eq!(
            statement(
                b"2026-12-14 20:51:51.554 UTC [1] a@b LOG:  temporary file: path \"x\", size 1"
            ),
            None
        );
    }

    #[test]
    fn extracts_pid_from_common_prefixes() {
        assert_eq!(
            pid(b"2026-12-14 20:51:51.554 UTC [245788] postgres@postgres LOG:  x"),
            Some(245_788)
        );
        assert_eq!(
            pid(
                b"2025-05-21 10:57:10.100 UTC [596]: [1-1] db=postgres,user=postgres STATEMENT:  x"
            ),
            Some(596)
        );
        assert_eq!(
            pid(b"2025-05-21 10:57:10.100 UTC [1-1] pid=42 user=a LOG:  x"),
            Some(42)
        );
        assert_eq!(
            pid(b"2025-05-21 11:01:20 UTC-682db26c.535-LOG:  [123] message"),
            None
        );
    }

    #[test]
    fn user_and_database_from_statement_records() {
        let record = b"2026-12-14 20:51:51.554 UTC [245788] app@prod STATEMENT:  select 1";
        assert_eq!(username(record), Some(b"app".as_slice()));
        assert_eq!(database(record), Some(b"prod".as_slice()));
    }
}
