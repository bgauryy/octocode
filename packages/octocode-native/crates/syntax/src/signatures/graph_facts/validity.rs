//! Recovery context for extracted occurrences, without guessing repaired names.

use crate::signatures::node_kinds::kind_of;
use octocode_engine::num::saturating_u32;
use tree_sitter::Node;

use crate::signatures::nodes::declaration_extent_from_parents;
use octocode_engine::graph::{GraphParseAssessment, GraphParseScope, ObservedSpan};

use super::positions::NodePositions;

#[cfg(feature = "tree-sitter-c-sharp")]
fn is_csharp(node: Node<'_>) -> bool {
    static LANGUAGE: std::sync::LazyLock<tree_sitter::Language> =
        std::sync::LazyLock::new(|| tree_sitter_c_sharp::LANGUAGE.into());
    *node.language() == *LANGUAGE
}

#[cfg(not(feature = "tree-sitter-c-sharp"))]
fn is_csharp(_: Node<'_>) -> bool {
    false
}

pub(super) fn byte_range(node: Node<'_>) -> ObservedSpan {
    ObservedSpan::root(
        saturating_u32(node.start_byte()),
        saturating_u32(node.end_byte()),
    )
}

/// A declaration's syntax extent widened to start at `header`, the first of
/// the annotations written before it, without trailing parser trivia.
pub(super) fn header_byte_range(node: Node<'_>, header: Option<usize>) -> ObservedSpan {
    ObservedSpan::root(
        saturating_u32(header.map_or(node.start_byte(), |at| at.min(node.start_byte()))),
        saturating_u32(super::positions::declaration_end_byte(node)),
    )
}

/// A clean child can belong to a recovered header. Inspect the carried
/// ancestor path up to a body boundary, excluding the document root so an
/// unrelated malformed sibling cannot taint a healthy declaration.
pub(super) fn assess<'t>(
    node: Node<'t>,
    ancestors: &[Node<'t>],
    positions: &NodePositions<'_>,
) -> GraphParseAssessment {
    let extent = declaration_extent_from_parents(node, ancestors.iter().rev().copied());
    if ancestors.first().is_some_and(|root| !root.has_error()) {
        return GraphParseAssessment::parsed(positions.range(extent));
    }
    if extent.has_error() || extent.is_error() || extent.is_missing() {
        return GraphParseAssessment::recovered(
            GraphParseScope::Declaration,
            positions.range(extent),
        );
    }
    let mut child = node;
    for (index, &parent) in ancestors.iter().enumerate().rev() {
        // Macro bodies can be walked from an interior node. Only a true
        // document root is excluded; inspect its parent once, not every hop.
        if index == 0 && parent.parent().is_none() {
            break;
        }
        if parent.is_error() || parent.is_missing() {
            return GraphParseAssessment::recovered(
                GraphParseScope::EnclosingDeclaration,
                positions.range(parent),
            );
        }
        // A C, C++ or CUDA block: tree-sitter parses before the
        // preprocessor, so a conditional branch it cannot place (`else`
        // followed by `#ifdef`) is an error in that one statement, and its
        // clean sibling statements keep their parse.
        if kind_of(parent) == "compound_statement" {
            break;
        }
        // C# has preprocessor branches at case labels which its grammar can
        // recover inside an otherwise valid body. The owner names its body,
        // but we encounter that container first: isolate clean siblings here.
        // Expression bodies are not sibling containers; missing body
        // delimiters still make the enclosing extent uncertain.
        if matches!(kind_of(parent), "block" | "declaration_list")
            && is_csharp(parent)
            && index
                .checked_sub(1)
                .and_then(|at| ancestors.get(at))
                .and_then(|owner| owner.child_by_field_name("body"))
                .is_some_and(|body| body.id() == parent.id())
            && !parent.child(0).is_some_and(|node| node.is_missing())
            && !parent
                .child(parent.child_count().saturating_sub(1))
                .is_some_and(|node| node.is_missing())
        {
            break;
        }
        if parent.child_by_field_name("body").is_some_and(|body| {
            body.start_byte() <= child.start_byte() && child.end_byte() <= body.end_byte()
        }) {
            break;
        }
        if parent.has_error() {
            return GraphParseAssessment::recovered(
                GraphParseScope::EnclosingDeclaration,
                positions.range(parent),
            );
        }
        child = parent;
    }
    GraphParseAssessment::parsed(positions.range(extent))
}
