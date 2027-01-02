mod autovacuum;
mod checkpoint_stats;
mod checkpoints;
mod connections;
mod error_frequency;
mod error_histogram;
mod peaks;
mod slow_query_total;
mod slow_stats;
mod stats;
mod temp_files;
mod top_autovacuum;
mod top_checkpoints;
mod top_plans;
mod top_slow_query;

use std::any::Any;

pub use autovacuum::AutovacuumAggregator;
pub use checkpoint_stats::CheckpointStatsAggregator;
pub use checkpoints::CheckpointsAggregator;
use chrono::{DateTime, Local};
pub use connections::ConnectionsAggregator;
pub use error_frequency::ErrorFrequencyAggregator;
pub use error_histogram::ErrorHistogramAggregator;
pub use peaks::PeaksAggregator;
pub use slow_query_total::SlowQueryTotalAggregator;
pub use slow_stats::SlowStatsAggregator;
pub use stats::StatsAggregator;
pub use temp_files::{TempFilesAggregator, TempFilesMode};
pub use top_autovacuum::TopAutovacuum;
pub use top_checkpoints::TopCheckpoints;
pub use top_plans::TopPlans;
pub use top_slow_query::TopSlowQueries;

use crate::{error::Result, format::Format, severity::Severity};

pub trait Aggregator: Send + Sync {
    fn accepts_context_record(&self, _record: &[u8], _fmt: &Format) -> bool {
        false
    }

    fn update(
        &mut self,
        record: &[u8],
        fmt: &Format,
        severity: Severity,
        log_time: DateTime<Local>,
    ) -> Result<()>;
    fn merge_box(&mut self, other: &dyn Aggregator);
    fn print(&mut self);
    fn boxed_clone(&self) -> Box<dyn Aggregator>;
    fn as_any(&self) -> &dyn Any;
}
