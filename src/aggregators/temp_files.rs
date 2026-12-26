use std::{
    any::Any,
    collections::{HashMap, HashSet},
};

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
    /// Query that created the temp file, if the log has it.
    query: Option<String>,
}

/// Backend PID; `None` when the log line prefix has no PID.
type Pid = Option<u32>;

/// What a pending temp file record turns into once its `STATEMENT` is known.
#[derive(Clone, Debug)]
enum PendingTarget {
    /// Simple temp file, added to `files` when completed.
    File(TempFileEntry),
    /// Fileset part; the fileset entry is already in `filesets`.
    Fileset(String),
}

/// Temp file record (plain log) waiting for the `STATEMENT` record that
/// Postgres writes right after it, as part of the same message: same PID and
/// same timestamp.
#[derive(Clone, Debug)]
struct Pending {
    log_time: DateTime<Local>,
    target: PendingTarget,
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
    /// Plain logs: temp file records whose `STATEMENT` has not been seen yet.
    /// Can be completed by the next parallel chunk in `merge_box`.
    pending: HashMap<Pid, Pending>,
    /// Plain logs: `STATEMENT` records that were the first record of their PID
    /// in this chunk. They may complete a pending entry of the previous chunk.
    leading: HashMap<Pid, (DateTime<Local>, String)>,
    /// PIDs that had a temp file or `STATEMENT` record in this chunk.
    seen: HashSet<Pid>,
}

impl TempFilesAggregator {
    pub fn new(mode: TempFilesMode) -> Self {
        Self {
            mode,
            files: Vec::new(),
            file_stats: SizeStats::default(),
            filesets: HashMap::new(),
            pending: HashMap::new(),
            leading: HashMap::new(),
            seen: HashSet::new(),
        }
    }

    /// Queries are not shown in summary mode, so there is nothing to pair.
    fn pairs_statements(&self) -> bool {
        !matches!(self.mode, TempFilesMode::Summary)
    }

    fn add_temp_file(
        &mut self,
        record: &[u8],
        fmt: &Format,
        path: &[u8],
        size: u64,
        log_time: DateTime<Local>,
    ) {
        // csvlog has the query in the same record; plain logs pair it later
        let pairing = self.pairs_statements() && matches!(fmt, Format::Plain);
        let pid = if pairing {
            let pid = fmt.pid_from_bytes(record);
            self.seen.insert(pid);
            // A new temp file record of the same backend: the previous one
            // got no STATEMENT
            if let Some(previous) = self.pending.remove(&pid) {
                self.complete(previous.target, None);
            }
            pid
        } else {
            None
        };
        let query = fmt
            .query_from_bytes(record)
            .map(|query| query_text(query, true));

        if let Some(key) = fileset_key(path) {
            let key = String::from_utf8_lossy(key).into_owned();
            self.add_fileset_part(&key, size, log_time, who(record, fmt), query);
            if pairing {
                self.pending.insert(
                    pid,
                    Pending {
                        log_time,
                        target: PendingTarget::Fileset(key),
                    },
                );
            }
            return;
        }

        self.file_stats.add(size);
        let keep = match self.mode {
            TempFilesMode::List { min_size } => size >= min_size,
            TempFilesMode::Top { .. } => true,
            TempFilesMode::Summary => false,
        };
        if !keep {
            return;
        }
        let entry = TempFileEntry {
            path: String::from_utf8_lossy(path).into_owned(),
            size,
            parts: 0,
            first_seen: log_time,
            who: who(record, fmt),
            query,
        };
        if pairing {
            self.pending.insert(
                pid,
                Pending {
                    log_time,
                    target: PendingTarget::File(entry),
                },
            );
        } else {
            self.files.push(entry);
            self.prune();
        }
    }

    fn add_statement(
        &mut self,
        record: &[u8],
        fmt: &Format,
        query: &[u8],
        log_time: DateTime<Local>,
    ) {
        let pid = fmt.pid_from_bytes(record);
        let first_of_pid = self.seen.insert(pid);
        match self.pending.remove(&pid) {
            Some(pending) => {
                let query = (pending.log_time == log_time).then(|| query_text(query, false));
                self.complete(pending.target, query);
            }
            None if first_of_pid => {
                self.leading
                    .insert(pid, (log_time, query_text(query, false)));
            }
            None => {}
        }
    }

    /// Stores a pending temp file record, with the query if one was found.
    fn complete(&mut self, target: PendingTarget, query: Option<String>) {
        match target {
            PendingTarget::File(mut entry) => {
                if query.is_some() {
                    entry.query = query;
                }
                self.files.push(entry);
                self.prune();
            }
            PendingTarget::Fileset(key) => {
                if let Some(entry) = self.filesets.get_mut(&key)
                    && entry.query.is_none()
                {
                    entry.query = query;
                }
            }
        }
    }

    /// Stores all pending records without a query. Called before printing,
    /// when no more `STATEMENT` records can follow.
    fn flush_pending(&mut self) {
        let pending: Vec<Pending> = self.pending.drain().map(|(_, pending)| pending).collect();
        for pending in pending {
            self.complete(pending.target, None);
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
        key: &str,
        size: u64,
        log_time: DateTime<Local>,
        who: Option<String>,
        query: Option<String>,
    ) {
        if let Some(entry) = self.filesets.get_mut(key) {
            entry.size += size;
            entry.parts += 1;
            entry.first_seen = entry.first_seen.min(log_time);
            if entry.who.is_none() {
                entry.who = who;
            }
            if entry.query.is_none() {
                entry.query = query;
            }
            return;
        }
        self.filesets.insert(
            key.to_owned(),
            TempFileEntry {
                path: key.to_owned(),
                size,
                parts: 1,
                first_seen: log_time,
                who,
                query,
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
        if let Some((path, size)) = parse_temp_file(record) {
            self.add_temp_file(record, fmt, path, size, log_time);
        } else if self.pairs_statements()
            && let Some(query) = fmt.statement_from_bytes(record)
        {
            self.add_statement(record, fmt, query, log_time);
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
                if existing.query.is_none() {
                    existing.query.clone_from(&entry.query);
                }
            } else {
                self.filesets.insert(key.clone(), entry.clone());
            }
        }

        // Chunks are merged in file order, so `other` continues right after
        // `self`. Its leading STATEMENT records may complete our pending ones.
        for (pid, (log_time, query)) in &other.leading {
            if let Some(pending) = self.pending.remove(pid) {
                let query = (pending.log_time == *log_time).then(|| query.clone());
                self.complete(pending.target, query);
            }
        }
        // Any other record of the same backend in `other` means the
        // STATEMENT can no longer follow.
        let finished: Vec<Pid> = self
            .pending
            .keys()
            .filter(|pid| other.seen.contains(pid))
            .copied()
            .collect();
        for pid in finished {
            if let Some(pending) = self.pending.remove(&pid) {
                self.complete(pending.target, None);
            }
        }
        for (pid, pending) in &other.pending {
            self.pending.insert(*pid, pending.clone());
        }
        self.prune();
    }

    fn print(&mut self) {
        self.flush_pending();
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
    let query = entry
        .query
        .as_deref()
        .map_or_else(String::new, |query| format!("  {query}"));
    format!(
        "{}  {:>9}  {}  {}{}{}",
        entry.first_seen.format("%Y-%m-%d %H:%M:%S%.3f"),
        format_size(entry.size),
        entry.who.as_deref().unwrap_or("-"),
        entry.path,
        parts,
        query
    )
}

/// Query text on one line: whitespace runs (including newlines of multi-line
/// queries) become a single space. csvlog doubles the quotes inside a field.
fn query_text(raw: &[u8], csv: bool) -> String {
    let text = String::from_utf8_lossy(raw);
    let text = if csv {
        std::borrow::Cow::Owned(text.replace("\"\"", "\""))
    } else {
        text
    };
    text.split_whitespace().collect::<Vec<_>>().join(" ")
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
        // The last record waits for a STATEMENT that never comes
        assert_eq!(aggregator.pending.len(), 1);
        aggregator.flush_pending();
        sort_by_size_desc(&mut aggregator.files);
        assert_eq!(aggregator.files[0].size, 10);
        assert_eq!(aggregator.files[1].size, 9);
        assert_eq!(aggregator.file_stats.count, 10);
    }

    /// Printed list lines, after flushing pending entries.
    fn list_lines(aggregator: &mut TempFilesAggregator) -> Vec<String> {
        aggregator.flush_pending();
        let mut entries: Vec<&TempFileEntry> = aggregator
            .files
            .iter()
            .chain(aggregator.filesets.values())
            .collect();
        entries.sort_by(|a, b| {
            a.first_seen
                .cmp(&b.first_seen)
                .then_with(|| a.path.cmp(&b.path))
        });
        entries.into_iter().map(format_entry).collect()
    }

    /// Feeds each chunk of records into its own aggregator and merges them in
    /// order, like `process_parallel` does.
    fn run_chunks(mode: TempFilesMode, fmt: &Format, chunks: &[&[Timed]]) -> Vec<String> {
        let template = TempFilesAggregator::new(mode);
        let mut merged = template.clone();
        for chunk in chunks {
            let mut part = template.clone();
            for (record, time) in *chunk {
                part.update(record.as_bytes(), fmt, Severity::Log, *time)
                    .unwrap();
            }
            merged.merge_box(&part);
        }
        list_lines(&mut merged)
    }

    /// Record with its parsed log time.
    type Timed<'a> = (&'a str, DateTime<Local>);

    fn timed<'a>(records: &[&'a str]) -> Vec<Timed<'a>> {
        records
            .iter()
            .map(|record| {
                let time = crate::util::parse_log_time_prefix(record).unwrap().instant;
                (*record, time)
            })
            .collect()
    }

    fn run(records: &[&str]) -> Vec<String> {
        run_chunks(
            TempFilesMode::List { min_size: 0 },
            &Format::Plain,
            &[&timed(records)],
        )
    }

    const INTERLEAVED: &[&str] = &[
        "2026-12-14 20:00:00.100 UTC [100] a@db LOG:  temporary file: path \"t/p100.0\", size 5000000",
        "2026-12-14 20:00:00.200 UTC [200] b@db LOG:  temporary file: path \"t/p200.0\", size 9000000",
        "2026-12-14 20:00:00.200 UTC [200] b@db STATEMENT:  select big",
        "2026-12-14 20:00:00.100 UTC [100] a@db STATEMENT:  select\n\t small",
    ];

    #[test]
    fn statements_are_paired_by_pid() {
        let lines = run(INTERLEAVED);
        assert_eq!(lines.len(), 2);
        assert!(
            lines[0].ends_with("a@db  t/p100.0  select small"),
            "{}",
            lines[0]
        );
        assert!(
            lines[1].ends_with("b@db  t/p200.0  select big"),
            "{}",
            lines[1]
        );
    }

    #[test]
    fn temp_file_without_statement_gets_no_query() {
        let lines = run(&[
            "2026-12-14 20:00:00.100 UTC [100] a@db LOG:  temporary file: path \"t/p100.0\", size 1",
            "2026-12-14 20:00:00.300 UTC [100] a@db LOG:  temporary file: path \"t/p100.1\", size 2",
            "2026-12-14 20:00:00.300 UTC [100] a@db STATEMENT:  select second",
            "2026-12-14 20:00:01.000 UTC [300] a@db LOG:  temporary file: path \"t/p300.0\", size 3",
            // An ERROR record of the same backend is filtered out; its
            // STATEMENT must not be taken for the temp file's query
            "2026-12-14 20:00:05.000 UTC [300] a@db STATEMENT:  select broken",
        ]);
        assert_eq!(lines.len(), 3);
        assert!(lines[0].ends_with("t/p100.0"), "{}", lines[0]);
        assert!(
            lines[1].ends_with("t/p100.1  select second"),
            "{}",
            lines[1]
        );
        assert!(lines[2].ends_with("t/p300.0"), "{}", lines[2]);
    }

    #[test]
    fn statement_is_attached_to_fileset() {
        let lines = run(&[
            "2026-12-14 20:00:00.100 UTC [101] LOG:  temporary file: path \"t/p1.0.fileset/o1of2.p0.0\", size 10",
            "2026-12-14 20:00:00.100 UTC [100] a@db LOG:  temporary file: path \"t/p1.0.fileset/o2of2.p0.0\", size 20",
            "2026-12-14 20:00:00.100 UTC [100] a@db STATEMENT:  select parallel",
        ]);
        assert_eq!(lines.len(), 1);
        assert!(
            lines[0].ends_with("t/p1.0.fileset (2 parts)  select parallel"),
            "{}",
            lines[0]
        );
    }

    #[test]
    fn statement_in_next_chunk_completes_pending_entry() {
        let records = timed(INTERLEAVED);
        let (first, second) = records.split_at(2);
        assert_eq!(
            run_chunks(
                TempFilesMode::List { min_size: 0 },
                &Format::Plain,
                &[first, second]
            ),
            run(INTERLEAVED)
        );
    }

    #[test]
    fn every_chunk_split_matches_single_chunk() {
        let log = std::fs::read_to_string("tests/files/temp_files.log").unwrap();
        // All simple temp files plus a few fileset parts keep the test fast
        let mut lines: Vec<&str> = log.lines().take(70).collect();
        lines.extend_from_slice(INTERLEAVED);
        let records = timed(&lines);

        for mode in [
            TempFilesMode::List { min_size: 0 },
            TempFilesMode::Top { limit: 3 },
        ] {
            let expected = run_chunks(mode, &Format::Plain, &[&records]);
            if matches!(mode, TempFilesMode::List { .. }) {
                assert_eq!(
                    expected
                        .iter()
                        .filter(|line| line.contains("select"))
                        .count(),
                    24
                );
            }
            for first in 1..records.len() {
                // Two chunks, and three with a one-record middle chunk
                for second in [first + 1, records.len()] {
                    let second = second.min(records.len());
                    let chunks = [
                        &records[..first],
                        &records[first..second],
                        &records[second..],
                    ];
                    let mut actual = run_chunks(mode, &Format::Plain, &chunks);
                    let mut expected = expected.clone();
                    if let TempFilesMode::Top { limit } = mode {
                        actual = top_lines(actual, limit);
                        expected = top_lines(expected, limit);
                    }
                    assert_eq!(actual, expected, "split at {first}/{second}");
                }
            }
        }
    }

    /// The biggest `limit` lines; Top keeps a bounded candidate list whose
    /// size depends on chunking, so only the head is comparable.
    fn top_lines(lines: Vec<String>, limit: usize) -> Vec<String> {
        let mut entries: Vec<(u64, String)> = lines
            .into_iter()
            .map(|line| (parse_size_column(&line), line))
            .collect();
        entries.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        entries
            .into_iter()
            .take(limit)
            .map(|(_, line)| line)
            .collect()
    }

    fn parse_size_column(line: &str) -> u64 {
        let mut fields = line.split_whitespace().skip(2);
        let value: f64 = fields.next().unwrap().parse().unwrap();
        let unit = match fields.next().unwrap() {
            "kB" => 1e3,
            "MB" => 1e6,
            "GB" => 1e9,
            _ => 1.0,
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let size = (value * unit) as u64;
        size
    }

    #[test]
    fn csv_query_is_taken_from_the_record() {
        let record = "2026-12-14 20:51:51.554 UTC,\"krl\",\"appdb\",245788,\"[local]\",abc,1,\"SELECT\",2026-12-14 20:51:40 UTC,3/2,0,LOG,00000,\"temporary file: path \"\"base/pgsql_tmp/pgsql_tmp245788.9\"\", size 78744442\",,,,,,\"select \"\"a b\"\"\nfrom t\",,,\"psql\",\"client backend\",,0";
        let lines = run_chunks(
            TempFilesMode::List { min_size: 0 },
            &Format::Csv,
            &[&timed(&[record])],
        );
        assert_eq!(lines.len(), 1);
        assert!(
            lines[0]
                .ends_with("krl@appdb  base/pgsql_tmp/pgsql_tmp245788.9  select \"a b\" from t"),
            "{}",
            lines[0]
        );
    }

    #[test]
    fn summary_mode_does_not_track_statements() {
        let mut aggregator = TempFilesAggregator::new(TempFilesMode::Summary);
        for (record, time) in timed(INTERLEAVED) {
            aggregator
                .update(record.as_bytes(), &Format::Plain, Severity::Log, time)
                .unwrap();
        }
        assert!(aggregator.pending.is_empty());
        assert!(aggregator.leading.is_empty());
        assert_eq!(aggregator.file_stats.count, 2);
    }
}
