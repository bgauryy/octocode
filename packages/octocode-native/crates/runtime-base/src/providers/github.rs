//! GitHub host integration: credential policy, OAuth, and relative query dates.
mod auth;
mod dates;
pub mod login;

pub use auth::{
    AuthMode, AuthSelection, Authentication, CallSelection, CredentialStore, OAuthToken,
    StoredCredentials, configured_credential_host,
};
pub use dates::utc_timestamp;

pub use crate::response::rows::{GITHUB_LOGIN_COMMAND, GITHUB_TOKEN_GUIDE};

#[cfg(test)]
mod guide_tests;
