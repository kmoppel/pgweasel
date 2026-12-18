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
    let severity_start = severity_marker_start(first_line)?;
    let prefix = first_line[..severity_start].trim_ascii_end();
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
    let severity_start = severity_marker_start(first_line)?;
    let prefix = first_line[..severity_start].trim_ascii_end();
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
        .filter_map(|marker| {
            memchr::memmem::find_iter(line, marker).find(|pos| {
                let end = pos + marker.len();
                let followed_by_space = line.get(end) == Some(&b' ');
                let word_start = *pos == 0 || !line[pos - 1].is_ascii_alphanumeric();
                followed_by_space && word_start
            })
        })
        .min()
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
}
