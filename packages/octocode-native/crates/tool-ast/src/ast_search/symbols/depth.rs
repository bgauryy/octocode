//! `maxDepth` on an outline: the declarations to that depth (1: the rows a
//! full outline shows unindented) come first, each one at the depth that
//! holds declarations below it counting them (`membersUnlisted`, the
//! outline's `members N`); the declarations below it follow in source
//! order, on pages of their own ([`super::page`]), each one naming its
//! parent as any row listed outside it does. A walk of every page serves
//! every declaration of the outline once.

use octocode_runtime_base::response::symbol_outline::enclosing_rows;
use serde_json::json;

/// Where the rows below a depth bound start, once they follow the rows
/// within it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Below {
    /// The first row below the bound, in the reordered declarations.
    pub(super) start: usize,
    /// The rows below the bound.
    pub(super) rows: usize,
}

/// The private field a row carries from the outline's own nesting: how
/// deep the declaration sits among every declaration of its file, before
/// `symbolKinds` or `symbolFilter` leave any out ([`stamp_depths`]).
const DEPTH: &str = "_depth";

/// Writes each row's nesting depth in the unfiltered outline onto it.
pub(super) fn stamp_depths(rows: &mut [serde_json::Value]) {
    let enclosing = enclosing_rows(rows);
    let mut depths: Vec<usize> = Vec::with_capacity(enclosing.len());
    for parent in &enclosing {
        let depth = parent
            .and_then(|parent| depths.get(parent).copied())
            .map_or(0, |depth| depth + 1);
        depths.push(depth);
    }
    for (row, depth) in rows.iter_mut().zip(depths) {
        row[DEPTH] = json!(depth);
    }
}

/// Lays `declarations` out for `max_depth`
/// levels: the rows within it in source order, then the rows below it in
/// source order, each row at the last level within it counting the rows
/// below it. `None`, with nothing moved, when no bound is asked or no row
/// lies below it. A row's depth is its place in the source outline
/// ([`stamp_depths`]), so a nested function whose enclosing method a
/// `symbolKinds` filter drops stays below the bound. The depth stamp
/// leaves every row.
pub(super) fn bound(
    max_depth: Option<usize>,
    declarations: &mut Vec<serde_json::Value>,
) -> Option<Below> {
    let below = bound_rows(max_depth, declarations);
    for row in declarations.iter_mut() {
        if let Some(fields) = row.as_object_mut() {
            fields.shift_remove(DEPTH);
        }
    }
    below
}

fn bound_rows(
    max_depth: Option<usize>,
    declarations: &mut Vec<serde_json::Value>,
) -> Option<Below> {
    let bound = max_depth?.max(1);
    let enclosing = enclosing_rows(declarations);
    // A parent precedes its members, so its depth is known first; a row
    // stamped before filtering keeps its source depth.
    let mut depths: Vec<usize> = Vec::with_capacity(enclosing.len());
    for (row, parent) in declarations.iter().zip(&enclosing) {
        let depth = match row[DEPTH].as_u64() {
            Some(stamped) => usize::try_from(stamped).unwrap_or(usize::MAX),
            None => parent
                .and_then(|parent| depths.get(parent).copied())
                .map_or(0, |depth| depth + 1),
        };
        depths.push(depth);
    }
    if depths.iter().all(|depth| *depth < bound) {
        return None;
    }
    // The row at the last level within the bound each row lies under.
    let mut owner: Vec<Option<usize>> = Vec::with_capacity(depths.len());
    for (at, depth) in depths.iter().enumerate() {
        let held = match depth.cmp(&(bound - 1)) {
            std::cmp::Ordering::Less => None,
            std::cmp::Ordering::Equal => Some(at),
            std::cmp::Ordering::Greater => enclosing[at]
                .and_then(|parent| owner.get(parent).copied())
                .flatten(),
        };
        owner.push(held);
    }
    let mut unlisted = vec![0u64; depths.len()];
    for (at, depth) in depths.iter().enumerate() {
        if *depth >= bound
            && let Some(held) = owner[at]
        {
            unlisted[held] += 1;
        }
    }
    let (within, below): (Vec<usize>, Vec<usize>) =
        (0..depths.len()).partition(|&at| depths[at] < bound);
    let start = within.len();
    let order = within.into_iter().chain(below).collect::<Vec<_>>();
    let mut rows = std::mem::take(declarations)
        .into_iter()
        .map(Some)
        .collect::<Vec<_>>();
    *declarations = order
        .iter()
        .filter_map(|&at| {
            let mut row = rows[at].take()?;
            if unlisted[at] > 0 {
                row["membersUnlisted"] = json!(unlisted[at]);
            }
            Some(row)
        })
        .collect();
    Some(Below {
        start,
        rows: declarations.len() - start,
    })
}
