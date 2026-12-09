//! Ranking suggestions for the typed prefix, and the list's selection.

use tiny_core::lsp::{Completion, Completions};

use super::Accept;

/// The order a list shows `items` in for a typed `prefix`: the items whose filter text (else
/// label) starts with it first, then those that hold its characters in order, ignoring case;
/// ties by the server's sort text, then the label. Items that match neither are left out.
pub fn rank(items: &[Completion], prefix: &str) -> Vec<usize> {
    let wanted: Vec<char> = prefix.chars().flat_map(char::to_lowercase).collect();
    let mut ranked: Vec<(u8, &str, &str, usize)> = items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| {
            let key = item.filter_text.as_deref().unwrap_or(&item.label);
            let key: Vec<char> = key.chars().flat_map(char::to_lowercase).collect();
            let group = if key.starts_with(&wanted) {
                0
            } else {
                let mut rest = key.iter();
                let ordered = wanted.iter().all(|c| rest.any(|k| k == c));
                if !ordered {
                    return None;
                }
                1
            };
            let sort = item.sort_text.as_deref().unwrap_or(&item.label);
            Some((group, sort, item.label.as_str(), index))
        })
        .collect();
    ranked.sort_unstable();
    ranked.into_iter().map(|(.., index)| index).collect()
}

/// The suggestion list.
pub(crate) struct List {
    pub(crate) items: Vec<Completion>,
    pub(crate) incomplete: bool,
    /// Where the word being completed starts, and where the caret was when it was asked for.
    pub(crate) start: usize,
    pub(crate) asked_at: usize,
    /// The typed prefix `shown` was ranked for.
    pub(crate) prefix: String,
    /// The items on show, best first, as indices into `items`.
    pub(crate) shown: Vec<usize>,
    /// A place in `shown`.
    pub(crate) selected: usize,
    /// The selection changed: the list scrolls it into view.
    pub(crate) reveal: bool,
    /// The list's scroll position.
    pub(crate) offset: f32,
    /// The docs of the selected item, made when the selection changes: (item, Markdown).
    pub(crate) docs: Option<(usize, Option<String>)>,
    /// Items already sent to `completionItem/resolve`.
    pub(crate) resolved: Vec<bool>,
    /// Whether plugin `[[snippet]]` completions have been merged into `items`.
    pub(crate) snippets_merged: bool,
}

impl List {
    pub(crate) fn new(
        completions: Completions,
        start: usize,
        asked_at: usize,
        prefix: &str,
    ) -> Self {
        let resolved = vec![false; completions.items.len()];
        let mut list = Self {
            items: completions.items,
            incomplete: completions.incomplete,
            start,
            asked_at,
            prefix: String::new(),
            shown: Vec::new(),
            selected: 0,
            reveal: true,
            offset: 0.0,
            docs: None,
            resolved,
            snippets_merged: false,
        };
        list.filter(prefix, true);
        list
    }

    /// Ranks the items for `prefix`, unless they are ranked for it already.
    pub(crate) fn filter(&mut self, prefix: &str, force: bool) {
        if !force && self.prefix == prefix {
            return;
        }
        prefix.clone_into(&mut self.prefix);
        self.shown = rank(&self.items, prefix);
        self.selected = 0;
        self.reveal = true;
        self.docs = None;
    }

    /// Moves the selection one item down (else up), round the ends.
    pub(crate) fn select(&mut self, down: bool) {
        let count = self.shown.len();
        if count == 0 {
            return;
        }
        self.selected = if down {
            (self.selected + 1) % count
        } else {
            (self.selected + count - 1) % count
        };
        self.reveal = true;
        self.docs = None;
    }

    /// The selected item, as an index into `items`.
    pub(crate) fn chosen_index(&self) -> Option<usize> {
        self.shown.get(self.selected).copied()
    }

    pub(crate) fn chosen(&self) -> Option<Accept> {
        Some(Accept {
            item: self.items.get(self.chosen_index()?)?.clone(),
            start: self.start,
            asked_at: self.asked_at,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn item(label: &str, sort: Option<&str>, filter: Option<&str>) -> Completion {
        let mut item = Completion::new(label);
        item.sort_text = sort.map(str::to_owned);
        item.filter_text = filter.map(str::to_owned);
        item
    }

    #[test]
    fn prefix_matches_rank_first_then_subsequences_then_by_sort_text_and_label() {
        let items = [
            item("HashSet", Some("1"), None),
            item("hash_map", None, None),
            item("HashMap", Some("1"), None),
            item("Hasher", Some("0"), None),
            item("PathBuf", None, None),
            item("chain", None, Some("HaChain")),
            item("other", None, None),
        ];
        let labels = |prefix: &str| -> Vec<&str> {
            rank(&items, prefix)
                .into_iter()
                .map(|index| items[index].label.as_str())
                .collect()
        };
        // Prefix (case ignored, by filter text when there is one): sort text first ("0" <
        // "1" < a label used as its own sort text), then label. `PathBuf` has no `h` before
        // an `a`, `other` no `a`.
        assert_eq!(
            labels("Ha"),
            ["Hasher", "HashMap", "HashSet", "chain", "hash_map"]
        );
        // Subsequences only: none starts with `hm`.
        assert_eq!(labels("hm"), ["HashMap", "hash_map"]);
        // A prefix match comes before a subsequence one, whatever their sort texts.
        assert_eq!(labels("pb"), ["PathBuf"]);
        let mixed = [item("xay", Some("0"), None), item("ay", Some("9"), None)];
        let order: Vec<usize> = rank(&mixed, "ay");
        assert_eq!(order, [1, 0]);
        // Nothing typed: everything, by sort text then label.
        assert_eq!(labels("").len(), items.len());
        assert_eq!(labels("zz"), Vec::<&str>::new());
    }
}
