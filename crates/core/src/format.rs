use crate::SizeUnit;

const DECIMAL_UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
const BINARY_UNITS: [&str; 6] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];

/// Formats a byte count using either decimal (1000) or binary (1024) units.
#[must_use]
pub fn format_bytes(bytes: u64, unit: SizeUnit) -> String {
    let (base, labels) = match unit {
        SizeUnit::Decimal => (1000.0_f64, &DECIMAL_UNITS),
        SizeUnit::Binary => (1024.0_f64, &BINARY_UNITS),
    };

    if bytes < 1000 && matches!(unit, SizeUnit::Decimal)
        || bytes < 1024 && matches!(unit, SizeUnit::Binary)
    {
        return format!("{bytes} B");
    }

    let mut value = bytes as f64;
    let mut idx = 0usize;
    while value >= base && idx + 1 < labels.len() {
        value /= base;
        idx += 1;
    }

    if value >= 100.0 {
        format!("{value:.0} {}", labels[idx])
    } else if value >= 10.0 {
        format!("{value:.1} {}", labels[idx])
    } else {
        format!("{value:.2} {}", labels[idx])
    }
}

/// Formats a signed byte delta with explicit `+` / `-` sign.
#[must_use]
pub fn format_signed_delta(delta: i64, unit: SizeUnit) -> String {
    if delta == 0 {
        return "0 B".to_owned();
    }
    let abs = delta.unsigned_abs();
    let sign = if delta > 0 { "+" } else { "-" };
    format!("{sign}{}", format_bytes(abs, unit))
}

/// Formats a percentage share of `part` over `total`.
#[must_use]
pub fn format_percent(part: u64, total: u64) -> String {
    if total == 0 || part == 0 {
        return "0%".to_owned();
    }
    let pct = (part as f64 / total as f64) * 100.0;
    if pct < 0.1 {
        "<0.1%".to_owned()
    } else if pct >= 10.0 {
        format!("{pct:.0}%")
    } else {
        format!("{pct:.1}%")
    }
}

/// Formats an item count with compact K / M suffixes.
#[must_use]
pub fn format_count(count: u64) -> String {
    if count >= 1_000_000 {
        format!("{:.1}M", count as f64 / 1_000_000.0)
    } else if count >= 1_000 {
        format!("{:.1}K", count as f64 / 1_000.0)
    } else {
        count.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_bytes_decimal_and_binary() {
        assert_eq!(format_bytes(0, SizeUnit::Decimal), "0 B");
        assert_eq!(format_bytes(1_500_000, SizeUnit::Decimal), "1.50 MB");
        assert_eq!(format_bytes(1_048_576, SizeUnit::Binary), "1.00 MiB");
        assert_eq!(format_bytes(25_600_000_000, SizeUnit::Decimal), "25.6 GB");
    }

    #[test]
    fn test_format_signed_delta() {
        assert_eq!(format_signed_delta(0, SizeUnit::Decimal), "0 B");
        assert_eq!(
            format_signed_delta(2_500_000_000, SizeUnit::Decimal),
            "+2.50 GB"
        );
        assert_eq!(format_signed_delta(-500_000, SizeUnit::Decimal), "-500 KB");
    }

    #[test]
    fn test_format_percent_and_count() {
        assert_eq!(format_percent(0, 100), "0%");
        assert_eq!(format_percent(1, 10_000), "<0.1%");
        assert_eq!(format_percent(25, 100), "25%");
        assert_eq!(format_count(1_250_000), "1.2M");
    }
}
