//! The detector searches each pattern through `regex-automata`, with caches
//! kept between scans. Every fixture of this crate's tests reads exactly as it
//! read through the `regex` crate, one `Regex` per pattern and form: the same
//! spans, so the same redaction, byte for byte.

use super::super::prescan::prescan_candidates;
use super::super::regex_forms::{Classes, ascii_classes, ascii_word_boundaries};
use super::super::scan::{Reading, Value, judged};
use super::*;
use regex_automata::Anchored;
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
        let (source, blanks) = (text, escapes::as_blanks(text));
        for idx in prescan_candidates(text).iter() {
            let text = match &blanks {
                Some(blanks) if !PATTERNS[idx].reads_escapes() => blanks,
                _ => source,
            };
            let regex = self.regex(idx, classes);
            let secret = named(regex, |name| name.starts_with(SECRET_GROUP));
            let template = named(regex, |name| name.starts_with(TEMPLATE_GROUP));
            let bare = named(regex, |name| name.starts_with(BARE_GROUP));
            let login = named(regex, |name| name == LOGIN_GROUP);
            let next_line = named(regex, |name| name == NEXT_LINE_GROUP);
            let keep = |range: Range<usize>| {
                if !range.is_empty() && !is_hidden(&text[range.clone()]) {
                    found.push(SecretSpan {
                        range,
                        pattern: idx,
                    });
                }
            };
            if secret.is_empty() {
                regex.find_iter(text).map(|hit| hit.range()).for_each(keep);
                continue;
            }
            let read = |from: usize, anchored: Anchored| {
                let captures = regex.captures_at(text, from)?;
                let whole = captures.get(0)?;
                if anchored == Anchored::Yes && whole.start() != from {
                    return None;
                }
                let first = |groups: &[usize]| {
                    groups
                        .iter()
                        .find_map(|&at| captures.get(at))
                        .map(|hit| hit.range())
                };
                let (value, range) = match (first(&bare), first(&template)) {
                    (Some(hit), _) if form == ValueForm::Code => (Value::Exempt, hit),
                    (Some(hit), _) => (Value::Bare, hit),
                    (None, Some(hit)) => (Value::Exempt, hit),
                    (None, None) => {
                        let range = first(&secret).unwrap_or(whole.range());
                        let (login, next) = (first(&login).is_some(), first(&next_line).is_some());
                        (judged(text, range.clone(), login, next), range)
                    }
                };
                Some(Reading {
                    start: whole.start(),
                    range,
                    value,
                })
            };
            scan::secrets(text, read, keep);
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
        include_str!("exempt.rs"),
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
