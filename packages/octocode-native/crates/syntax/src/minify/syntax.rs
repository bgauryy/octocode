//! Comment and literal regions from a real parse, one rule for every linked
//! grammar: a grammar names its own comment and literal nodes, so raw strings,
//! lifetimes, regexes and template literals are right by construction.

use std::cell::RefCell;
use std::sync::{Arc, PoisonError, RwLock};

use tree_sitter::{Language, Node, Tree};

use super::apply::CompactFallback;
use super::grammars::{self, Spacing};
use super::layout::{Indent, Region, RegionKind};
use crate::signatures::extractor::ParseFailure;

/// Node kinds that hold comment text: every grammar's name for one has this
/// in it (`line_comment`, `block_comment`, `html_comment`).
const COMMENT_KIND: &str = "comment";

/// Node kinds whose whitespace is content: every grammar's names for them
/// have one of these in them. `template_string` and `template_literal`, not
/// `template`, which C++ uses for whole declarations.
const LITERAL_KINDS: &[&str] = &[
    "string",
    "template_literal",
    "regex",
    "char",
    "rune",
    "jsx_text",
    "preproc_arg",
];

/// What a grammar names a source's comments and literals with, and whether
/// its layout is syntax.
pub(super) struct Lexed {
    pub(super) regions: Vec<Region>,
    pub(super) indent: Indent,
    pub(super) spacing: Spacing,
    /// The grammar that read it.
    pub(super) grammar: grammars::Grammar,
}

/// The regions of `source` under the first grammar for `extension` that
/// reads it without an error: the extension's owner, then any grammar that
/// also parses it (a `.h` of C++ is not C). Else the one that leaves the
/// fewest bytes unread, the first of those on a tie, if it reads more than
/// half: what it cannot read (macros a grammar does not expand) stays as it
/// is.
pub(super) fn lex(
    source: &str,
    extension: &str,
    stop: &dyn Fn() -> bool,
) -> Result<Lexed, CompactFallback> {
    let candidates = grammars::for_extension(extension);
    if candidates.is_empty() {
        return Err(CompactFallback::NoGrammar);
    }
    // Compute the digest at most once across candidate grammars for the same
    // source (e.g. `.h` trying C++ then C) when within the hot-tree cap.
    let known_digest = (candidates.len() > 1
        && source.len() <= crate::grammar::hot_trees::HOT_TREE_SOURCE_BYTE_CAP)
        .then(|| octocode_engine::digest::sha256_digest(source.as_bytes()));
    // The readable candidate with the fewest unread bytes so far.
    let mut readable: Option<(usize, Lexed)> = None;
    for grammar in candidates {
        let tree = match crate::grammar::hot_trees::parse_tree_cached_with(
            source,
            known_digest,
            None,
            grammar.language,
            None,
            stop,
            crate::grammar::hot_trees::TreeCacheMode::Populate,
        ) {
            Ok(tree) => tree,
            Err(ParseFailure::Interrupted) => return Err(CompactFallback::Interrupted),
            // Past the linear work bound, or a grammar the parser refuses:
            // the next grammar may read it, else it stays exact.
            Err(ParseFailure::Unbounded | ParseFailure::Language(_)) => continue,
        };
        let kinds = grammar_kinds(grammar.language);
        let Some((mut regions, unread)) =
            regions_of(&tree, source, &kinds.regions, grammar.lexis.is_some())
        else {
            continue;
        };
        if let Some(lexis) = grammar.lexis {
            regions =
                super::lexis::agree(source, regions, &super::lexis::spans(source, lexis), lexis);
        }
        let lexed = Lexed {
            regions,
            indent: kinds.indent,
            spacing: grammar.spacing,
            grammar,
        };
        if unread == 0 {
            return Ok(lexed);
        }
        let fewer = readable.as_ref().is_none_or(|(least, _)| unread < *least);
        if fewer && unread * 2 < source.len() {
            readable = Some((unread, lexed));
        }
    }
    readable
        .map(|(_, lexed)| lexed)
        .ok_or(CompactFallback::SyntaxErrors)
}

/// What compaction reads of a grammar's node kinds, built once per grammar:
/// each kind id's region kind, and whether its layout is syntax. A node's
/// kind name is read through `strlen` and a UTF-8 check on every call, so the
/// walk reads this table by kind id, and the grammar's kinds are scanned for
/// indent tokens once instead of for every source.
struct GrammarKinds {
    regions: Box<[Option<RegionKind>]>,
    indent: Indent,
}

static GRAMMAR_KINDS: RwLock<Vec<(Language, Arc<GrammarKinds>)>> = RwLock::new(Vec::new());

thread_local! {
    static LOCAL_GRAMMAR_KINDS: RefCell<Vec<(Language, Arc<GrammarKinds>)>> =
        const { RefCell::new(Vec::new()) };
}

fn grammar_kinds(language: &Language) -> Arc<GrammarKinds> {
    let local = LOCAL_GRAMMAR_KINDS.with(|cell| {
        cell.borrow()
            .iter()
            .find(|(held, _)| held == language)
            .map(|(_, kinds)| Arc::clone(kinds))
    });
    if let Some(kinds) = local {
        return kinds;
    }
    let shared = {
        let read = GRAMMAR_KINDS.read().unwrap_or_else(PoisonError::into_inner);
        read.iter()
            .find(|(held, _)| held == language)
            .map(|(_, kinds)| Arc::clone(kinds))
    };
    let kinds = shared.unwrap_or_else(|| {
        let mut known = GRAMMAR_KINDS
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some((_, kinds)) = known.iter().find(|(held, _)| held == language) {
            return Arc::clone(kinds);
        }
        // Node kind ids are `u16`: a count past it has no further ids to ask.
        let count = u16::try_from(language.node_kind_count()).unwrap_or(u16::MAX);
        let names = || (0..count).map(|id| language.node_kind_for_id(id));
        // A grammar whose scanner emits indent tokens has significant layout.
        let indent = if names().any(|name| name == Some("_indent")) {
            Indent::Keep
        } else {
            Indent::Strip
        };
        let kinds = Arc::new(GrammarKinds {
            regions: names().map(|name| name.and_then(kind_of)).collect(),
            indent,
        });
        known.push((language.clone(), Arc::clone(&kinds)));
        kinds
    });
    LOCAL_GRAMMAR_KINDS.with(|cell| {
        let mut local = cell.borrow_mut();
        if !local.iter().any(|(held, _)| held == language) {
            local.push((language.clone(), Arc::clone(&kinds)));
        }
    });
    kinds
}

/// [`kind_of`] the kind of `node`, read from its grammar's table by kind id.
fn region_kind(regions: &[Option<RegionKind>], node: Node<'_>) -> Option<RegionKind> {
    regions
        .get(usize::from(node.kind_id()))
        .copied()
        .unwrap_or_else(|| kind_of(node.kind()))
}

fn kind_of(name: &str) -> Option<RegionKind> {
    if name.contains(COMMENT_KIND) {
        Some(RegionKind::Comment)
    } else if LITERAL_KINDS.iter().any(|kind| name.contains(kind)) {
        Some(RegionKind::Literal)
    } else {
        None
    }
}

/// Node walk that stops at each comment, literal or `ERROR` node: what is
/// inside one is its text, whatever nodes a grammar gives it, and what the
/// grammar could not read is kept as it is. Also returns the bytes it could
/// not read. `TreeCursor` is iterative, so a deep tree costs no call stack.
fn regions_of(
    tree: &Tree,
    source: &str,
    kinds: &[Option<RegionKind>],
    checked_against_lexis: bool,
) -> Option<(Vec<Region>, usize)> {
    let mut regions = Vec::new();
    let mut unread = 0;
    let mut cursor = tree.walk();
    loop {
        let node = cursor.node();
        let (start, end) = (node.start_byte(), node.end_byte());
        // Recovery around a literal can classify its payload as comments or
        // ordinary spacing. Decline this grammar rather than guessing its end.
        let quotes = ['"', '\'', '`'];
        if !checked_against_lexis
            && ((node.is_error() && source.get(start..end)?.contains(quotes))
                || (node.is_missing() && node.kind().contains(quotes))
                || (node.has_error() && region_kind(kinds, node) == Some(RegionKind::Literal)))
        {
            return None;
        }
        let found = if node.is_error() {
            unread += end - start;
            Some(RegionKind::Literal)
        } else if let Some(kind) = node.is_named().then(|| region_kind(kinds, node)).flatten() {
            Some(kind)
        } else {
            // A token with whitespace inside (C's `#  define`, a shebang line
            // ending in `\r`) is one token: its whitespace is part of it.
            (node.child_count() == 0
                && source
                    .as_bytes()
                    .get(start..end)
                    .is_some_and(|slice| slice.iter().any(u8::is_ascii_whitespace)))
            .then_some(RegionKind::Literal)
        };
        if let Some(kind) = found {
            // A shebang is a comment to its language, and read by the kernel.
            let read_by_a_tool = kind == RegionKind::Comment
                && ((start == 0 && source.starts_with("#!"))
                    || source.get(start..end).is_some_and(super::directive::keep));
            regions.push(Region {
                start,
                end,
                kind: if read_by_a_tool {
                    RegionKind::Literal
                } else {
                    kind
                },
            });
        } else if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                keep_cgo_preambles(source, &mut regions);
                return Some((regions, unread));
            }
        }
    }
}

/// The comments right above Go's `import "C"` are C code that cgo compiles.
fn keep_cgo_preambles(source: &str, regions: &mut [Region]) {
    let mut attached = false;
    let mut next_start = source.len();
    for region in regions.iter_mut().rev() {
        let after = source.get(region.end..).unwrap_or("");
        let gap_is_blank = source
            .get(region.end..next_start)
            .unwrap_or("")
            .trim()
            .is_empty();
        attached = region.kind == RegionKind::Comment
            && ((attached && gap_is_blank) || after.trim_start().starts_with("import \"C\""));
        if attached {
            region.kind = RegionKind::Literal;
        }
        next_start = region.start;
    }
}
