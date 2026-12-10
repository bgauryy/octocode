//! The detector searches each pattern through `regex-automata`, with caches
//! kept between scans. Every fixture of this crate's tests reads exactly as it
//! read through the `regex` crate, one `Regex` per pattern and form: the same
//! spans, so the same redaction, byte for byte.

use super::super::prescan::prescan_candidates;
use super::super::regex_forms::{Classes, ascii_classes, ascii_word_boundaries};
use super::*;
use std::sync::OnceLock;

/// Each pattern in both forms, compiled by the `regex` crate on first use as
/// the detector compiled it before: CRLF mode, the same lazy DFA bound.
struct RegexCrate {
    ascii: Vec<OnceLock<regex::Regex>>,
    full: Vec<OnceLock<Option<regex::Regex>>>,
}

fn compile(source: &str) -> regex::Regex {
    regex::RegexBuilder::new(source)
        .crlf(true)
        .dfa_size_limit(1024 * 1024)
        .build()
        .expect(source)
}

/// The capture groups of `regex` whose name `want` takes.
fn named(regex: &regex::Regex, want: fn(&str) -> bool) -> Vec<usize> {
    regex
        .capture_names()
        .enumerate()
        .filter(|(_, name)| name.is_some_and(want))
        .map(|(index, _)| index)
        .collect()
}

impl RegexCrate {
    fn new() -> Self {
        Self {
            ascii: PATTERNS.iter().map(|_| OnceLock::new()).collect(),
            full: PATTERNS.iter().map(|_| OnceLock::new()).collect(),
        }
    }

    fn regex(&self, idx: usize, classes: Classes) -> &regex::Regex {
        let bounded = ascii_word_boundaries(PATTERNS[idx].regex);
        let full = self.full[idx]
            .get_or_init(|| (ascii_classes(&bounded) != bounded).then(|| compile(&bounded)));
        match (classes, full) {
            (Classes::Unicode, Some(full)) => full,
            _ => self.ascii[idx].get_or_init(|| compile(&ascii_classes(&bounded))),
        }
    }

    /// The spans of `text` read as `form`, as the detector read them through
    /// the `regex` crate.
    fn spans(&self, text: &str, form: ValueForm) -> Vec<SecretSpan> {
        let classes = Classes::of(text);
        let mut found = Vec::new();
        for idx in prescan_candidates(text).iter() {
            let regex = self.regex(idx, classes);
            let groups = named(regex, |name| name.starts_with(SECRET_GROUP));
            let templates = named(regex, |name| name.starts_with(TEMPLATE_GROUP));
            let bare = if form == ValueForm::Code {
                named(regex, |name| name == BARE_GROUP)
            } else {
                Vec::new()
            };
            let mut keep = |secret: regex::Match<'_>| {
                if !secret.is_empty() && !is_hidden(secret.as_str()) {
                    found.push(SecretSpan {
                        range: secret.range(),
                        pattern: idx,
                    });
                }
            };
            if groups.is_empty() {
                regex.find_iter(text).for_each(&mut keep);
                continue;
            }
            for captures in regex.captures_iter(text) {
                let took = |group: &usize| captures.get(*group).is_some();
                if bare.iter().any(took) || templates.iter().any(took) {
                    continue;
                }
                if let Some(secret) = groups
                    .iter()
                    .find_map(|&group| captures.get(group))
                    .or_else(|| captures.get(0))
                {
                    keep(secret);
                }
            }
        }
        found.sort_by_key(|span| (span.range.start, span.pattern));
        let mut joined: Vec<SecretSpan> = Vec::with_capacity(found.len());
        for span in found {
            match joined.last_mut() {
                Some(last) if span.range.start < last.range.end => {
                    last.range.end = last.range.end.max(span.range.end);
                }
                _ => joined.push(span),
            }
        }
        joined
    }
}

/// This crate's secret fixtures: each pattern's samples, the corpus of
/// ordinary lines, and the sources whose tests and pattern tables spell
/// credentials, each also after letters outside ASCII and with CRLF lines.
fn fixtures() -> Vec<String> {
    let mut rng = Lcg(0xe9a1);
    let mut texts: Vec<String> = (0..PATTERNS.len())
        .flat_map(|idx| matching_samples(idx, &mut rng).into_iter().take(8))
        .collect();
    texts.extend(
        corpus::VERBATIM
            .iter()
            .chain(corpus::VERBATIM_IN_CODE)
            .map(|line| (*line).to_owned()),
    );
    for source in [
        include_str!("../../patterns.rs"),
        include_str!("../../patterns/ai_and_analytics.rs"),
        include_str!("../../patterns/auth_and_cloud.rs"),
        include_str!("../../patterns/dev_tooling.rs"),
        include_str!("../../patterns/git_hosting.rs"),
        include_str!("../../patterns/keys_and_databases.rs"),
        include_str!("../../patterns/labelled_values.rs"),
        include_str!("../../patterns/observability_and_payments.rs"),
        include_str!("../../patterns/platforms.rs"),
        include_str!("../../patterns/workspace_and_messaging.rs"),
        include_str!("../../sanitizer/tests.rs"),
        include_str!("corpus.rs"),
        include_str!("key_armor.rs"),
        include_str!("labelled.rs"),
        include_str!("versions.rs"),
    ] {
        texts.push(source.to_owned());
    }
    let unicode = texts.iter().map(|text| format!("// café Größe\n{text}"));
    let crlf = texts.iter().map(|text| text.replace('\n', "\r\n"));
    let more: Vec<String> = unicode.chain(crlf).collect();
    texts.extend(more);
    texts
}

/// Every fixture, in both value forms, has the spans and the redaction it
/// had through the `regex` crate.
#[test]
fn every_fixture_reads_as_it_read_through_the_regex_crate() {
    let before = RegexCrate::new();
    let mut spans = 0;
    for text in fixtures() {
        for form in [ValueForm::Code, ValueForm::Config] {
            let expected = before.spans(&text, form);
            let found = secret_spans_in(&text, form);
            assert_eq!(found, expected, "{form:?}: {text:?}");
            let sanitized = redact(&text, form).map(|result| result.sanitized);
            let expected_sanitized = (!expected.is_empty()).then(|| replaced(&text, &expected));
            assert_eq!(sanitized, expected_sanitized, "{form:?}: {text:?}");
            spans += found.len();
        }
    }
    assert!(spans >= PATTERNS.len(), "{spans} spans compared");
}
