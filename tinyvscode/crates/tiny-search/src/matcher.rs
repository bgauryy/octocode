//! The [`RegexMatcher`] built from a [`Query`].

use anyhow::{Context, Result};
use grep_regex::{RegexMatcher, RegexMatcherBuilder};

use crate::query::Query;

pub(crate) fn matcher(query: &Query) -> Result<RegexMatcher> {
    RegexMatcherBuilder::new()
        .case_smart(!query.match_case)
        .fixed_strings(!query.regex)
        .word(query.whole_word)
        .multi_line(true)
        .crlf(true)
        // Lines are searched without crossing line breaks, enabling SIMD prefilters.
        .line_terminator(Some(b'\n'))
        .build(&query.text)
        .context("not a valid regular expression")
}
