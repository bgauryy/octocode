//! Generic tree-sitter graph facts.
//!
//! This is the language-neutral inventory lane used when the richer OXC JS/TS
//! graph extractor is not available. It deliberately emits syntax facts only:
//! declarations, imports, direct calls, containment, and language-public export
//! hints. LSP remains responsible for semantic identity and reference proof.

use octocode_engine::graph::{
    GraphFactCall, GraphFactCode, GraphFactDeclaration, GraphFactDiagnostic, GraphFactEdge,
    GraphFactExport, GraphFactImport, GraphFactRustModule,
};

use super::languages;
use octocode_engine::text::analysis::AdmittedSource;

mod arity;
#[cfg(test)]
mod arity_tests;
mod asm;
pub(super) mod c_family;
mod go;
mod heritage;
mod js_fallback;
mod modifiers;
mod python;
mod receiver;
mod rust;
mod rust_bodies;
mod rust_cfg;
mod rust_macro_args;
mod scala;
mod scripts;
#[cfg(feature = "tree-sitter-sql")]
pub(super) mod sql;

mod arguments;
mod collect;
mod declarations;
mod from_tree;
mod imports;
mod macro_bodies;
mod positions;
mod references;
mod reflection;
mod test_adapter;
mod validity;
mod walk;

use from_tree::facts_from_tree;
use imports::push_language_import;
use macro_bodies::MacroBody;
use positions::NodePositions;

/// The diagnostic of `code`, with the message this module states for it.
fn note(code: GraphFactCode) -> GraphFactDiagnostic {
    let message = match code {
        GraphFactCode::SyntaxOnly => {
            "tree-sitter graph facts are syntax-only; use LSP references/callHierarchy for semantic proof"
        }
        GraphFactCode::RecoveredParse => {
            "tree-sitter recovered from parse errors; graph facts may be partial"
        }
        GraphFactCode::ParseDeadline => "graph parsing was interrupted; facts are incomplete",
        GraphFactCode::TraversalDeadline => {
            "graph extraction exceeded its execution deadline; facts are incomplete"
        }
        GraphFactCode::RustMacroExpansion => {
            "unsupported Rust macro expansion: macro-generated imports are not linked"
        }
        GraphFactCode::RustModuleAttributes => {
            "unsupported Rust conditional or custom module attributes"
        }
        GraphFactCode::RustCrateAttributes => {
            "unsupported Rust inner conditional or custom crate attributes"
        }
        GraphFactCode::UnsupportedExportForwarding => {
            "export-forwarding clause observed; its member binding is not assessed"
        }
        // `js_oxc` states which CommonJS export write it could not order.
        GraphFactCode::UnsupportedCommonJsExports => {
            "CommonJS export shape is not provable; no CommonJS names are exported"
        }
        // `js_oxc` states its parser's own errors.
        GraphFactCode::ParseError => "the parser reported a syntax error",
        GraphFactCode::BuildExcluded => {
            "a `//go:build` constraint no build satisfies keeps this file out of its package: it links to nothing and nothing links to it"
        }
        GraphFactCode::ParserFallback => {
            "oxc did not read this file, so its facts come from the tree-sitter lane: module load is unknown unless a `type` token states it, and class fields and interface members are not declared"
        }
    };
    GraphFactDiagnostic {
        code,
        message: message.to_owned(),
        line: None,
    }
}

struct GraphAccumulator {
    file_path: String,
    ext: String,
    declarations: Vec<GraphFactDeclaration>,
    imports: Vec<GraphFactImport>,
    exports: Vec<GraphFactExport>,
    calls: Vec<GraphFactCall>,
    argument_sites: Vec<octocode_engine::graph::GraphFactArgumentSite>,
    call_adapter: Option<super::calls::CallAdapter>,
    visibility_adapter: super::visibility::VisibilityAdapter,
    export_forwarding_node: Option<&'static str>,
    /// A JS/TS file oxc did not read: [`js_fallback`] owns its module facts.
    js_fallback: bool,
    argument_adapter: Option<super::arguments::ArgumentAdapter>,
    argument_bindings: Option<super::arguments::binding::Bindings>,
    source_digest: String,
    source_templates: octocode_engine::text::analysis::SourceTemplates,
    edges: Vec<GraphFactEdge>,
    diagnostics: Vec<GraphFactDiagnostic>,
    modules: Vec<GraphFactRustModule>,
    /// Rust qualified paths outside call and `use` position.
    paths: Vec<octocode_engine::graph::GraphFactPath>,
    /// First line of each bare Rust type name written in type position.
    type_names: std::collections::BTreeMap<String, u32>,
    /// Line spans of items compiled only under test, outermost only.
    test_lines: Vec<[u32; 2]>,
    /// Start bytes of name tokens that are not value references: declaration
    /// names and the callee tokens of recorded calls (call edges).
    non_reference_tokens: std::collections::HashSet<usize>,
    /// Named namespace occurrences whose public scope is transparent to children.
    public_namespace_scopes: std::collections::HashSet<String>,
    /// Bodies of Rust item-level macro calls (`cfg_rt! { mod x; }`) and of
    /// admitted expression macros (`ready!(f(cx))`) with their enclosing
    /// module scope and declaration (an `impl` holding `cfg_io_util! { pub
    /// fn … }`), re-read after the main walk.
    macro_bodies: Vec<MacroBody>,
    /// Current nesting depth inside item-level macro body re-parses.
    macro_depth: usize,
    /// While an expression macro body is read: the macros that hold it,
    /// outermost first; stamped on its calls.
    macro_chain: Option<Vec<String>>,
    /// While such a body of a recovered declaration is read: that
    /// assessment, stamped on its calls and argument sites.
    macro_recovered: Option<octocode_engine::graph::GraphParseAssessment>,
    /// Start byte of the outer annotations written just before the node the
    /// walk is entering, keyed by that node's id (see `positions::leading_annotation_starts`).
    leading_start: Option<(usize, usize)>,
    /// Byte span of each entry of `declarations`, in the same order.
    declaration_spans: Vec<(usize, usize)>,
    /// Name tokens the main walk passed, for `count_name_references`;
    /// `None` outside that walk (macro bodies are not counted).
    name_tokens: Option<Vec<NameToken>>,
    /// Outline extraction: skip call facts, which an outline never reads and
    /// which are most of a large file's walk and facts.
    declarations_only: bool,
    /// When set, the walk enters only the nodes that spell this word.
    only_spelling: Option<crate::signatures::spelled::Spelled>,
    /// When set, the walk enters only the nodes touching these byte spans.
    only_spans: Option<walk::Spans>,
    /// Where the file writes an item word, `#` or `'`: built by the first
    /// outline walk of a Rust file and shared by its macro-body walks.
    item_marks: Option<std::sync::Arc<rust_bodies::ItemMarks>>,
    test_context: test_adapter::TestContext,
    /// Python: the file's names for `typing.TYPE_CHECKING`.
    typing: python::TypingBindings,
    /// C++ `namespace al = a::b;` seen so far: alias → what it names.
    namespace_aliases: std::collections::HashMap<String, String>,
    /// Python class members declared so far, by class declaration ID and
    /// name: a later declaration of the name declares nothing.
    class_members: std::collections::HashSet<(String, String)>,
    /// The instance attribute names each Python class's `__init__` declares,
    /// by class node ID: another method's assignment of one is no declaration.
    init_attributes: std::collections::HashMap<usize, std::collections::HashSet<String>>,
}

/// A token `count_name_references` reads: a name leaf, or (`format`) a Rust
/// string literal inside a macro token tree, whose inline captures name
/// bindings.
struct NameToken {
    start: usize,
    end: usize,
    format: bool,
}

impl GraphAccumulator {
    fn new(file_path: &str, ext: &str) -> Self {
        Self {
            file_path: file_path.to_owned(),
            ext: ext.to_owned(),
            declarations: Vec::new(),
            imports: Vec::new(),
            exports: Vec::new(),
            calls: Vec::new(),
            argument_sites: Vec::new(),
            call_adapter: None,
            visibility_adapter: super::visibility::VisibilityAdapter::TopLevel,
            export_forwarding_node: None,
            js_fallback: false,
            argument_adapter: None,
            argument_bindings: None,
            source_digest: String::new(),
            source_templates: Default::default(),
            edges: Vec::new(),
            modules: Vec::new(),
            paths: Vec::new(),
            type_names: std::collections::BTreeMap::new(),
            test_lines: Vec::new(),
            non_reference_tokens: std::collections::HashSet::new(),
            public_namespace_scopes: std::collections::HashSet::new(),
            macro_bodies: Vec::new(),
            macro_depth: 0,
            namespace_aliases: std::collections::HashMap::new(),
            class_members: std::collections::HashSet::new(),
            init_attributes: std::collections::HashMap::new(),
            macro_chain: None,
            macro_recovered: None,
            leading_start: None,
            declaration_spans: Vec::new(),
            name_tokens: None,
            declarations_only: false,
            only_spelling: None,
            only_spans: None,
            item_marks: None,
            test_context: test_adapter::TestContext::default(),
            typing: python::TypingBindings::default(),
            diagnostics: vec![note(GraphFactCode::SyntaxOnly)],
        }
    }
}

pub(crate) use from_tree::named_heritage_from_tree;
pub use from_tree::{NamedSites, declarations_on_lines, named_sites_from_tree};

pub(crate) use js_fallback::OxcFallbackReason;

#[cfg(test)]
pub(crate) fn extract_graph_facts_with_metadata_with_extension(
    source: &AdmittedSource<'_>,
    file_path: &str,
    extension: &str,
) -> Option<super::GraphFactsExtraction> {
    extract_graph_facts_with_metadata_with_cache(
        source,
        file_path,
        extension,
        OxcFallbackReason::Unknown,
        crate::grammar::hot_trees::TreeCacheMode::Populate,
    )
}

pub(crate) fn extract_graph_facts_with_metadata_with_cache(
    source: &AdmittedSource<'_>,
    file_path: &str,
    extension: &str,
    oxc_reason: OxcFallbackReason,
    cache_mode: crate::grammar::hot_trees::TreeCacheMode,
) -> Option<super::GraphFactsExtraction> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        extract_facts_before_with_cache(
            source,
            file_path,
            extension,
            super::extractor::whole_file_deadline(),
            false,
            oxc_reason,
            cache_mode,
        )
    }))
    .unwrap_or(None)
}

#[cfg(test)]
fn extract_graph_facts_with_metadata_before(
    source: &AdmittedSource<'_>,
    file_path: &str,
    extension: &str,
    deadline: std::time::Instant,
) -> Option<super::GraphFactsExtraction> {
    extract_facts_before(source, file_path, extension, deadline, false)
}

/// The facts of `source` parsed with `extension`'s grammar before
/// `deadline`, named by the source's digest.
#[cfg(test)]
pub(super) fn extract_facts_before(
    source: &AdmittedSource<'_>,
    file_path: &str,
    extension: &str,
    deadline: std::time::Instant,
    declarations_only: bool,
) -> Option<super::GraphFactsExtraction> {
    extract_facts_before_with_oxc_reason(
        source,
        file_path,
        extension,
        deadline,
        declarations_only,
        OxcFallbackReason::Unknown,
    )
}

/// Extract Tree-sitter graph facts before `deadline`, carrying any prior Oxc failure reason.
pub(super) fn extract_facts_before_with_oxc_reason(
    source: &AdmittedSource<'_>,
    file_path: &str,
    extension: &str,
    deadline: std::time::Instant,
    declarations_only: bool,
    oxc_reason: OxcFallbackReason,
) -> Option<super::GraphFactsExtraction> {
    extract_facts_before_with_cache(
        source,
        file_path,
        extension,
        deadline,
        declarations_only,
        oxc_reason,
        crate::grammar::hot_trees::TreeCacheMode::Populate,
    )
}

/// Extract Tree-sitter graph facts before `deadline` with explicit
/// [`crate::grammar::hot_trees::TreeCacheMode`].
pub(super) fn extract_facts_before_with_cache(
    source: &AdmittedSource<'_>,
    file_path: &str,
    extension: &str,
    deadline: std::time::Instant,
    declarations_only: bool,
    oxc_reason: OxcFallbackReason,
    cache_mode: crate::grammar::hot_trees::TreeCacheMode,
) -> Option<super::GraphFactsExtraction> {
    let entry = languages::find_entry(extension)?.admitted(if declarations_only {
        octocode_engine::text::analysis::AnalysisOperation::Declarations
    } else {
        octocode_engine::text::analysis::AnalysisOperation::GraphFacts
    })?;
    let parsed = octocode_engine::contain::within(octocode_engine::contain::Phase::Parse, || {
        parse_facts_tree(
            source.text(),
            Some(source.text_digest()),
            &entry.language,
            extension,
            deadline,
            cache_mode,
        )
    });
    facts_from_tree(
        source,
        file_path,
        extension,
        deadline,
        declarations_only,
        parsed.as_ref(),
        oxc_reason,
    )
}

fn parse_facts_tree(
    text: &str,
    known_digest: Option<&str>,
    language: &tree_sitter::Language,
    extension: &str,
    deadline: std::time::Instant,
    cache_mode: crate::grammar::hot_trees::TreeCacheMode,
) -> Result<tree_sitter::Tree, super::extractor::ParseFailure> {
    let raw_digest = (cache_mode != crate::grammar::hot_trees::TreeCacheMode::Bypass)
        .then(|| known_digest.and_then(crate::grammar::hot_trees::decode_digest_hex))
        .flatten();
    let tree = crate::grammar::hot_trees::parse_tree_cached_with(
        text,
        raw_digest,
        None,
        language,
        Some(deadline),
        &|| false,
        cache_mode,
    )?;
    if extension == "java"
        && let Some(masked) = arity::annotated_spread_source(&tree, text)
    {
        return crate::grammar::hot_trees::parse_tree_cached_with(
            &masked,
            None,
            None,
            language,
            Some(deadline),
            &|| false,
            cache_mode,
        );
    }
    Ok(tree)
}

pub fn graph_fact_extensions() -> Vec<String> {
    let mut exts = languages::RegistryView::installed()
        .extensions(octocode_engine::text::analysis::AnalysisOperation::GraphFacts);
    exts.sort();
    exts.dedup();
    exts
}

/// Whether the heritage clauses of the grammar `extension` names can name a
/// supertype (`extends` / `implements`); Go's only record `embeds`.
pub(crate) fn names_supertypes(extension: &str) -> bool {
    heritage::Clauses::of(canonical_extension(extension)).names_supertypes()
}

/// The first extension of the language `ext` belongs to (`pyi` → `py`).
fn canonical_extension(ext: &str) -> &str {
    languages::find_entry(ext).map_or(ext, |entry| entry.extensions[0])
}

#[cfg(test)]
mod tests;
