use serde::Deserialize;
use zeroize::Zeroize;

#[derive(Deserialize)]
#[serde(untagged)]
pub(crate) enum TokenExchangeResponse {
    Token(TokenResponse),
    Error(TokenErrorResponse),
}

#[derive(Deserialize)]
pub(crate) struct TokenErrorResponse {
    pub(crate) error: String,
}

#[derive(Deserialize)]
pub(crate) struct TokenResponse {
    pub(crate) access_token: String,
    pub(crate) scope: String,
    pub(crate) token_type: String,
    #[serde(default)]
    pub(crate) refresh_token: Option<String>,
}

impl Drop for TokenResponse {
    fn drop(&mut self) {
        self.access_token.zeroize();
        self.refresh_token.zeroize();
    }
}

#[derive(Deserialize)]
pub(crate) struct UserResponse {
    pub(crate) id: i64,
    pub(crate) login: String,
    pub(crate) name: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct EmailResponse {
    pub(crate) email: String,
    pub(crate) verified: bool,
    pub(crate) primary: bool,
}
