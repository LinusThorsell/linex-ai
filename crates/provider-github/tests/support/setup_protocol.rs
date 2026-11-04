use super::*;
use linex_application::ports::providers::{CommitId, GitSetupProvider};
#[path = "../../../../tests/contract/providers/git_setup.rs"]
mod contract;
fn replies() -> Vec<Reply> {
    let mut replies = inspection_replies();
    let mut token: serde_json::Value = serde_json::from_str(&replies[1].body).unwrap();
    token["permissions"]["contents"] = "read".into();
    replies[1] = reply(token);
    replies.push(reply(
        serde_json::json!({"name":"main","commit":{"sha":"a".repeat(40)}}),
    ));
    replies.push(reply(serde_json::json!([])));
    replies
}

#[tokio::test]
async fn setup_refuses_excess_tokens_substituted_resources_and_guessed_authority() {
    for variant in 0..5 {
        let mut plan = replies();
        let index = if variant < 3 { 1 } else { 2 };
        let mut value: serde_json::Value = serde_json::from_str(&plan[index].body).unwrap();
        match variant {
            0 => value["permissions"]["issues"] = "write".into(),
            1 => value["repositories"] = serde_json::json!([{"id":456},{"id":789}]),
            2 => {
                value["expires_at"] =
                    UtcTimestamp::from_unix_timestamp_micros((NOW + 3601) * 1_000_000)
                        .unwrap()
                        .to_string()
                        .into();
            }
            3 => value["repositories"][0]["id"] = 789.into(),
            _ => value["repositories"][0]["full_name"] = "../substituted".into(),
        }
        plan[index] = reply(value);
        let f = fixture(plan).await;
        let ctx = context();
        let resource = Resource {
            scope: scope(ctx),
            id: ExternalId::new("456").unwrap(),
        };
        assert_eq!(
            f.adapter
                .inspect_setup(ctx, &resource, None)
                .await
                .unwrap_err()
                .kind,
            FailureKind::InvalidData
        );
        assert_eq!(f.requests.lock().unwrap().len(), index + 1);
    }
    let f = fixture(replies()).await;
    let ctx = context();
    let resource = Resource {
        scope: scope(ctx),
        id: ExternalId::new("789").unwrap(),
    };
    assert_eq!(
        f.adapter
            .inspect_setup(ctx, &resource, None)
            .await
            .unwrap_err()
            .kind,
        FailureKind::Denied
    );
    let foreign = context();
    assert_eq!(
        f.adapter
            .inspect_setup(foreign, &resource, None)
            .await
            .unwrap_err()
            .kind,
        FailureKind::Denied
    );
    assert!(f.requests.lock().unwrap().is_empty());
}
#[tokio::test]
async fn setup_reads_the_exact_branch_and_rules_with_one_repo_read_only_token() {
    let f = fixture(replies()).await;
    let ctx = context();
    let resource = Resource {
        scope: scope(ctx),
        id: ExternalId::new("456").unwrap(),
    };
    contract::inspection(
        &f.adapter,
        ctx,
        None,
        &contract::InspectionOracle {
            repository: resource,
            reference: RefName::new("main").unwrap(),
            commit: CommitId::new("a".repeat(40)).unwrap(),
            permissions: vec![
                PermissionRequirement {
                    permission: RepositoryPermission::Metadata,
                    level: PermissionLevel::Read,
                },
                PermissionRequirement {
                    permission: RepositoryPermission::Contents,
                    level: PermissionLevel::Write,
                },
            ],
            signatures_required: false,
        },
    )
    .await;
    let requests = f.requests.lock().unwrap();
    assert_eq!(requests.len(), 5);
    assert_eq!(
        requests[1].body,
        Some(
            serde_json::json!({"repository_ids":[456],"permissions":{"metadata":"read","contents":"read"}})
        )
    );
    assert!(
        requests[3]
            .line
            .contains("/repos/example-org/repo-456/branches/main")
    );
    assert!(
        requests[4]
            .line
            .contains("/rules/branches/main?per_page=100&page=1")
    );
    assert!(!format!("{requests:?}").contains(INSTALL_TOKEN));
}
#[tokio::test]
async fn setup_uses_configured_ref_and_reads_every_rules_page_before_qualifying() {
    let mut plan = replies();
    plan[3] =
        reply(serde_json::json!({"name":"release/candidate","commit":{"sha":"b".repeat(64)}}));
    plan[4] = reply(serde_json::json!(
        (0..100)
            .map(|n| serde_json::json!({"type":"required_status_checks","ruleset_id":n}))
            .collect::<Vec<_>>()
    ));
    plan.push(reply(
        serde_json::json!([{"type":"required_signatures","ruleset_id":101}]),
    ));
    let f = fixture(plan).await;
    let ctx = context();
    let resource = Resource {
        scope: scope(ctx),
        id: ExternalId::new("456").unwrap(),
    };
    let reference = RefName::new("release/candidate").unwrap();
    let result = f
        .adapter
        .inspect_setup(ctx, &resource, Some(&reference))
        .await
        .unwrap();
    assert_eq!(result.value.reference, reference);
    assert_eq!(result.value.commit.as_str(), "b".repeat(64));
    assert!(result.value.ruleset_signatures_required);
    let requests = f.requests.lock().unwrap();
    assert_eq!(requests.len(), 6);
    assert!(requests[3].line.contains("release%2Fcandidate"));
    assert!(requests[5].line.contains("page=2"));
}
#[tokio::test]
async fn setup_rejects_missing_empty_substituted_or_unverifiable_branches_and_rules() {
    for (index, replacement, kind) in [
        (
            3,
            Reply {
                status: 404,
                body: "{}".into(),
                headers: vec![],
                revoke: false,
            },
            FailureKind::Missing,
        ),
        (
            3,
            reply(serde_json::json!({"name":"different","commit":{"sha":"a".repeat(40)}})),
            FailureKind::InvalidData,
        ),
        (
            3,
            reply(serde_json::json!({"name":"main","commit":{"sha":"abbreviated"}})),
            FailureKind::InvalidData,
        ),
        (
            4,
            Reply {
                status: 403,
                body: "{}".into(),
                headers: vec![],
                revoke: false,
            },
            FailureKind::Denied,
        ),
        (
            4,
            Reply {
                status: 429,
                body: "{}".into(),
                headers: vec![("retry-after".into(), "60".into())],
                revoke: false,
            },
            FailureKind::Throttled,
        ),
        (
            4,
            Reply {
                status: 302,
                body: "{}".into(),
                headers: vec![("location".into(), "https://attacker.invalid/".into())],
                revoke: false,
            },
            FailureKind::InvalidData,
        ),
        (
            4,
            Reply {
                status: 200,
                body: "invalid".into(),
                headers: vec![],
                revoke: false,
            },
            FailureKind::InvalidData,
        ),
        (
            4,
            Reply {
                status: 200,
                body: "[]".into(),
                headers: vec![],
                revoke: true,
            },
            FailureKind::Denied,
        ),
    ] {
        let mut plan = replies();
        plan[index] = replacement;
        let f = fixture(plan).await;
        let ctx = context();
        let resource = Resource {
            scope: scope(ctx),
            id: ExternalId::new("456").unwrap(),
        };
        let error = f
            .adapter
            .inspect_setup(ctx, &resource, None)
            .await
            .unwrap_err();
        assert_eq!(error.kind, kind);
        assert!(!format!("{error:?}").contains(INSTALL_TOKEN));
    }
}
