//! GitHub provider adapters.
//!
//! Human OAuth identity is deliberately isolated from the future GitHub App
//! credential path. This crate contains no repository integration in M2.1.

mod dto;
mod oauth;

pub use oauth::{GitHubOAuthAdapter, GitHubOAuthEndpoints};
