use memchr::memmem;

use crate::{filters::Filter, format::Format, severity::Severity};

pub struct CheckpointFilter;

impl CheckpointFilter {
    pub const fn new() -> Self {
        Self
    }
}

impl Filter for CheckpointFilter {
    fn matches(&self, record: &[u8], fmt: &Format) -> bool {
        fmt.exact_severity_from_bytes(record) == Some(Severity::Log)
            && fmt
                .message_from_bytes(record)
                .is_some_and(|message| memmem::find(message, b"checkpoint") == Some(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_only_log_checkpoint_messages() {
        assert!(CheckpointFilter::new().matches(
            b"2027-01-01 20:50:21.768 EET [76931] LOG:  checkpoint starting: wal",
            &Format::Plain,
        ));
        assert!(CheckpointFilter::new().matches(
            b"2027-01-01 20:50:21.768 EET [76931] LOG:  checkpoints are occurring too frequently",
            &Format::Plain,
        ));
        assert!(!CheckpointFilter::new().matches(
            b"2027-01-01 20:50:21.768 EET [76931] HINT:  checkpoint starting: wal",
            &Format::Plain,
        ));
        assert!(!CheckpointFilter::new().matches(
            b"2027-01-01 20:50:21.768 EET [76931] LOG:  unrelated checkpoint message",
            &Format::Plain,
        ));
    }

    #[test]
    fn matches_csv_checkpoint_messages() {
        let record = b"2027-01-01 20:50:21.768 EET,,,76931,,abc,1,\"\",2027-01-01 20:50:21 EET,,0,LOG,00000,\"checkpoint complete: total=10.349 s\"";
        assert!(CheckpointFilter::new().matches(record, &Format::Csv));
    }
}
