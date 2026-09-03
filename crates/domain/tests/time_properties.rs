use core::str::FromStr;
use std::time::{Duration, UNIX_EPOCH};

use linex_domain::{TimestampError, UtcTimestamp};
use proptest::prelude::*;

#[test]
fn offset_input_is_normalized_to_utc_and_microseconds() {
    let timestamp = UtcTimestamp::from_str("2026-09-03T14:34:56.123456789+02:00")
        .expect("offset timestamp is valid");

    assert_eq!(timestamp.to_string(), "2026-09-03T12:34:56.123456Z");
    assert_eq!(
        timestamp.as_offset_datetime().offset(),
        time::UtcOffset::UTC
    );
    assert_eq!(timestamp.as_offset_datetime().nanosecond(), 123_456_000);
}

#[test]
fn canonical_boundary_years_round_trip_and_outside_years_are_rejected() {
    for text in ["0000-01-01T00:00:00Z", "9999-12-31T23:59:59.999999Z"] {
        let timestamp = text
            .parse::<UtcTimestamp>()
            .expect("boundary is in canonical range");
        assert_eq!(timestamp.to_string(), text);
    }

    let outside = time::OffsetDateTime::UNIX_EPOCH
        .replace_year(-1)
        .expect("time supports a negative year");
    assert_eq!(
        UtcTimestamp::from_offset_datetime(outside),
        Err(TimestampError::OutsideCanonicalRange)
    );
    assert_eq!(
        "2026-09-03".parse::<UtcTimestamp>(),
        Err(TimestampError::InvalidRfc3339)
    );
}

#[test]
fn system_time_before_and_after_epoch_is_normalized_deterministically() {
    let before = UtcTimestamp::from_system_time(UNIX_EPOCH - Duration::from_micros(1))
        .expect("near-epoch system time is supported");
    let after = UtcTimestamp::from_system_time(UNIX_EPOCH + Duration::from_micros(1))
        .expect("near-epoch system time is supported");

    assert_eq!(before.to_string(), "1969-12-31T23:59:59.999999Z");
    assert_eq!(before.unix_timestamp_micros(), -1);
    assert_eq!(after.to_string(), "1970-01-01T00:00:00.000001Z");
    assert_eq!(after.unix_timestamp_micros(), 1);
}

proptest! {
    #[test]
    fn unix_microseconds_round_trip_in_the_canonical_year_range(
        micros in -62_167_219_200_000_000_i64..=253_402_300_799_999_999_i64,
    ) {
        let timestamp = UtcTimestamp::from_unix_timestamp_micros(micros)
            .expect("generated microseconds stay in year 0000 through 9999");
        let reparsed = timestamp.to_string().parse::<UtcTimestamp>()
            .expect("canonical output parses");

        prop_assert_eq!(timestamp.unix_timestamp_micros(), i128::from(micros));
        prop_assert_eq!(reparsed, timestamp);
        prop_assert_eq!(timestamp.as_offset_datetime().offset(), time::UtcOffset::UTC);
        prop_assert_eq!(timestamp.as_offset_datetime().nanosecond() % 1_000, 0);
    }
}
