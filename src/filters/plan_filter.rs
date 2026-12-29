use memchr::memmem;

use crate::{filters::Filter, format::Format};

pub struct PlanFilter;

impl PlanFilter {
    pub fn new() -> Self {
        Self
    }
}

impl Filter for PlanFilter {
    fn matches(&self, record: &[u8], _fmt: &Format) -> bool {
        record.split(|byte| *byte == b'\n').any(|line| {
            let text = line.trim_ascii_start();
            text.len() < line.len()
                && memmem::find(text, b"Query Text:").is_some_and(|start| start == 0)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_indented_query_text_line() {
        let record = b"2026-12-29 16:38:09.429 EET [1] LOG:  duration: 0.003 ms  plan:\n\
                       \tQuery Text: INSERT INTO example VALUES (1);\n\
                       \tInsert on example  (cost=0.00..0.01 rows=0 width=0)\n";

        assert!(PlanFilter::new().matches(record, &Format::Plain));
    }

    #[test]
    fn requires_query_text_at_start_of_indented_line() {
        assert!(!PlanFilter::new().matches(
            b"2026-12-29 16:38:09.429 EET [1] LOG:  Query Text: select 1",
            &Format::Plain
        ));
        assert!(!PlanFilter::new().matches(
            b"2026-12-29 16:38:09.429 EET [1] LOG:  plan:\n  note: Query Text: select 1\n",
            &Format::Plain
        ));
    }
}
