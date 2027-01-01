use crate::severity::Severity;

pub fn message(record: &[u8]) -> Option<&[u8]> {
    extract_csv_field(record, 14)
}

pub fn severity(record: &[u8]) -> Option<Severity> {
    match extract_csv_field(record, 12)? {
        b"DEBUG5" => Some(Severity::Debug5),
        b"DEBUG4" => Some(Severity::Debug4),
        b"DEBUG3" => Some(Severity::Debug3),
        b"DEBUG2" => Some(Severity::Debug2),
        b"DEBUG1" => Some(Severity::Debug1),
        b"LOG" => Some(Severity::Log),
        b"INFO" => Some(Severity::Info),
        b"NOTICE" => Some(Severity::Notice),
        b"WARNING" => Some(Severity::Warning),
        b"ERROR" => Some(Severity::Error),
        b"FATAL" => Some(Severity::Fatal),
        b"PANIC" => Some(Severity::Panic),
        _ => None,
    }
}

// csvlog column order: log_time, user_name, database_name, process_id, ...
pub fn username(record: &[u8]) -> Option<&[u8]> {
    extract_csv_field(record, 2)
}

pub fn database(record: &[u8]) -> Option<&[u8]> {
    extract_csv_field(record, 3)
}

pub fn pid(record: &[u8]) -> Option<u32> {
    std::str::from_utf8(extract_csv_field(record, 4)?)
        .ok()?
        .parse()
        .ok()
}

pub fn query(record: &[u8]) -> Option<&[u8]> {
    extract_csv_field(record, 20)
}

pub fn command_tag(record: &[u8]) -> Option<&[u8]> {
    extract_csv_field(record, 8)
}

/// Extracts nth field from CSV record
/// Field index is 1-based.
fn extract_csv_field(record: &[u8], field_index: usize) -> Option<&[u8]> {
    if field_index == 0 {
        return None;
    }

    let mut in_quotes = false;
    let mut current_field = 1;
    let mut field_start = 0;

    let mut i = 0;
    while i < record.len() {
        match record[i] {
            b'"' => {
                if in_quotes && i + 1 < record.len() && record[i + 1] == b'"' {
                    i += 1; // escaped quote
                } else {
                    in_quotes = !in_quotes;
                }
            }
            b',' if !in_quotes => {
                if current_field == field_index {
                    return Some(strip_csv_quotes(&record[field_start..i]));
                }
                current_field += 1;
                field_start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }

    // Handle last field
    if current_field == field_index {
        Some(strip_csv_quotes(&record[field_start..]))
    } else {
        None
    }
}

#[inline]
fn strip_csv_quotes(field: &[u8]) -> &[u8] {
    if field.len() >= 2 && field[0] == b'"' && field[field.len() - 1] == b'"' {
        &field[1..field.len() - 1]
    } else {
        field
    }
}

#[cfg(test)]
mod test {

    use super::*;

    #[test]
    fn test_message() {
        let line = b"2025-12-01 01:56:57.080 EET,,,1637804,\"10.203.8.108:53096\",692cd9c9.18fdac,1,\"\",2025-12-01 01:56:57 EET,,0,LOG,00000,\"connection received: host=10.203.8.108 port=53096\",,,,,,,,,\"\",\"not initialized\",,0
";

        assert_eq!(
            message(line),
            Some(b"connection received: host=10.203.8.108 port=53096".as_slice())
        );
    }

    #[test]
    fn test_database() {
        let line = b"2025-12-01 01:56:57.080 EET,\"app\",\"production\",1637804";

        assert_eq!(database(line), Some(b"production".as_slice()));
    }

    #[test]
    fn test_username() {
        let line = b"2025-12-01 01:56:57.080 EET,\"app\",\"production\",1637804";

        assert_eq!(username(line), Some(b"app".as_slice()));
    }

    #[test]
    fn test_pid_and_query() {
        let record = b"2026-12-14 20:51:51.554 UTC,\"krl\",\"appdb\",245788,\"[local]\",abc,1,\"SELECT\",2026-12-14 20:51:40 UTC,3/2,0,LOG,00000,\"temporary file: path \"\"x\"\", size 1\",,,,,,\"select 1\",,,\"psql\",\"client backend\",,0";
        assert_eq!(pid(record), Some(245_788));
        assert_eq!(query(record), Some(b"select 1".as_slice()));
    }

    #[test]
    fn test_command_tag() {
        let line = b"2025-12-01 01:56:57.080 EET,app,production,42,\"127.0.0.1:5432\",abc,1,\"UPDATE\",2025-12-01 01:56:57 EET";

        assert_eq!(command_tag(line), Some(b"UPDATE".as_slice()));
    }
}
