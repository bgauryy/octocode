//! SQL DDL facts. Keep reads separate from executable call sites. Only
//! bind a literal relation in the same document to one unambiguous object.
use super::{GraphFactDeclaration, GraphFactEdge, positions::NodePositions, validity::byte_range};
use crate::signatures::{extractor, graph_facts_document, languages::FactProvider};
use octocode_engine::graph::{GraphFactsDocument, GraphParseAssessment};
use octocode_engine::text::analysis::{AnalysisOperation, Producer, SourceError, SourceTemplates};
use octocode_engine::types::GrammarFactCapabilities;
use std::collections::BTreeMap;
use tree_sitter::Node;

pub(in crate::signatures) const PROVIDER: FactProvider = FactProvider {
    id: "sql-ddl",
    version: "1",
    name: "SQL",
    extensions: &["sql"],
    capabilities: GrammarFactCapabilities {
        declarations: true,
        imports: false,
        exports: false,
        calls: false,
        heritage: false,
    },
    extract,
};

fn object(node: Node<'_>) -> Option<Node<'_>> {
    node.named_children(&mut node.walk())
        .find(|n| n.kind() == "object_reference")
}

// CTEs may shadow a table anywhere in a nested query. Until their scope
// is modeled, suppress links for the whole view containing a WITH clause.
fn relations(root: Node<'_>) -> Vec<Node<'_>> {
    let mut found = Vec::new();
    let mut cursor = root.walk();
    loop {
        let n = cursor.node();
        if n.kind() == "keyword_with" || extractor::is_stopped() {
            return Vec::new();
        }
        if n.kind() == "relation"
            && let Some(name) = object(n)
        {
            found.push(name);
        }
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return found;
            }
        }
    }
}

fn extract(
    source: &str,
    file: &str,
    op: AnalysisOperation,
) -> Result<Option<GraphFactsDocument>, SourceError> {
    let Ok(tree) = extractor::parse_until_stopped(
        source,
        &tree_sitter_sequel::LANGUAGE.into(),
        &extractor::is_stopped,
    ) else {
        return Ok(None);
    };
    let root = tree.root_node();
    if root.has_error() {
        return Ok(None);
    }
    let templates = SourceTemplates::new(source, Producer::new(PROVIDER.id, PROVIDER.version), op)?;
    let mut facts = graph_facts_document("sql".into(), file, templates);
    let positions = NodePositions::new(source);
    let mut objects = BTreeMap::new();
    let mut views = Vec::new();
    for statement in root
        .named_children(&mut root.walk())
        .filter(|n| n.kind() == "statement")
    {
        if extractor::is_stopped() {
            return Err(SourceError::Cancelled);
        }
        for ddl in statement.named_children(&mut statement.walk()) {
            let kind = match ddl.kind() {
                "create_table" => "table",
                "create_view" | "create_materialized_view" => "view",
                _ => continue,
            };
            let Some(token) = object(ddl) else {
                continue;
            };
            let Some(name) = source.get(token.byte_range()) else {
                continue;
            };
            let range = positions.range(ddl);
            let selection_range = positions.range(token);
            let line = selection_range.start.line + 1;
            let id = format!("{kind}:{name}:{}", token.start_byte());
            objects
                .entry(name)
                .and_modify(|item| *item = None)
                .or_insert_with(|| Some(id.clone()));
            if kind == "view" && op == AnalysisOperation::GraphFacts {
                views.push((id.clone(), ddl));
            }
            facts.declarations.push(GraphFactDeclaration {
                id,
                kind: kind.into(),
                name: name.into(),
                line,
                parse_assessment: GraphParseAssessment::parsed(range.clone()),
                range,
                selection_range,
                source_range: Some(byte_range(ddl)),
                selection_byte_range: Some(byte_range(token)),
                ..Default::default()
            });
        }
    }
    for (from, view) in views {
        for node in relations(view) {
            let Some(name) = source.get(node.byte_range()) else {
                continue;
            };
            let Some(Some(to)) = objects.get(name) else {
                continue;
            };
            if *to != from {
                facts.edges.push(GraphFactEdge {
                    id: format!("reads_from:{}", node.start_byte()),
                    from: from.clone(),
                    to: to.clone(),
                    relation: "reads_from".into(),
                    line: positions.range(node).start.line + 1,
                    source: "native-ast".into(),
                    resolution: "same-file".into(),
                });
            }
        }
    }
    Ok(Some(facts))
}
