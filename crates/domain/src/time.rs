//! Canonical timezone-aware UTC timestamps.

use core::{fmt, str::FromStr};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};
use thiserror::Error;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

const NANOS_PER_MICROSECOND: u32 = 1_000;
const NANOS_PER_SECOND: i128 = 1_000_000_000;

/// A timestamp cannot be represented by the canonical Linex UTC timestamp contract.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum TimestampError {
    /// The input is not a valid RFC 3339 timestamp.
    #[error("timestamp must be valid RFC 3339")]
    InvalidRfc3339,
    /// The timestamp is outside the four-digit-year RFC 3339 range.
    #[error("timestamp must have a year from 0000 through 9999")]
    OutsideCanonicalRange,
    /// The platform time is outside the range supported by the timestamp implementation.
    #[error("system time is outside the supported timestamp range")]
    OutsideSupportedRange,
}

/// A timezone-aware instant normalized to UTC and microsecond precision.
#[derive(Clone, Copy, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct UtcTimestamp(OffsetDateTime);

impl UtcTimestamp {
    /// Normalizes an offset-aware timestamp to UTC and truncates sub-microsecond precision.
    ///
    /// # Errors
    ///
    /// Returns [`TimestampError`] when the normalized value is outside the
    /// canonical four-digit-year range.
    pub fn from_offset_datetime(value: OffsetDateTime) -> Result<Self, TimestampError> {
        let utc = value.to_offset(time::UtcOffset::UTC);
        if !(0..=9_999).contains(&utc.year()) {
            return Err(TimestampError::OutsideCanonicalRange);
        }
        let nanos = utc.nanosecond() - (utc.nanosecond() % NANOS_PER_MICROSECOND);
        let normalized = utc
            .replace_nanosecond(nanos)
            .map_err(|_| TimestampError::OutsideSupportedRange)?;
        Ok(Self(normalized))
    }

    /// Constructs a timestamp from a platform wall-clock value.
    ///
    /// # Errors
    ///
    /// Returns [`TimestampError`] when the value is outside the timestamp
    /// implementation or canonical four-digit-year range.
    pub fn from_system_time(value: SystemTime) -> Result<Self, TimestampError> {
        let unix_nanos = match value.duration_since(UNIX_EPOCH) {
            Ok(duration) => i128::try_from(duration.as_nanos())
                .map_err(|_| TimestampError::OutsideSupportedRange)?,
            Err(error) => -i128::try_from(error.duration().as_nanos())
                .map_err(|_| TimestampError::OutsideSupportedRange)?,
        };
        let value = OffsetDateTime::from_unix_timestamp_nanos(unix_nanos)
            .map_err(|_| TimestampError::OutsideSupportedRange)?;
        Self::from_offset_datetime(value)
    }

    /// Constructs a timestamp from microseconds since the Unix epoch.
    ///
    /// # Errors
    ///
    /// Returns [`TimestampError`] when the instant is outside the timestamp
    /// implementation or canonical four-digit-year range.
    pub fn from_unix_timestamp_micros(value: i64) -> Result<Self, TimestampError> {
        let nanos = i128::from(value) * NANOS_PER_SECOND / 1_000_000;
        let value = OffsetDateTime::from_unix_timestamp_nanos(nanos)
            .map_err(|_| TimestampError::OutsideSupportedRange)?;
        Self::from_offset_datetime(value)
    }

    /// Returns this value as an offset date-time whose offset is always UTC.
    #[must_use]
    pub const fn as_offset_datetime(self) -> OffsetDateTime {
        self.0
    }

    /// Returns whole microseconds since the Unix epoch.
    #[must_use]
    pub fn unix_timestamp_micros(self) -> i128 {
        self.0.unix_timestamp_nanos() / i128::from(NANOS_PER_MICROSECOND)
    }
}

impl FromStr for UtcTimestamp {
    type Err = TimestampError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let parsed =
            OffsetDateTime::parse(value, &Rfc3339).map_err(|_| TimestampError::InvalidRfc3339)?;
        Self::from_offset_datetime(parsed)
    }
}

impl fmt::Display for UtcTimestamp {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = self.0.format(&Rfc3339).map_err(|_| fmt::Error)?;
        formatter.write_str(&text)
    }
}

impl fmt::Debug for UtcTimestamp {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("UtcTimestamp")
            .field(&self.to_string())
            .finish()
    }
}

impl Serialize for UtcTimestamp {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for UtcTimestamp {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        value.parse().map_err(D::Error::custom)
    }
}
