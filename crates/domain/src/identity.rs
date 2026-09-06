//! Provider-neutral identity values and deterministic verified-email normalization.

use core::fmt;
use std::collections::BTreeSet;

use thiserror::Error;
use unicode_casefold::UnicodeCaseFold;
use unicode_normalization::UnicodeNormalization;

const MAX_LOGIN_BYTES: usize = 255;
const MAX_DISPLAY_NAME_BYTES: usize = 255;
const MAX_EMAIL_BYTES: usize = 320;

/// Provider identity data did not satisfy Linex's bounded canonical contract.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum IdentityValidationError {
    #[error("numeric provider identity is invalid")]
    InvalidNumericId,
    #[error("provider login is invalid")]
    InvalidLogin,
    #[error("provider display name is invalid")]
    InvalidDisplayName,
    #[error("verified email is invalid")]
    InvalidEmail,
    #[error("verified email data is contradictory")]
    ContradictoryEmailData,
}

/// Redacted deterministic match representation for one complete email address.
#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
#[repr(transparent)]
pub struct NormalizedEmail(String);

impl NormalizedEmail {
    /// Applies Linex's exact verified-email normalization algorithm.
    ///
    /// # Errors
    ///
    /// Returns [`IdentityValidationError::InvalidEmail`] for incomplete,
    /// malformed, noncanonical, control-bearing, or oversized input.
    pub fn new(original: &str) -> Result<Self, IdentityValidationError> {
        if original.trim() != original
            || !bounded_clean(original, MAX_EMAIL_BYTES)
            || original.chars().any(char::is_whitespace)
            || original.matches('@').count() != 1
        {
            return Err(IdentityValidationError::InvalidEmail);
        }
        let (local, domain) = original
            .split_once('@')
            .ok_or(IdentityValidationError::InvalidEmail)?;
        if local.is_empty() || domain.is_empty() {
            return Err(IdentityValidationError::InvalidEmail);
        }
        let local = local.case_fold().nfc().collect::<String>();
        let domain = idna::domain_to_ascii_strict(domain)
            .map_err(|_| IdentityValidationError::InvalidEmail)?
            .to_ascii_lowercase();
        if domain.ends_with('.') || local.is_empty() || domain.is_empty() {
            return Err(IdentityValidationError::InvalidEmail);
        }
        let normalized = format!("{local}@{domain}");
        if !bounded_clean(&normalized, MAX_EMAIL_BYTES) {
            return Err(IdentityValidationError::InvalidEmail);
        }
        Ok(Self(normalized))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for NormalizedEmail {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("NormalizedEmail(<redacted>)")
    }
}

/// GitHub's stable numeric user identity.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[repr(transparent)]
pub struct GitHubUserId(i64);

impl GitHubUserId {
    /// Constructs a positive GitHub numeric user identifier.
    ///
    /// # Errors
    ///
    /// Returns [`IdentityValidationError::InvalidNumericId`] for zero or a
    /// negative value.
    pub fn new(value: i64) -> Result<Self, IdentityValidationError> {
        (value > 0)
            .then_some(Self(value))
            .ok_or(IdentityValidationError::InvalidNumericId)
    }

    #[must_use]
    pub const fn get(self) -> i64 {
        self.0
    }
}

/// Bounded mutable GitHub login metadata.
#[derive(Clone, Eq, PartialEq)]
#[repr(transparent)]
pub struct GitHubLogin(String);

impl GitHubLogin {
    /// Constructs bounded, whitespace-preserving GitHub login metadata.
    ///
    /// # Errors
    ///
    /// Returns [`IdentityValidationError::InvalidLogin`] when the login is
    /// empty, too long, padded with whitespace, or contains control bytes.
    pub fn new(value: String) -> Result<Self, IdentityValidationError> {
        if !bounded_clean(&value, MAX_LOGIN_BYTES) || value.trim() != value {
            return Err(IdentityValidationError::InvalidLogin);
        }
        Ok(Self(value))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for GitHubLogin {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_tuple("GitHubLogin").field(&self.0).finish()
    }
}

/// Optional bounded display metadata normalized to Unicode NFC.
#[derive(Clone, Debug, Eq, PartialEq)]
#[repr(transparent)]
pub struct DisplayName(String);

impl DisplayName {
    /// Normalizes optional display metadata to Unicode NFC.
    ///
    /// # Errors
    ///
    /// Returns [`IdentityValidationError::InvalidDisplayName`] when a
    /// nonempty normalized value is too long or contains control bytes.
    pub fn new(value: &str) -> Result<Option<Self>, IdentityValidationError> {
        let value = value.trim().nfc().collect::<String>();
        if value.is_empty() {
            return Ok(None);
        }
        if !bounded_clean(&value, MAX_DISPLAY_NAME_BYTES) {
            return Err(IdentityValidationError::InvalidDisplayName);
        }
        Ok(Some(Self(value)))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A verified provider email with original and deterministic match forms.
#[derive(Clone, Eq, PartialEq)]
pub struct VerifiedEmail {
    original: String,
    normalized: String,
    primary: bool,
}

impl VerifiedEmail {
    /// Constructs a verified-email value and its deterministic match form.
    ///
    /// # Errors
    ///
    /// Returns [`IdentityValidationError::InvalidEmail`] when the original
    /// value is malformed, ambiguous, unbounded, or cannot be normalized.
    pub fn new(original: String, primary: bool) -> Result<Self, IdentityValidationError> {
        let normalized = NormalizedEmail::new(&original)?;
        Ok(Self {
            original,
            normalized: normalized.0,
            primary,
        })
    }

    #[must_use]
    pub fn original(&self) -> &str {
        &self.original
    }

    #[must_use]
    pub fn normalized(&self) -> &str {
        &self.normalized
    }

    #[must_use]
    pub const fn is_primary(&self) -> bool {
        self.primary
    }
}

impl fmt::Debug for VerifiedEmail {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("VerifiedEmail")
            .field("original", &"<redacted verified email>")
            .field("normalized", &"<redacted verified email>")
            .field("primary", &self.primary)
            .finish()
    }
}

/// Eligibility state derived from the current verified-email snapshot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VerifiedEmailStatus {
    Available,
    Missing,
}

/// Complete replacement snapshot retrieved during one authenticated login.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerifiedEmailSnapshot {
    emails: Vec<VerifiedEmail>,
    status: VerifiedEmailStatus,
}

impl VerifiedEmailSnapshot {
    /// Constructs a deterministic complete replacement snapshot.
    ///
    /// # Errors
    ///
    /// Returns [`IdentityValidationError::ContradictoryEmailData`] for
    /// duplicate normalized addresses or more than one primary address.
    pub fn new(mut emails: Vec<VerifiedEmail>) -> Result<Self, IdentityValidationError> {
        let primary_count = emails.iter().filter(|email| email.is_primary()).count();
        let distinct = emails
            .iter()
            .map(|email| email.normalized().to_owned())
            .collect::<BTreeSet<_>>();
        if primary_count > 1 || distinct.len() != emails.len() {
            return Err(IdentityValidationError::ContradictoryEmailData);
        }
        emails.sort_by(|left, right| left.normalized.cmp(&right.normalized));
        let status = if emails.is_empty() {
            VerifiedEmailStatus::Missing
        } else {
            VerifiedEmailStatus::Available
        };
        Ok(Self { emails, status })
    }

    #[must_use]
    pub fn emails(&self) -> &[VerifiedEmail] {
        &self.emails
    }

    #[must_use]
    pub const fn status(&self) -> VerifiedEmailStatus {
        self.status
    }
}

fn bounded_clean(value: &str, maximum: usize) -> bool {
    !value.is_empty()
        && value.len() <= maximum
        && !value.chars().any(char::is_control)
        && !value.contains('\0')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn email_normalization_is_case_insensitive_and_idna_canonical() {
        let email = VerifiedEmail::new("Straße@BÜCHER.example".to_owned(), true).unwrap();
        assert_eq!(email.normalized(), "strasse@xn--bcher-kva.example");
        assert_eq!(email.original(), "Straße@BÜCHER.example");
    }

    #[test]
    fn standalone_normalized_email_matches_verified_email_and_redacts() {
        let email = NormalizedEmail::new("Straße@BÜCHER.example").unwrap();
        assert_eq!(email.as_str(), "strasse@xn--bcher-kva.example");
        assert_eq!(format!("{email:?}"), "NormalizedEmail(<redacted>)");
    }

    #[test]
    fn contradictory_snapshot_fails_closed() {
        let left = VerifiedEmail::new("Person@example.com".to_owned(), true).unwrap();
        let duplicate = VerifiedEmail::new("person@EXAMPLE.com".to_owned(), false).unwrap();
        assert_eq!(
            VerifiedEmailSnapshot::new(vec![left, duplicate]),
            Err(IdentityValidationError::ContradictoryEmailData)
        );
    }

    #[test]
    fn missing_verified_email_is_a_valid_ineligible_snapshot() {
        let snapshot = VerifiedEmailSnapshot::new(Vec::new()).unwrap();
        assert_eq!(snapshot.status(), VerifiedEmailStatus::Missing);
    }

    #[test]
    fn whitespace_and_structurally_ambiguous_email_values_are_rejected() {
        for value in [
            "person",
            "person @example.com",
            "person@@example.com",
            "@example.com",
        ] {
            assert_eq!(
                VerifiedEmail::new(value.to_owned(), false),
                Err(IdentityValidationError::InvalidEmail)
            );
        }
    }
}
