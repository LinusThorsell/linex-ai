//! Bounded, redacted deployment-secret inputs.

use std::{
    fmt,
    fs::File,
    io::{self, Read},
    path::Path,
};

use zeroize::Zeroizing;

/// Maximum accepted bytes for any deployment secret file.
pub const MAX_SECRET_FILE_BYTES: usize = 64 * 1024;

/// Reads deployment secret files through an injectable boundary.
pub trait SecretReader {
    /// Read at most `limit + 1` bytes so callers can detect oversized inputs.
    ///
    /// # Errors
    ///
    /// Returns a value-free I/O failure; callers project it to a safe setting category.
    fn read_bounded(&self, path: &Path, limit: usize) -> io::Result<Vec<u8>>;
}

/// Production filesystem-backed secret reader.
#[derive(Clone, Copy, Debug, Default)]
pub struct FileSecretReader;

impl SecretReader for FileSecretReader {
    fn read_bounded(&self, path: &Path, limit: usize) -> io::Result<Vec<u8>> {
        let path_metadata = path.metadata()?;
        if !path_metadata.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "secret input is not a regular file",
            ));
        }

        let file = File::open(path)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "secret input is not a regular file",
            ));
        }

        let mut bytes = Vec::new();
        file.take(u64::try_from(limit).unwrap_or(u64::MAX) + 1)
            .read_to_end(&mut bytes)?;
        Ok(bytes)
    }
}

/// UTF-8 secret text with zeroizing storage and deliberately restricted exposure.
pub struct SecretText {
    setting: String,
    value: Zeroizing<String>,
}

impl SecretText {
    pub(super) fn new(setting: impl Into<String>, value: String) -> Self {
        Self {
            setting: setting.into(),
            value: Zeroizing::new(value),
        }
    }

    /// Expose the value only for a narrowly scoped operation.
    pub fn expose_secret<R>(&self, operation: impl FnOnce(&str) -> R) -> R {
        operation(self.value.as_str())
    }
}

impl fmt::Debug for SecretText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SecretText")
            .field("setting", &self.setting)
            .field("value", &"<redacted>")
            .finish()
    }
}

/// Arbitrary key bytes with zeroizing storage and deliberately restricted exposure.
pub struct SecretBytes {
    setting: String,
    value: Zeroizing<Vec<u8>>,
}

impl SecretBytes {
    pub(super) fn new(setting: impl Into<String>, value: Vec<u8>) -> Self {
        Self {
            setting: setting.into(),
            value: Zeroizing::new(value),
        }
    }

    /// Expose the value only for a narrowly scoped operation.
    pub fn expose_secret<R>(&self, operation: impl FnOnce(&[u8]) -> R) -> R {
        operation(self.value.as_slice())
    }
}

impl fmt::Debug for SecretBytes {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SecretBytes")
            .field("setting", &self.setting)
            .field("value", &"<redacted>")
            .finish()
    }
}
