//! `octocode-security` — secret detection and content redaction.
//!
//! `patterns.rs` is the one list of known secret formats; `build.rs` derives the
//! detector's prescan gate from it. Only what a pattern matches is redacted.
//! The crate depends on no other Octocode crate, so any Rust project can use it.
// A library: output goes through its callers, never to stdout/stderr.
#![deny(clippy::print_stdout, clippy::print_stderr)]
// Numeric conversions are explicit (`try_from` with a stated outcome): a
// lossy `as` cast fails CI (`-D warnings`). Tests may cast fixture values.
#![cfg_attr(
    not(test),
    warn(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_possible_wrap
    )
)]

pub(crate) mod detector;
mod edits;
pub(crate) mod patterns;
mod repeats;
pub mod sanitizer;
pub mod types;

pub use detector::{
    KeptBytes, LONG_LINE_BYTES, LONGEST_BOUNDED_MATCH, LongLine, MAX_CONTENT_SIZE, SecretSpan,
    ValueForm, on_kept_caches, secret_spans, secret_spans_in,
};
pub use edits::Edits;
pub use repeats::repeats;

/// A scan that failed: the detector panicked on pathological input. Callers
/// fail closed ([`SANITIZER_FAILURE_PLACEHOLDER`]).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Error {
    reason: String,
}

impl Error {
    pub(crate) fn new(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.reason)
    }
}

impl std::error::Error for Error {}

/// The result of a scan that can fail ([`Error`]).
pub type Result<T> = std::result::Result<T, Error>;

/// Prefix of detector placeholders (`[REDACTED-<NAME>]`).
pub const REDACTION_PREFIX: &str = "[REDACTED";

/// The placeholder that stands in for a secret of kind `name`.
pub fn redaction_placeholder(name: &str) -> String {
    format!("{REDACTION_PREFIX}-{}]", name.to_ascii_uppercase())
}

/// The placeholder of every detector pattern: what the detector writes in
/// place of a value it hides.
pub fn pattern_placeholders() -> &'static [String] {
    &detector::REPLACEMENTS
}

/// A digest of the known-format list (every pattern's name and regex, in
/// order): what a scrub of a text depends on besides the text. Two builds
/// with equal digests hide the same spans of the same source, so a result
/// derived from scrubbed text is reusable exactly while it is equal.
pub fn patterns_identity() -> &'static str {
    static IDENTITY: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        let list: Vec<(&str, &str)> = patterns::PATTERNS
            .iter()
            .map(|pattern| (pattern.name, pattern.regex))
            .collect();
        // A bare value after a label is judged by the source's file kind
        // ([`detector::ValueForm`]): part of what a scrub depends on.
        use sha2::Digest as _;
        hex::encode(sha2::Sha256::digest(
            format!("{list:?}:bare-by-file-kind").as_bytes(),
        ))
    });
    &IDENTITY
}

/// Prefix of placeholders replacing a whole content view.
pub const CONTENT_REDACTION_PREFIX: &str = "[CONTENT-REDACTED";

/// The whole-content placeholder when sanitizing failed: content fails closed.
pub const SANITIZER_FAILURE_PLACEHOLDER: &str = "[CONTENT-REDACTED-SANITIZER-FAILURE]";

/// Every detector and whole-content redaction placeholder.
#[expect(clippy::expect_used, reason = "static pattern, valid by construction")]
pub fn placeholder_regex() -> &'static regex::Regex {
    static PATTERN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(&format!(
            r"(?:{}|{})-[A-Z0-9_-]+\]",
            regex::escape(REDACTION_PREFIX),
            regex::escape(CONTENT_REDACTION_PREFIX)
        ))
        .expect("placeholder regex")
    });
    &PATTERN
}

#[cfg(test)]
mod placeholder_tests;
