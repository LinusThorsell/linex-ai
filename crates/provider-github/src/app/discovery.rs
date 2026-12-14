//! Candidate discovery through actor-scoped App consent, before any connection exists.
use std::collections::BTreeSet;

use super::{
    FailureKind, GitHubAppAdapter, MAX_ITEMS, Observation, Operation, PAGE_SIZE, ProviderFailure,
    ProviderResult, RequestAdmission, TenantContext, dto, external_id, failure, metadata,
    safe_text, sanitize_result, validate_page,
};
use linex_application::ports::providers::{
    GitInstallationDiscoveryAccess, InstallationAuthorization, InstallationCandidate,
    InstallationDiscoveryScope,
};

const OP: Operation = Operation::GitInstallationAuthorization;

impl GitHubAppAdapter {
    pub(super) async fn discover_installations_inner(
        &self,
        context: TenantContext,
        scope: InstallationDiscoveryScope,
        authorization: InstallationAuthorization,
        access: &dyn GitInstallationDiscoveryAccess,
    ) -> ProviderResult<Vec<InstallationCandidate>> {
        if scope.actor != authorization.expected_actor || scope.app_id != self.app_id {
            return Err(failure(OP, FailureKind::Denied));
        }
        let admission = RequestAdmission::Discovery { scope, access };
        let token = self
            .exchange_user_token(context, admission, &authorization)
            .await?;
        let mut result = self
            .discover_with_token(
                context,
                admission,
                &authorization,
                &token.access,
                &token.refresh,
            )
            .await;
        let code = zeroize::Zeroizing::new(
            authorization
                .code
                .expose_text()
                .unwrap_or_default()
                .to_owned(),
        );
        let verifier = zeroize::Zeroizing::new(
            authorization
                .pkce_verifier
                .expose_text()
                .unwrap_or_default()
                .to_owned(),
        );
        sanitize_result(
            &mut result,
            &[&token.access, &token.refresh, &code, &verifier],
        );
        result
    }

    async fn discover_with_token(
        &self,
        context: TenantContext,
        admission: RequestAdmission<'_>,
        authorization: &InstallationAuthorization,
        token: &str,
        refresh: &str,
    ) -> ProviderResult<Vec<InstallationCandidate>> {
        let user: dto::User = self
            .send_request(context, admission, self.get("user", token), OP)
            .await?
            .value;
        if user.id != authorization.expected_actor.get() {
            return Err(failure(OP, FailureKind::Denied));
        }
        let installations = self
            .accessible_installations(context, admission, token)
            .await?;
        let eligible = installations.into_iter().filter(|installation| {
            installation.app_id == self.app_id
                && installation.repository_selection == "selected"
                && installation.suspended_at.is_none()
        });
        let secrets = [
            token,
            refresh,
            self.client_secret
                .expose_text()
                .map_err(|_| failure(OP, FailureKind::Permanent))?,
            authorization
                .code
                .expose_text()
                .map_err(|_| failure(OP, FailureKind::InvalidInput))?,
            authorization
                .pkce_verifier
                .expose_text()
                .map_err(|_| failure(OP, FailureKind::InvalidInput))?,
        ];
        let mut candidates = Vec::new();
        for installation in eligible {
            external_id(installation.account.id, OP)?;
            if self
                .can_administer_repository(context, admission, &installation, token)
                .await?
            {
                candidates.push(InstallationCandidate {
                    installation_id: external_id(installation.id, OP)?,
                    account_name: safe_text(installation.account.login, &secrets, OP)?,
                });
            }
        }
        candidates.sort_by(|left, right| left.installation_id.cmp(&right.installation_id));
        Ok(Observation {
            value: candidates,
            metadata: metadata(OP),
        })
    }

    async fn can_administer_repository(
        &self,
        context: TenantContext,
        admission: RequestAdmission<'_>,
        installation: &dto::Installation,
        token: &str,
    ) -> Result<bool, ProviderFailure> {
        let mut seen = BTreeSet::new();
        let mut expected = None;
        for page in 1..=MAX_ITEMS / PAGE_SIZE {
            let path = format!(
                "user/installations/{}/repositories?per_page={PAGE_SIZE}&page={page}",
                installation.id,
            );
            let result: dto::Repositories = self
                .send_request(context, admission, self.get(&path, token), OP)
                .await?
                .value;
            validate_page(
                result.total_count,
                result.repositories.len(),
                seen.len(),
                &mut expected,
                OP,
            )?;
            let mut can_administer = false;
            for repository in result.repositories {
                if repository.owner.id != installation.account.id
                    || repository.id <= 0
                    || !seen.insert(repository.id)
                {
                    return Err(failure(OP, FailureKind::InvalidData));
                }
                can_administer |= repository
                    .permissions
                    .is_some_and(|permissions| permissions.admin);
            }
            if can_administer {
                return Ok(true);
            }
            if seen.len() == result.total_count {
                return Ok(false);
            }
        }
        Err(failure(OP, FailureKind::InvalidData))
    }
}
