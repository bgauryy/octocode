//! Which grammar parses a source: Flow-typed JavaScript parses as TSX, and a
//! `.h` header as C, C++ or CUDA by the syntax it holds, when that grammar is
//! compiled in.

mod c_header;
pub(crate) mod hot_trees;
pub(crate) mod parse;
pub(crate) mod parse_cost;

use octocode_engine::text::JS_EXTENSIONS;

/// Bytes of a file's head searched for the `@flow` pragma.
const FLOW_PRAGMA_WINDOW: usize = 4096;

/// `@flow` as its own word (`@flow`, `@flow strict`), not the prefix of a
/// package name or another tag such as `@flowjs/flow.js`.
fn has_flow_pragma(head: &str) -> bool {
    head.match_indices("@flow").any(|(start, tag)| {
        head.get(start + tag.len()..)
            .and_then(|tail| tail.chars().next())
            .is_none_or(|next| !(next.is_alphanumeric() || matches!(next, '_' | '-' | '/')))
    })
}

/// True when a JavaScript-family source (`js`/`jsx`/`mjs`/`cjs`) carries Flow
/// type syntax: an `@flow` pragma in its head, or a Flow-only statement
/// (`import type`, `import typeof`, `export type`, `opaque type`) at the start
/// of a line. The JS grammars reject that syntax, so such a file parses into
/// garbage (keywords recovered as declarations). Flow's annotation syntax is
/// close to TypeScript's, so callers parse it with a TSX grammar instead.
pub(crate) fn is_flow_source(content: &str, ext: &str) -> bool {
    if !JS_EXTENSIONS.contains(&ext) {
        return false;
    }
    let head_end = content.floor_char_boundary(FLOW_PRAGMA_WINDOW);
    if content.get(..head_end).is_some_and(has_flow_pragma) {
        return true;
    }
    content.lines().any(|line| {
        let line = line.trim_start();
        [
            "import type ",
            "import typeof ",
            "export type ",
            "opaque type ",
        ]
        .iter()
        .any(|prefix| line.starts_with(prefix))
    })
}

/// Grammar extension to parse `ext` with: `tsx` for Flow-typed JavaScript
/// (see [`is_flow_source`]), the C++ or CUDA grammar for a `.h` header of
/// that dialect (see [`c_header`]), otherwise `ext` unchanged.
pub(crate) fn grammar_extension<'a>(content: &str, ext: &'a str) -> &'a str {
    if is_flow_source(content, ext) {
        "tsx"
    } else if ext == "h" {
        c_header::header_grammar(content).unwrap_or(ext)
    } else {
        ext
    }
}

/// Whether `path` names a TypeScript declaration file (`.d.ts`, `.d.mts`,
/// `.d.cts`, `.d.<ext>.ts`) according to `oxc_span::SourceType`.
#[must_use]
pub fn is_typescript_definition_path(path: &std::path::Path) -> bool {
    oxc_span::SourceType::from_path(path).is_ok_and(oxc_span::SourceType::is_typescript_definition)
}

#[cfg(test)]
mod tests;
