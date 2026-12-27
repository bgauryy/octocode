//! Bounded, paginated tree-sitter syntax-tree inspection.
//!
//! This is deliberately a view over the structural parser's existing grammar
//! registry. It does not retain a parser or source snapshot between pages; the
//! caller supplies the same content and asks for the next preorder offset.

use octocode_engine::num::saturating_u32;
use std::time::Instant;

use tree_sitter::Node;

use crate::signatures::extractor::whole_file_deadline;
use octocode_engine::text::LineIndex;
use octocode_engine::text::extension_of;

use super::types::StructuralDiagnostic;
use crate::signatures::languages;

mod line_root;

use line_root::{LineRoot, line_node};

const DEFAULT_NODE_LIMIT: usize = 1_000;
const MAX_NODE_LIMIT: usize = 100_000;

#[derive(Clone, Debug, Default)]
pub struct SyntaxTreeInspectOptions {
    pub named_only: Option<bool>,
    pub node_offset: Option<u32>,
    pub node_limit: Option<u32>,
    /// 1-based line: the walk starts at the smallest node (named, with
    /// `named_only`) covering that line's text instead of the file root.
    pub line: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct SyntaxTreeNode {
    pub id: u32,
    pub parent_id: Option<u32>,
    pub kind: String,
    /// The grammar field this node fills in its parent (`name`, `body`), the
    /// name a rule's `field` matches; `None` for the walk's root and for a
    /// child no field names.
    pub field: Option<String>,
    pub named: bool,
    pub start_line: u32,
    pub start_column: u32,
    pub end_line: u32,
    pub end_column: u32,
    pub source_span: octocode_engine::text::analysis::ObservedSpan,
}

#[derive(Clone)]
pub struct SyntaxTreeInspectResult {
    pub nodes: Vec<SyntaxTreeNode>,
    pub source_templates: octocode_engine::text::analysis::SourceTemplates,
    pub total_nodes: u32,
    pub next_offset: Option<u32>,
    pub status: String,
    pub diagnostics: Vec<StructuralDiagnostic>,
}

struct Pending<'tree> {
    node: Node<'tree>,
    field: Option<&'tree str>,
    included_parent: Option<u32>,
}

fn diagnostic(
    code: &str,
    severity: &str,
    stage: &str,
    message: impl Into<String>,
    path: &str,
) -> StructuralDiagnostic {
    StructuralDiagnostic::new(code, severity, stage, message).with_path(path)
}

/// A failed inspection: no nodes, one error diagnostic.
fn failed(
    code: &str,
    stage: &str,
    message: impl Into<String>,
    path: &str,
) -> SyntaxTreeInspectResult {
    SyntaxTreeInspectResult {
        nodes: Vec::new(),
        source_templates: Default::default(),
        total_nodes: 0,
        next_offset: None,
        status: "error".to_owned(),
        diagnostics: vec![diagnostic(code, "error", stage, message, path)],
    }
}

/// The node the walk starts at: the file root, or the node covering the
/// requested 1-based `line` with the note a blank line earns. A line past
/// the end of the file fails the inspection.
fn walk_root<'tree>(
    tree: &'tree tree_sitter::Tree,
    content: &str,
    line: Option<u32>,
    named_only: bool,
    file_path: &str,
) -> Result<(Node<'tree>, Option<StructuralDiagnostic>), Box<SyntaxTreeInspectResult>> {
    let Some(line) = line else {
        return Ok((tree.root_node(), None));
    };
    match line_node(tree.root_node(), content, line, named_only) {
        Some(LineRoot::Covering(node)) => Ok((node, None)),
        Some(LineRoot::Blank { node, note }) => Ok((
            node,
            Some(diagnostic(
                "syntaxTree.options.lineBlank",
                "warning",
                "options",
                note,
                file_path,
            )),
        )),
        None => Err(Box::new(failed(
            "syntaxTree.options.lineOutOfRange",
            "options",
            format!("line {line} is past the end of the file"),
            file_path,
        ))),
    }
}

/// The page row of `node`: its `(id, parent id)`, the grammar `field` it
/// fills, its kind and its span (1-based lines, UTF-16 columns, bytes).
fn page_node(
    node: Node<'_>,
    field: Option<&str>,
    (id, parent_id): (u32, Option<u32>),
    content: &str,
    line_index: &LineIndex,
) -> SyntaxTreeNode {
    let start = line_index.byte_to_position(content, saturating_u32(node.start_byte()));
    let end = line_index.byte_to_position(content, saturating_u32(node.end_byte()));
    SyntaxTreeNode {
        id,
        parent_id,
        kind: node.kind().to_owned(),
        field: field.map(str::to_owned),
        named: node.is_named(),
        start_line: start.0 + 1,
        start_column: start.1,
        end_line: end.0 + 1,
        end_column: end.1,
        source_span: octocode_engine::text::analysis::ObservedSpan::root(
            saturating_u32(node.start_byte()),
            saturating_u32(node.end_byte()),
        ),
    }
}

/// Inspect a bounded preorder view of the syntax tree, parsed with the
/// grammar of `extension` (default: the path's own). IDs are assigned only to
/// emitted nodes, so `named_only` pages remain contiguous and parent IDs
/// always point to the nearest emitted ancestor.
pub fn inspect_with_extension(
    content: &str,
    file_path: &str,
    extension: Option<&str>,
    options: Option<SyntaxTreeInspectOptions>,
) -> SyntaxTreeInspectResult {
    let options = options.unwrap_or_default();
    let named_only = options.named_only.unwrap_or(false);
    let offset = options.node_offset.unwrap_or(0) as usize;
    let requested_limit = options
        .node_limit
        .map_or(DEFAULT_NODE_LIMIT, |limit| limit as usize);
    if requested_limit == 0 {
        return failed(
            "syntaxTree.options.invalidLimit",
            "options",
            "nodeLimit must be greater than zero",
            file_path,
        );
    }
    let limit = requested_limit.min(MAX_NODE_LIMIT);
    let ext = extension.map_or_else(
        || {
            let path_ext = extension_of(file_path, true, "txt");
            crate::grammar::grammar_extension(content, &path_ext).to_owned()
        },
        str::to_owned,
    );

    let Some(entry) = languages::find_entry(&ext).filter(|entry| {
        entry.admits(octocode_engine::text::analysis::AnalysisOperation::SyntaxTree)
    }) else {
        return failed(
            "syntaxTree.language.unsupported",
            "parse",
            format!("No registered tree-sitter grammar for .{ext} files"),
            file_path,
        );
    };

    let deadline = whole_file_deadline();
    let tree = match crate::grammar::hot_trees::parse_tree_cached(
        content,
        None,
        &entry.language,
        Some(deadline),
        &|| false,
    ) {
        Ok(tree) => tree,
        Err(crate::signatures::extractor::ParseFailure::Language(message)) => {
            return failed("structural.parse.failed", "parse", message, file_path);
        }
        Err(crate::signatures::extractor::ParseFailure::Interrupted) => {
            return failed(
                crate::structural::octo::PARSE_INTERRUPTED,
                "parse",
                "Structural parsing exceeded its execution deadline",
                file_path,
            );
        }
        Err(crate::signatures::extractor::ParseFailure::Unbounded) => {
            return failed(
                "structural.parse.failed",
                "parse",
                "The grammar's error recovery stopped being linear in this file, so it was not parsed",
                file_path,
            );
        }
    };

    let line_index = LineIndex::tree_sitter(content);
    let (root, line_note) = match walk_root(&tree, content, options.line, named_only, file_path) {
        Ok(root) => root,
        Err(failure) => return *failure,
    };
    let mut pending = vec![Pending {
        node: root,
        field: None,
        included_parent: None,
    }];
    // Only the requested window is materialized; every included node still gets
    // its preorder id so ids, parents and `total_nodes` are page-independent.
    let window_start = offset;
    let window_end = offset.saturating_add(limit);
    let mut page_nodes = Vec::with_capacity(limit.min(1_000));
    let mut next_id: usize = 0;
    let mut cursor = tree.walk();
    let mut children = Vec::new();
    let mut status = if tree.root_node().has_error() {
        "partial".to_owned()
    } else {
        "ok".to_owned()
    };
    let mut diagnostics = if tree.root_node().has_error() {
        vec![diagnostic(
            "syntaxTree.parse.recovered",
            "warning",
            "parse",
            "Tree-sitter recovered from one or more syntax errors",
            file_path,
        )]
    } else {
        Vec::new()
    };
    diagnostics.extend(line_note);

    while let Some(Pending {
        node,
        field,
        included_parent,
    }) = pending.pop()
    {
        if crate::signatures::extractor::is_stopped() || Instant::now() >= deadline {
            status = "partial".to_owned();
            diagnostics.push(diagnostic(
                "syntaxTree.budget.deadline",
                "warning",
                "walk",
                "Syntax-tree traversal exceeded its execution deadline",
                file_path,
            ));
            break;
        }
        let included = !named_only || node.is_named();
        let next_parent = if included {
            let id = saturating_u32(next_id);
            if (window_start..window_end).contains(&next_id) {
                page_nodes.push(page_node(
                    node,
                    field,
                    (id, included_parent),
                    content,
                    &line_index,
                ));
            }
            next_id += 1;
            Some(id)
        } else {
            included_parent
        };

        // Push children in reverse source order so the stack visits preorder.
        // One reused cursor: `node.child(i)` scans siblings linearly (O(k²));
        // the cursor also names each child's field.
        children.clear();
        cursor.reset(node);
        if cursor.goto_first_child() {
            loop {
                children.push((cursor.node(), cursor.field_name()));
                if !cursor.goto_next_sibling() {
                    break;
                }
            }
        }
        pending.extend(children.drain(..).rev().map(|(child, field)| Pending {
            node: child,
            field,
            included_parent: next_parent,
        }));
    }

    let total_nodes = saturating_u32(next_id);
    let end = window_end.min(next_id);
    // Every numbered node pages, whether the walk finished, recovered from
    // syntax errors, or stopped at its deadline; only nodes past a deadline
    // stop are unknown.
    let next_offset = (end < next_id).then_some(saturating_u32(end));
    SyntaxTreeInspectResult {
        source_templates: source_templates(content, entry.name),
        nodes: page_nodes,
        total_nodes,
        next_offset,
        status,
        diagnostics,
    }
}

#[expect(
    clippy::expect_used,
    reason = "source templates address u32 offsets; tree-sitter positions are u32, so a parsed input fits them"
)]
fn source_templates(content: &str, name: &str) -> octocode_engine::text::analysis::SourceTemplates {
    octocode_engine::text::analysis::SourceTemplates::new(
        content,
        octocode_engine::text::analysis::Producer::new(format!("tree-sitter-syntax:{name}"), "1"),
        octocode_engine::text::analysis::AnalysisOperation::SyntaxTree,
    )
    .expect("syntax source has passed the parser size limit")
}

#[cfg(test)]
mod tests;

impl std::ops::Deref for SyntaxTreeNode {
    type Target = octocode_engine::text::analysis::ObservedSpan;
    fn deref(&self) -> &Self::Target {
        &self.source_span
    }
}
