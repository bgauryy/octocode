mod arguments;
mod calls;
pub mod extractor;
pub mod graph_facts;
pub(crate) mod js_oxc;
pub mod markup;
pub use js_oxc::call_sites::{EnclosingCallable, ReferenceSite, reference_sites};
pub mod node_kinds;
mod nodes;
pub mod spelled;
mod visibility;

mod js_oxc_arguments;
mod js_oxc_calls;
mod js_oxc_commonjs;
mod js_oxc_receiver;
mod js_oxc_references;
mod js_oxc_shared;
pub(crate) mod receiver_fields;

/// v7: CommonJS `require` bindings and `module.exports` export shapes.
/// v8: Scala heritage, one site per curried chain, generic callees without
/// type arguments, receiver types and term bindings.
/// v9: Scala self-alias templates and import scopes; React-wrapped default
/// exports. v10: calls read from Rust expression-macro arguments.
/// v11: CommonJS exports defined in place are declarations; C/C++
/// prototypes and out-of-line owners, C++ `.h` headers, callees without
/// template arguments, statements beside a preprocessor-recovered one.
/// v12: Go method owners, embedded types and import aliases; Python
/// decorator calls and `TYPE_CHECKING` imports; JS chained receivers and
/// object-literal members; C# local functions; Scala `new` constructions.
/// v13: missing argument names remain unsupported observations, without
/// manufacturing references to an empty target. v14: JS/TS private-method
/// calls (`this.#m()`, `this?.#m()`) are call sites. v15: each file is
/// extracted to completion; no per-file clock cuts facts. v16: Rust
/// declared return types, receiver-call references, and block-level and
/// file-level `static`/`const` receiver types. v17: TS/JS receivers
/// destructured from a call to the file's own function take the types of
/// the object it returns (`const { s } = make()`). v18: the JS/TS tree-sitter
/// lane says it is the fallback, reads `import type`, re-exports, written
/// `export`s and module-level variables, and leaves other load unknown.
/// v20: CommonJS `require` bindings in a function or block, and inline
/// `require(x).k()` receivers, carry the scope extent they hold over.
/// v21: an inline receiver's extent is its callee `require(x).k`, not the
/// whole call, so a call in its arguments is never under it.
/// v22: a module `cfg_attr(not(test), path = ..)` records `plain_path`, so its
/// own-name file is known to compile only under test.
/// v23: a declaration's range and source range start at the outer annotations
/// written before it (Rust `#[…]` attributes), and its doc line is read above
/// or between them.
/// v24: `module.exports = require('./impl')` exports `*` from `./impl`, as
/// `export * from` does.
/// v25: a Go function declares the type of its first result (`return_type`),
/// and a Go member call carries the call whose value its receiver is
/// (`receiver_call`), as Rust's already do.
/// v26: a Go result named by a type parameter declares no `return_type`, and
/// a Go receiver bound to a call keeps that call (`receiver_call`) beside a
/// constructor-name `receiver_type`, which the callee's declared result
/// outranks.
/// v27: JS/TS facts list the declared types of the file's classes,
/// interfaces and type aliases (`declared_types`), and a member call whose
/// receiver only such a type reaches (`x.f.m()` with `x: T`, a parameter of
/// `const f: Alias = (p) => …`, `T["k"]`) carries it (`receiver_declared`).
/// v28: a data member whose written type is a function type says so
/// (`function_typed`), and a Scala for-comprehension generator (an
/// `enumerator` outside an `enumerator_list`) declares no enum member.
/// v29: a JS/TS declared type says whether it is declared in the global scope
/// (`declare global`, a script file; `global`), a `const` takes the declared
/// type of a member of a typed value or of `window`, and
/// `InstanceType<typeof C>` is the declared type `C`; a const arrow or a
/// function declares its parameters' types (a type parameter reads as its
/// constraint), and a function passed to a call, or in an object literal
/// passed to one, takes its parameters' types from the callee's.
/// v30: a CommonJS file (`require`, `module.exports`) is a module, so its
/// declarations are not global, and the DOM `window` is typed
/// `globalThis.Window`, never a `Window` the file declares or imports.
/// v31: a TypeScript value import whose binding the file uses only as a type
/// (or not at all) says so (`typeUseOnly`).
/// v32: a bare call of a parameter, a local variable or a closure says so
/// (`termBinding`) in JS/TS, Python, Go, Rust, C/C++/CUDA and C#, not only in
/// Scala; a JS/TS bare callee oxc binds to a listed declaration names it
/// (`boundDeclaration`); a pattern's written type (`x: T`, `Wrapper(x)`) and
/// a block-scope C/C++ function prototype bind no local value.
/// v34: the path of a restricted visibility (`pub(in crate::x)`) is no
/// path reference, so it links no import of that module.
/// v35: an unextracted argument group (a macro invocation's token tree) lists
/// the identifiers written inside it (`names`).
/// v36: a Rust file lists the bare type names it writes in type and
/// struct-literal position (`typeNames`).
/// v37: a Rust macro invocation (`format!(..)`) is a call of kind `expands`,
/// not `calls`: macros and functions are separate namespaces.
/// v38: a call is cited at the name it calls first (its callee's name token, or a chain's head call), not at
/// the first line of its expression.
/// v39: the same in the JS/TS (oxc) lane and for a C `p->f()` call.
/// v40: calls in `json!` values and `tokio`/`futures` `join!`/`try_join!`
/// arguments are read.
/// v41: an `async fn` records its return types (`asynchronous`), a tuple
/// return its elements, and a receiver call whether it is awaited and which
/// tuple element a destructuring `let` takes.
/// v42: a callable declaration records its parameter list and return type as
/// written (`params`, `returns`).
/// v43: clean C# occurrences in named statement/declaration body containers
/// keep their parse assessment when a sibling contains parser recovery.
/// v45: a Go type declaration states `struct` or `interface` when it
/// declares one, as gopls does, else `type`.
/// v46: a declaration lists the modifiers its header writes (`modifiers`:
/// `static`, `abstract`, `async`, a generator, a getter or setter), and a
/// JS/TS name bound to a class (`const A = class extends B {}`) states the
/// class's bases; an `import(..)` whose path is no string literal is a load
/// (`commonJs`), with the path its constant holds or the reason it has none.
/// v47: Java type annotations on a varargs ellipsis retain the declaration
/// and arity. Rust option patterns can carry a collection element type.
/// v48: C# and C++ declarations state their parameter arity (defaults,
/// `params`/`...`, an extension method's `this` receiver) and their calls the
/// argument count, so same-name overloads filter by structure.
/// v49: TypeScript, Python and Scala declarations state their arity
/// (Python `@overload` stubs are prototypes); Python `__all__` and Scala
/// visibility decide `exported`; a require inside a function is a lazy load;
/// `Class.forName`/`Type.GetType` literals are `reflects` calls; assembly
/// states its calls, `.globl` exports and `.include` imports.
/// v51: Python stores through attributes and subscripts do not bind names
/// from their expressions. Comprehension targets stay in the comprehension.
/// v52: Scala immutable receivers retain the static type of an explicit
/// `asInstanceOf` initializer when no wider annotation was written.
pub const GRAPH_FACTS_SCHEMA_VERSION: u32 = 52;

/// The declaration kinds an `extends`/`implements` clause can name or
/// declare: the nodes of a type hierarchy. One list for the graph's linking
/// and the hierarchy walks.
pub const TYPE_DECLARATION_KINDS: &[&str] =
    &["class", "interface", "struct", "trait", "type", "enum"];

/// An empty native syntax facts document for `file`, parsed as `language`
/// by oxc for `operation`, from `content` and its SHA-256 `digest`.
#[expect(
    clippy::expect_used,
    reason = "source templates address u32 offsets; oxc spans are u32, so its admitted input fits them"
)]
fn native_graph_facts(
    language: String,
    file: &str,
    (content, digest): (&str, &str),
    operation: octocode_engine::text::analysis::AnalysisOperation,
) -> octocode_engine::graph::GraphFactsDocument {
    let source_templates = octocode_engine::text::analysis::SourceTemplates::with_digest(
        content,
        digest,
        octocode_engine::text::analysis::Producer::new(format!("oxc-facts:{language}"), "6"),
        operation,
    )
    .expect("oxc input fits u32 offsets");
    graph_facts_document(language, file, source_templates)
}

/// An empty facts document for `file` whose source correspondence is
/// `source_templates`: the source digest is the one those templates hold, so
/// each extraction names its source by one digest.
fn graph_facts_document(
    language: String,
    file: &str,
    source_templates: octocode_engine::text::analysis::SourceTemplates,
) -> octocode_engine::graph::GraphFactsDocument {
    octocode_engine::graph::GraphFactsDocument {
        kind: "graphFacts".to_owned(),
        schema_version: GRAPH_FACTS_SCHEMA_VERSION,
        source: "native-ast".to_owned(),
        source_digest: source_templates
            .root_digest()
            .unwrap_or_default()
            .to_owned(),
        source_templates,
        language,
        file: file.to_owned(),
        ..Default::default()
    }
}

pub(crate) struct GraphFactsExtraction {
    pub facts: octocode_engine::graph::GraphFactsDocument,
    /// One syntax-aware value-reference count per declaration id, so the
    /// dead-code analysis can tell value escapes from declarations and calls.
    pub reference_counts: Vec<octocode_engine::graph::GraphReferenceCount>,
}

/// [`graph_facts_extraction_of`] of a text no scan admitted.
#[cfg(test)]
pub(crate) fn extract_graph_facts_with_metadata_inner(
    content: &str,
    file_path: &str,
) -> Option<GraphFactsExtraction> {
    graph_facts_extraction_of(
        &octocode_engine::text::analysis::AdmittedSource::from_text(content),
        file_path,
        None,
    )
}

/// The graph facts of an admitted source, read with the grammar of
/// `extension` when one is given (a `language` override: the override
/// selects the grammar, and the extraction stays with that grammar's owner),
/// else the path's own. The source's digest, which a scan that admitted it
/// already holds, names the facts' source: the text is hashed at most once.
pub(crate) fn graph_facts_extraction_of(
    source: &octocode_engine::text::analysis::AdmittedSource<'_>,
    file_path: &str,
    extension: Option<&str>,
) -> Option<GraphFactsExtraction> {
    graph_facts_extraction_of_with_cache(
        source,
        file_path,
        extension,
        crate::grammar::hot_trees::TreeCacheMode::Populate,
    )
}

/// [`graph_facts_extraction_of`] with explicit [`crate::grammar::hot_trees::TreeCacheMode`]:
/// bulk one-pass graph builds pass `Bypass` so they do not pollute `HOT_TREES`.
pub(crate) fn graph_facts_extraction_of_with_cache(
    source: &octocode_engine::text::analysis::AdmittedSource<'_>,
    file_path: &str,
    extension: Option<&str>,
    cache_mode: crate::grammar::hot_trees::TreeCacheMode,
) -> Option<GraphFactsExtraction> {
    let digest = source.text_digest();
    let oxc_reason =
        match js_oxc::try_extract_graph_facts_as(source.text(), digest, file_path, extension) {
            js_oxc::OxcAttempt::Ok(extraction) => return Some(extraction),
            js_oxc::OxcAttempt::NotJs => graph_facts::OxcFallbackReason::Unknown,
            js_oxc::OxcAttempt::Failed(failure) => graph_facts::OxcFallbackReason::Known(failure),
        };
    unless_stopped(|| match extension {
        Some(extension) => graph_facts::extract_graph_facts_with_metadata_with_cache(
            source, file_path, extension, oxc_reason, cache_mode,
        ),
        None => tree_sitter_graph_facts_with_oxc_reason(source, file_path, oxc_reason, cache_mode),
    })
}

/// `fallback`, unless the caller's work was stopped: an oxc job it cancelled
/// returns nothing, which is no reason to read the file another way.
fn unless_stopped<T>(fallback: impl FnOnce() -> Option<T>) -> Option<T> {
    if octocode_engine::deep_stack::caller_stopped() {
        return None;
    }
    fallback()
}

/// Tree-sitter graph facts with the grammar chosen from the path, except that
/// Flow-typed JavaScript is read with the TSX grammar: the JS grammar recovers
/// Flow annotations as garbage declarations (`if` "functions").
#[cfg(test)]
fn tree_sitter_graph_facts(
    source: &octocode_engine::text::analysis::AdmittedSource<'_>,
    file_path: &str,
) -> Option<GraphFactsExtraction> {
    tree_sitter_graph_facts_with_oxc_reason(
        source,
        file_path,
        graph_facts::OxcFallbackReason::Unknown,
        crate::grammar::hot_trees::TreeCacheMode::Populate,
    )
}

fn tree_sitter_graph_facts_with_oxc_reason(
    source: &octocode_engine::text::analysis::AdmittedSource<'_>,
    file_path: &str,
    oxc_reason: graph_facts::OxcFallbackReason,
    cache_mode: crate::grammar::hot_trees::TreeCacheMode,
) -> Option<GraphFactsExtraction> {
    let ext = extension_of(file_path, true, "txt");
    let grammar = crate::grammar::grammar_extension(source.text(), &ext);
    graph_facts::extract_graph_facts_with_metadata_with_cache(
        source, file_path, grammar, oxc_reason, cache_mode,
    )
}

/// The doc line of `declaration`: the doc comment above its header (the
/// first row of its range: decorators, attributes), else, for a header that
/// comments can sit inside (Rust `#[allow] /// doc`), the one above its item.
pub(crate) fn declaration_doc_line(
    lines: &[&str],
    declaration: &octocode_engine::graph::GraphFactDeclaration,
    ext: &str,
) -> Option<u32> {
    leading_doc_line(lines, declaration.range.start.line as usize, ext).or_else(|| {
        let item = (declaration.line as usize).saturating_sub(1);
        (item > declaration.range.start.line as usize)
            .then(|| leading_doc_line(lines, item, ext))
            .flatten()
    })
}

/// [`declaration_doc_line`] backed by an already-built [`octocode_engine::text::LineIndex`],
/// avoiding a `Vec<&str>` allocation of all lines in the file.
pub(crate) fn declaration_doc_line_indexed(
    content: &str,
    index: &octocode_engine::text::LineIndex,
    declaration: &octocode_engine::graph::GraphFactDeclaration,
    ext: &str,
) -> Option<u32> {
    let line_count = if content.is_empty() {
        0
    } else {
        index.content_len()
    };
    let line_at = |row: usize| {
        let line = index.line(content, row).unwrap_or_default();
        line.strip_suffix('\r').unwrap_or(line)
    };
    leading_doc_line_by(
        line_count,
        &line_at,
        declaration.range.start.line as usize,
        ext,
    )
    .or_else(|| {
        let item = (declaration.line as usize).saturating_sub(1);
        (item > declaration.range.start.line as usize)
            .then(|| leading_doc_line_by(line_count, &line_at, item, ext))
            .flatten()
    })
}

/// 0-based line where the doc comment above a declaration starting at
/// `start` (0-based) begins, if any: the topmost comment of the run of
/// comment lines and, for Rust, `#[...]` attribute lines directly above it,
/// in any order (`/// doc` above or between attributes). Blank lines end the
/// run. Comments follow the grammar's [`CommentStyle`] (so C/C++ `#include`
/// and `#define` are code), and a `*` continuation run must reach its `/*`
/// opener.
pub(crate) fn leading_doc_line(lines: &[&str], start: usize, ext: &str) -> Option<u32> {
    leading_doc_line_by(
        lines.len(),
        &|row| lines.get(row).copied().unwrap_or_default(),
        start,
        ext,
    )
}

fn leading_doc_line_by<'a>(
    line_count: usize,
    line_at: &dyn Fn(usize) -> &'a str,
    start: usize,
    ext: &str,
) -> Option<u32> {
    let style = languages::find_entry(ext).map_or(CommentStyle::C, |entry| entry.comment_style);
    let is_comment = |line: &str| renderer::is_pure_comment(line, style);
    let mut top = start.min(line_count);
    let mut doc = None;
    while top > 0 {
        let line = line_at(top - 1);
        if is_comment(line) {
            doc = Some(top - 1);
        } else if !(ext == "rs" && line.trim_start().starts_with("#[")) {
            break;
        }
        top -= 1;
    }
    // A block's continuation line alone (` * …`) is not where it starts.
    let doc = doc.filter(|&row| {
        style == CommentStyle::Hash || !line_at(row).trim_start().starts_with('*')
    })?;
    u32::try_from(doc).ok()
}

/// Declarations-only facts for outlines: the light oxc path for JS/TS; other
/// languages' single tree-sitter walk already costs about the same.
#[must_use]
pub fn extract_declarations_document(
    content: &str,
    file_path: &str,
) -> Option<octocode_engine::graph::GraphFactsDocument> {
    extract_declarations_of(
        &octocode_engine::text::analysis::AdmittedSource::from_text(content),
        file_path,
        None,
    )
}

/// [`extract_declarations_document`] parsed with the grammar of `extension`
/// (a `language` override) instead of the path's own: declarations only, no
/// call facts, reference counts or import uses, which is what outlines and
/// enclosing names read, at a fraction of the walk.
#[must_use]
pub fn extract_declarations_document_with_extension(
    content: &str,
    file_path: &str,
    extension: &str,
) -> Option<octocode_engine::graph::GraphFactsDocument> {
    extract_declarations_of(
        &octocode_engine::text::analysis::AdmittedSource::from_text(content),
        file_path,
        Some(extension),
    )
}

/// [`extract_declarations_document`] of an admitted source, parsed with the
/// grammar of `extension` when one is given, else the path's own. The
/// source's digest, which a scan that admitted it already holds, names the
/// document's source: the text is hashed at most once.
#[must_use]
pub fn extract_declarations_of(
    source: &octocode_engine::text::analysis::AdmittedSource<'_>,
    file_path: &str,
    extension: Option<&str>,
) -> Option<octocode_engine::graph::GraphFactsDocument> {
    let digest = source.text_digest();
    let oxc_reason =
        match js_oxc::try_extract_declarations_as(source.text(), digest, file_path, extension) {
            js_oxc::OxcAttempt::Ok(facts) => return Some(facts),
            js_oxc::OxcAttempt::NotJs => graph_facts::OxcFallbackReason::Unknown,
            js_oxc::OxcAttempt::Failed(failure) => graph_facts::OxcFallbackReason::Known(failure),
        };
    if octocode_engine::deep_stack::caller_stopped() {
        return None;
    }
    let path_extension = extension_of(file_path, true, "txt");
    let grammar = extension
        .unwrap_or_else(|| crate::grammar::grammar_extension(source.text(), &path_extension));
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        graph_facts::extract_facts_before_with_oxc_reason(
            source,
            file_path,
            grammar,
            extractor::whole_file_deadline(),
            true,
            oxc_reason,
        )
    }))
    .unwrap_or(None)
    .map(|extraction| extraction.facts)
}

#[must_use]
pub fn extract_graph_facts(
    content: &str,
    file_path: &str,
) -> Option<octocode_engine::graph::GraphFactsDocument> {
    extract_graph_facts_of(
        &octocode_engine::text::analysis::AdmittedSource::from_text(content),
        file_path,
    )
}

/// [`extract_graph_facts`] of an admitted source, named by its digest
/// ([`extract_declarations_of`]).
#[must_use]
pub fn extract_graph_facts_of(
    source: &octocode_engine::text::analysis::AdmittedSource<'_>,
    file_path: &str,
) -> Option<octocode_engine::graph::GraphFactsDocument> {
    graph_facts_extraction_of(source, file_path, None).map(|extraction| extraction.facts)
}

/// The declarations of `content` whose `extends`/`implements` clause names
/// `name`, with those edges, as [`extract_graph_facts`] records them, reading
/// only the parts of the file that spell `name`; `None` when only the whole
/// facts can tell (oxc owns the file, or the narrow walk cannot decide).
#[must_use]
pub fn extract_named_heritage(
    content: &str,
    file_path: &str,
    name: &str,
) -> Option<octocode_engine::graph::GraphFactsDocument> {
    let (entry, grammar) = graph_facts_grammar(content, file_path)?;
    let tree = crate::grammar::hot_trees::parse_tree_cached(
        content,
        None,
        &entry.language,
        Some(extractor::whole_file_deadline()),
        &|| false,
    )
    .ok()?;
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        graph_facts::named_heritage_from_tree(content, file_path, &grammar, &tree, name)
    }))
    .unwrap_or(None)
}

/// Whether `content`, the text of `file_path`, can declare a type whose
/// `extends` / `implements` clause the facts record: `false` only for a
/// grammar whose heritage clauses never name a supertype (Go embeds), so a
/// subtype scan reads nothing there without parsing it. Every file oxc
/// owns, and one no grammar reads, may.
#[must_use]
pub fn may_name_supertypes(content: &str, file_path: &str) -> bool {
    graph_facts_grammar(content, file_path)
        .is_none_or(|(_, grammar)| graph_facts::names_supertypes(&grammar))
}

/// The byte range of the scope of the local binding (a parameter no call
/// site names by keyword, or a variable bound inside a callable) that `name`
/// at byte `at` of `content`
/// names, read with `file_path`'s grammar (oxc semantics for JS/TS, see
/// [`js_oxc::local_binding_scope`]); `None` when it names no local
/// binding, or the grammar or a recovered parse cannot tell.
pub fn local_binding_scope(
    content: &str,
    file_path: &str,
    name: &str,
    at: usize,
    deadline: std::time::Instant,
) -> Option<std::ops::Range<usize>> {
    if js_oxc::reads(file_path) {
        return js_oxc::local_binding_scope(content, file_path, name, at);
    }
    let (entry, _) = graph_facts_grammar(content, file_path)?;
    let adapter = entry.argument_adapter?;
    let tree = extractor::parse_before(content, &entry.language, deadline)?;
    let root = tree.root_node();
    if root.has_error() {
        return None;
    }
    arguments::binding::Bindings::collect(root, adapter, content, deadline).local_scope(name, at)
}

/// The grammar [`extract_graph_facts`] reads a file with when tree-sitter
/// reads it, with the extension that grammar goes by; `None` when oxc owns
/// the file or no grammar does.
pub fn graph_facts_grammar(
    content: &str,
    file_path: &str,
) -> Option<(&'static languages::LanguageEntry, String)> {
    if js_oxc::reads(file_path) {
        return None;
    }
    let ext = extension_of(file_path, true, "txt");
    let grammar = crate::grammar::grammar_extension(content, &ext).to_owned();
    Some((languages::find_entry(&grammar)?, grammar))
}

pub mod languages;
pub(crate) mod renderer;

/// Every declaration kind the extractors emit: tree-sitter graph facts
/// (`nodes::declaration_kind` and `nodes::declaration`) and the JS/TS oxc
/// extractor (`js_oxc::symbol_kind_name`).
pub const DECLARATION_KINDS: &[&str] = &[
    "class",
    "constant",
    "constructor",
    "enum",
    "enumMember",
    "function",
    "impl",
    "interface",
    "label",
    "macro",
    "method",
    "module",
    "namespace",
    "property",
    "struct",
    "symbol",
    "trait",
    "type",
    "variable",
];

use languages::CommentStyle;
use octocode_engine::text::extension_of;

mod outline;
pub use outline::{OutlineUnavailable, declarations_outline, is_comment_line};

// ── Tests ────────────────────────────────────────────────────────────────────
#[cfg(test)]
mod tests;
