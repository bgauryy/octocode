//! Function bodies a declarations-only Rust walk need not read.
//!
//! An outline reads, below a body's `block`, only what an item, a label, an
//! attribute, a `use`, a `mod`, an `extern crate` or an `include!` there
//! declares or names, and the grammar writes each with a keyword or sign of
//! its own: a word of [`ITEM_WORDS`], `#` or `'`. So a node below a body
//! whose bytes hold none of them declares nothing, nor does any node within
//! it, and the walk skips it whole. Three things the node's own bytes cannot
//! show keep it read:
//!
//! - a recovered parse: an `ERROR` or missing node need not follow the
//!   grammar, so the whole file is read;
//! - an outer `#[cfg(test)]` written before the node: its lines are test
//!   lines, and the attribute is a sibling, not one of its bytes;
//! - a node whose meaning its item's keyword gives: a struct's fields, an
//!   enum's variants, the item-position macros of an `impl`, `trait`, `mod`
//!   or `extern` block. [`body_below`] reads no item's contents as a body.
//!
//! A full graph walk reads every node: its calls and references live in the
//! bodies.

/// The keywords that open what a body can declare or name: items (`fn`,
/// `struct`, `union`, `enum`, `trait`, `impl`, `mod`, `const`, `static`,
/// `type`, `macro_rules`, `extern`), `use`, and the `include!` macros.
const ITEM_WORDS: [&str; 16] = [
    "const",
    "enum",
    "extern",
    "fn",
    "impl",
    "include",
    "include_bytes",
    "include_str",
    "macro_rules",
    "mod",
    "static",
    "struct",
    "trait",
    "type",
    "union",
    "use",
];

/// Where a Rust text writes an item word, `#` or `'`, as start offsets in
/// ascending order.
pub(super) struct ItemMarks {
    starts: Vec<usize>,
}

impl ItemMarks {
    /// Every mark of `content`. A word counts when no letter, digit or `_`
    /// touches it on either side, as the lexer reads a keyword; words in
    /// strings and comments count too, which only reads more.
    pub(super) fn of(content: &str) -> Self {
        let bytes = content.as_bytes();
        let mut starts = Vec::new();
        let mut at = 0;
        while let Some(&byte) = bytes.get(at) {
            if is_word_byte(byte) {
                let end = bytes
                    .get(at..)
                    .and_then(|rest| rest.iter().position(|&next| !is_word_byte(next)))
                    .map_or(bytes.len(), |len| at + len);
                if content
                    .get(at..end)
                    .is_some_and(|word| ITEM_WORDS.contains(&word))
                {
                    starts.push(at);
                }
                at = end;
            } else {
                if matches!(byte, b'#' | b'\'') {
                    starts.push(at);
                }
                at += 1;
            }
        }
        Self { starts }
    }

    /// Whether bytes `start..end` hold the start of a mark.
    pub(super) fn within(&self, start: usize, end: usize) -> bool {
        let next = self.starts.partition_point(|&at| at < start);
        self.starts.get(next).is_some_and(|&at| at < end)
    }
}

/// A byte a keyword cannot touch: an ASCII letter, digit or `_`. A non-ASCII
/// byte ends a word here, so a mark next to one counts, which only reads more.
fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Whether the children of a `kind` node, whose own flag is `body`, are
/// below a body: a `block` starts one, and an item or a list of an item's
/// members (the nodes whose keyword their parent holds) ends it.
pub(super) fn body_below(body: bool, kind: &str) -> bool {
    match kind {
        "block" => true,
        "source_file"
        | "declaration_list"
        | "field_declaration_list"
        | "ordered_field_declaration_list"
        | "enum_variant_list"
        | "enum_variant"
        | "function_item"
        | "function_signature_item"
        | "struct_item"
        | "union_item"
        | "enum_item"
        | "trait_item"
        | "impl_item"
        | "mod_item"
        | "foreign_mod_item"
        | "const_item"
        | "static_item"
        | "type_item"
        | "macro_definition" => false,
        _ => body,
    }
}

#[cfg(test)]
mod tests;
