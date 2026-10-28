use super::{ApiError, CorrelationId, ErrorCode, OrganizationId, ProviderConnectionId};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Cursor {
    pub v: u8,
    pub organization_id: OrganizationId,
    pub connection_id: Option<ProviderConnectionId>,
    pub after: String,
    pub limit: u16,
    pub revision: Option<i64>,
}
impl Cursor {
    pub fn encode(&self, id: CorrelationId) -> Result<String, ApiError> {
        serde_json::to_vec(self)
            .map(|v| URL_SAFE_NO_PAD.encode(v))
            .map_err(|_| ApiError::new(ErrorCode::InternalError, id))
    }
}
pub(super) fn decode(
    value: Option<String>,
    org: OrganizationId,
    connection: Option<ProviderConnectionId>,
    limit: u16,
    id: CorrelationId,
) -> Result<Option<Cursor>, ApiError> {
    let invalid = || ApiError::new(ErrorCode::InvalidRequest, id);
    if !(1..=100).contains(&limit) {
        return Err(invalid());
    }
    value
        .map(|value| {
            if value.len() > 1024 {
                return Err(invalid());
            }
            let bytes = URL_SAFE_NO_PAD.decode(&value).map_err(|_| invalid())?;
            if URL_SAFE_NO_PAD.encode(&bytes) != value {
                return Err(invalid());
            }
            let cursor: Cursor = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
            if cursor.v != 1
                || cursor.organization_id != org
                || cursor.connection_id != connection
                || cursor.limit != limit
                || (connection.is_some() != cursor.revision.is_some())
                || cursor.revision.is_some_and(|revision| revision <= 0)
            {
                return Err(invalid());
            }
            let valid_after = if connection.is_some() {
                cursor
                    .after
                    .parse::<i64>()
                    .is_ok_and(|id| id > 0 && id.to_string() == cursor.after)
            } else {
                cursor.after.parse::<ProviderConnectionId>().is_ok()
            };
            if !valid_after {
                return Err(invalid());
            }
            Ok(cursor)
        })
        .transpose()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cursors_are_canonical_bounded_and_bound_to_the_complete_selection_page() {
        let org = OrganizationId::generate();
        let connection = ProviderConnectionId::generate();
        let request = CorrelationId::generate();
        let mut cursor = Cursor {
            v: 1,
            organization_id: org,
            connection_id: Some(connection),
            after: "9007199254740993".to_owned(),
            limit: 25,
            revision: Some(3),
        };
        let encoded = cursor.encode(request).unwrap();
        assert_eq!(
            decode(Some(encoded.clone()), org, Some(connection), 25, request)
                .unwrap()
                .unwrap()
                .after,
            "9007199254740993"
        );
        for (org, c, limit) in [
            (OrganizationId::generate(), Some(connection), 25),
            (org, Some(ProviderConnectionId::generate()), 25),
            (org, None, 25),
            (org, Some(connection), 26),
        ] {
            assert!(decode(Some(encoded.clone()), org, c, limit, request).is_err());
        }
        for value in [
            format!("{encoded}="),
            "A".repeat(1025),
            "invalid".to_owned(),
        ] {
            assert!(decode(Some(value), org, Some(connection), 25, request).is_err());
        }
        cursor.revision = Some(0);
        assert!(
            decode(
                Some(cursor.encode(request).unwrap()),
                org,
                Some(connection),
                25,
                request
            )
            .is_err()
        );
        cursor.revision = Some(3);
        cursor.after = "0456".to_owned();
        assert!(
            decode(
                Some(cursor.encode(request).unwrap()),
                org,
                Some(connection),
                25,
                request
            )
            .is_err()
        );
        assert!(decode(None, org, None, 0, request).is_err());
        assert!(decode(None, org, None, 101, request).is_err());
    }
}
