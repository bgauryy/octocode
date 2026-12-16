//! TS/JS module reach: a top-level declaration of an ES module that the
//! module does not export is named by no other file.
//!
//! A file is an ES module when it holds an `import` or `export` statement
//! (TypeScript's own rule); a script's top-level declaration is a global,
//! and a declaration file's (`.d.ts`) module declarations are exported
//! implicitly, so both keep every file in reach. The declaration leaves the
//! module when an export names it (a clause, `export default`, `export =`,
//! a CommonJS export) or a shorthand property (`{ tool }`) makes it a member
//! of an object the module may export: TypeScript's references follow that
//! property to its readers in other files. Every undecidable file (unparsed,
//! recovered from syntax errors) keeps every file in reach.
use std::path::Path;

/// Script extensions whose imports and exports the graph facts read.
const SCRIPT_EXTENSIONS: [&str; 8] = ["ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs"];

/// Whether the anchor at zero-based `line` of `file`, whose text is
/// `content`, starts a top-level declaration of `symbol` that its ES module
/// does not export (see the module docs).
pub(super) fn private_to_module(file: &str, content: &str, symbol: &str, line: u32) -> bool {
    let path = Path::new(file);
    let script = path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| SCRIPT_EXTENSIONS.contains(&ext));
    let declaration_file = path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.contains(".d."));
    if !script || declaration_file || symbol.is_empty() {
        return false;
    }
    let Some(facts) = octocode_tools_shared::declarations::graph_facts(content, file) else {
        return false;
    };
    let clean = facts.error_lines.is_empty()
        && !facts.diagnostics.iter().any(|diagnostic| {
            matches!(
                diagnostic.code,
                octocode_engine::graph::GraphFactCode::ParseError
                    | octocode_engine::graph::GraphFactCode::RecoveredParse
                    | octocode_engine::graph::GraphFactCode::ParseDeadline
            )
        });
    let es_module = !facts.imports.is_empty() || !facts.exports.is_empty();
    if !clean || !es_module {
        return false;
    }
    let declares = facts.declarations.iter().any(|declaration| {
        declaration.parent.is_none()
            && declaration.name == symbol
            && declaration.selection_range.start.line == line
    });
    let exported = facts.declarations.iter().any(|declaration| {
        declaration.parent.is_none()
            && declaration.name == symbol
            && (declaration.exported || !declaration.exported_as.is_empty())
    }) || facts.exports.iter().any(|export| {
        export.source.is_none()
            && (export.name == symbol || export.local_name.as_deref() == Some(symbol))
    });
    declares && !exported && !shorthand_property(content, symbol)
}

/// Whether `content` spells `symbol` as a shorthand property or binding
/// (`{ symbol }`, `{ a, symbol, b }`): a property of the same symbol. A
/// listed argument (`f(a, symbol)`) or element (`[a, symbol]`) is none.
fn shorthand_property(content: &str, symbol: &str) -> bool {
    let bytes = content.as_bytes();
    octocode_engine::text::whole_word_starts(content, symbol).any(|at| {
        let before = bytes[..at]
            .iter()
            .rev()
            .find(|byte| !byte.is_ascii_whitespace());
        let after = bytes[at + symbol.len()..]
            .iter()
            .find(|byte| !byte.is_ascii_whitespace());
        matches!(before, Some(b'{' | b','))
            && matches!(after, Some(b'}' | b','))
            && enclosing_bracket(&bytes[..at]) == Some(b'{')
    })
}

/// The innermost bracket left open at the end of `before`.
fn enclosing_bracket(before: &[u8]) -> Option<u8> {
    let mut depth = 0usize;
    for &byte in before.iter().rev() {
        match byte {
            b')' | b']' | b'}' => depth += 1,
            b'(' | b'[' | b'{' if depth == 0 => return Some(byte),
            b'(' | b'[' | b'{' => depth -= 1,
            _ => {}
        }
    }
    None
}
