use std::{
    fs::File,
    io::{BufRead, BufReader, Read},
    path::Path,
    time::Instant,
};

use chrono::{DateTime, Local};
use flate2::read::MultiGzDecoder;
use log::debug;
use memmap2::MmapOptions;
use zip::ZipArchive;

use crate::Severity;
use crate::aggregators::Aggregator;
use crate::convert_args::ConvertedArgs;
use crate::filters::{Filter, FilterContains};
use crate::format::Format;
use crate::util::{TimeBound, parse_log_time_prefix};
use rayon::prelude::*;

use crate::Result;

pub fn output_results(
    converted_args: &ConvertedArgs,
    min_severity: Severity,
    aggregators: &mut Vec<Box<dyn Aggregator>>,
    filters: &Vec<Box<dyn Filter>>,
) -> Result<()> {
    let min_severity_num: i32 = min_severity.into();
    // Empty copies taken before any file is read. Parallel chunks start from
    // these, so totals already gathered from earlier files are not merged again.
    let templates: Vec<Box<dyn Aggregator>> = aggregators.iter().map(|a| a.boxed_clone()).collect();

    for path in &converted_args.file_list {
        if converted_args.verbose {
            debug!("Processing file: {}", path.display());
        }

        let timing = Instant::now();
        let extension = path.extension().and_then(|ext| ext.to_str());

        if extension.is_some_and(|ext| ext.eq_ignore_ascii_case("gz")) {
            process_gzip(path, converted_args, min_severity_num, aggregators, filters)?;
        } else if extension.is_some_and(|ext| ext.eq_ignore_ascii_case("zip")) {
            process_zip(path, converted_args, min_severity_num, aggregators, filters)?;
        } else {
            process_mapped_file(
                path,
                converted_args,
                min_severity_num,
                aggregators,
                &templates,
                filters,
            )?;
        }

        debug!(
            "Finished processing {} in: {:?}",
            path.display(),
            timing.elapsed()
        );
    }
    for aggregator in &mut *aggregators {
        aggregator.print();
    }
    Ok(())
}

fn process_mapped_file(
    path: &Path,
    args: &ConvertedArgs,
    min_severity: i32,
    aggregators: &mut Vec<Box<dyn Aggregator>>,
    templates: &[Box<dyn Aggregator>],
    custom_filters: &Vec<Box<dyn Filter>>,
) -> Result<()> {
    let timing = Instant::now();
    let file = File::open(path)?;
    let mmap = unsafe { MmapOptions::new().map(&file)? };
    let bytes: &[u8] = &mmap;
    let filter_container =
        create_filter_container(&path.to_string_lossy(), args, min_severity, custom_filters);

    debug!("File did read in: {:?}", timing.elapsed());

    if args.before_context > 0 || args.after_context > 0 {
        process_with_context(
            bytes,
            &filter_container,
            aggregators,
            args.before_context,
            args.after_context,
        )
    } else {
        process_parallel(
            bytes,
            &filter_container,
            aggregators,
            templates,
            args.print_details,
        )
    }
}

fn process_gzip(
    path: &Path,
    args: &ConvertedArgs,
    min_severity: i32,
    aggregators: &mut Vec<Box<dyn Aggregator>>,
    custom_filters: &Vec<Box<dyn Filter>>,
) -> Result<()> {
    let file = File::open(path)?;
    let decoder = MultiGzDecoder::new(BufReader::new(file));
    let uncompressed_name = path
        .file_stem()
        .map_or_else(|| path.to_string_lossy(), |stem| stem.to_string_lossy());
    let filter_container =
        create_filter_container(&uncompressed_name, args, min_severity, custom_filters);
    process_stream(decoder, &filter_container, aggregators, args)
}

fn process_zip(
    path: &Path,
    args: &ConvertedArgs,
    min_severity: i32,
    aggregators: &mut Vec<Box<dyn Aggregator>>,
    custom_filters: &Vec<Box<dyn Filter>>,
) -> Result<()> {
    let file = File::open(path)?;
    let mut archive = ZipArchive::new(file)?;

    for index in 0..archive.len() {
        let entry = archive.by_index(index)?;
        if entry.is_dir() {
            continue;
        }

        let entry_name = entry.name().to_owned();
        if args.verbose {
            debug!("Processing ZIP member: {entry_name}");
        }
        let filter_container =
            create_filter_container(&entry_name, args, min_severity, custom_filters);
        process_stream(entry, &filter_container, aggregators, args)?;
    }

    Ok(())
}

fn create_filter_container<'a>(
    file_name: &str,
    args: &ConvertedArgs,
    min_severity: i32,
    custom_filters: &'a Vec<Box<dyn Filter + 'a>>,
) -> FilterContainer<'a> {
    let mut filters: Vec<Box<dyn Filter>> = Vec::new();
    if let Some(mask) = &args.mask {
        filters.push(Box::new(FilterContains::new(mask.clone())));
    }

    FilterContainer {
        filters,
        custom_filters,
        min_severity,
        begin: args.begin,
        end: args.end,
        format: Format::from_file_extension(file_name),
    }
}

fn process_stream<R: Read>(
    reader: R,
    filters: &FilterContainer,
    aggregators: &mut Vec<Box<dyn Aggregator>>,
    args: &ConvertedArgs,
) -> Result<()> {
    let mut reader = BufReader::new(reader);
    let mut line = Vec::new();
    let mut record = Vec::new();
    let mut before_buf: std::collections::VecDeque<Vec<u8>> = std::collections::VecDeque::new();
    let mut after_remaining = 0;

    loop {
        line.clear();
        let bytes_read = reader.read_until(b'\n', &mut line)?;
        if bytes_read > 0 && is_record_start(&line) && !record.is_empty() {
            process_stream_record(
                &record,
                filters,
                aggregators,
                args,
                &mut before_buf,
                &mut after_remaining,
            )?;
            record.clear();
        }

        if bytes_read == 0 {
            break;
        }
        record.extend_from_slice(&line);
    }

    if !record.is_empty() {
        process_stream_record(
            &record,
            filters,
            aggregators,
            args,
            &mut before_buf,
            &mut after_remaining,
        )?;
    }
    Ok(())
}

fn process_stream_record(
    record: &[u8],
    filters: &FilterContainer,
    aggregators: &mut Vec<Box<dyn Aggregator>>,
    args: &ConvertedArgs,
    before_buf: &mut std::collections::VecDeque<Vec<u8>>,
    after_remaining: &mut usize,
) -> Result<()> {
    let with_context = args.before_context > 0 || args.after_context > 0;
    if !with_context {
        let mut printed = Vec::new();
        filter_record(
            record,
            filters,
            aggregators,
            args.print_details,
            &mut printed,
        )?;
        for record in printed {
            println!("{}", String::from_utf8_lossy(record));
        }
        return Ok(());
    }

    if !filters.allows_context(record) {
        return Ok(());
    }

    if let Some(matched) = record_passes(record, filters, aggregators) {
        if matched.meets_min_severity {
            for previous in before_buf.drain(..) {
                print!("{}", String::from_utf8_lossy(&previous));
            }
            print!("{}", String::from_utf8_lossy(record));
            aggragate_record(
                aggregators,
                record,
                &filters.format,
                matched.severity,
                matched.log_time,
                true,
            )?;
            *after_remaining = args.after_context;
        } else {
            aggragate_record(
                aggregators,
                record,
                &filters.format,
                matched.severity,
                matched.log_time,
                false,
            )?;
            if *after_remaining > 0 {
                print!("{}", String::from_utf8_lossy(record));
                *after_remaining -= 1;
            }
        }
    } else if *after_remaining > 0 {
        print!("{}", String::from_utf8_lossy(record));
        *after_remaining -= 1;
    } else if args.before_context > 0 {
        before_buf.push_back(record.to_vec());
        while before_buf.len() > args.before_context {
            before_buf.pop_front();
        }
    }
    Ok(())
}

/// Splits the file into per-thread byte ranges, snapping each chunk boundary
/// forward to the start of the next log record so records are never split.
fn compute_ranges(bytes: &[u8]) -> Vec<std::ops::Range<usize>> {
    let num_threads = rayon::current_num_threads();
    compute_ranges_with_chunk_size(bytes, (bytes.len() / num_threads).max(1))
}

fn compute_ranges_with_chunk_size(bytes: &[u8], chunk_size: usize) -> Vec<std::ops::Range<usize>> {
    let mut ranges = Vec::new();
    let mut start = 0;

    while start < bytes.len() {
        let candidate = (start + chunk_size).min(bytes.len());
        let end = if candidate == bytes.len() {
            bytes.len()
        } else {
            next_record_boundary(bytes, candidate)
        };

        ranges.push(start..end);
        start = if end == bytes.len() { end } else { end + 1 };
    }

    ranges
}

fn next_record_boundary(bytes: &[u8], from: usize) -> usize {
    let mut search_from = from;

    while let Some(offset) = memchr::memchr(b'\n', &bytes[search_from..]) {
        let newline = search_from + offset;
        let line_start = newline + 1;
        if line_start == bytes.len() {
            return bytes.len();
        }

        let line_end = memchr::memchr(b'\n', &bytes[line_start..])
            .map_or(bytes.len(), |offset| line_start + offset);
        if is_record_start(&bytes[line_start..line_end]) {
            return newline;
        }
        search_from = line_end;
    }

    bytes.len()
}

/// Single-threaded path used when `-A`/`-B`/`-C` context lines are requested:
/// prints each matching record together with the surrounding context lines.
fn process_with_context(
    bytes: &[u8],
    filter_container: &FilterContainer,
    aggregators: &mut Vec<Box<dyn Aggregator>>,
    before_n: usize,
    after_n: usize,
) -> Result<()> {
    let records = collect_records(bytes);
    let mut before_buf: std::collections::VecDeque<&[u8]> = std::collections::VecDeque::new();
    let mut after_remaining: usize = 0;

    for record in records {
        if !filter_container.allows_context(record) {
            continue;
        }

        if let Some(matched) = record_passes(record, filter_container, aggregators) {
            if matched.meets_min_severity {
                for prev in &before_buf {
                    print!("{}", String::from_utf8_lossy(prev));
                }
                before_buf.clear();
                print!("{}", String::from_utf8_lossy(record));
                aggragate_record(
                    aggregators,
                    record,
                    &filter_container.format,
                    matched.severity,
                    matched.log_time,
                    true,
                )?;
                after_remaining = after_n;
            } else {
                aggragate_record(
                    aggregators,
                    record,
                    &filter_container.format,
                    matched.severity,
                    matched.log_time,
                    false,
                )?;
                if after_remaining > 0 {
                    print!("{}", String::from_utf8_lossy(record));
                    after_remaining -= 1;
                }
            }
        } else if after_remaining > 0 {
            print!("{}", String::from_utf8_lossy(record));
            after_remaining -= 1;
        } else {
            before_buf.push_back(record);
            while before_buf.len() > before_n {
                before_buf.pop_front();
            }
        }
    }
    Ok(())
}

/// Default path: processes each byte range in parallel with a per-range clone
/// of the empty `templates`, then merges the partial results back into
/// `aggregators`.
fn process_parallel(
    bytes: &[u8],
    filter_container: &FilterContainer,
    aggregators: &mut [Box<dyn Aggregator>],
    templates: &[Box<dyn Aggregator>],
    print_details: bool,
) -> Result<()> {
    type Partial<'a> = (Vec<Box<dyn Aggregator>>, Vec<&'a [u8]>);

    let timing = Instant::now();
    let ranges = compute_ranges(bytes);

    let partials: Result<Vec<Partial<'_>>> = ranges
        .par_iter()
        .map(|range| -> Result<Partial<'_>> {
            let mut local_aggregators: Vec<Box<dyn Aggregator>> =
                templates.iter().map(|a| a.boxed_clone()).collect();
            let mut printed = Vec::new();

            let slice = &bytes[range.clone()];

            let mut record_start = 0;
            let mut offset = 0;

            for line in slice.split(|&b| b == b'\n') {
                let line_len = line.len() + 1; // include '\n'

                if is_record_start(line) && offset != 0 {
                    let record = &slice[record_start..offset];
                    filter_record(
                        record,
                        filter_container,
                        &mut local_aggregators,
                        print_details,
                        &mut printed,
                    )?;
                    record_start = offset;
                }

                offset += line_len;
            }

            // last record in chunk
            if record_start < slice.len() {
                filter_record(
                    &slice[record_start..slice.len()],
                    filter_container,
                    &mut local_aggregators,
                    print_details,
                    &mut printed,
                )?;
            }
            Ok((local_aggregators, printed))
        })
        .collect();

    debug!("Finished output in: {:?}", timing.elapsed());
    let partials = partials?;
    for (partial_aggregators, partial_printed) in partials {
        for (i, aggregator) in partial_aggregators.into_iter().enumerate() {
            aggregators[i].merge_box(aggregator.as_ref());
        }
        if print_details {
            for record in partial_printed {
                println!("{}", String::from_utf8_lossy(record));
            }
        }
    }
    debug!("Finished aggregating in: {:?}", timing.elapsed());
    Ok(())
}

struct FilterContainer<'a> {
    custom_filters: &'a Vec<Box<dyn Filter + 'a>>,
    filters: Vec<Box<dyn Filter>>,
    min_severity: i32,
    begin: Option<TimeBound>,
    end: Option<TimeBound>,
    format: Format,
}

impl FilterContainer<'_> {
    fn allows_context(&self, record: &[u8]) -> bool {
        self.filters
            .iter()
            .chain(self.custom_filters)
            .all(|filter| filter.allows_context(record, &self.format))
    }
}

#[inline]
fn filter_record<'a>(
    record: &'a [u8],
    filters: &FilterContainer,
    local_aggregators: &mut Vec<Box<dyn Aggregator>>,
    print: bool,
    printed: &mut Vec<&'a [u8]>,
) -> Result<()> {
    for filter in &filters.filters {
        if !filter.matches(record, &filters.format) {
            return Ok(());
        }
    }

    // Next code is not written as filters to avoid multiple string parsing and degradation of performance
    // Log files may contain non-UTF-8 bytes (e.g. Latin-1 query text), so the
    // conversion must be checked. `from_utf8_lossy` borrows for valid input.
    let text = String::from_utf8_lossy(record);
    let severity = filters.format.severity_from_string(&text);
    let level: i32 = severity.into();
    let meets_min_severity = level >= filters.min_severity;
    if !meets_min_severity
        && !local_aggregators
            .iter()
            .any(|aggregator| aggregator.accepts_context_record(record, &filters.format))
    {
        return Ok(());
    }

    let log_time = parse_log_time_prefix(&text)?;
    if filters.begin.is_some_and(|b| b.is_after(&log_time)) {
        return Ok(());
    }
    if filters.end.is_some_and(|e| e.is_before(&log_time)) {
        return Ok(());
    }

    for custom_filter in filters.custom_filters {
        if !custom_filter.matches(record, &filters.format) {
            return Ok(());
        }
    }

    aggragate_record(
        local_aggregators,
        record,
        &filters.format,
        severity,
        log_time.instant,
        meets_min_severity,
    )?;

    if print && meets_min_severity {
        printed.push(record);
    }
    Ok(())
}

#[inline]
fn aggragate_record(
    local_aggregators: &mut Vec<Box<dyn Aggregator>>,
    record: &[u8],
    fmt: &Format,
    severity: Severity,
    log_time: DateTime<Local>,
    meets_min_severity: bool,
) -> Result<()> {
    for aggregator in local_aggregators.iter_mut() {
        if meets_min_severity || aggregator.accepts_context_record(record, fmt) {
            aggregator.update(record, fmt, severity, log_time)?;
        }
    }
    Ok(())
}

fn collect_records(bytes: &[u8]) -> Vec<&[u8]> {
    let mut records = Vec::new();
    let mut record_start = 0usize;
    let mut offset = 0usize;

    for line in bytes.split(|&b| b == b'\n') {
        let line_len = line.len() + 1;
        if is_record_start(line) && offset != 0 {
            records.push(&bytes[record_start..offset]);
            record_start = offset;
        }
        offset += line_len;
    }
    if record_start < bytes.len() {
        records.push(&bytes[record_start..]);
    }
    records
}

struct MatchedRecord {
    severity: Severity,
    log_time: DateTime<Local>,
    meets_min_severity: bool,
}

fn record_passes(
    record: &[u8],
    filter_container: &FilterContainer<'_>,
    aggregators: &[Box<dyn Aggregator>],
) -> Option<MatchedRecord> {
    for filter in &filter_container.filters {
        if !filter.matches(record, &filter_container.format) {
            return None;
        }
    }
    // Log files may contain non-UTF-8 bytes (e.g. Latin-1 query text), so the
    // conversion must be checked. `from_utf8_lossy` borrows for valid input.
    let text = String::from_utf8_lossy(record);
    let severity = filter_container.format.severity_from_string(&text);
    let meets_min_severity = i32::from(severity) >= filter_container.min_severity;
    if !meets_min_severity
        && !aggregators
            .iter()
            .any(|aggregator| aggregator.accepts_context_record(record, &filter_container.format))
    {
        return None;
    }
    let log_time = parse_log_time_prefix(&text).ok()?;
    if filter_container
        .begin
        .is_some_and(|b| b.is_after(&log_time))
    {
        return None;
    }
    if filter_container.end.is_some_and(|e| e.is_before(&log_time)) {
        return None;
    }
    for custom_filter in filter_container.custom_filters {
        if !custom_filter.matches(record, &filter_container.format) {
            return None;
        }
    }
    Some(MatchedRecord {
        severity,
        log_time: log_time.instant,
        meets_min_severity,
    })
}

#[inline]
fn is_record_start(record: &[u8]) -> bool {
    record.len() >= 23
        && record[4] == b'-'
        && record[7] == b'-'
        && record[10] == b' '
        && record[13] == b':'
        && record[16] == b':'
        && (record[19] == b'.' || record[19] == b' ')
}

#[cfg(test)]
mod test {

    use super::*;

    #[test]
    fn test_record_start() {
        let line = b"2025-05-21 11:01:20 UTC-682db26c.535-LOG:  disconnection: session time: 0:00:20.034 user=azuresu database=azure_maintenance host=127.0.0.1 port=55304";
        assert!(is_record_start(line));
    }

    #[test]
    fn ranges_skip_multiline_continuations_until_next_record() {
        let bytes = concat!(
            "2025-05-21 11:01:20 UTC ERROR: first\n",
            "continuation one\r\n",
            "continuation two\n",
            "2025-05-21 11:01:21 UTC ERROR: second\n",
        )
        .as_bytes();

        let ranges = compute_ranges_with_chunk_size(bytes, 10);

        assert_eq!(ranges.len(), 2);
        assert_eq!(
            &bytes[ranges[0].clone()],
            b"2025-05-21 11:01:20 UTC ERROR: first\ncontinuation one\r\ncontinuation two"
        );
        assert_eq!(
            &bytes[ranges[1].clone()],
            b"2025-05-21 11:01:21 UTC ERROR: second\n"
        );
    }
}
