use serde::Deserialize;
use std::collections::BTreeMap;
use zeroize::Zeroize;

#[derive(Deserialize)]
pub(super) struct ErrorBody {
    pub message: String,
}
impl Drop for ErrorBody {
    fn drop(&mut self) {
        self.message.zeroize();
    }
}

#[derive(Deserialize)]
pub(super) struct User {
    pub id: i64,
}

#[derive(Deserialize)]
pub(super) struct Account {
    pub id: i64,
    pub login: String,
}

#[derive(Deserialize)]
pub(super) struct Installation {
    pub id: i64,
    pub app_id: u64,
    pub account: Account,
    pub repository_selection: String,
    pub permissions: BTreeMap<String, String>,
    #[serde(deserialize_with = "required_nullable")]
    pub suspended_at: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct Installations {
    pub total_count: usize,
    pub installations: Vec<Installation>,
}

#[derive(Deserialize)]
pub(super) struct Repo {
    pub id: i64,
    pub full_name: String,
    #[serde(deserialize_with = "required_nullable")]
    pub default_branch: Option<String>,
    pub owner: Account,
    pub archived: bool,
    pub disabled: bool,
    pub permissions: Option<RepositoryPermissions>,
}

#[derive(Deserialize)]
pub(super) struct RepositoryPermissions {
    pub admin: bool,
}

#[derive(Deserialize)]
pub(super) struct Repositories {
    pub total_count: usize,
    pub repositories: Vec<Repo>,
}

#[derive(Deserialize)]
pub(super) struct UserToken {
    pub access_token: String,
    pub token_type: String,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
}
impl Drop for UserToken {
    fn drop(&mut self) {
        self.access_token.zeroize();
        self.refresh_token.zeroize();
    }
}

#[derive(Deserialize)]
pub(super) struct InstallationToken {
    pub token: String,
    pub expires_at: String,
    pub permissions: BTreeMap<String, String>,
    pub repository_selection: String,
    pub repositories: Vec<TokenRepository>,
}
#[derive(Deserialize)]
pub(super) struct TokenRepository {
    pub id: i64,
}
impl Drop for InstallationToken {
    fn drop(&mut self) {
        self.token.zeroize();
    }
}

fn required_nullable<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    Option::<String>::deserialize(deserializer)
}
