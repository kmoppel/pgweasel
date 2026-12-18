use memchr::memmem;

use crate::{filters::Filter, format::Format};

pub struct UserFilter {
    usernames: Vec<Vec<u8>>,
    exclude: bool,
}

impl UserFilter {
    pub fn new(username: &str) -> Self {
        Self {
            usernames: parse_usernames(username),
            exclude: false,
        }
    }

    pub fn new_excluding(username: &str) -> Self {
        Self {
            usernames: parse_usernames(username),
            exclude: true,
        }
    }
}

fn parse_usernames(username: &str) -> Vec<Vec<u8>> {
    username
        .split(',')
        .map(str::trim)
        .filter(|username| !username.is_empty())
        .map(|username| username.as_bytes().to_vec())
        .collect()
}

impl Filter for UserFilter {
    fn matches(&self, record: &[u8], fmt: &Format) -> bool {
        fmt.username_from_bytes(record)
            .filter(|username| !username.is_empty())
            .map_or(self.exclude, |username| {
                let contains = self
                    .usernames
                    .iter()
                    .any(|needle| memmem::find(username, needle).is_some());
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
    fn matches_any_comma_separated_substring() {
        let filter = UserFilter::new("admin,report");
        let admin = b"2026-12-18 12:00:00 UTC [1]: db=app,user=pg_admin ERROR:  failure";
        let reporter = b"2026-12-18 12:00:00 UTC [1]: db=app,user=reporting ERROR:  failure";
        let app = b"2026-12-18 12:00:00 UTC [1]: db=app,user=application ERROR:  failure";

        assert!(filter.matches(admin, &Format::Plain));
        assert!(filter.matches(reporter, &Format::Plain));
        assert!(!filter.matches(app, &Format::Plain));
    }

    #[test]
    fn excluding_filter_keeps_records_without_username() {
        let filter = UserFilter::new_excluding("admin");
        let admin = b"2026-12-18 12:00:00 UTC [1]: db=app,user=pg_admin ERROR:  failure";
        let app = b"2026-12-18 12:00:00 UTC [1]: db=app,user=application ERROR:  failure";
        let unknown = b"2026-12-18 12:00:00 UTC [1] ERROR:  failure";

        assert!(!filter.matches(admin, &Format::Plain));
        assert!(filter.matches(app, &Format::Plain));
        assert!(filter.matches(unknown, &Format::Plain));
    }
}
