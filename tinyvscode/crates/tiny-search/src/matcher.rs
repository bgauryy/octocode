//! The matcher built from a [`Query`], and the sink that turns matching lines into [`Match`]es.

use std::io;
use std::path::Path;

use anyhow::{Context, Result};
use grep_matcher::Matcher;
use grep_regex::{RegexMatcher, RegexMatcherBuilder};
use grep_searcher::{Searcher, Sink, SinkMatch};

use crate::query::{MAX_MATCHES, Match, Query};
use crate::shape::shape;

pub(crate) fn matcher(query: &Query) -> Result<RegexMatcher> {
    RegexMatcherBuilder::new()
        .case_smart(!query.match_case)
        .fixed_strings(!query.regex)
        .word(query.whole_word)
        // Lines are searched one at a time, so a match never spans a line break.
        .line_terminator(Some(b'\n'))
        .build(&query.text)
        .context("not a valid regular expression")
}

/// Collects the matching lines of one file.
pub(crate) struct Lines<'a> {
    pub(crate) matcher: &'a RegexMatcher,
    pub(crate) path: &'a Path,
    pub(crate) found: Vec<Match>,
}

impl Sink for Lines<'_> {
    type Error = io::Error;

    fn matched(&mut self, _: &Searcher, found: &SinkMatch<'_>) -> Result<bool, io::Error> {
        // Without its line break, as the searcher matched it: `$` matches at the end.
        let line = found.bytes();
        let line = line.strip_suffix(b"\n").unwrap_or(line);
        let hit = self
            .matcher
            .find(line)
            .map_err(io::Error::other)?
            .map(|at| (at.start(), at.end()));
        let (text, hit) = shape(line, hit);
        self.found.push(Match {
            path: self.path.to_owned(),
            line: found
                .line_number()
                .map_or(0, |line| u32::try_from(line).unwrap_or(u32::MAX)),
            text,
            hit,
        });
        // One file never needs more than the whole search keeps (one more shows "more").
        Ok(self.found.len() <= MAX_MATCHES)
    }
}
