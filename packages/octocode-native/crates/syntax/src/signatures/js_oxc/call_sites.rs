//! Reference sites of one JS/TS file, classified from a single oxc parse:
//! whether each is a call site by TypeScript's call-hierarchy rule,
//! and the callable of the file's outline enclosing it.
//! Language-server references name positions; this answers what the server's
//! own call hierarchy would make of each one, without a `documentSymbol`
//! request.

use crate::signatures::js_oxc_shared::SpanPositions;
use octocode_engine::graph::{GraphPosition, GraphRange};
#[cfg(test)]
use octocode_engine::symbol_kind;

/// The callable of the outline that holds a site: LSP `DocumentSymbol`
/// fields, 0-based UTF-16 positions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnclosingCallable {
    pub name: String,
    /// LSP `SymbolKind`: method, constructor or function.
    pub kind: u8,
    pub range: GraphRange,
    pub selection_range: GraphRange,
}

/// One classified reference start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReferenceSite {
    /// Whether the name there is a call site; `None` when the position starts
    /// no name of the parse (a comment, a string, a recovered region).
    pub is_call: Option<bool>,
    /// Whether the name there binds or re-exports the symbol from another
    /// module (`import`, `export … from`, `import x = require`); `None` as
    /// for [`Self::is_call`].
    pub is_import: Option<bool>,
    /// The file's own binding the name there resolves to (a declaration,
    /// parameter or import of the file, by its scope analysis), as an id
    /// equal across the sites of one parse: sites with one binding name one
    /// thing. `None` for a property name, a shorthand property (it names a
    /// binding and a property at once), a global, or an undecided site.
    pub binding: Option<u32>,
    /// The innermost method, constructor, function or labelled callback
    /// (`it('adds', () => ..)`) holding the site; `None` at module top level.
    pub caller: Option<EnclosingCallable>,
}

/// Each of `starts` (0-based line, UTF-16 character of a name's first unit)
/// classified, in order; `None` when `content` is not JS/TS oxc can parse.
#[must_use]
pub fn reference_sites(
    content: &str,
    file_path: &str,
    starts: &[GraphPosition],
) -> Option<Vec<ReferenceSite>> {
    let facts = super::hot_facts::semantic_facts(content, file_path)?;
    if starts.is_empty() {
        return Some(Vec::new());
    }
    let positions = SpanPositions::new(content);
    Some(
        starts
            .iter()
            .map(|start| {
                let offset = positions.byte_offset(start.line, start.character);
                let flags = facts.site_at(offset);
                ReferenceSite {
                    is_call: flags.map(|f| f.is_call),
                    is_import: flags.map(|f| f.is_import),
                    binding: flags.and_then(|f| f.binding),
                    caller: facts.enclosing(start),
                }
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests;
