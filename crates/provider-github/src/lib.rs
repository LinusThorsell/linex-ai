//! GitHub provider adapters.
//!
//! Human OAuth identity and GitHub App authorization use independent clients
//! and credentials. Neither exports a provider token.

mod app;
mod dto;
mod oauth;

pub use app::{
    GITHUB_APP_API_VERSION, GitHubAppAdapter, GitHubAppFactory, GitHubAppWebhookVerifier,
};
pub use oauth::{GITHUB_OAUTH_ISSUER, GitHubOAuthAdapter, GitHubOAuthEndpoints};
