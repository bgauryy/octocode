//! Bounded cross-call tree-sitter syntax-tree cache drawing on
//! [`octocode_engine::memory::MEMORY`].

use std::cell::RefCell;
use std::sync::{PoisonError, RwLock};
use std::time::Instant;

use tree_sitter::Language;

use super::parse::{
    ParseFailure, is_stopped, parse_until_stopped, parse_with_deadline, whole_file_deadline,
};
use super::parse_cost::parse_cost;

/// How a tree-sitter parse interacts with [`HOT_TREES`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum TreeCacheMode {
    /// Look up in [`HOT_TREES`] and insert on miss (interactive single-file and
    /// narrow queries: `structureSearch`, `syntaxTree`, `minify`, outlines).
    #[default]
    Populate,
    /// Reuse a warm [`HOT_TREES`] hit when present, but never insert on miss
    /// and never compute `parse_cost`.
    LookupOnly,
    /// Parse directly without touching [`HOT_TREES`], hashing, or computing
    /// `parse_cost` (one-pass bulk `graphBuild` scans).
    Bypass,
}

struct HotTree {
    language: Language,
    tree: tree_sitter::Tree,
}

struct StampedHotTree {
    stamp: octocode_engine::stamp::SourceStamp,
    content_len: usize,
    language: Language,
    tree: tree_sitter::Tree,
}

type HotTreeKey = ([u8; 32], usize, usize);
type StampedHotTreeKey = (String, usize);

/// Upper source-byte ceiling for cross-query [`HOT_TREES`] retention (`512 KiB`)
/// so pathological multi-megabyte syntax trees never thrash [`octocode_engine::memory::MEMORY`].
pub(crate) const HOT_TREE_SOURCE_BYTE_CAP: usize = 512 * 1024;

/// Bounded cross-call tree cache drawing on [`octocode_engine::memory::MEMORY`]: keeps
/// parsed syntax trees so consecutive `structureSearch` queries over overlapping
/// candidate files clone `tree_sitter::Tree` (`ts_tree_copy`, $O(1)$) instead
/// of re-parsing unchanged bytes.
static HOT_TREES: octocode_io::memo::Memo<HotTreeKey, HotTree> =
    octocode_io::memo::Memo::with_cost_tier(
        &octocode_engine::memory::MEMORY,
        octocode_io::memo::CostTier::Expensive,
    )
    .reusable();

/// Settled-file fast path over [`HOT_TREES`]: skips SHA-256 hashing over full
/// source bytes when a workspace file's [`octocode_engine::stamp::SourceStamp`] is
/// settled and unchanged.
static STAMPED_HOT_TREES: octocode_io::memo::Memo<StampedHotTreeKey, StampedHotTree> =
    octocode_io::memo::Memo::with_cost_tier(
        &octocode_engine::memory::MEMORY,
        octocode_io::memo::CostTier::Expensive,
    )
    .reusable();

/// Compiled-in grammars assigned a compact process-local slot id for memo keys
/// alongside a language equality check on hit. Backed by an `RwLock` plus a
/// per-thread cache so parallel workers never contend on a global mutex.
static LANGUAGE_SLOTS: RwLock<Vec<Language>> = RwLock::new(Vec::new());

thread_local! {
    static LOCAL_LANGUAGE_SLOTS: RefCell<Vec<(Language, usize)>> = const { RefCell::new(Vec::new()) };
}

fn language_slot(language: &Language) -> usize {
    let local = LOCAL_LANGUAGE_SLOTS.with(|cell| {
        cell.borrow()
            .iter()
            .find(|(held, _)| held == language)
            .map(|(_, slot)| *slot)
    });
    if let Some(pos) = local {
        return pos;
    }
    let pos = {
        let read = LANGUAGE_SLOTS
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        read.iter().position(|held| held == language)
    }
    .unwrap_or_else(|| {
        let mut slots = LANGUAGE_SLOTS
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(pos) = slots.iter().position(|held| held == language) {
            return pos;
        }
        let pos = slots.len();
        slots.push(language.clone());
        pos
    });
    LOCAL_LANGUAGE_SLOTS.with(|cell| {
        let mut local = cell.borrow_mut();
        if !local.iter().any(|(held, _)| held == language) {
            local.push((language.clone(), pos));
        }
    });
    pos
}

#[cfg(test)]
thread_local! {
    static HOT_TREE_MISS_PARSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn note_hot_tree_miss_parse() {
    HOT_TREE_MISS_PARSES.with(|count| count.set(count.get() + 1));
}

#[cfg(test)]
fn hot_tree_miss_parses() -> usize {
    HOT_TREE_MISS_PARSES.with(std::cell::Cell::get)
}

/// Capture a settled [`octocode_engine::stamp::SourceStamp`] for a regular file
/// from metadata read BEFORE reading its bytes. Symlinks return `None` so
/// `STAMPED_HOT_TREES` never keys a syntax tree on an unchanging symlink inode
/// when its target is edited in place.
pub(crate) fn settled_regular_stamp_of(
    meta: &std::fs::Metadata,
) -> Option<octocode_engine::stamp::SourceStamp> {
    meta.is_file().then_some(())?;
    octocode_engine::stamp::SourceStamp::settled(meta, octocode_engine::stamp::settle_clock())
}

#[cfg(test)]
fn settled_regular_stamp(path: &std::path::Path) -> Option<octocode_engine::stamp::SourceStamp> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    settled_regular_stamp_of(&meta)
}

/// Parse `content` with `language`, checking [`STAMPED_HOT_TREES`] (when
/// `stamped` is given) and [`HOT_TREES`] before falling back to tree-sitter.
pub(crate) fn parse_with_hot_memo(
    stamped: Option<(&std::path::Path, octocode_engine::stamp::SourceStamp)>,
    language: &Language,
    content: &str,
    deadline: Option<Instant>,
) -> Result<tree_sitter::Tree, ParseFailure> {
    let parse_by = deadline.unwrap_or_else(whole_file_deadline);
    if deadline.is_some_and(|at| Instant::now() >= at) || is_stopped() {
        return parse_with_deadline(content, language, parse_by);
    }
    let bytes = content.as_bytes();
    if bytes.len() > HOT_TREE_SOURCE_BYTE_CAP {
        #[cfg(test)]
        note_hot_tree_miss_parse();
        return parse_with_deadline(content, language, parse_by);
    }
    let slot = language_slot(language);

    if let Some((path, settled)) = stamped {
        let key = (path.to_string_lossy().into_owned(), slot);
        if let Some(hit) = STAMPED_HOT_TREES.get(&key)
            && hit.value.stamp == settled
            && hit.value.content_len == bytes.len()
            && hit.value.language == *language
        {
            return Ok(hit.value.tree.clone());
        }
        #[cfg(test)]
        note_hot_tree_miss_parse();
        let tree = parse_with_deadline(content, language, parse_by)?;
        let cost = parse_cost(bytes);
        if cost <= octocode_engine::memory::MEMORY.limit() / 8 {
            STAMPED_HOT_TREES.insert(
                key,
                StampedHotTree {
                    stamp: settled,
                    content_len: bytes.len(),
                    language: language.clone(),
                    tree: tree.clone(),
                },
                cost.max(64),
                None,
            );
        }
        return Ok(tree);
    }

    let key = (
        octocode_engine::digest::sha256_digest(bytes),
        bytes.len(),
        slot,
    );
    if let Some(hit) = HOT_TREES.get(&key)
        && hit.value.language == *language
    {
        return Ok(hit.value.tree.clone());
    }
    #[cfg(test)]
    note_hot_tree_miss_parse();
    let tree = parse_with_deadline(content, language, parse_by)?;
    let cost = parse_cost(bytes);
    if cost <= octocode_engine::memory::MEMORY.limit() / 8 {
        HOT_TREES.insert(
            key,
            HotTree {
                language: language.clone(),
                tree: tree.clone(),
            },
            cost.max(64),
            None,
        );
    }
    Ok(tree)
}

fn decode_hex_digest(hex: &str) -> Option<[u8; 32]> {
    let bytes = hex.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let nibble = |b: u8| match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    };
    let (chunks, remainder) = bytes.as_chunks::<2>();
    if !remainder.is_empty() {
        return None;
    }
    let mut out = [0u8; 32];
    for (slot, chunk) in out.iter_mut().zip(chunks) {
        *slot = (nibble(chunk[0])? << 4) | nibble(chunk[1])?;
    }
    Some(out)
}

/// Shared cross-subsystem tree parse backed by [`HOT_TREES`] for `syntax_tree`,
/// `signatures`, and `minify`. Respects `HOT_TREE_SOURCE_BYTE_CAP`, memory
/// limits, deadlines, and cancellation (`is_stopped()` / `stop()`). When
/// `known_digest` is supplied (a 64-hex SHA-256 already computed by
/// `AdmittedSource`), zero bytes are hashed again.
pub(crate) fn parse_tree_cached(
    content: &str,
    known_digest: Option<&str>,
    language: &Language,
    deadline: Option<Instant>,
    stop: &dyn Fn() -> bool,
) -> Result<tree_sitter::Tree, ParseFailure> {
    parse_tree_cached_with(
        content,
        known_digest.and_then(decode_hex_digest),
        None,
        language,
        deadline,
        stop,
        TreeCacheMode::Populate,
    )
}

/// [`parse_tree_cached`] accepting an explicit [`TreeCacheMode`], an optional
/// precomputed raw SHA-256 `known_digest`, and an optional precomputed
/// `parse_cost` so callers avoid hashing or scanning bytes twice.
pub(crate) fn parse_tree_cached_with(
    content: &str,
    known_digest: Option<[u8; 32]>,
    precomputed_cost: Option<usize>,
    language: &Language,
    deadline: Option<Instant>,
    stop: &dyn Fn() -> bool,
    mode: TreeCacheMode,
) -> Result<tree_sitter::Tree, ParseFailure> {
    let check_stop = || stop() || deadline.is_some_and(|at| Instant::now() >= at);
    if check_stop() || is_stopped() {
        return Err(ParseFailure::Interrupted);
    }
    let bytes = content.as_bytes();
    if mode == TreeCacheMode::Bypass || bytes.len() > HOT_TREE_SOURCE_BYTE_CAP {
        return parse_until_stopped(content, language, &check_stop);
    }
    let slot = language_slot(language);
    let digest = known_digest.unwrap_or_else(|| octocode_engine::digest::sha256_digest(bytes));
    let key = (digest, bytes.len(), slot);
    if let Some(hit) = HOT_TREES.get(&key)
        && hit.value.language == *language
    {
        return Ok(hit.value.tree.clone());
    }
    let tree = parse_until_stopped(content, language, &check_stop)?;
    if mode == TreeCacheMode::Populate {
        let cost = precomputed_cost.unwrap_or_else(|| parse_cost(bytes));
        if cost <= octocode_engine::memory::MEMORY.limit() / 8 {
            HOT_TREES.insert(
                key,
                HotTree {
                    language: language.clone(),
                    tree: tree.clone(),
                },
                cost.max(64),
                None,
            );
        }
    }
    Ok(tree)
}

pub(crate) fn decode_digest_hex(hex: &str) -> Option<[u8; 32]> {
    decode_hex_digest(hex)
}

#[cfg(test)]
mod tests;
