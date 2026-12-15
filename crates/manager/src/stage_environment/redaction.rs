use std::{collections::BTreeMap, fmt};

use base64::{Engine as _, engine::general_purpose};
use linex_application::secrets::environment::EnvironmentBinding;
use zeroize::Zeroizing;

pub(super) const MAX_TEXT_BYTES: usize = 1024 * 1024;
const MAX_PATTERN_BYTES: usize = 32 * 1024 * 1024;
const MAX_MATCH_WORK: usize = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OutputSuppressed {
    TooLarge,
    InvalidText,
    RedactionLimit,
    SensitivePath,
    UnsafeReplacement,
    ReadFailed,
}

#[derive(Eq, PartialEq)]
pub struct RedactedText(String);

impl fmt::Debug for RedactedText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("RedactedText(..)")
    }
}

impl RedactedText {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

struct Pattern {
    bytes: Zeroizing<Vec<u8>>,
    name: String,
}

#[derive(Default)]
pub(super) struct Redactor {
    by_first_byte: BTreeMap<u8, Vec<Pattern>>,
    pattern_bytes: usize,
}

impl Redactor {
    pub(super) fn register(
        &mut self,
        bindings: &[EnvironmentBinding],
    ) -> Result<(), OutputSuppressed> {
        for binding in bindings {
            if !binding.value().is_empty() {
                self.add_value(binding.name(), binding.value())?;
            }
        }
        Ok(())
    }

    fn add_value(&mut self, name: &str, value: &str) -> Result<(), OutputSuppressed> {
        let bytes = value.as_bytes();
        self.insert(name, Zeroizing::new(bytes.to_vec()))?;
        for engine in [
            &general_purpose::STANDARD,
            &general_purpose::STANDARD_NO_PAD,
            &general_purpose::URL_SAFE,
            &general_purpose::URL_SAFE_NO_PAD,
        ] {
            self.insert(name, Zeroizing::new(engine.encode(bytes).into_bytes()))?;
        }
        for alphabet in [b"0123456789ABCDEF", b"0123456789abcdef"] {
            self.insert(name, encode(bytes, alphabet, Escape::Hex))?;
            self.insert(name, encode(bytes, alphabet, Escape::Percent))?;
            self.insert(name, encode(bytes, alphabet, Escape::Uri))?;
            self.insert(name, encode(bytes, alphabet, Escape::Form))?;
        }
        let mut quoted = Zeroizing::new(Vec::with_capacity(2 + 6 * bytes.len()));
        serde_json::to_writer(&mut *quoted, value).map_err(|_| OutputSuppressed::RedactionLimit)?;
        quoted.pop();
        quoted.remove(0);
        self.insert(name, quoted)
    }

    fn insert(&mut self, name: &str, bytes: Zeroizing<Vec<u8>>) -> Result<(), OutputSuppressed> {
        let patterns = self.by_first_byte.entry(bytes[0]).or_default();
        let by_priority = |pattern: &Pattern| {
            bytes
                .len()
                .cmp(&pattern.bytes.len())
                .then_with(|| pattern.bytes.as_slice().cmp(bytes.as_slice()))
        };
        match patterns.binary_search_by(by_priority) {
            Ok(index) => {
                if name < patterns[index].name.as_str() {
                    name.clone_into(&mut patterns[index].name);
                }
            }
            Err(index) => {
                let total = self.pattern_bytes + bytes.len();
                if total > MAX_PATTERN_BYTES {
                    return Err(OutputSuppressed::RedactionLimit);
                }
                patterns.insert(
                    index,
                    Pattern {
                        bytes,
                        name: name.to_owned(),
                    },
                );
                self.pattern_bytes = total;
            }
        }
        Ok(())
    }

    fn at<'a>(
        &'a self,
        bytes: &[u8],
        work: &mut usize,
    ) -> Result<Option<&'a Pattern>, OutputSuppressed> {
        if let Some(patterns) = self.by_first_byte.get(&bytes[0]) {
            for pattern in patterns {
                let prefix = &pattern.bytes[..pattern.bytes.len().min(4)];
                spend(work, prefix.len())?;
                if bytes.len() < pattern.bytes.len() || !bytes.starts_with(prefix) {
                    continue;
                }
                spend(work, pattern.bytes.len())?;
                if bytes.starts_with(&pattern.bytes) {
                    return Ok(Some(pattern));
                }
            }
        }
        Ok(None)
    }

    fn contains_match(&self, bytes: &[u8], work: &mut usize) -> Result<bool, OutputSuppressed> {
        for offset in 0..bytes.len() {
            if self.at(&bytes[offset..], work)?.is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(super) fn text(&self, bytes: &[u8]) -> Result<RedactedText, OutputSuppressed> {
        validate_text(bytes)?;
        let mut work = MAX_MATCH_WORK;
        // Preallocate once so intermediate content is erased without a reallocation.
        let mut sanitized = Zeroizing::new(Vec::with_capacity(
            MAX_TEXT_BYTES.min(bytes.len().saturating_mul(140)),
        ));
        let mut offset = 0;
        while offset < bytes.len() {
            if let Some(pattern) = self.at(&bytes[offset..], &mut work)? {
                let marker = format!("[REDACTED: {}]", pattern.name);
                append(&mut sanitized, marker.as_bytes())?;
                offset += pattern.bytes.len();
            } else {
                append(&mut sanitized, &bytes[offset..=offset])?;
                offset += 1;
            }
        }
        if self.contains_match(&sanitized, &mut work)? {
            return Err(OutputSuppressed::UnsafeReplacement);
        }
        String::from_utf8(sanitized.to_vec())
            .map(RedactedText)
            .map_err(|_| OutputSuppressed::InvalidText)
    }

    pub(super) fn artifact_path<'a>(&self, bytes: &'a [u8]) -> Result<&'a str, OutputSuppressed> {
        let path = validate_text(bytes)?;
        let mut work = MAX_MATCH_WORK;
        if self.contains_match(bytes, &mut work)? {
            return Err(OutputSuppressed::SensitivePath);
        }
        Ok(path)
    }
}

fn append(buffer: &mut Vec<u8>, bytes: &[u8]) -> Result<(), OutputSuppressed> {
    if buffer.len() + bytes.len() > MAX_TEXT_BYTES {
        return Err(OutputSuppressed::TooLarge);
    }
    buffer.extend_from_slice(bytes);
    Ok(())
}

fn spend(work: &mut usize, amount: usize) -> Result<(), OutputSuppressed> {
    *work = work
        .checked_sub(amount)
        .ok_or(OutputSuppressed::RedactionLimit)?;
    Ok(())
}

fn validate_text(bytes: &[u8]) -> Result<&str, OutputSuppressed> {
    if bytes.len() > MAX_TEXT_BYTES {
        return Err(OutputSuppressed::TooLarge);
    }
    std::str::from_utf8(bytes).map_err(|_| OutputSuppressed::InvalidText)
}

#[derive(Clone, Copy)]
enum Escape {
    Hex,
    Percent,
    Uri,
    Form,
}

fn encode(bytes: &[u8], alphabet: &[u8; 16], escape: Escape) -> Zeroizing<Vec<u8>> {
    let mut encoded = Zeroizing::new(Vec::with_capacity(3 * bytes.len()));
    for &byte in bytes {
        let unescaped = byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_');
        match escape {
            Escape::Uri if unescaped || byte == b'~' => encoded.push(byte),
            Escape::Form if unescaped || byte == b'*' => encoded.push(byte),
            Escape::Form if byte == b' ' => encoded.push(b'+'),
            _ => {
                if !matches!(escape, Escape::Hex) {
                    encoded.push(b'%');
                }
                encoded.push(alphabet[usize::from(byte >> 4)]);
                encoded.push(alphabet[usize::from(byte & 15)]);
            }
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_encodings_and_overlaps_have_deterministic_markers() {
        let mut redactor = Redactor::default();
        for (name, value) in [
            ("SHORT", "dog"),
            ("ZEBRA", "dogwood"),
            ("ALPHA", "dogwood"),
            ("MULTILINE", "Ω\n+/"),
        ] {
            redactor.add_value(name, value).unwrap();
        }
        assert_eq!(
            redactor.text(b"dogwood dog").unwrap().as_str(),
            "[REDACTED: ALPHA] [REDACTED: SHORT]"
        );
        let forms = [
            "Ω\n+/",
            "zqkKKy8=",
            "zqkKKy8",
            "cea90a2b2f",
            "CEA90A2B2F",
            "%ce%a9%0a%2b%2f",
            "%CE%A9%0A%2B%2F",
            r"Ω\n+/",
        ];
        for form in forms {
            assert_eq!(
                redactor.text(form.as_bytes()).unwrap().as_str(),
                "[REDACTED: MULTILINE]"
            );
        }
        redactor.add_value("FORM", "a ~/*").unwrap();
        for form in ["a%20~%2F%2A", "a+%7E%2F*", "a+%7e%2f*"] {
            assert_eq!(
                redactor.text(form.as_bytes()).unwrap().as_str(),
                "[REDACTED: FORM]"
            );
        }
        redactor.add_value("URL64", "🧿").unwrap();
        for form in ["8J+nvw==", "8J+nvw", "8J-nvw==", "8J-nvw"] {
            assert_eq!(
                redactor.text(form.as_bytes()).unwrap().as_str(),
                "[REDACTED: URL64]"
            );
        }
    }

    #[test]
    fn redaction_suppresses_unsafe_or_unbounded_output() {
        let mut redactor = Redactor::default();
        redactor.add_value("TOKEN", "REDACTED").unwrap();
        assert_eq!(
            redactor.text(b"REDACTED"),
            Err(OutputSuppressed::UnsafeReplacement)
        );
        assert_eq!(redactor.text(b"\xff"), Err(OutputSuppressed::InvalidText));
        assert_eq!(
            redactor.text(&vec![b'x'; MAX_TEXT_BYTES + 1]),
            Err(OutputSuppressed::TooLarge)
        );
        let long = format!("{}z", "x".repeat(8192));
        redactor.add_value("LONG", &long).unwrap();
        assert_eq!(
            redactor.text(&vec![b'x'; 65_536]),
            Err(OutputSuppressed::RedactionLimit)
        );
        redactor.pattern_bytes = MAX_PATTERN_BYTES;
        assert_eq!(
            redactor.add_value("NEW", "new"),
            Err(OutputSuppressed::RedactionLimit)
        );
    }

    #[tokio::test]
    async fn matches_survive_single_byte_reads_and_oversize_streams_are_suppressed() {
        use tokio::io::AsyncWriteExt as _;

        let mut redactor = Redactor::default();
        redactor
            .add_value("TOKEN", "synthetic-split-value")
            .unwrap();
        let (reader, mut writer) = tokio::io::duplex(1);
        let write = async move {
            writer
                .write_all(b"prefix:synthetic-split-value:suffix")
                .await
                .unwrap();
        };
        let (result, ()) = tokio::join!(super::super::capture(Some(reader), &redactor), write);
        assert_eq!(result.unwrap().as_str(), "prefix:[REDACTED: TOKEN]:suffix");

        let input = vec![b'x'; MAX_TEXT_BYTES + 1];
        assert_eq!(
            super::super::capture(Some(input.as_slice()), &redactor).await,
            Err(OutputSuppressed::TooLarge)
        );
    }
}
