//! Stable match ranking with lexicographic tie-breaking.
use octocode_github::{ProviderError, ProviderErrorKind};
use std::cmp::Reverse;

pub(super) struct Match<'a> {
    pub path: &'a str,
    pub score: u8,
}
pub(super) struct Group<'a> {
    pub id: &'a str,
    pub matches: Vec<Match<'a>>,
}
pub(super) struct Term {
    lower: String,
    word: Option<regex::Regex>,
}

pub(super) fn terms<'a>(
    keywords: impl IntoIterator<Item = &'a str>,
) -> Result<Vec<Term>, ProviderError> {
    keywords
        .into_iter()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(|value| {
            let word = if value
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_')
            {
                Some(
                    regex::Regex::new(&format!(r"(?i-u:\b{}\b)", regex::escape(value))).map_err(
                        |error| {
                            ProviderError::new(ProviderErrorKind::Configuration, error.to_string())
                        },
                    )?,
                )
            } else {
                None
            };
            Ok(Term {
                lower: value.to_lowercase(),
                word,
            })
        })
        .collect()
}

pub(super) fn score(path: &str, value: &str, terms: &[Term]) -> u8 {
    let base = path.rsplit('/').next().unwrap_or_default().to_lowercase();
    let stem = base
        .rsplit_once('.')
        .map_or(base.as_str(), |(stem, _)| stem);
    let mut folded = None;
    let mut score = 0;
    for term in terms {
        if base == term.lower || stem == term.lower {
            return 2;
        }
        if score == 0
            && term.word.as_ref().map_or_else(
                || {
                    folded
                        .get_or_insert_with(|| value.to_lowercase())
                        .contains(&term.lower)
                },
                |pattern| pattern.is_match(value),
            )
        {
            score = 1;
        }
    }
    score
}

/// Sort groups: highest-scoring match first, then by match count, then
/// lexicographically by group ID as a stable tiebreaker.
/// Repository IDs use ASCII characters, so lexicographic order is equivalent
/// to locale-aware collation for all practical repository names.
pub(super) fn sort(groups: &mut [Group<'_>]) {
    for group in groups.iter_mut() {
        group.matches.sort_by_key(|value| Reverse(value.score));
    }
    groups.sort_by(|left, right| {
        let left_exact = left.matches.first().is_some_and(|value| value.score > 0);
        let right_exact = right.matches.first().is_some_and(|value| value.score > 0);
        right_exact
            .cmp(&left_exact)
            .then_with(|| right.matches.len().cmp(&left.matches.len()))
            .then_with(|| left.id.cmp(right.id))
    });
}
