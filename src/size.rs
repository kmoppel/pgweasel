//! Byte size parsing and formatting.
//!
//! Units follow the Postgres convention (`pg_size_pretty`, config units):
//! `kB`, `MB`, `GB`, `TB` are multiples of 1024.

const UNITS: [&str; 5] = ["B", "kB", "MB", "GB", "TB"];

/// Parses a size like `1048576`, `512kB`, `10MB`, `10M`, `1.5 GB` or `2GiB`
/// into bytes. Units are case-insensitive and 1024-based.
pub fn parse_size(input: &str) -> Result<u64, String> {
    let trimmed = input.trim();
    let split = trimmed
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(trimmed.len());
    let (number, unit) = trimmed.split_at(split);
    let unit = unit.trim();

    let multiplier: u64 = match unit.to_ascii_lowercase().as_str() {
        "" | "b" => 1,
        "k" | "kb" | "kib" => 1 << 10,
        "m" | "mb" | "mib" => 1 << 20,
        "g" | "gb" | "gib" => 1 << 30,
        "t" | "tb" | "tib" => 1 << 40,
        _ => return Err(format!("unknown size unit `{unit}` in `{input}`")),
    };

    if let Ok(value) = number.parse::<u64>() {
        return value
            .checked_mul(multiplier)
            .ok_or_else(|| format!("size `{input}` is too large"));
    }

    let value: f64 = number
        .parse()
        .map_err(|_| format!("invalid size `{input}`"))?;
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    let bytes = (value * multiplier as f64).round() as u64;
    Ok(bytes)
}

/// Formats bytes like Postgres `pg_size_pretty`-style output, e.g. `75.1 MB`.
#[allow(clippy::cast_precision_loss)]
pub fn format_size(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_bytes_and_units() {
        assert_eq!(parse_size("1048576"), Ok(1_048_576));
        assert_eq!(parse_size("512kB"), Ok(512 * 1024));
        assert_eq!(parse_size("10MB"), Ok(10 * 1024 * 1024));
        assert_eq!(parse_size("10m"), Ok(10 * 1024 * 1024));
        assert_eq!(parse_size("2GiB"), Ok(2 * 1024 * 1024 * 1024));
        assert_eq!(parse_size("1 TB"), Ok(1 << 40));
        assert_eq!(parse_size("1.5GB"), Ok(1_610_612_736));
    }

    #[test]
    fn rejects_invalid_sizes() {
        assert!(parse_size("10XB").is_err());
        assert!(parse_size("MB").is_err());
        assert!(parse_size("").is_err());
    }

    #[test]
    fn formats_sizes() {
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(1024), "1.0 kB");
        assert_eq!(format_size(78_744_442), "75.1 MB");
        assert_eq!(format_size(52_035_584), "49.6 MB");
        assert_eq!(format_size(3 << 30), "3.0 GB");
    }
}
