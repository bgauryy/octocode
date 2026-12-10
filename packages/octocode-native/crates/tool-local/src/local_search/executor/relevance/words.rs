//! The words a relevance ranking counts: identifiers split where a reader
//! splits them, and the BM25 weight of each word a file holds.

use std::ops::Range;

/// A question's function words: they say how a question is asked, not what
/// it is about, and dropping them leaves the words a file can be about. A
/// question of function words alone keeps them.
const FUNCTION_WORDS: [&str; 33] = [
    "a", "about", "an", "and", "are", "as", "at", "be", "by", "can", "do", "does", "for", "from",
    "how", "i", "if", "in", "into", "is", "it", "its", "of", "on", "or", "the", "that", "this",
    "to", "what", "when", "where", "which",
];

/// BM25's term-frequency saturation.
const K1: f64 = 1.2;
/// BM25's length normalization.
const B: f64 = 0.75;

/// The byte spans of the words of `text`: each run of letters and digits,
/// split again where a lowercase letter or a digit meets an uppercase one
/// (`getUser`: get, User) and before the last capital of a capital run that
/// a lowercase letter follows (`HTTPServer`: HTTP, Server); `_`, `-` and
/// every other character end a word. A digit stays with the letters before
/// it (`utf8Decode`: utf8, Decode).
pub(super) fn spans(text: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut start: Option<usize> = None;
    let mut chars = text.char_indices().peekable();
    let mut before: Option<char> = None;
    while let Some((at, ch)) = chars.next() {
        let after = chars.peek().map(|&(_, ch)| ch);
        if !ch.is_alphanumeric() {
            if let Some(from) = start.take() {
                found.push(from..at);
            }
        } else if let Some(from) = start {
            let turns_upper = ch.is_uppercase()
                && before.is_some_and(|before| before.is_lowercase() || before.is_numeric());
            let ends_capitals = ch.is_uppercase()
                && before.is_some_and(char::is_uppercase)
                && after.is_some_and(char::is_lowercase);
            if turns_upper || ends_capitals {
                found.push(from..at);
                start = Some(at);
            }
        } else {
            start = Some(at);
        }
        before = Some(ch);
    }
    if let Some(from) = start {
        found.push(from..text.len());
    }
    found
}

/// The words of `text` ([`spans`]), lowercase, in order.
pub(super) fn words(text: &str) -> Vec<String> {
    spans(text)
        .into_iter()
        .filter_map(|span| text.get(span).map(str::to_lowercase))
        .collect()
}

/// `word` (lowercase) with an English plural ending and a silent final `e`
/// folded, so a word and its plural are one word: a final `s` is dropped,
/// except after `s`, `u` or `i` (class, status, analysis); then `ie` becomes
/// `y` (entries: entry), or a final `e` is dropped (caches, cache: cach;
/// matches, match: match; boxes, box: box). Words of three letters or
/// fewer, and words with other than ASCII letters, stay. A word only ever
/// loses letters from its end (or `ie` turns `y`), so the [`spelled`] stem
/// is in every form it folds.
pub(super) fn fold(word: &str) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    if word.len() <= 3 || !word.bytes().all(|byte| byte.is_ascii_lowercase()) {
        return Cow::Borrowed(word);
    }
    let single = match word.strip_suffix('s') {
        Some(stem) if !["s", "u", "i"].iter().any(|ending| stem.ends_with(ending)) => stem,
        _ => word,
    };
    if let Some(stem) = single.strip_suffix("ie").filter(|stem| stem.len() >= 3) {
        return Cow::Owned(format!("{stem}y"));
    }
    match single.strip_suffix('e') {
        Some(stem) if single.len() > 3 => Cow::Borrowed(stem),
        _ => Cow::Borrowed(single),
    }
}

/// What a candidate search spells to find every file holding a word that
/// [`fold`]s to `folded`, case ignored: the stem, without the `y` an `ie`
/// became (entry: entr, which `entries` holds too).
pub(super) fn spelled(folded: &str) -> &str {
    match folded.strip_suffix('y') {
        Some(stem) if folded.len() >= 5 => stem,
        _ => folded,
    }
}

/// The words a relevance ranking looks for in `entries` (the request's
/// `matchString`), in order, as written (lowercase), each once by its
/// [`fold`]: function words and one-character words left out unless nothing
/// else is left.
pub(super) fn query_words<'a>(entries: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut every = Vec::<String>::new();
    for entry in entries {
        for word in words(entry) {
            if !every.iter().any(|known| fold(known) == fold(&word)) {
                every.push(word);
            }
        }
    }
    let content = every
        .iter()
        .filter(|word| word.chars().count() > 1 && !FUNCTION_WORDS.contains(&word.as_str()))
        .cloned()
        .collect::<Vec<_>>();
    if content.is_empty() { every } else { content }
}

/// Lucene's non-negative inverse document frequency of a word `held_by` of
/// `files`: the rarer, the heavier.
pub(super) fn rarity(held_by: u32, files: u32) -> f64 {
    let (files, held_by) = (f64::from(files.max(held_by)), f64::from(held_by));
    (1.0 + (files - held_by + 0.5) / (held_by + 0.5)).ln()
}

/// What one word adds to a file's score (BM25): its [`rarity`], the file
/// holding it `count` times in `length` bytes against the scope's
/// `mean_length`.
pub(super) fn contribution(
    (count, length, mean_length): (u32, u64, f64),
    (held_by, files): (u32, u32),
) -> f64 {
    if count == 0 {
        return 0.0;
    }
    let count = f64::from(count);
    // A scope of empty files has no length to normalize by.
    let relative = if mean_length > 0.0 {
        as_float(length) / mean_length
    } else {
        1.0
    };
    rarity(held_by, files) * count * (K1 + 1.0) / (count + K1 * (1.0 - B + B * relative))
}

/// `value` as a float: byte counts stay far below 2^53, where the
/// conversion is exact.
pub(super) fn as_float(value: u64) -> f64 {
    value as f64
}

/// `value` to three decimals, the precision a row states a score in.
pub(super) fn rounded(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

#[cfg(test)]
mod tests;
