use memchr::memmem;

use crate::{filters::Filter, format::Format};

pub const TEMP_FILE_NEEDLE: &[u8] = b"temporary file: path ";
const STATEMENT_NEEDLE: &[u8] = b"STATEMENT:  ";

/// Matches `log_temp_files` records, e.g.
/// `LOG:  temporary file: path "base/pgsql_tmp/pgsql_tmp245788.9", size 78744442`
///
/// In plain logs it also passes `STATEMENT:` records, so the aggregator can
/// attach the query that follows a temp file record (csvlog has the query in
/// the same record).
pub struct TempFileFilter;

impl TempFileFilter {
    pub fn new() -> Self {
        Self
    }
}

impl Filter for TempFileFilter {
    fn matches(&self, record: &[u8], fmt: &Format) -> bool {
        memmem::find(record, TEMP_FILE_NEEDLE).is_some()
            || (matches!(fmt, Format::Plain) && memmem::find(record, STATEMENT_NEEDLE).is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_temp_file_and_statement_records() {
        let filter = TempFileFilter::new();
        let temp = b"2026-12-14 20:51:51.554 UTC [245788] postgres@postgres LOG:  temporary file: path \"base/pgsql_tmp/pgsql_tmp245788.9\", size 78744442";
        let statement =
            b"2026-12-14 20:51:51.554 UTC [245788] postgres@postgres STATEMENT:  select 1";

        let error = b"2026-12-14 20:51:51.554 UTC [245788] postgres@postgres ERROR:  boom";

        assert!(filter.matches(temp, &Format::Plain));
        assert!(filter.matches(statement, &Format::Plain));
        assert!(!filter.matches(error, &Format::Plain));
        assert!(!filter.matches(statement, &Format::Csv));
    }
}
