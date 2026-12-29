use regex::bytes::{Regex, RegexBuilder};

use crate::{error::Result, filters::Filter, format::Format};

#[derive(Clone)]
pub struct FilterRegexCi {
    regex: Regex,
}

impl FilterRegexCi {
    pub fn new(pattern: &str) -> Result<Self> {
        let regex = RegexBuilder::new(pattern)
            .case_insensitive(true)
            .build()
            .map_err(|error| {
                crate::Error::custom(format!("invalid regular expression '{pattern}': {error}"))
            })?;
        Ok(Self { regex })
    }
}

impl Filter for FilterRegexCi {
    fn matches(&self, record: &[u8], _fmt: &Format) -> bool {
        self.regex.is_match(record)
    }
}

#[cfg(test)]
mod tests {
    use super::FilterRegexCi;
    use crate::{filters::Filter, format::Format};

    #[test]
    fn matches_case_insensitively() {
        let filter = FilterRegexCi::new(r"DELETE\s+FROM").unwrap();

        assert!(filter.matches(
            b"duration: 1 ms statement: delete from items",
            &Format::Plain
        ));
        assert!(!filter.matches(
            b"duration: 1 ms statement: SELECT * FROM items",
            &Format::Plain
        ));
    }
}
