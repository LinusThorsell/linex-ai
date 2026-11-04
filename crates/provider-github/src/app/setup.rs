use super::{
    API, BoxFuture, DeserializeOwned, Duration, FailureKind, GITHUB_APP_API_VERSION,
    GitHubAppAdapter, InstallationRequestTarget, MAX_ITEMS, Observation, Operation, PAGE_SIZE,
    ProviderFailure, ProviderResult, RefName, RepositoryAccessOperation, Resource, TenantContext,
    TokenRequest, Url, UtcTimestamp, Zeroizing, dto, failure, header, normalize_permissions,
    normalize_repository, numeric_id, permission_payload, sanitize_metadata, valid_token,
    validate_scope,
};
use linex_application::ports::providers::{CommitId, GitSetupInspection, GitSetupProvider};
use serde::Deserialize;
#[derive(Deserialize)]
struct Branch {
    name: String,
    commit: Commit,
}
#[derive(Deserialize)]
struct Commit {
    sha: String,
}
#[derive(Deserialize)]
struct Rule {
    #[serde(rename = "type")]
    kind: String,
}
impl GitHubAppAdapter {
    async fn setup_request<T: DeserializeOwned>(
        &self,
        context: TenantContext,
        repository: &Resource,
        request: reqwest::RequestBuilder,
    ) -> ProviderResult<T> {
        self.admitted_request(
            context,
            &repository.scope,
            InstallationRequestTarget::InspectSetupRepository(repository.id.clone()),
            request,
            Operation::GitSetupRead,
        )
        .await
    }
    async fn setup_token(
        &self,
        context: TenantContext,
        resource: &Resource,
    ) -> Result<(Zeroizing<String>, Zeroizing<String>, dto::Installation), ProviderFailure> {
        let op = Operation::GitSetupRead;
        validate_scope(context, &resource.scope, op)?;
        let installation_id = numeric_id(resource.scope.namespace.as_str(), op)?;
        let repository_id = numeric_id(resource.id.as_str(), op)?;
        let jwt = self
            .signer
            .jwt(self.clock.now().as_offset_datetime().unix_timestamp())?;
        let installation: dto::Installation = self
            .setup_request(
                context,
                resource,
                self.get(&format!("app/installations/{installation_id}"), &jwt),
            )
            .await?
            .value;
        if installation.id != installation_id
            || installation.app_id != self.app_id
            || installation.repository_selection != "selected"
            || installation.suspended_at.is_some()
        {
            return Err(failure(op, FailureKind::Denied));
        }
        let permissions = permission_payload(RepositoryAccessOperation::InspectSetup.permissions());
        let payload = serde_json::to_vec(&TokenRequest {
            repository_ids: [repository_id],
            permissions: &permissions,
        })
        .map_err(|_| failure(op, FailureKind::Permanent))?;
        let request = self
            .client
            .post(format!(
                "{API}app/installations/{installation_id}/access_tokens"
            ))
            .header(header::ACCEPT, "application/vnd.github+json")
            .header(header::CONTENT_TYPE, "application/json")
            .header("X-GitHub-Api-Version", GITHUB_APP_API_VERSION)
            .bearer_auth(jwt.as_str())
            .body(payload);
        let mut token: dto::InstallationToken =
            self.setup_request(context, resource, request).await?.value;
        let expiry: UtcTimestamp = token
            .expires_at
            .parse()
            .map_err(|_| failure(op, FailureKind::InvalidData))?;
        let remaining = expiry.as_offset_datetime().unix_timestamp()
            - self.clock.now().as_offset_datetime().unix_timestamp();
        if !valid_token(token.token.as_bytes())
            || token.repository_selection != "selected"
            || token.repositories.len() != 1
            || token.repositories[0].id != repository_id
            || token.permissions != permissions
            || !(1..=3600).contains(&remaining)
        {
            return Err(failure(op, FailureKind::InvalidData));
        }
        Ok((
            Zeroizing::new(core::mem::take(&mut token.token)),
            jwt,
            installation,
        ))
    }
    fn setup_url(owner: &str, name: &str, segments: &[&str]) -> Result<Url, ProviderFailure> {
        let op = Operation::GitSetupRead;
        let mut url = Url::parse(API).map_err(|_| failure(op, FailureKind::Permanent))?;
        url.path_segments_mut()
            .map_err(|()| failure(op, FailureKind::InvalidInput))?
            .extend(["repos", owner, name])
            .extend(segments);
        Ok(url)
    }
    async fn setup_read<T: DeserializeOwned>(
        &self,
        context: TenantContext,
        resource: &Resource,
        request: reqwest::RequestBuilder,
        token: &str,
        jwt: &str,
    ) -> ProviderResult<T> {
        let mut result = self.setup_request(context, resource, request).await;
        let secrets = [
            Zeroizing::new(token.to_owned()),
            Zeroizing::new(jwt.to_owned()),
        ];
        match &mut result {
            Ok(observation) => sanitize_metadata(&mut observation.metadata, &secrets),
            Err(error) => sanitize_metadata(&mut error.metadata, &secrets),
        }
        result
    }
    async fn setup_inner(
        &self,
        context: TenantContext,
        resource: &Resource,
        reference: Option<&RefName>,
    ) -> ProviderResult<GitSetupInspection> {
        let op = Operation::GitSetupRead;
        let (token, jwt, installation) = self.setup_token(context, resource).await?;
        let mut listed: Observation<dto::Repositories> = self
            .setup_read(
                context,
                resource,
                self.get("installation/repositories?per_page=100&page=1", &token),
                &token,
                &jwt,
            )
            .await?;
        if listed.value.total_count != 1 || listed.value.repositories.len() != 1 {
            return Err(failure(op, FailureKind::InvalidData));
        }
        let raw = listed.value.repositories.remove(0);
        if raw.id != numeric_id(resource.id.as_str(), op)?
            || raw.owner.id != installation.account.id
        {
            return Err(failure(op, FailureKind::InvalidData));
        }
        let full_name = raw.full_name.clone();
        let repository = normalize_repository(
            raw,
            &resource.scope,
            &[
                token.as_str(),
                jwt.as_str(),
                self.client_secret.expose_text().unwrap_or_default(),
            ],
            op,
        )?;
        let reference = reference
            .cloned()
            .or_else(|| repository.default_ref.clone())
            .ok_or_else(|| failure(op, FailureKind::Missing))?;
        let (owner, name) = full_name
            .split_once('/')
            .ok_or_else(|| failure(op, FailureKind::InvalidData))?;
        if owner.is_empty()
            || name.is_empty()
            || name.contains('/')
            || [".", ".."].contains(&owner)
            || [".", ".."].contains(&name)
        {
            return Err(failure(op, FailureKind::InvalidData));
        }
        let branch_url = Self::setup_url(owner, name, &["branches", reference.as_str()])?;
        let branch: Observation<Branch> = self
            .setup_read(
                context,
                resource,
                self.get(
                    branch_url
                        .as_str()
                        .strip_prefix(API)
                        .ok_or_else(|| failure(op, FailureKind::InvalidInput))?,
                    &token,
                ),
                &token,
                &jwt,
            )
            .await?;
        if branch.value.name != reference.as_str() {
            return Err(failure(op, FailureKind::InvalidData));
        }
        let commit = CommitId::new(branch.value.commit.sha)
            .map_err(|_| failure(op, FailureKind::InvalidData))?;
        let rules = self
            .setup_rules(context, resource, (owner, name), &reference, (&token, &jwt))
            .await?;
        Ok(Observation {
            value: GitSetupInspection {
                repository,
                permissions: normalize_permissions(&installation.permissions, op)?,
                reference,
                commit,
                ruleset_signatures_required: rules.value,
            },
            metadata: rules.metadata,
        })
    }
    async fn setup_rules(
        &self,
        context: TenantContext,
        resource: &Resource,
        repository_path: (&str, &str),
        reference: &RefName,
        credentials: (&str, &str),
    ) -> ProviderResult<bool> {
        let op = Operation::GitSetupRead;
        let (token, jwt) = credentials;
        let mut signatures = false;
        let mut count = 0;
        for page in 1..=MAX_ITEMS / PAGE_SIZE + 1 {
            let mut rules_url = Self::setup_url(
                repository_path.0,
                repository_path.1,
                &["rules", "branches", reference.as_str()],
            )?;
            rules_url
                .query_pairs_mut()
                .append_pair("per_page", &PAGE_SIZE.to_string())
                .append_pair("page", &page.to_string());
            let rules: Observation<Vec<Rule>> = self
                .setup_read(
                    context,
                    resource,
                    self.get(
                        rules_url
                            .as_str()
                            .strip_prefix(API)
                            .ok_or_else(|| failure(op, FailureKind::InvalidInput))?,
                        token,
                    ),
                    token,
                    jwt,
                )
                .await?;
            count += rules.value.len();
            if rules.value.len() > PAGE_SIZE || count > MAX_ITEMS {
                return Err(failure(op, FailureKind::InvalidData));
            }
            signatures |= rules
                .value
                .iter()
                .any(|rule| rule.kind == "required_signatures");
            if rules.value.len() < PAGE_SIZE {
                return Ok(Observation {
                    value: signatures,
                    metadata: rules.metadata,
                });
            }
        }
        Err(failure(op, FailureKind::InvalidData))
    }
}
impl GitSetupProvider for GitHubAppAdapter {
    fn inspect_setup<'a>(
        &'a self,
        context: TenantContext,
        repository: &'a Resource,
        reference: Option<&'a RefName>,
    ) -> BoxFuture<'a, ProviderResult<GitSetupInspection>> {
        Box::pin(async move {
            tokio::time::timeout(
                Duration::from_secs(30),
                self.setup_inner(context, repository, reference),
            )
            .await
            .map_err(|_| failure(Operation::GitSetupRead, FailureKind::Transient))?
        })
    }
}
