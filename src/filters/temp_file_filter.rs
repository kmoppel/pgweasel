use memchr::memmem;

use crate::{filters::Filter, format::Format};

pub const TEMP_FILE_NEEDLE: &[u8] = b"temporary file: path ";

/// Matches `log_temp_files` records, e.g.
/// `LOG:  temporary file: path "base/pgsql_tmp/pgsql_tmp245788.9", size 78744442`
pub struct TempFileFilter;

impl TempFileFilter {
    pub fn new() -> Self {
        Self
    }
}

impl Filter for TempFileFilter {
    fn matches(&self, record: &[u8], _fmt: &Format) -> bool {
        memmem::find(record, TEMP_FILE_NEEDLE).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_temp_file_records_only() {
        let filter = TempFileFilter::new();
        let temp = b"2026-12-14 20:51:51.554 UTC [245788] postgres@postgres LOG:  temporary file: path \"base/pgsql_tmp/pgsql_tmp245788.9\", size 78744442";
        let statement =
            b"2026-12-14 20:51:51.554 UTC [245788] postgres@postgres STATEMENT:  select 1";

        assert!(filter.matches(temp, &Format::Plain));
        assert!(!filter.matches(statement, &Format::Plain));
    }
}
