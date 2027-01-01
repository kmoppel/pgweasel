mod checkpoint_filter;
mod database_filter;
mod filter_contains;
mod filter_contains_ci;
mod filter_regex_ci;
mod filter_slow;
mod locking_filter;
mod plan_filter;
mod system_filter;
mod temp_file_filter;
mod user_filter;

pub use checkpoint_filter::CheckpointFilter;
pub use database_filter::DatabaseFilter;
pub use filter_contains::FilterContains;
pub use filter_contains_ci::FilterContainsCi;
pub use filter_regex_ci::FilterRegexCi;
pub use filter_slow::FilterSlow;
pub use locking_filter::LockingFilter;
pub use plan_filter::PlanFilter;
pub use system_filter::SystemFilter;
pub use temp_file_filter::{TEMP_FILE_NEEDLE, TempFileFilter};
pub use user_filter::UserFilter;

use crate::format::Format;

pub trait Filter: Sync {
    fn matches(&self, record: &[u8], fmt: &Format) -> bool;

    fn allows_context(&self, _record: &[u8], _fmt: &Format) -> bool {
        true
    }
}
