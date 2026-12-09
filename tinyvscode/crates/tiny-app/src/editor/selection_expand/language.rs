//! Language-pack delimiter selection in a bounded character window.
use tiny_core::grammar::{Language, structure};

pub(super) fn language_range(
    text: &str,
    (lo, hi): (usize, usize),
    language: &Language,
) -> Option<(usize, usize)> {
    if hi.saturating_sub(lo) > super::MAX_SCAN_CHARS {
        return None;
    }
    let base = lo.saturating_sub(super::MAX_SCAN_CHARS);
    let start = text.char_indices().nth(base)?.0;
    let end = text
        .char_indices()
        .nth(hi.saturating_add(super::MAX_SCAN_CHARS))
        .map_or(text.len(), |(i, _)| i);
    let offsets: Vec<_> = text[start..end]
        .char_indices()
        .map(|(i, _)| i)
        .chain(std::iter::once(end - start))
        .collect();
    structure::pairs(&text[start..end], language)
        .into_iter()
        .filter_map(|r| {
            let a = base + offsets.binary_search(&r.start).ok()?;
            let b = base + offsets.binary_search(&r.end).ok()?;
            (a <= lo && hi <= b && (a < lo || hi < b)).then_some((a, b))
        })
        .min_by_key(|(a, b)| b - a)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unicode_plugin_pair_uses_character_offsets() {
        let decl: tiny_core::plugin::LanguageDecl =
            serde_json::from_str(r#"{"extensions":["x"],"brackets":[["«","»"]]}"#).unwrap();
        let lang = Language::from(&decl);
        assert_eq!(language_range("α «word» β", (3, 7), &lang), Some((2, 8)));
    }
}
