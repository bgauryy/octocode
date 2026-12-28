//! One predicate for slash-separated paths below the caller's search base.
//! Apply it to candidate entries, never to decide which directories to enter.

use crate::error::{Error, ErrorKind};
use regex::Regex;

/// An absent path filter accepts every entry without compiling a regex.
#[derive(Clone, Debug, Default)]
pub struct PathRegex(Option<Regex>);

impl PathRegex {
    /// The schema excludes empty strings. Only the Rust engine decides
    /// whether a pattern is valid, including its Unicode and inline flags.
    pub fn compile(pattern: Option<&str>) -> Result<Self, Error> {
        pattern
            .map(Regex::new)
            .transpose()
            .map(Self)
            .map_err(|error| {
                Error::with_kind(
                    ErrorKind::InvalidPattern,
                    format!("pathRegex is not a valid Rust regex: {error}"),
                )
            })
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    pub fn matches(&self, relative: &str) -> bool {
        self.0.as_ref().is_none_or(|regex| regex.is_match(relative))
    }
}
