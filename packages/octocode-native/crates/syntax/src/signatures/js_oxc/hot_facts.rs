//! Bounded cross-call memo of derived, arena-free Oxc semantic facts for
//! hot JS/TS files (`reference_sites` and `local_binding_scope`).
//!
//! Analogous to `HOT_TREES` in `structural/octo/matching.rs`: draws on
//! [`octocode_engine::memory::MEMORY`], respects the same 512 KiB source-byte
//! cap and `MEMORY.limit() / 8` per-entry ceiling, and releases automatically
//! under memory pressure or idle eviction. No Oxc arena reference escapes.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use oxc_ast::AstKind;
use oxc_ast::ast::BindingPattern;
use oxc_semantic::{NodeId, ScopeFlags, ScopeId, Scoping, Semantic, SemanticBuilder, SymbolId};
use oxc_span::{GetSpan, Span};

use crate::signatures::js_oxc_references::is_call_site;
use crate::signatures::js_oxc_shared::SpanPositions;
use octocode_engine::graph::{GraphPosition, GraphRange};
use octocode_engine::symbol_kind;
use octocode_engine::text::JS_TS_EXTENSIONS;

use super::DocumentSymbol;
use super::call_sites::EnclosingCallable;
use super::dialect::{
    dialect_extension, on_oxc_worker, source_type_for, source_type_key, with_js_program,
};
use super::walk::{collect_callback_calls, collect_member_functions, collect_program};

/// Upper source-byte ceiling for cross-query [`HOT_OXC_FACTS`] retention (`512 KiB`).
const HOT_OXC_SOURCE_BYTE_CAP: usize = 512 * 1024;

/// The kinds of outline symbols that own call sites.
const CALLABLE_KINDS: [u8; 3] = [
    symbol_kind::METHOD,
    symbol_kind::CONSTRUCTOR,
    symbol_kind::FUNCTION,
];

type HotOxcKey = ([u8; 32], usize, u8);

/// Compact outline node holding only what [`EnclosingCallable`] lookup reads.
#[derive(Clone, Debug)]
struct OutlineNode {
    name: String,
    kind: u8,
    range: GraphRange,
    selection_range: GraphRange,
    children: Vec<Self>,
}

impl OutlineNode {
    fn from_symbol(symbol: DocumentSymbol) -> Self {
        Self {
            name: symbol.name,
            kind: symbol.kind,
            range: symbol.range,
            selection_range: symbol.selection_range,
            children: symbol.children.into_iter().map(Self::from_symbol).collect(),
        }
    }
}

/// Pre-classified flags for all name nodes starting at one byte offset.
#[derive(Clone, Copy, Debug)]
pub(super) struct SiteFlags {
    pub is_call: bool,
    pub is_import: bool,
    pub binding: Option<u32>,
}

/// One resolved local binding occurrence (declaration or reference) and its scope span.
#[derive(Clone, Debug)]
struct LocalBindingSpan {
    start: u32,
    end: u32,
    name: String,
    scope_start: usize,
    scope_end: usize,
}

/// Owned, arena-free semantic facts derived from a single Oxc parse + `SemanticBuilder`.
#[derive(Clone, Debug)]
pub(super) struct HotOxcSemanticFacts {
    outline: Vec<OutlineNode>,
    sites: HashMap<u32, SiteFlags>,
    /// `None` when the parse had syntax diagnostics or dynamic scope (`with`/`eval`).
    local_bindings: Option<Vec<LocalBindingSpan>>,
}

impl HotOxcSemanticFacts {
    pub(super) fn site_at(&self, byte_offset: u32) -> Option<SiteFlags> {
        self.sites.get(&byte_offset).copied()
    }

    pub(super) fn enclosing(&self, at: &GraphPosition) -> Option<EnclosingCallable> {
        let mut best: Option<&OutlineNode> = None;
        let mut level = self.outline.as_slice();
        while let Some(symbol) = level
            .iter()
            .filter(|symbol| symbol.range.start <= *at && *at <= symbol.range.end)
            .max_by(|a, b| a.range.start.cmp(&b.range.start))
        {
            if CALLABLE_KINDS.contains(&symbol.kind) {
                best = Some(symbol);
            }
            level = &symbol.children;
        }
        best.map(|symbol| EnclosingCallable {
            name: symbol.name.clone(),
            kind: symbol.kind,
            range: symbol.range.clone(),
            selection_range: symbol.selection_range.clone(),
        })
    }

    pub(super) fn local_binding_scope(&self, name: &str, at: u32) -> Option<Range<usize>> {
        let entries = self.local_bindings.as_deref()?;
        // Entries are sorted by `start` ascending. Any span containing `at` has `start <= at`.
        let upper = entries.partition_point(|entry| entry.start <= at);
        for entry in entries[..upper].iter().rev() {
            if entry.end > at && entry.name == name {
                return Some(entry.scope_start..entry.scope_end);
            }
            if entry.end <= at && entry.start < at {
                // Identifiers are non-overlapping; once we pass spans before `at`
                // we can stop scanning.
                break;
            }
        }
        None
    }
}

static HOT_OXC_FACTS: octocode_io::memo::Memo<HotOxcKey, Arc<HotOxcSemanticFacts>> =
    octocode_io::memo::Memo::with_cost_tier(
        &octocode_engine::memory::MEMORY,
        octocode_io::memo::CostTier::Expensive,
    )
    .reusable();

/// Returns cached or freshly computed Oxc semantic facts for `content` at `file_path`.
/// Cache hits return immediately without hopping to the deep-stack pool or copying `content`.
pub(super) fn semantic_facts(content: &str, file_path: &str) -> Option<Arc<HotOxcSemanticFacts>> {
    let ext = dialect_extension(file_path, None);
    if !JS_TS_EXTENSIONS.contains(&ext.as_str()) {
        return None;
    }
    let bytes = content.as_bytes();
    let cache_key = if bytes.len() <= HOT_OXC_SOURCE_BYTE_CAP {
        let st_key = source_type_key(source_type_for(&ext, file_path, content));
        let key = (
            octocode_engine::digest::sha256_digest(bytes),
            bytes.len(),
            st_key,
        );
        if let Some(hit) = HOT_OXC_FACTS.get(&key) {
            return Some(Arc::clone(&hit.value));
        }
        Some(key)
    } else {
        None
    };

    let facts = on_oxc_worker(content, file_path, None, move |content, file_path| {
        with_js_program::<false, _>(content, file_path, None, |_, parser_ret| {
            Some(Arc::new(build_semantic_facts(content, &parser_ret)))
        })
    })?;

    if let Some(key) = cache_key {
        let cost = estimate_cost(bytes.len(), &facts);
        if cost <= octocode_engine::memory::MEMORY.limit() / 8 {
            HOT_OXC_FACTS.insert(key, Arc::clone(&facts), cost.max(64), None);
        }
    }
    Some(facts)
}

fn estimate_cost(source_bytes: usize, facts: &HotOxcSemanticFacts) -> usize {
    let sites_bytes = facts
        .sites
        .len()
        .saturating_mul(std::mem::size_of::<(u32, SiteFlags)>() * 2);
    let bindings_bytes = facts.local_bindings.as_ref().map_or(0, |v| {
        v.len()
            .saturating_mul(std::mem::size_of::<LocalBindingSpan>() + 16)
    });
    source_bytes
        .saturating_add(sites_bytes)
        .saturating_add(bindings_bytes)
        .max(256)
}

#[derive(Clone, Copy)]
enum BindingAccum {
    None,
    One(u32),
    Conflict,
}

#[derive(Clone, Copy)]
struct SiteAccum {
    is_call: bool,
    is_import: bool,
    binding: BindingAccum,
}

fn build_semantic_facts(
    content: &str,
    parser_ret: &oxc_parser::ParserReturn<'_>,
) -> HotOxcSemanticFacts {
    let positions = SpanPositions::new(content);
    let mut raw_outline = Vec::new();
    collect_program(&parser_ret.program, &positions, &mut raw_outline);
    collect_member_functions(&parser_ret.program.body, &positions, &mut raw_outline);
    collect_callback_calls(&parser_ret.program.body, &positions, &mut raw_outline);
    let outline = raw_outline
        .into_iter()
        .map(OutlineNode::from_symbol)
        .collect();

    let semantic = SemanticBuilder::new()
        .with_build_nodes(true)
        .build(&parser_ret.program)
        .semantic;
    let nodes = semantic.nodes();
    let scoping = semantic.scoping();

    let mut sites_accum: HashMap<u32, SiteAccum> = HashMap::new();
    let mut shorthand_spans: HashSet<Span> = HashSet::new();

    for node in nodes.iter() {
        let span = node.kind().span();
        if let AstKind::BindingProperty(property) = node.kind()
            && property.shorthand
        {
            let bound = match &property.value {
                BindingPattern::BindingIdentifier(binding) => Some(binding.span),
                BindingPattern::AssignmentPattern(assignment) => match &assignment.left {
                    BindingPattern::BindingIdentifier(binding) => Some(binding.span),
                    _ => None,
                },
                _ => None,
            };
            if let Some(bound_span) = bound {
                shorthand_spans.insert(bound_span);
            }
            continue;
        }
        let starts: &[u32] = match node.kind() {
            AstKind::IdentifierReference(_)
            | AstKind::IdentifierName(_)
            | AstKind::BindingIdentifier(_)
            | AstKind::LabelIdentifier(_)
            | AstKind::JSXIdentifier(_) => &[span.start],
            AstKind::PrivateIdentifier(_) | AstKind::StringLiteral(_) => {
                &[span.start, span.start + 1]
            }
            _ => continue,
        };
        let id = node.id();
        let call = is_call_site(nodes, id);
        let import = is_import_site(nodes, id);
        let binding_step = node_binding(nodes, scoping, id);

        for &start in starts {
            let entry = sites_accum.entry(start).or_insert(SiteAccum {
                is_call: false,
                is_import: false,
                binding: BindingAccum::None,
            });
            entry.is_call |= call;
            entry.is_import |= import;
            entry.binding = merge_binding(entry.binding, binding_step);
        }
    }

    let sites = sites_accum
        .into_iter()
        .map(|(offset, acc)| {
            let binding = match acc.binding {
                BindingAccum::One(sym) => Some(sym),
                BindingAccum::None | BindingAccum::Conflict => None,
            };
            (
                offset,
                SiteFlags {
                    is_call: acc.is_call,
                    is_import: acc.is_import,
                    binding,
                },
            )
        })
        .collect();

    let local_bindings = if parser_ret.diagnostics.is_empty()
        && !super::super::js_oxc_arguments::dynamic_scope(&semantic)
    {
        Some(build_local_bindings(&semantic, &shorthand_spans))
    } else {
        None
    };

    HotOxcSemanticFacts {
        outline,
        sites,
        local_bindings,
    }
}

#[derive(Clone, Copy)]
enum NodeBinding {
    None,
    One(u32),
    ForceConflict,
}

fn node_binding(nodes: &oxc_semantic::AstNodes<'_>, scoping: &Scoping, id: NodeId) -> NodeBinding {
    let symbol = match nodes.kind(id) {
        AstKind::IdentifierReference(reference) => {
            if matches!(nodes.parent_kind(id), AstKind::ObjectProperty(property) if property.shorthand)
            {
                return NodeBinding::ForceConflict;
            }
            reference
                .reference_id
                .get()
                .and_then(|reference| scoping.get_reference(reference).symbol_id())
        }
        AstKind::BindingIdentifier(binding) => binding.symbol_id.get(),
        _ => None,
    };
    match symbol.and_then(|sym| u32::try_from(sym.index()).ok()) {
        Some(sym) => NodeBinding::One(sym),
        None => NodeBinding::None,
    }
}

fn merge_binding(current: BindingAccum, step: NodeBinding) -> BindingAccum {
    match (current, step) {
        (BindingAccum::Conflict, _) | (_, NodeBinding::ForceConflict) => BindingAccum::Conflict,
        (acc, NodeBinding::None) => acc,
        (BindingAccum::None, NodeBinding::One(sym)) => BindingAccum::One(sym),
        (BindingAccum::One(prev), NodeBinding::One(sym)) if prev == sym => BindingAccum::One(prev),
        (BindingAccum::One(_), NodeBinding::One(_)) => BindingAccum::Conflict,
    }
}

fn is_import_site(nodes: &oxc_semantic::AstNodes<'_>, id: NodeId) -> bool {
    nodes.ancestor_kinds(id).any(|kind| {
        matches!(
            kind,
            AstKind::ImportDeclaration(_)
                | AstKind::ExportFromDeclaration(_)
                | AstKind::ExportAllDeclaration(_)
                | AstKind::TSImportEqualsDeclaration(_)
        )
    })
}

fn build_local_bindings(
    semantic: &Semantic<'_>,
    shorthand_spans: &HashSet<Span>,
) -> Vec<LocalBindingSpan> {
    let scoping = semantic.scoping();
    let mut scope_cache: HashMap<SymbolId, Option<Span>> = HashMap::new();
    let mut entries = Vec::new();

    for node in semantic.nodes().iter() {
        let (name, symbol) = match node.kind() {
            AstKind::BindingIdentifier(binding) => (binding.name.as_str(), binding.symbol_id.get()),
            AstKind::IdentifierReference(reference) => (
                reference.name.as_str(),
                reference
                    .reference_id
                    .get()
                    .and_then(|id| scoping.get_reference(id).symbol_id()),
            ),
            _ => continue,
        };
        let Some(symbol) = symbol else { continue };
        let scope = *scope_cache
            .entry(symbol)
            .or_insert_with(|| local_scope(semantic, symbol, shorthand_spans));
        if let Some(scope_span) = scope {
            let span = node.kind().span();
            entries.push(LocalBindingSpan {
                start: span.start,
                end: span.end,
                name: name.to_owned(),
                scope_start: scope_span.start as usize,
                scope_end: scope_span.end as usize,
            });
        }
    }
    entries.sort_unstable_by_key(|entry| (entry.start, entry.end));
    entries
}

fn local_scope(
    semantic: &Semantic<'_>,
    symbol: SymbolId,
    shorthand_spans: &HashSet<Span>,
) -> Option<Span> {
    let scoping = semantic.scoping();
    if scoping.symbol_flags(symbol).is_enum_member()
        || shorthand_spans.contains(&scoping.symbol_span(symbol))
    {
        return None;
    }
    let own = scoping.symbol_scope_id(symbol);
    if own == scoping.root_scope_id() {
        return None;
    }
    let mut boundary = None;
    for scope in scoping.scope_ancestors(own) {
        let flags = scoping.scope_flags(scope);
        if flags.is_ts_module_block() {
            return None;
        }
        if flags.is_function() || flags.contains(ScopeFlags::ClassStaticBlock) {
            boundary = Some(scope);
            break;
        }
    }
    let scope = boundary.unwrap_or(own);
    Some(node_span(semantic, scoping, scope))
}

fn node_span(semantic: &Semantic<'_>, scoping: &Scoping, scope: ScopeId) -> Span {
    semantic.nodes().kind(scoping.get_node_id(scope)).span()
}
