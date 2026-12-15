//! Outer composition and HTTP transport for the Linex Manager modular monolith.

pub mod auth;
pub mod codex_auth;
pub mod config;
pub mod database;
pub mod encryption;
pub mod http;
pub mod object_storage;
pub mod openapi;
pub mod script_syntax;
pub mod shutdown;
pub mod telemetry;

pub mod oci;

#[cfg(unix)]
pub mod stage_environment;
