use super::ArtifactError;
use octocode_contract_types::ErrorCode;
use octocode_io::budget::RequestBudget;
use secrecy::SecretString;
use std::fmt;
use std::future::Future;
use std::net::SocketAddr;
use std::ops::ControlFlow;
use std::pin::Pin;
use url::Url;

mod client;
mod system;

pub use client::rejection_detail;
pub(crate) use client::{RegistryClient, RegistryLifetime, Reread, View};
pub use system::SystemArtifactHttp;

pub const JSON: &str = "application/json";
/// npm's abbreviated packument: versions and dist-tags without readmes.
pub(crate) const NPM_INSTALL_JSON: &str = "application/vnd.npm.install-v1+json";

pub(crate) type ArtifactHttpFuture<'a> =
    Pin<Box<dyn Future<Output = Result<ArtifactHttpResponse, ArtifactError>> + Send + 'a>>;

#[derive(Clone)]
pub struct ArtifactHttpRequest {
    pub url: Url,
    pub accept: &'static str,
    pub authorization: Option<SecretString>,
    pub dns_pin: Option<DnsPin>,
    /// Asks the registry to confirm a kept answer instead of sending it again.
    pub validator: Option<(reqwest::header::HeaderName, String)>,
}

impl fmt::Debug for ArtifactHttpRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ArtifactHttpRequest")
            .field("url", &self.url)
            .field("accept", &self.accept)
            .field(
                "authorization",
                &self.authorization.as_ref().map(|_| "[REDACTED]"),
            )
            .finish()
    }
}

/// A custom registry DNS result that was checked by the registry policy and
/// must be reused for the actual connection. Reusing these exact addresses
/// closes the validation-to-connect DNS rebinding window.
#[derive(Clone, Debug)]
pub struct DnsPin {
    pub host: String,
    pub addresses: Vec<SocketAddr>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ArtifactHttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
    /// Freshness headers and, on a 429, a normalized retry-after in seconds.
    pub headers: Vec<(String, String)>,
}

/// The response headers a kept registry answer needs.
pub(crate) const FRESHNESS_HEADERS: [&str; 6] = [
    "cache-control",
    "date",
    "age",
    "etag",
    "last-modified",
    "vary",
];

/// Takes one body chunk; `Break` ends the read before the body does.
pub(crate) type BodySink<'a> = &'a mut (dyn FnMut(&[u8]) -> ControlFlow<()> + Send);
pub(crate) type StatusFuture<'a> =
    Pin<Box<dyn Future<Output = Result<u16, ArtifactError>> + Send + 'a>>;

pub trait ArtifactHttp: Send + Sync {
    fn get<'a>(
        &'a self,
        request: ArtifactHttpRequest,
        budget: &'a RequestBudget,
    ) -> ArtifactHttpFuture<'a>;

    /// POSTs a JSON `body` that only reads, so a retry is safe. Only the
    /// system client and a test's double send one.
    fn post<'a>(
        &'a self,
        _request: ArtifactHttpRequest,
        _body: Vec<u8>,
        _budget: &'a RequestBudget,
    ) -> ArtifactHttpFuture<'a> {
        Box::pin(async {
            Err(ArtifactError::new(
                ErrorCode::ProviderError,
                "This registry client does not POST.",
            ))
        })
    }

    /// Feeds a 2xx body to `sink` as it arrives, until the sink breaks or
    /// the body ends, and returns the answer's status (another status feeds
    /// nothing). By default the whole body is read with [`Self::get`] and
    /// fed once.
    fn stream<'a>(
        &'a self,
        request: ArtifactHttpRequest,
        budget: &'a RequestBudget,
        sink: BodySink<'a>,
    ) -> StatusFuture<'a> {
        Box::pin(async move {
            let response = self.get(request, budget).await?;
            if (200..300).contains(&response.status) {
                let _ = sink(&response.body);
            }
            Ok(response.status)
        })
    }
}

#[cfg(test)]
mod post_tests;

#[cfg(test)]
mod tests;
