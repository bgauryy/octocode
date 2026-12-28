//! Native JS/TS symbol outline via `oxc_parser`.
//!
//! Builds an LSP-shaped `DocumentSymbol` tree (nested, numeric `SymbolKind`,
//! 0-based UTF-16 ranges) and flattens it into graph-facts declarations.
//!
//! **No type inference.** oxc parses ECMAScript/TypeScript *syntax*; it resolves
//! in-file scopes/bindings but not types. Callers stamp `source: "native"` so
//! the fidelity tier is explicit. Type-aware outlines still require a server.
//!
//! oxc is less error-tolerant than tree-sitter, so on a hard parse failure we
//! return `None` and the caller falls back to the tree-sitter signature path.

use oxc_allocator::Allocator;
use oxc_parser::Parser;
use oxc_semantic::SemanticBuilder;
use serde::Serialize;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use octocode_engine::deep_stack::job_cancelled;

/// Arena capacity retained between jobs. `reset()` keeps the current chunk;
/// after an unusually large file, drop it instead of pinning that memory on
/// an idle worker forever.
const MAX_RETAINED_ARENA_BYTES: usize = 16 * 1024 * 1024;

thread_local! {
    static THREAD_ALLOCATOR: RefCell<Allocator> = RefCell::new(Allocator::default());
}

/// Run `f` with this thread's reusable oxc arena, reset first. A re-entrant
/// call (arena already borrowed) falls back to a fresh arena.
pub(super) fn with_thread_allocator<R>(f: impl FnOnce(&Allocator) -> R) -> R {
    THREAD_ALLOCATOR.with(|cell| match cell.try_borrow_mut() {
        Ok(mut allocator) => {
            allocator.reset();
            let retained = RetainedArena(&mut allocator);
            f(retained.0)
        }
        Err(_) => f(&Allocator::default()),
    })
}

/// A recovered parser panic must release oversized scratch space too.
struct RetainedArena<'a>(&'a mut Allocator);

impl Drop for RetainedArena<'_> {
    fn drop(&mut self) {
        if self.0.capacity() > MAX_RETAINED_ARENA_BYTES {
            *self.0 = Allocator::default();
        } else {
            self.0.reset();
        }
    }
}

use super::{
    js_oxc_calls::collect_program_calls,
    js_oxc_commonjs,
    js_oxc_references::{CountTarget, mark_type_use_only, value_reference_counts},
    js_oxc_shared::SpanPositions,
};
use octocode_engine::graph::{
    GraphFactEdge, GraphFactExport, GraphFactsDocument, GraphModifier, GraphRange,
};

pub(in crate::signatures) mod arity;
pub(super) mod call_sites;
mod callers;
mod dialect;
mod hot_facts;
mod local_binding;
mod module_facts;
pub(crate) mod nesting;
mod outline;
mod symbols;
mod validity;
mod walk;

#[cfg(test)]
use dialect::with_js_program;
pub(crate) use dialect::{OxcAttempt, OxcFailure};
use dialect::{
    first_diagnostic, is_oxc_dialect, on_oxc_worker, on_oxc_worker_attempt, source_type_for,
    with_js_program_attempt,
};
pub(crate) use local_binding::local_binding_scope;
use outline::{declared_types_of, mark_member_exports, module_outline};
use validity::assess_recovery;
use walk::{
    collect_callback_calls, collect_member_functions, collect_program, push_defined_exports,
};

/// The kind of a TypeScript type alias, module-private: LSP has no type-alias
/// kind, and the tree never leaves this module, so declarations name it
/// `type`. Outside the LSP range (1..=26): never confused with a spec kind.
const TYPE_ALIAS_KIND: u8 = 0;

#[derive(Serialize)]
struct DocumentSymbol {
    name: String,
    kind: u8,
    range: GraphRange,
    #[serde(rename = "selectionRange")]
    selection_range: GraphRange,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    children: Vec<Self>,
    /// A callable's parameter list and return type as written (graph facts
    /// only: the outline does not show them).
    #[serde(skip)]
    params: Option<String>,
    #[serde(skip)]
    returns: Option<String>,
    /// The modifiers its header writes.
    #[serde(skip)]
    modifiers: Vec<GraphModifier>,
    /// The parameter counts its list writes (graph facts only).
    #[serde(skip)]
    arity: Option<octocode_engine::graph::GraphArity>,
    /// A function written without a body: an overload signature or an
    /// ambient declaration.
    #[serde(skip)]
    bodiless: bool,
    /// The types its `extends`/`implements` clauses name.
    #[serde(skip)]
    bases: Vec<Base>,
}

/// One base type a class or interface names (`Base`, `ns.Base`: as written,
/// without type arguments).
struct Base {
    /// `extends` or `implements`.
    relation: &'static str,
    to: String,
    /// 1-based line of the base type reference.
    line: u32,
}

impl DocumentSymbol {
    /// This symbol with the signature `function` writes.
    fn with_signature(mut self, signature: (Option<String>, Option<String>)) -> Self {
        (self.params, self.returns) = signature;
        self
    }

    /// This symbol with the modifiers whose condition holds.
    fn with_modifiers(mut self, written: &[(bool, GraphModifier)]) -> Self {
        self.modifiers.extend(
            written
                .iter()
                .filter(|(holds, _)| *holds)
                .map(|(_, modifier)| *modifier),
        );
        self.modifiers.sort_unstable();
        self
    }
}

/// Module exports indexed by local binding, with sorted distinct public names.
/// Re-exports (`export … from`) bind no local and are not listed.
#[derive(Default)]
struct LocalExports {
    bindings: BTreeMap<String, BTreeSet<String>>,
}

impl LocalExports {
    fn push(&mut self, local: String, public: String) {
        self.bindings.entry(local).or_default().insert(public);
    }

    fn public_names(&self, local: &str) -> Option<Vec<String>> {
        self.bindings
            .get(local)
            .map(|names| names.iter().cloned().collect())
    }
}

/// Whether oxc, not a tree-sitter grammar, reads `file_path` for graph facts.
pub(crate) fn reads(file_path: &str) -> bool {
    is_oxc_dialect(file_path, None)
}

/// Native JS/TS graph facts: a syntax-level AST inventory of declarations,
/// imports, exports, function/class containment, and direct call expressions.
/// It deliberately avoids type inference and cross-file resolution; callers
/// combine it with LSP proof when they need semantic identity.
#[cfg(test)]
pub(crate) fn extract_graph_facts_with_metadata(
    content: &str,
    file_path: &str,
) -> Option<super::GraphFactsExtraction> {
    let digest = octocode_engine::digest::sha256(content.as_bytes());
    extract_graph_facts_as(content, &digest, file_path, None)
}

/// The native JS/TS graph facts of `content` and its SHA-256 `digest`, read
/// as `parser`'s dialect.
#[cfg(test)]
pub(crate) fn extract_graph_facts_as(
    content: &str,
    digest: &str,
    file_path: &str,
    parser: Option<&str>,
) -> Option<super::GraphFactsExtraction> {
    try_extract_graph_facts_as(content, digest, file_path, parser).ok()
}

#[cfg(test)]
fn extract_graph_facts_with_metadata_inner(
    (content, digest): (&str, &str),
    file_path: &str,
    parser: Option<&str>,
) -> Option<super::GraphFactsExtraction> {
    with_js_program::<true, _>(content, file_path, parser, |ext, parser_ret| {
        graph_facts_of(ext, parser_ret, (content, digest), file_path, true)
    })
}

/// Extract Oxc graph facts for `content` (`digest`) as `parser`'s dialect,
/// carrying Oxc's first failure diagnostic so a Tree-sitter fallback never re-parses with Oxc.
pub(crate) fn try_extract_graph_facts_as(
    content: &str,
    digest: &str,
    file_path: &str,
    parser: Option<&str>,
) -> OxcAttempt<super::GraphFactsExtraction> {
    let dialect = parser.map(str::to_owned);
    let digest = digest.to_owned();
    on_oxc_worker_attempt(content, file_path, parser, move |content, file_path| {
        with_js_program_attempt::<true, _>(
            content,
            file_path,
            dialect.as_deref(),
            |ext, parser_ret| graph_facts_of(ext, parser_ret, (content, &digest), file_path, true),
        )
    })
}

/// The graph facts of a parse that kept its tokens: all of them when `whole`,
/// else only what module references need (declarations, imports, exports and
/// CommonJS loads), without calls, declared types, argument sites and
/// reference counts.
fn graph_facts_of(
    ext: String,
    parser_ret: oxc_parser::ParserReturn<'_>,
    (content, digest): (&str, &str),
    file_path: &str,
    whole: bool,
) -> Option<super::GraphFactsExtraction> {
    {
        let line_index = SpanPositions::new(content);
        let mut symbols = Vec::new();
        collect_program(&parser_ret.program, &line_index, &mut symbols);
        // One semantic build serves CommonJS shapes, arguments and references.
        let semantic = SemanticBuilder::new()
            .with_build_nodes(true)
            .build(&parser_ret.program)
            .semantic;
        let program = &parser_ret.program;
        let (common_js_exports, common_js_note) =
            if js_oxc_commonjs::may_contain_exports(&parser_ret.tokens, content) {
                js_oxc_commonjs::collect_common_js_exports(&semantic, program, &line_index)
            } else {
                Default::default()
            };
        let mut common_js_names = common_js_exports.names;
        common_js_names.extend(push_defined_exports(
            common_js_exports.defined,
            &line_index,
            &mut symbols,
        ));
        let (mut declarations, mut edges, mut imports, mut exports) = module_outline(
            &parser_ret.program,
            &line_index,
            file_path,
            &ext,
            content,
            &symbols,
            common_js_names,
        );
        mark_type_use_only(&semantic, &line_index, &mut imports);
        mark_member_exports(&mut declarations, &common_js_exports.members);
        if job_cancelled() {
            return None;
        }

        let mut calls = Vec::new();
        if whole {
            collect_program_calls(&parser_ret.program, &line_index, &mut calls);
        }
        assess_recovery(&parser_ret, &line_index, &mut declarations, &mut calls);
        if job_cancelled() {
            return None;
        }
        // OXC tokens make this an absence check, not a binding claim. Candidate
        // loaders still require the full native scope inventory, including escapes.
        let js_oxc_commonjs::CommonJsLoads {
            loads: common_js,
            proven: proven_loads,
        } = if js_oxc_commonjs::may_contain_loader(&parser_ret.tokens, content) {
            js_oxc_commonjs::collect_common_js_loads(
                &semantic,
                &parser_ret.program,
                &line_index,
                &declarations,
            )
        } else {
            Default::default()
        };
        // `module.exports = require('./impl')` forwards the whole target.
        if let Some(load) = common_js_exports
            .whole_call
            .and_then(|call| proven_loads.get(&call))
            .map(|index| &common_js[*index])
        {
            exports.push(GraphFactExport {
                id: format!("export:*:{}", load.line),
                name: "*".to_owned(),
                line: load.line,
                export_kind: "value".to_owned(),
                local_name: None,
                source: load.specifier.clone(),
            });
        }
        // `module.exports = { ...require('./a') }` star re-exports each load.
        for load in common_js_exports
            .star_calls
            .iter()
            .filter_map(|call| proven_loads.get(call))
            .map(|index| &common_js[*index])
        {
            exports.push(GraphFactExport {
                id: format!("export:*:{}", load.line),
                name: "*".to_owned(),
                line: load.line,
                export_kind: "value".to_owned(),
                local_name: None,
                source: load.specifier.clone(),
            });
        }
        super::js_oxc_calls::mark_local_calls(&semantic, &declarations, &common_js, &mut calls);
        link_calls(file_path, &declarations, &mut calls, &mut edges);
        let base = super::native_graph_facts(
            ext,
            file_path,
            (content, digest),
            octocode_engine::text::analysis::AnalysisOperation::GraphFacts,
        );
        let (declared_types, argument_sites) = if whole {
            (
                declared_types_of(
                    &declarations,
                    super::js_oxc_receiver::declared::declared_types(program, &line_index),
                ),
                super::js_oxc_arguments::collect(
                    &semantic,
                    &parser_ret,
                    &line_index,
                    (content, &base.source_digest),
                    file_path,
                    &declarations,
                    &imports,
                    &calls,
                ),
            )
        } else {
            Default::default()
        };

        let (error_lines, mut diagnostics) =
            oxc_error_lines_and_diagnostics(&parser_ret, &line_index);
        diagnostics.extend(common_js_note);
        let facts = GraphFactsDocument {
            declarations,
            imports,
            exports,
            calls,
            argument_sites,
            common_js,
            edges,
            declared_types,
            conditional_exports: common_js_exports.conditional,
            diagnostics,
            error_lines,
            ..base
        };
        if crate::signatures::extractor::is_stopped() {
            return None;
        }
        let targets: Vec<_> = facts
            .declarations
            .iter()
            .map(|declaration| CountTarget {
                id: &declaration.id,
                name: &declaration.name,
                line: declaration.selection_range.start.line,
                character: declaration.selection_range.start.character,
            })
            .collect();
        let reference_counts = if whole {
            value_reference_counts(&semantic, &line_index, &targets)
        } else {
            Vec::new()
        };
        Some(super::GraphFactsExtraction {
            facts,
            reference_counts,
        })
    }
}

/// Give each call its id and enclosing caller, and an unresolved edge from
/// that caller (the file, outside any declaration) to the call's reference.
fn link_calls(
    file_path: &str,
    declarations: &[octocode_engine::graph::GraphFactDeclaration],
    calls: &mut [octocode_engine::graph::GraphFactCall],
    edges: &mut Vec<GraphFactEdge>,
) {
    let callers = callers::Callers::new(declarations);
    for (index, call) in calls.iter_mut().enumerate() {
        // Names are display labels. Source ranges identify the enclosing occurrence;
        // callee binding resolution requires semantics and remains explicitly unknown.
        call.id = format!(
            "call:{}@{}:{}:{index}",
            file_path, call.range.start.line, call.range.start.character
        );
        if let Some(caller) = callers.of(call) {
            call.caller.clone_from(&caller.name);
            call.caller_id = Some(caller.id.clone());
        }
        edges.push(GraphFactEdge {
            id: format!("edge:{}", call.id),
            from: call
                .caller_id
                .clone()
                .unwrap_or_else(|| format!("file:{file_path}")),
            to: format!(
                "reference:{}@{}:{}:{index}",
                file_path, call.range.start.line, call.range.start.character
            ),
            relation: call.kind.clone(),
            source: "ast".to_owned(),
            line: call.line,
            resolution: "unresolved".to_owned(),
        });
    }
}

/// Declarations (with exports and containment) only: the calls, CommonJS
/// loads, and value-reference counts a dependency graph needs are skipped. An
/// outline of a large file otherwise pays for a full semantic pass and a
/// multi-megabyte facts document it never reads. Reads `content`, whose
/// SHA-256 is `digest`, as `parser`'s dialect.
#[cfg(test)]
pub(crate) fn extract_declarations_as(
    content: &str,
    digest: &str,
    file_path: &str,
    parser: Option<&str>,
) -> Option<GraphFactsDocument> {
    try_extract_declarations_as(content, digest, file_path, parser).ok()
}

/// Extract Oxc declarations for `content` (`digest`) as `parser`'s dialect,
/// carrying Oxc's first failure diagnostic so a Tree-sitter fallback never re-parses with Oxc.
pub(crate) fn try_extract_declarations_as(
    content: &str,
    digest: &str,
    file_path: &str,
    parser: Option<&str>,
) -> OxcAttempt<GraphFactsDocument> {
    let dialect = parser.map(str::to_owned);
    let digest = digest.to_owned();
    on_oxc_worker_attempt(content, file_path, parser, move |content, file_path| {
        with_js_program_attempt::<false, _>(
            content,
            file_path,
            dialect.as_deref(),
            |ext, parser_ret| declarations_of(ext, parser_ret, (content, &digest), file_path),
        )
    })
}

/// The declarations-only facts of a parse.
fn declarations_of(
    ext: String,
    parser_ret: oxc_parser::ParserReturn<'_>,
    (content, digest): (&str, &str),
    file_path: &str,
) -> Option<GraphFactsDocument> {
    {
        let line_index = SpanPositions::new(content);
        let mut symbols = Vec::new();
        collect_program(&parser_ret.program, &line_index, &mut symbols);
        collect_member_functions(&parser_ret.program.body, &line_index, &mut symbols);
        collect_callback_calls(&parser_ret.program.body, &line_index, &mut symbols);
        symbols.sort_by_key(|symbol| (symbol.range.start.line, symbol.range.start.character));
        let (mut declarations, edges, imports, exports) = module_outline(
            &parser_ret.program,
            &line_index,
            file_path,
            &ext,
            content,
            &symbols,
            Vec::new(),
        );
        assess_recovery(&parser_ret, &line_index, &mut declarations, &mut []);
        if crate::signatures::extractor::is_stopped() {
            return None;
        }
        let (error_lines, diagnostics) = oxc_error_lines_and_diagnostics(&parser_ret, &line_index);
        Some(GraphFactsDocument {
            declarations,
            imports,
            exports,
            edges,
            diagnostics,
            error_lines,
            ..super::native_graph_facts(
                ext,
                file_path,
                (content, digest),
                octocode_engine::text::analysis::AnalysisOperation::Declarations,
            )
        })
    }
}

/// Why oxc gives no facts for `content` read as `parser`'s dialect: a nesting
/// deeper than its stack holds, else its first error, with the 1-based line
/// either names. `None` when it reports none (it could not run, or the caller
/// stopped).
pub(super) fn parse_failure(
    content: &str,
    file_path: &str,
    parser: &str,
) -> Option<(String, Option<u32>)> {
    let dialect = parser.to_owned();
    on_oxc_worker(
        content,
        file_path,
        Some(parser),
        move |content, file_path| {
            if let Some(too_deep) = nesting::too_deep(content, &dialect) {
                return Some((too_deep.reason(), too_deep.line));
            }
            with_thread_allocator(|allocator| {
                #[cfg(test)]
                dialect::record_oxc_parse(content);
                let source_type = source_type_for(&dialect, file_path, content);
                let parser_ret = Parser::new(allocator, content, source_type).parse();
                first_diagnostic(content, &parser_ret)
            })
        },
    )
}

/// Convert OXC parser diagnostics into merged 1-based `error_lines` spans and
/// line-annotated [`octocode_engine::graph::GraphFactDiagnostic`] entries.
fn oxc_error_lines_and_diagnostics(
    parser_ret: &oxc_parser::ParserReturn<'_>,
    line_index: &SpanPositions,
) -> (
    Vec<[u32; 2]>,
    Vec<octocode_engine::graph::GraphFactDiagnostic>,
) {
    const MAX_ERROR_SPANS: usize = 64;
    let mut raw_spans: Vec<[u32; 2]> = Vec::new();
    let mut diagnostics = Vec::with_capacity(parser_ret.diagnostics.len());
    for error in &parser_ret.diagnostics {
        let mut first_line = None;
        for label in error.labels.iter() {
            let start_off = label.offset();
            let end_off = start_off.saturating_add(label.len());
            let start_line = line_index.position(start_off).line.saturating_add(1);
            let end_line = line_index
                .position(end_off)
                .line
                .saturating_add(1)
                .max(start_line);
            first_line.get_or_insert(start_line);
            raw_spans.push([start_line, end_line]);
        }
        diagnostics.push(octocode_engine::graph::GraphFactDiagnostic {
            code: octocode_engine::graph::GraphFactCode::ParseError,
            message: error.message.to_string(),
            line: first_line,
        });
    }
    raw_spans.sort_unstable();
    let mut merged: Vec<[u32; 2]> = Vec::new();
    for [start, end] in raw_spans {
        match merged.last_mut() {
            Some(last) if start <= last[1].saturating_add(1) => {
                last[1] = last[1].max(end);
            }
            _ => merged.push([start, end]),
        }
    }
    if merged.len() > MAX_ERROR_SPANS
        && let (Some(first), Some(last)) = (merged.first().copied(), merged.last().copied())
    {
        merged = vec![[first[0], last[1]]];
    }
    (merged, diagnostics)
}

#[cfg(test)]
pub(super) mod tests;
