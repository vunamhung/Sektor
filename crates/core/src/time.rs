use jiff::Timestamp;
use jiff::tz::TimeZone;

/// Formats a Unix epoch timestamp (seconds) in local time (`YYYY-MM-DD HH:MM`).
#[must_use]
pub fn format_unix_timestamp(epoch_secs: i64) -> String {
    let Ok(ts) = Timestamp::from_second(epoch_secs) else {
        return "-".to_owned();
    };
    let zoned = ts.to_zoned_datetime(TimeZone::system());
    zoned.strftime("%Y-%m-%d %H:%M").to_string()
}

/// Formats a Unix epoch timestamp (seconds) in UTC (`YYYY-MM-DD HH:MM UTC`).
#[must_use]
pub fn format_utc_timestamp(epoch_secs: i64) -> String {
    let Ok(ts) = Timestamp::from_second(epoch_secs) else {
        return "-".to_owned();
    };
    let zoned = ts.to_zoned_datetime(TimeZone::UTC);
    zoned.strftime("%Y-%m-%d %H:%M UTC").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_utc_timestamp() {
        assert_eq!(format_utc_timestamp(0), "1970-01-01 00:00 UTC");
        assert_eq!(format_utc_timestamp(1_700_000_000), "2023-11-14 22:13 UTC");
    }

    #[test]
    fn test_format_unix_timestamp_out_of_range() {
        assert_eq!(format_unix_timestamp(i64::MAX), "-");
    }
}
