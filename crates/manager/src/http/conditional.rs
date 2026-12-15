//! Strict conditional-request, idempotency, reason, and cursor parsing.

use axum::http::{HeaderMap, HeaderName, header};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use linex_application::{
    IdempotencyInput, MembershipPagePosition, OrganizationPagePosition, ProjectRolePagePosition,
};
use linex_domain::{
    AdministrativeReason, MembershipId, OrganizationId, ProjectId, ProjectRoleAssignmentId,
    Revision, UtcTimestamp,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const IDEMPOTENCY_KEY: HeaderName = HeaderName::from_static("idempotency-key");
pub const ADMIN_REASON: HeaderName = HeaderName::from_static("x-linex-admin-reason");
const CURSOR_MAX_BYTES: usize = 512;

#[derive(Clone, Copy, Debug)]
pub enum ConditionalError {
    Invalid,
    MissingPrecondition,
    MissingIdempotencyKey,
}

fn exactly_one<'a>(headers: &'a HeaderMap, name: &HeaderName) -> Result<&'a str, ConditionalError> {
    let mut values = headers.get_all(name).iter();
    let value = values
        .next()
        .and_then(|value| value.to_str().ok())
        .ok_or(ConditionalError::Invalid)?;
    if values.next().is_some() {
        return Err(ConditionalError::Invalid);
    }
    Ok(value)
}

pub(crate) fn parse_if_match(headers: &HeaderMap) -> Result<Revision, ConditionalError> {
    if !headers.contains_key(header::IF_MATCH) {
        return Err(ConditionalError::MissingPrecondition);
    }
    let value = exactly_one(headers, &header::IF_MATCH)?;
    let revision = value
        .strip_prefix("\"rev-")
        .and_then(|value| value.strip_suffix('"'))
        .filter(|value| !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()))
        .and_then(|value| value.parse::<i64>().ok())
        .ok_or(ConditionalError::Invalid)?;
    Revision::new(revision).map_err(|_| ConditionalError::Invalid)
}

pub(crate) fn parse_reason(headers: &HeaderMap) -> Result<AdministrativeReason, ConditionalError> {
    let value = exactly_one(headers, &ADMIN_REASON)?;
    AdministrativeReason::new(value).map_err(|_| ConditionalError::Invalid)
}

pub(crate) fn idempotency(
    headers: &HeaderMap,
    operation: &[u8],
    canonical_request: &[u8],
) -> Result<IdempotencyInput, ConditionalError> {
    if !headers.contains_key(&IDEMPOTENCY_KEY) {
        return Err(ConditionalError::MissingIdempotencyKey);
    }
    let key = exactly_one(headers, &IDEMPOTENCY_KEY)?;
    if !(16..=128).contains(&key.len())
        || !key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'~' | b'-'))
    {
        return Err(ConditionalError::Invalid);
    }
    let mut key_digest = Sha256::new();
    key_digest.update(b"linex-idempotency-key-v1\0");
    key_digest.update(operation);
    key_digest.update(b"\0");
    key_digest.update(key.as_bytes());
    let mut fingerprint_input = zeroize::Zeroizing::new(Vec::with_capacity(
        operation.len() + canonical_request.len() + 1,
    ));
    fingerprint_input.extend_from_slice(operation);
    fingerprint_input.push(0);
    fingerprint_input.extend_from_slice(canonical_request);
    Ok(IdempotencyInput {
        key_hash: key_digest.finalize().into(),
        request_fingerprint: hmac_sha256(key.as_bytes(), &fingerprint_input),
    })
}

fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut normalized = [0_u8; BLOCK];
    if key.len() > BLOCK {
        normalized[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        normalized[..key.len()].copy_from_slice(key);
    }
    let mut inner_pad = [0x36_u8; BLOCK];
    let mut outer_pad = [0x5c_u8; BLOCK];
    for index in 0..BLOCK {
        inner_pad[index] ^= normalized[index];
        outer_pad[index] ^= normalized[index];
    }
    let mut inner = Sha256::new();
    inner.update(inner_pad);
    inner.update(message);
    let mut outer = Sha256::new();
    outer.update(outer_pad);
    outer.update(inner.finalize());
    outer.finalize().into()
}

#[derive(Serialize, Deserialize)]
struct OrganizationCursor {
    v: u8,
    scope: String,
    created_at: String,
    id: String,
}

#[derive(Serialize, Deserialize)]
struct MembershipCursor {
    v: u8,
    organization_id: String,
    created_at: String,
    id: String,
}

#[derive(Serialize, Deserialize)]
struct ProjectRoleCursor {
    v: u8,
    audience: String,
    organization_id: String,
    project_id: String,
    created_at: String,
    id: String,
}

pub(crate) fn encode_organization_cursor(
    scope: &str,
    position: OrganizationPagePosition,
) -> Result<String, ConditionalError> {
    let bytes = serde_json::to_vec(&OrganizationCursor {
        v: 1,
        scope: scope.to_owned(),
        created_at: position.created_at.to_string(),
        id: position.id.to_string(),
    })
    .map_err(|_| ConditionalError::Invalid)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

pub(crate) fn decode_organization_cursor(
    cursor: Option<&str>,
    scope: &str,
) -> Result<Option<OrganizationPagePosition>, ConditionalError> {
    let Some(cursor) = cursor else {
        return Ok(None);
    };
    if cursor.is_empty() || cursor.len() > CURSOR_MAX_BYTES {
        return Err(ConditionalError::Invalid);
    }
    let bytes = URL_SAFE_NO_PAD
        .decode(cursor)
        .map_err(|_| ConditionalError::Invalid)?;
    let value: OrganizationCursor =
        serde_json::from_slice(&bytes).map_err(|_| ConditionalError::Invalid)?;
    if value.v != 1 || value.scope != scope || URL_SAFE_NO_PAD.encode(&bytes) != cursor {
        return Err(ConditionalError::Invalid);
    }
    Ok(Some(OrganizationPagePosition {
        created_at: value
            .created_at
            .parse::<UtcTimestamp>()
            .map_err(|_| ConditionalError::Invalid)?,
        id: value
            .id
            .parse::<OrganizationId>()
            .map_err(|_| ConditionalError::Invalid)?,
    }))
}

pub(crate) fn encode_membership_cursor(
    organization_id: OrganizationId,
    position: MembershipPagePosition,
) -> Result<String, ConditionalError> {
    let bytes = serde_json::to_vec(&MembershipCursor {
        v: 1,
        organization_id: organization_id.to_string(),
        created_at: position.created_at.to_string(),
        id: position.id.to_string(),
    })
    .map_err(|_| ConditionalError::Invalid)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

pub(crate) fn decode_membership_cursor(
    cursor: Option<&str>,
    organization_id: OrganizationId,
) -> Result<Option<MembershipPagePosition>, ConditionalError> {
    let Some(cursor) = cursor else {
        return Ok(None);
    };
    if cursor.is_empty() || cursor.len() > CURSOR_MAX_BYTES {
        return Err(ConditionalError::Invalid);
    }
    let bytes = URL_SAFE_NO_PAD
        .decode(cursor)
        .map_err(|_| ConditionalError::Invalid)?;
    let value: MembershipCursor =
        serde_json::from_slice(&bytes).map_err(|_| ConditionalError::Invalid)?;
    if value.v != 1
        || value.organization_id != organization_id.to_string()
        || URL_SAFE_NO_PAD.encode(&bytes) != cursor
    {
        return Err(ConditionalError::Invalid);
    }
    Ok(Some(MembershipPagePosition {
        created_at: value
            .created_at
            .parse::<UtcTimestamp>()
            .map_err(|_| ConditionalError::Invalid)?,
        id: value
            .id
            .parse::<MembershipId>()
            .map_err(|_| ConditionalError::Invalid)?,
    }))
}

pub(crate) fn encode_project_role_cursor(
    audience: &str,
    organization_id: OrganizationId,
    project_id: ProjectId,
    position: ProjectRolePagePosition,
) -> Result<String, ConditionalError> {
    let bytes = serde_json::to_vec(&ProjectRoleCursor {
        v: 1,
        audience: audience.to_owned(),
        organization_id: organization_id.to_string(),
        project_id: project_id.to_string(),
        created_at: position.created_at.to_string(),
        id: position.id.to_string(),
    })
    .map_err(|_| ConditionalError::Invalid)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

pub(crate) fn decode_project_role_cursor(
    cursor: Option<&str>,
    audience: &str,
    organization_id: OrganizationId,
    project_id: ProjectId,
) -> Result<Option<ProjectRolePagePosition>, ConditionalError> {
    let Some(cursor) = cursor else {
        return Ok(None);
    };
    if cursor.is_empty() || cursor.len() > CURSOR_MAX_BYTES {
        return Err(ConditionalError::Invalid);
    }
    let bytes = URL_SAFE_NO_PAD
        .decode(cursor)
        .map_err(|_| ConditionalError::Invalid)?;
    let value: ProjectRoleCursor =
        serde_json::from_slice(&bytes).map_err(|_| ConditionalError::Invalid)?;
    if value.v != 1
        || value.audience != audience
        || value.organization_id != organization_id.to_string()
        || value.project_id != project_id.to_string()
        || URL_SAFE_NO_PAD.encode(&bytes) != cursor
    {
        return Err(ConditionalError::Invalid);
    }
    Ok(Some(ProjectRolePagePosition {
        created_at: value
            .created_at
            .parse::<UtcTimestamp>()
            .map_err(|_| ConditionalError::Invalid)?,
        id: value
            .id
            .parse::<ProjectRoleAssignmentId>()
            .map_err(|_| ConditionalError::Invalid)?,
    }))
}

#[cfg(test)]
mod tests {
    use axum::http::{HeaderMap, HeaderValue, header};
    use linex_application::{
        MembershipPagePosition, OrganizationPagePosition, ProjectRolePagePosition,
    };
    use linex_domain::{
        MembershipId, OrganizationId, ProjectId, ProjectRoleAssignmentId, Revision, UtcTimestamp,
    };

    use super::{
        ConditionalError, decode_membership_cursor, decode_organization_cursor,
        decode_project_role_cursor, encode_membership_cursor, encode_organization_cursor,
        encode_project_role_cursor, idempotency, parse_if_match,
    };

    #[test]
    fn etags_and_idempotency_keys_are_canonical_and_bounded() {
        let mut headers = HeaderMap::new();
        headers.insert(header::IF_MATCH, HeaderValue::from_static("\"rev-17\""));
        assert_eq!(
            parse_if_match(&headers).unwrap(),
            Revision::new(17).unwrap()
        );
        headers.insert(
            super::IDEMPOTENCY_KEY,
            HeaderValue::from_static("abcdefghijklmnop"),
        );
        let first = idempotency(&headers, b"member.add", b"request").unwrap();
        let replay = idempotency(&headers, b"member.add", b"request").unwrap();
        assert_eq!(first, replay);
        headers.insert(super::IDEMPOTENCY_KEY, HeaderValue::from_static("short"));
        assert!(matches!(
            idempotency(&headers, b"member.add", b"request"),
            Err(ConditionalError::Invalid)
        ));
    }

    #[test]
    fn cursors_are_canonical_bounded_versioned_and_scope_bound() {
        let created_at = UtcTimestamp::from_unix_timestamp_micros(1_700_000_000_000_000).unwrap();
        let organization_id = OrganizationId::generate();
        let organization_cursor = encode_organization_cursor(
            "current-user",
            OrganizationPagePosition {
                created_at,
                id: organization_id,
            },
        )
        .unwrap();
        assert_eq!(
            decode_organization_cursor(Some(&organization_cursor), "current-user")
                .unwrap()
                .unwrap()
                .id,
            organization_id
        );
        assert!(matches!(
            decode_organization_cursor(Some(&organization_cursor), "platform-global"),
            Err(ConditionalError::Invalid)
        ));

        let membership_id = MembershipId::generate();
        let membership_cursor = encode_membership_cursor(
            organization_id,
            MembershipPagePosition {
                created_at,
                id: membership_id,
            },
        )
        .unwrap();
        assert_eq!(
            decode_membership_cursor(Some(&membership_cursor), organization_id)
                .unwrap()
                .unwrap()
                .id,
            membership_id
        );
        assert!(matches!(
            decode_membership_cursor(Some(&membership_cursor), OrganizationId::generate()),
            Err(ConditionalError::Invalid)
        ));
        assert!(matches!(
            decode_organization_cursor(Some(&"a".repeat(513)), "current-user"),
            Err(ConditionalError::Invalid)
        ));
        assert!(matches!(
            decode_organization_cursor(Some("not-a-canonical-cursor"), "current-user"),
            Err(ConditionalError::Invalid)
        ));

        let project_id = ProjectId::generate();
        let assignment_id = ProjectRoleAssignmentId::generate();
        let project_cursor = encode_project_role_cursor(
            "owner",
            organization_id,
            project_id,
            ProjectRolePagePosition {
                created_at,
                id: assignment_id,
            },
        )
        .unwrap();
        assert_eq!(
            decode_project_role_cursor(
                Some(&project_cursor),
                "owner",
                organization_id,
                project_id,
            )
            .unwrap()
            .unwrap()
            .id,
            assignment_id
        );
        assert!(decode_project_role_cursor(
            Some(&project_cursor),
            "admin",
            organization_id,
            project_id,
        )
        .is_err());
        assert!(
            decode_project_role_cursor(
                Some(&project_cursor),
                "owner",
                organization_id,
                ProjectId::generate(),
            )
            .is_err()
        );
    }
}
