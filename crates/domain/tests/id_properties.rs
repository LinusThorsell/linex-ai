use core::{fmt::Debug, str::FromStr};
use std::collections::HashSet;

use linex_domain::{
    CorrelationId, DomainEventId, ExecutionId, InvalidUuidV7, OAuthAttemptId, OrganizationId,
    ProjectId, ProjectRoleAssignmentId, SessionId, TaskId, UserId,
};
use proptest::prelude::*;
use serde::{Serialize, de::DeserializeOwned};
use uuid::{Uuid, Version};

const FIXED_UUID_V7: &str = "01890e02-6c9b-7cc6-b5c6-11c0e09ea9a9";

fn assert_contract<T>()
where
    T: Copy + Debug + Eq + FromStr<Err = InvalidUuidV7> + Serialize + DeserializeOwned,
{
    let parsed = FIXED_UUID_V7
        .parse::<T>()
        .expect("fixture is canonical UUIDv7");
    let encoded = serde_json::to_string(&parsed).expect("typed ID serializes");
    assert_eq!(encoded, format!("\"{FIXED_UUID_V7}\""));
    let decoded = serde_json::from_str::<T>(&encoded).expect("typed ID deserializes");
    assert_eq!(decoded, parsed);
}

#[test]
fn every_identifier_has_the_same_canonical_contract() {
    assert_contract::<OrganizationId>();
    assert_contract::<UserId>();
    assert_contract::<ProjectId>();
    assert_contract::<ProjectRoleAssignmentId>();
    assert_contract::<TaskId>();
    assert_contract::<ExecutionId>();
    assert_contract::<DomainEventId>();
    assert_contract::<CorrelationId>();
    assert_contract::<OAuthAttemptId>();
    assert_contract::<SessionId>();
}

#[test]
fn parsing_rejects_non_v7_wrong_variant_and_noncanonical_text() {
    assert_eq!(
        "550e8400-e29b-41d4-a716-446655440000".parse::<TaskId>(),
        Err(InvalidUuidV7::WrongVersion)
    );

    let mut wrong_variant = Uuid::parse_str(FIXED_UUID_V7)
        .expect("fixture is a UUID")
        .into_bytes();
    wrong_variant[8] &= 0x3f;
    assert_eq!(
        TaskId::from_uuid(Uuid::from_bytes(wrong_variant)),
        Err(InvalidUuidV7::WrongVariant)
    );

    assert_eq!(
        FIXED_UUID_V7.to_uppercase().parse::<TaskId>(),
        Err(InvalidUuidV7::NonCanonical)
    );
    assert_eq!(
        FIXED_UUID_V7.replace('-', "").parse::<TaskId>(),
        Err(InvalidUuidV7::NonCanonical)
    );
    assert_eq!(
        "not-a-uuid".parse::<TaskId>(),
        Err(InvalidUuidV7::InvalidSyntax)
    );
}

#[test]
fn process_generated_ids_are_unique_v7_and_strictly_ordered() {
    let generated = (0..1_024)
        .map(|_| ExecutionId::generate())
        .collect::<Vec<_>>();
    assert!(generated.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(
        generated
            .iter()
            .all(|id| id.as_uuid().get_version() == Some(Version::SortRand))
    );
    assert_eq!(
        generated.iter().copied().collect::<HashSet<_>>().len(),
        generated.len()
    );
}

proptest! {
    #[test]
    fn arbitrary_valid_v7_bytes_round_trip(raw in any::<u128>()) {
        let mut bytes = raw.to_be_bytes();
        bytes[6] = (bytes[6] & 0x0f) | 0x70;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        let uuid = Uuid::from_bytes(bytes);
        let id = TaskId::from_uuid(uuid).expect("version and variant bits were set");
        let text = id.to_string();

        prop_assert_eq!(text.len(), 36);
        prop_assert_eq!(text.parse::<TaskId>(), Ok(id));
        prop_assert_eq!(Uuid::from(id), uuid);
    }
}
