use std::{any::Any, collections::HashMap};

use chrono::{DateTime, Local};
use memchr::memmem;

use crate::{
    aggregators::Aggregator, error::Result, filters::TEMP_FILE_NEEDLE, format::Format,
    severity::Severity, size::format_size,
};

/// What the `temp` command shows.
#[derive(Clone, Copy, Debug)]
pub enum TempFilesMode {
    /// Chronological list of temp files at least `min_size` bytes large.
    List { min_size: u64 },
    /// Biggest temp files by size.
    Top { limit: usize },
    /// Counts, totals and averages.
    Summary,
}

/// One temp file usage. Parallel query fileset parts are summed into one
/// entry keyed by the fileset directory.
#[derive(Clone, Debug)]
struct TempFileEntry {
    path: String,
    size: u64,
    /// Number of fileset parts; 0 for a simple temp file.
    parts: u64,
    first_seen: DateTime<Local>,
    who: Option<String>,
}

#[derive(Clone, Copy, Debug, Default)]
struct SizeStats {
    count: u64,
    total: u64,
    max: u64,
}

impl SizeStats {
    fn add(&mut self, size: u64) {
        self.count += 1;
        self.total += size;
        self.max = self.max.max(size);
    }

    fn merge(&mut self, other: &SizeStats) {
        self.count += other.count;
        self.total += other.total;
        self.max = self.max.max(other.max);
    }

    fn describe(&self) -> String {
        let avg = self.total.checked_div(self.count).unwrap_or(0);
        format!(
            "count={}, total={}, avg={}, max={}",
            self.count,
            format_size(self.total),
            format_size(avg),
            format_size(self.max)
        )
    }
}

#[derive(Clone, Debug)]
pub struct TempFilesAggregator {
    mode: TempFilesMode,
    /// Simple temp files kept for output (List: above `min_size`, Top: candidates).
    files: Vec<TempFileEntry>,
    /// Stats over all simple temp files.
    file_stats: SizeStats,
    /// Fileset directory -> summed entry. Kept whole until printing, because
    /// parts of one fileset can be spread over several parallel chunks.
    filesets: HashMap<String, TempFileEntry>,
}

impl TempFilesAggregator {
    pub fn new(mode: TempFilesMode) -> Self {
        Self {
            mode,
            files: Vec::new(),
            file_stats: SizeStats::default(),
            filesets: HashMap::new(),
        }
    }

    /// Keeps the Top candidate list bounded.
    fn prune(&mut self) {
        if let TempFilesMode::Top { limit } = self.mode
            && self.files.len() >= limit.max(1) * 2
        {
            sort_by_size_desc(&mut self.files);
            self.files.truncate(limit);
        }
    }

    fn add_fileset_part(
        &mut self,
        key: &[u8],
        size: u64,
        log_time: DateTime<Local>,
        who: Option<String>,
    ) {
        let key = String::from_utf8_lossy(key);
        if let Some(entry) = self.filesets.get_mut(key.as_ref()) {
            entry.size += size;
            entry.parts += 1;
            entry.first_seen = entry.first_seen.min(log_time);
            if entry.who.is_none() {
                entry.who = who;
            }
            return;
        }
        let path = key.into_owned();
        self.filesets.insert(
            path.clone(),
            TempFileEntry {
                path,
                size,
                parts: 1,
                first_seen: log_time,
                who,
            },
        );
    }

    fn print_list(&self, min_size: u64) {
        let mut entries: Vec<&TempFileEntry> = self
            .files
            .iter()
            .chain(self.filesets.values().filter(|e| e.size >= min_size))
            .collect();
        if entries.is_empty() {
            println!("No temporary files found");
            return;
        }
        entries.sort_by(|a, b| {
            a.first_seen
                .cmp(&b.first_seen)
                .then_with(|| a.path.cmp(&b.path))
        });
        for entry in entries {
            println!("{}", format_entry(entry));
        }
    }

    fn print_top(&self, limit: usize) {
        let mut entries: Vec<TempFileEntry> = self
            .files
            .iter()
            .chain(self.filesets.values())
            .cloned()
            .collect();
        if entries.is_empty() {
            println!("No temporary files found");
            return;
        }
        sort_by_size_desc(&mut entries);
        entries.truncate(limit);
        println!("Top {} temporary files by size:\n", entries.len());
        for entry in &entries {
            println!("{}", format_entry(entry));
        }
    }

    fn print_summary(&self) {
        let mut fileset_stats = SizeStats::default();
        let mut fileset_parts = 0;
        for entry in self.filesets.values() {
            fileset_stats.add(entry.size);
            fileset_parts += entry.parts;
        }
        let mut all = self.file_stats;
        all.merge(&fileset_stats);

        println!("Temporary files summary:");
        println!("All:      {}", all.describe());
        println!("Files:    {}", self.file_stats.describe());
        println!(
            "Filesets: {}, parts={fileset_parts}",
            fileset_stats.describe()
        );
    }
}

impl Aggregator for TempFilesAggregator {
    fn update(
        &mut self,
        record: &[u8],
        fmt: &Format,
        _severity: Severity,
        log_time: DateTime<Local>,
    ) -> Result<()> {
        let Some((path, size)) = parse_temp_file(record) else {
            return Ok(());
        };

        if let Some(key) = fileset_key(path) {
            self.add_fileset_part(key, size, log_time, who(record, fmt));
            return Ok(());
        }

        self.file_stats.add(size);
        let keep = match self.mode {
            TempFilesMode::List { min_size } => size >= min_size,
            TempFilesMode::Top { .. } => true,
            TempFilesMode::Summary => false,
        };
        if keep {
            self.files.push(TempFileEntry {
                path: String::from_utf8_lossy(path).into_owned(),
                size,
                parts: 0,
                first_seen: log_time,
                who: who(record, fmt),
            });
            self.prune();
        }
        Ok(())
    }

    fn merge_box(&mut self, other: &dyn Aggregator) {
        let other = other
            .as_any()
            .downcast_ref::<TempFilesAggregator>()
            .expect("Aggregator type mismatch");

        self.files.extend_from_slice(&other.files);
        self.file_stats.merge(&other.file_stats);
        for (key, entry) in &other.filesets {
            if let Some(existing) = self.filesets.get_mut(key) {
                existing.size += entry.size;
                existing.parts += entry.parts;
                existing.first_seen = existing.first_seen.min(entry.first_seen);
                if existing.who.is_none() {
                    existing.who.clone_from(&entry.who);
                }
            } else {
                self.filesets.insert(key.clone(), entry.clone());
            }
        }
        self.prune();
    }

    fn print(&mut self) {
        match self.mode {
            TempFilesMode::List { min_size } => self.print_list(min_size),
            TempFilesMode::Top { limit } => self.print_top(limit),
            TempFilesMode::Summary => self.print_summary(),
        }
    }

    fn boxed_clone(&self) -> Box<dyn Aggregator> {
        Box::new(self.clone())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn sort_by_size_desc(entries: &mut [TempFileEntry]) {
    entries.sort_by(|a, b| {
        b.size
            .cmp(&a.size)
            .then_with(|| a.first_seen.cmp(&b.first_seen))
            .then_with(|| a.path.cmp(&b.path))
    });
}

fn format_entry(entry: &TempFileEntry) -> String {
    let parts = if entry.parts > 0 {
        format!(" ({} parts)", entry.parts)
    } else {
        String::new()
    };
    format!(
        "{}  {:>9}  {}  {}{}",
        entry.first_seen.format("%Y-%m-%d %H:%M:%S%.3f"),
        format_size(entry.size),
        entry.who.as_deref().unwrap_or("-"),
        entry.path,
        parts
    )
}

/// `user@db` from the record prefix, if the prefix has them.
fn who(record: &[u8], fmt: &Format) -> Option<String> {
    let non_empty = |field: Option<&[u8]>| {
        field
            .filter(|value| !value.is_empty())
            .map(|value| String::from_utf8_lossy(value).into_owned())
    };
    match (
        non_empty(fmt.username_from_bytes(record)),
        non_empty(fmt.database_from_bytes(record)),
    ) {
        (Some(user), Some(db)) => Some(format!("{user}@{db}")),
        (Some(user), None) => Some(user),
        (None, Some(db)) => Some(format!("@{db}")),
        (None, None) => None,
    }
}

/// Extracts path and size from a `temporary file: path "...", size N` record.
/// Works for plain logs and csvlog (where quotes are doubled).
fn parse_temp_file(record: &[u8]) -> Option<(&[u8], u64)> {
    let start = memmem::find(record, TEMP_FILE_NEEDLE)? + TEMP_FILE_NEEDLE.len();
    let rest = &record[start..];
    let quotes = rest.iter().take_while(|&&b| b == b'"').count();
    if quotes == 0 {
        return None;
    }
    let rest = &rest[quotes..];
    let end = memchr::memchr(b'"', rest)?;
    let path = &rest[..end];

    let after = &rest[end..];
    let size_start = memmem::find(after, b"size ")? + b"size ".len();
    let digits = after[size_start..]
        .iter()
        .take_while(|b| b.is_ascii_digit())
        .count();
    let size = std::str::from_utf8(&after[size_start..size_start + digits])
        .ok()?
        .parse()
        .ok()?;
    Some((path, size))
}

/// For parallel query filesets returns the fileset directory, e.g.
/// `base/pgsql_tmp/pgsql_tmp245960.0.fileset` for
/// `base/pgsql_tmp/pgsql_tmp245960.0.fileset/o53of64.p0.0`.
/// Also covers `.sharedfileset` used before Postgres 15.
fn fileset_key(path: &[u8]) -> Option<&[u8]> {
    const MARKER: &[u8] = b"fileset/";
    memmem::find(path, MARKER).map(|position| &path[..position + MARKER.len() - 1])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_temp_file_record() {
        let record = b"2026-12-14 20:51:51.554 UTC [245788] postgres@postgres LOG:  temporary file: path \"base/pgsql_tmp/pgsql_tmp245788.9\", size 78744442\n";
        assert_eq!(
            parse_temp_file(record),
            Some((b"base/pgsql_tmp/pgsql_tmp245788.9".as_slice(), 78_744_442))
        );
    }

    #[test]
    fn parses_csv_temp_file_record() {
        let record = b"2026-12-14 20:51:51.554 UTC,\"postgres\",\"postgres\",245788,\"[local]\",abc,1,\"SELECT\",2026-12-14 20:51:40 UTC,3/2,0,LOG,00000,\"temporary file: path \"\"base/pgsql_tmp/pgsql_tmp245788.9\"\", size 78744442\",,,,,,\"select 1\",,,\"psql\",\"client backend\",,0";
        assert_eq!(
            parse_temp_file(record),
            Some((b"base/pgsql_tmp/pgsql_tmp245788.9".as_slice(), 78_744_442))
        );
    }

    #[test]
    fn rejects_non_temp_records() {
        assert_eq!(parse_temp_file(b"LOG:  checkpoint starting: time"), None);
    }

    #[test]
    fn fileset_key_strips_part_name() {
        assert_eq!(
            fileset_key(b"base/pgsql_tmp/pgsql_tmp245960.0.fileset/o53of64.p0.0"),
            Some(b"base/pgsql_tmp/pgsql_tmp245960.0.fileset".as_slice())
        );
        assert_eq!(
            fileset_key(b"base/pgsql_tmp/pgsql_tmp1.0.sharedfileset/i3of8.p0.0"),
            Some(b"base/pgsql_tmp/pgsql_tmp1.0.sharedfileset".as_slice())
        );
        assert_eq!(fileset_key(b"base/pgsql_tmp/pgsql_tmp245788.9"), None);
    }

    fn record(path: &str, size: u64) -> Vec<u8> {
        format!(
            "2026-12-14 20:59:39.419 UTC [1] LOG:  temporary file: path \"{path}\", size {size}"
        )
        .into_bytes()
    }

    #[test]
    fn fileset_parts_are_summed_across_merged_chunks() {
        let time = Local::now();
        let mut first = TempFilesAggregator::new(TempFilesMode::Summary);
        let mut second = first.clone();
        first
            .update(
                &record("t/p1.0.fileset/a", 100),
                &Format::Plain,
                Severity::Log,
                time,
            )
            .unwrap();
        second
            .update(
                &record("t/p1.0.fileset/b", 50),
                &Format::Plain,
                Severity::Log,
                time,
            )
            .unwrap();
        second
            .update(&record("t/p2.0", 10), &Format::Plain, Severity::Log, time)
            .unwrap();

        first.merge_box(&second);

        let fileset = &first.filesets["t/p1.0.fileset"];
        assert_eq!(fileset.size, 150);
        assert_eq!(fileset.parts, 2);
        assert_eq!(first.file_stats.count, 1);
        assert_eq!(first.file_stats.total, 10);
    }

    #[test]
    fn top_mode_keeps_candidate_list_bounded() {
        let time = Local::now();
        let mut aggregator = TempFilesAggregator::new(TempFilesMode::Top { limit: 2 });
        for size in 1..=10 {
            aggregator
                .update(
                    &record(&format!("t/p{size}.0"), size),
                    &Format::Plain,
                    Severity::Log,
                    time,
                )
                .unwrap();
        }
        assert!(aggregator.files.len() < 4);
        sort_by_size_desc(&mut aggregator.files);
        assert_eq!(aggregator.files[0].size, 10);
        assert_eq!(aggregator.files[1].size, 9);
        assert_eq!(aggregator.file_stats.count, 10);
    }
}
