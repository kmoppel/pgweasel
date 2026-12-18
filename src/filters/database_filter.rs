use memchr::memmem;

use crate::{filters::Filter, format::Format};

pub struct DatabaseFilter {
    databases: Vec<Vec<u8>>,
    exclude: bool,
}

impl DatabaseFilter {
    pub fn new(database: &str) -> Self {
        Self {
            databases: parse_databases(database),
            exclude: false,
        }
    }

    pub fn new_excluding(database: &str) -> Self {
        Self {
            databases: parse_databases(database),
            exclude: true,
        }
    }
}

fn parse_databases(database: &str) -> Vec<Vec<u8>> {
    database
        .split(',')
        .map(str::trim)
        .filter(|database| !database.is_empty())
        .map(|database| database.as_bytes().to_vec())
        .collect()
}

impl Filter for DatabaseFilter {
    fn matches(&self, record: &[u8], fmt: &Format) -> bool {
        fmt.database_from_bytes(record)
            .map_or(self.exclude, |database| {
                let contains = self
                    .databases
                    .iter()
                    .any(|needle| memmem::find(database, needle).is_some());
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

    #[test]
    fn matches_any_comma_separated_substring() {
        let filter = DatabaseFilter::new("prod, metrics, ,");
        let production = b"2026-12-18 12:00:00 UTC [1]: db=production,user=app ERROR:  failure";
        let metrics = b"2026-12-18 12:00:00 UTC [1]: db=app_metrics,user=app ERROR:  failure";
        let analytics = b"2026-12-18 12:00:00 UTC [1]: db=analytics,user=app ERROR:  failure";

        assert!(filter.matches(production, &Format::Plain));
        assert!(filter.matches(metrics, &Format::Plain));
        assert!(!filter.matches(analytics, &Format::Plain));
    }
}
