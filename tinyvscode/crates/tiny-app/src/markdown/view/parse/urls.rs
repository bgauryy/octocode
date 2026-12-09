//! Autolink web addresses in ordinary prose, preserving inline code and explicit links.
use super::{Builder, TagEnd};

impl Builder<'_> {
    pub(super) fn prose(&mut self, text: &str) {
        if self.link.is_some() || self.image.is_some() {
            self.text(text);
            return;
        }
        let mut consumed = 0;
        for (at, _) in text.match_indices("http") {
            if at < consumed
                || text[..at]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_alphanumeric)
            {
                continue;
            }
            let rest = &text[at..];
            if !rest.starts_with("https://") && !rest.starts_with("http://") {
                continue;
            }
            let candidate = rest
                .split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '“' | '”'))
                .next()
                .unwrap_or("");
            let mut href = candidate.trim_end_matches(['.', ',', ';', '!', '?']);
            let unequal = href
                .matches(')')
                .count()
                .saturating_sub(href.matches('(').count());
            let trailing = href.len() - href.trim_end_matches(')').len();
            href = &href[..href.len() - unequal.min(trailing)];
            if !tiny_core::codec::has_valid_url_host(href) {
                continue;
            }
            self.text(&text[consumed..at]);
            self.link = Some((self.chars, href.to_owned()));
            self.text(href);
            self.end(TagEnd::Link);
            consumed = at + href.len();
        }
        self.text(&text[consumed..]);
    }
}
