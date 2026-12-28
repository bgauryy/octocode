//! Where a text repeats the values a redaction of it replaced.
use crate::{ValueForm, placeholder_regex, secret_spans_in};
use std::ops::Range;

/// Where `clean`, a redacted text, still shows one of `values` (each with the
/// placeholder that replaced it): ascending, disjoint, each with the
/// placeholder to write there. Values that overlap in the text are one place,
/// named by the longest. Text inside a placeholder is the tool's own, never a
/// repeat.
///
/// A redaction can take an ordinary word for a value (`user:password@host`),
/// so a value counts only when the detector hides it under a credential's own
/// name too. It is asked only about values the text repeats.
#[must_use]
pub fn repeats<'v>(clean: &str, values: &'v [(String, String)]) -> Vec<(Range<usize>, &'v str)> {
    // A set too large for the automaton is a source whose every line was
    // withheld: no value is left to repeat.
    let Ok(search) = aho_corasick::AhoCorasick::new(values.iter().map(|(value, _)| value)) else {
        return Vec::new();
    };
    let mut secret = vec![None; values.len()];
    let mut found: Vec<(Range<usize>, usize)> = search
        .find_overlapping_iter(clean)
        .filter(|hit| {
            let value = hit.pattern().as_usize();
            *secret[value].get_or_insert_with(|| hidden_under_a_name(&values[value].0))
        })
        .map(|hit| (hit.range(), hit.pattern().as_usize()))
        .collect();
    if found.is_empty() {
        return Vec::new();
    }
    let mut written = placeholder_regex().find_iter(clean).peekable();
    found.sort_unstable_by_key(|(at, _)| (at.start, std::cmp::Reverse(at.end)));
    let mut places: Vec<(Range<usize>, usize)> = Vec::new();
    for (at, value) in found {
        while written.next_if(|held| held.end() <= at.start).is_some() {}
        if written.peek().is_some_and(|held| held.start() < at.end) {
            continue;
        }
        match places.last_mut() {
            Some((last, named)) if at.start < last.end => {
                last.end = last.end.max(at.end);
                if values[value].0.len() > values[*named].0.len() {
                    *named = value;
                }
            }
            _ => places.push((at, value)),
        }
    }
    places
        .into_iter()
        .map(|(at, value)| (at, values[value].1.as_str()))
        .collect()
}

/// Whether the detector hides all of `value` as a credential's quoted value.
fn hidden_under_a_name(value: &str) -> bool {
    let quote = if value.contains('"') { '\'' } else { '"' };
    let named = format!("password = {quote}{value}{quote}");
    let start = named.len() - value.len() - 1;
    secret_spans_in(&named, ValueForm::Code)
        .iter()
        .any(|span| span.range.start <= start && start + value.len() <= span.range.end)
}

#[cfg(test)]
mod tests;
