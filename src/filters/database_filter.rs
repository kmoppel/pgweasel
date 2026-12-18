use memchr::memmem;

use crate::{filters::Filter, format::Format};

pub struct DatabaseFilter {
    database: String,
    exclude: bool,
}

impl DatabaseFilter {
    pub fn new(database: &str) -> Self {
        Self {
            database: database.to_owned(),
            exclude: false,
        }
    }

    pub fn new_excluding(database: &str) -> Self {
        Self {
            database: database.to_owned(),
            exclude: true,
        }
    }
}

impl Filter for DatabaseFilter {
    fn matches(&self, record: &[u8], fmt: &Format) -> bool {
        fmt.database_from_bytes(record)
            .map_or(self.exclude, |database| {
                let contains = memmem::find(database, self.database.as_bytes()).is_some();
                contains != self.exclude
            })
    }

    fn allows_context(&self, record: &[u8], fmt: &Format) -> bool {
        self.matches(record, fmt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_plain_database_substring() {
        let filter = DatabaseFilter::new("prod");
        let record = b"2026-12-18 12:00:00 UTC [1]: db=production,user=app ERROR:  failure";

        assert!(filter.matches(record, &Format::Plain));
    }

    #[test]
    fn does_not_match_database_text_inside_message() {
        let filter = DatabaseFilter::new("production");
        let record = b"2026-12-18 12:00:00 UTC [1] ERROR:  database=production is unavailable";

        assert!(!filter.matches(record, &Format::Plain));
    }

    #[test]
    fn excluding_filter_skips_matching_database() {
        let filter = DatabaseFilter::new_excluding("prod");
        let production = b"2026-12-18 12:00:00 UTC [1]: db=production,user=app ERROR:  failure";
        let analytics = b"2026-12-18 12:00:00 UTC [1]: db=analytics,user=app ERROR:  failure";
        let unknown = b"2026-12-18 12:00:00 UTC [1] ERROR:  failure";

        assert!(!filter.matches(production, &Format::Plain));
        assert!(filter.matches(analytics, &Format::Plain));
        assert!(filter.matches(unknown, &Format::Plain));
    }
}
