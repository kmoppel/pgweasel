mod csv;
mod plain;

use crate::severity::Severity;

pub enum Format {
    Csv,
    Plain,
}

impl Format {
    pub fn from_file_extension(file_name: &str) -> Self {
        if std::path::Path::new(file_name)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("csv"))
        {
            Format::Csv
        } else {
            Format::Plain
        }
    }

    pub fn severity_from_string(&self, text: &str) -> Severity {
        match self {
            Format::Csv => Severity::from_csv_string(text),
            Format::Plain => Severity::from_log_string(text),
        }
    }

    pub fn exact_severity_from_bytes(&self, record: &[u8]) -> Option<Severity> {
        match self {
            Format::Plain => crate::format::plain::severity(record),
            Format::Csv => crate::format::csv::severity(record),
        }
    }

    pub fn message_from_bytes<'a>(&self, record: &'a [u8]) -> Option<&'a [u8]> {
        match self {
            Format::Plain => crate::format::plain::message(record),
            Format::Csv => crate::format::csv::message(record),
        }
    }

    pub fn command_tag_from_bytes<'a>(&self, record: &'a [u8]) -> Option<&'a [u8]> {
        match self {
            Format::Plain => None,
            Format::Csv => crate::format::csv::command_tag(record),
        }
    }

    pub fn database_from_bytes<'a>(&self, record: &'a [u8]) -> Option<&'a [u8]> {
        match self {
            Format::Plain => crate::format::plain::database(record),
            Format::Csv => crate::format::csv::database(record),
        }
    }

    pub fn username_from_bytes<'a>(&self, record: &'a [u8]) -> Option<&'a [u8]> {
        match self {
            Format::Plain => crate::format::plain::username(record),
            Format::Csv => crate::format::csv::username(record),
        }
    }

    /// Backend PID of the record.
    pub fn pid_from_bytes(&self, record: &[u8]) -> Option<u32> {
        match self {
            Format::Plain => crate::format::plain::pid(record),
            Format::Csv => crate::format::csv::pid(record),
        }
    }

    /// Query text of a plain-format `STATEMENT:` record. csvlog has no such
    /// records: the query is a column of the record itself.
    pub fn statement_from_bytes<'a>(&self, record: &'a [u8]) -> Option<&'a [u8]> {
        match self {
            Format::Plain => crate::format::plain::statement(record),
            Format::Csv => None,
        }
    }

    /// csvlog `query` column (raw, with doubled quotes); `None` for plain logs.
    pub fn query_from_bytes<'a>(&self, record: &'a [u8]) -> Option<&'a [u8]> {
        match self {
            Format::Plain => None,
            Format::Csv => crate::format::csv::query(record).filter(|query| !query.is_empty()),
        }
    }

    pub fn host_from_bytes(record: &[u8]) -> Option<&[u8]> {
        extract_after_needle(record, b"host=")
    }

    pub fn user_from_bytes(record: &[u8]) -> Option<&[u8]> {
        extract_after_needle(record, b"user=")
    }
    pub fn db_from_bytes(record: &[u8]) -> Option<&[u8]> {
        extract_after_needle(record, b"database=")
    }
    pub fn appname_from_bytes(record: &[u8]) -> Option<&[u8]> {
        extract_after_needle(record, b"application_name=")
    }
}

#[inline]
pub fn extract_after_needle<'a>(record: &'a [u8], needle: &'a [u8]) -> Option<&'a [u8]> {
    if let Some(pos) = memchr::memmem::find(record, needle) {
        let start = pos + needle.len();
        let mut end = start + 1;
        while end < record.len()
            && record[end] != b' '
            && record[end] != b','
            && record[end] != b'\"'
        {
            end += 1;
        }
        Some(&record[start..end])
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_user_extract_after_csv() {
        let record = b"2025-12-01 08:50:20.071 EET,\"binsy\",\"binsy\",1653291,\"10.203.8.108:50372\",692d3aac.193a2b,3,\"authentication\",2025-12-01 08:50:20 EET,104/121,0,LOG,00000,\"connection authorized: user=binsy database=binsy\",,,,,,,,,\"\",\"client backend\",,0";
        let needle = b"user=";
        let extracted = extract_after_needle(record, needle).unwrap();
        assert_eq!(extracted, b"binsy");
    }

    #[test]
    fn test_user_extract_after_log() {
        let record = b"2021-02-14 01:34:02 CET [30291]: db=template1,user=postgres,app=[unknown],client=[local] LOG:  connection authorized: user=postgres database=template1 application_name=psql";
        let needle = b"user=";
        let extracted = extract_after_needle(record, needle).unwrap();
        assert_eq!(extracted, b"postgres");
    }
}
