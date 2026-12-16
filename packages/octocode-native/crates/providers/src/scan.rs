//! Content-security helpers for provider payloads, bridging
//! [`ContentScan`] refusals into [`ProviderError`].
use octocode_github::{ProviderError, ProviderErrorKind};
use octocode_runtime_base::security::scan::ContentScan;
use octocode_runtime_base::security::{placeholders_in, sanitize_json};
use std::path::Path;

/// [`ContentScan::sanitize`] of provider text: the redacted text, or the
/// scanner's refusal message as a `Validation` provider error.
pub fn sanitize_provider_text(
    security: &(impl ContentScan + ?Sized),
    text: &str,
    path: &Path,
) -> Result<String, ProviderError> {
    security
        .sanitize(text, path)
        .map(|(text, _)| text)
        .map_err(|(_, message)| ProviderError::new(ProviderErrorKind::Validation, message))
}

/// Every string leaf of provider `value` sanitized as [`sanitize_provider_text`]
/// at `path`, through the one response walker ([`sanitize_json`]): a
/// value redacted where its context shows is redacted wherever else the
/// payload repeats it bare, so a secret named in a body that a row never
/// shows still redacts its bare copy in a title. Returns how many values it
/// replaced by placeholders.
pub fn sanitize_provider_json(
    security: &impl ContentScan,
    value: &mut serde_json::Value,
    path: &Path,
) -> Result<usize, ProviderError> {
    let before = placeholders_in(value);
    sanitize_json(value, &mut |text, _| {
        sanitize_provider_text(security, text, path)
    })?;
    Ok(placeholders_in(value).saturating_sub(before))
}

#[cfg(test)]
mod tests;
