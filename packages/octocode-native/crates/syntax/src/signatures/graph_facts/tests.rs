use super::references::inline_format_captures;
use super::*;
use octocode_engine::graph::GraphFactsDocument;
use octocode_engine::text::analysis::AdmittedSource;
use octocode_engine::text::extension_of;
use serde_json::Value;

pub(super) fn extract_graph_facts(content: &str, file_path: &str) -> Option<String> {
    extract_graph_facts_with_metadata(content, file_path)
        .and_then(|extraction| serde_json::to_string(&extraction.facts).ok())
}

fn extract_graph_facts_with_metadata(
    content: &str,
    file_path: &str,
) -> Option<crate::signatures::GraphFactsExtraction> {
    let extension = extension_of(file_path, true, "txt");
    extract_graph_facts_with_metadata_with_extension(
        &AdmittedSource::from_text(content),
        file_path,
        &extension,
    )
}

fn extract_graph_facts_before(
    content: &str,
    file_path: &str,
    deadline: std::time::Instant,
) -> Option<String> {
    let extension = extension_of(file_path, true, "txt");
    extract_graph_facts_with_metadata_before(
        &AdmittedSource::from_text(content),
        file_path,
        &extension,
        deadline,
    )
    .and_then(|extraction| serde_json::to_string(&extraction.facts).ok())
}

/// Reference count of the first declaration named `name`.
fn reference_count(source: &str, path: &str, name: &str) -> u32 {
    let extraction = extract_graph_facts_with_metadata(source, path).expect("graph facts");
    let id = &extraction
        .facts
        .declarations
        .iter()
        .find(|declaration| declaration.name == name)
        .unwrap_or_else(|| panic!("declaration {name}"))
        .id;
    extraction
        .reference_counts
        .iter()
        .find(|count| &count.declaration_id == id)
        .expect("counted")
        .count
}

fn facts(src: &str, path: &str) -> Value {
    let raw = extract_graph_facts(src, path).expect("graph facts expected");
    serde_json::from_str(&raw).expect("valid graph json")
}

#[test]
fn java_arity_counts_syntax_children_not_commas_in_types_or_expressions() {
    let parsed = facts(
        r#"class Use {
      void accept(Use this, java.util.Map<String, Integer> value, String... rest) {}
      void run() { accept(java.util.Map.of("a,b", 1), /* comment, */ "x,y"); }
    }"#,
        "Use.java",
    );
    let accept = parsed["declarations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["name"] == "accept")
        .unwrap();
    assert_eq!(
        accept["arity"],
        serde_json::json!({"required": 1, "variadic": true})
    );
    let call = parsed["calls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["callee"] == "accept")
        .unwrap();
    assert_eq!(call["argumentCount"], 2);
    let other = facts("function f(a, b) { f(a); }", "use.js");
    assert!(
        other["declarations"]
            .as_array()
            .unwrap()
            .iter()
            .all(|d| d.get("arity").is_none())
    );
    assert!(
        other["calls"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c.get("argumentCount").is_none())
    );
}

/// Facts under a wall-clock deadline that a loaded machine cannot reach, for
/// the complexity tests: they bound the work by thread CPU time instead
/// (`crate::test_cpu`), so scheduler delay neither cuts the walk short nor
/// fails the bound. Return typed facts so callers measure complete extraction
/// before converting to JSON values for assertions. Ordinary facts tests still
/// exercise the serialized API.
fn facts_with_load_proof_deadline(src: &str, path: &str) -> GraphFactsDocument {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
    let extension = extension_of(path, true, "txt");
    let extraction = extract_graph_facts_with_metadata_before(
        &AdmittedSource::from_text(src),
        path,
        &extension,
        deadline,
    )
    .expect("graph facts expected");
    extraction.facts
}

fn facts_json(source: &str, path: &str) -> Value {
    serde_json::from_str(&extract_graph_facts(source, path).expect("graph facts"))
        .expect("facts JSON")
}

fn declared_names(source: &str, path: &str) -> Vec<String> {
    facts_json(source, path)["declarations"]
        .as_array()
        .expect("declarations")
        .iter()
        .filter_map(|declaration| declaration["name"].as_str().map(str::to_owned))
        .collect()
}

/// `(relation, from declaration name, to, line)` for every heritage edge.
fn heritage(source: &str, path: &str) -> Vec<(String, String, String, u64)> {
    let facts = facts_json(source, path);
    let declarations = facts["declarations"].as_array().expect("declarations");
    facts["edges"]
        .as_array()
        .expect("edges")
        .iter()
        .filter(|edge| matches!(edge["relation"].as_str(), Some("extends" | "implements")))
        .map(|edge| {
            assert_eq!(edge["source"], "tree-sitter");
            assert_eq!(edge["resolution"], "syntax");
            let from = declarations
                .iter()
                .find(|declaration| declaration["id"] == edge["from"])
                .unwrap_or_else(|| panic!("edge from is a declaration id: {edge}"));
            (
                edge["relation"].as_str().unwrap_or_default().to_owned(),
                from["name"].as_str().unwrap_or_default().to_owned(),
                edge["to"].as_str().unwrap_or_default().to_owned(),
                edge["line"].as_u64().unwrap_or_default(),
            )
        })
        .collect()
}

fn edge(relation: &str, from: &str, to: &str, line: u64) -> (String, String, String, u64) {
    (relation.to_owned(), from.to_owned(), to.to_owned(), line)
}

/// The code of each diagnostic of a facts document, in order.
fn codes(facts: &Value) -> Vec<String> {
    facts["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|diagnostic| diagnostic["code"].as_str().unwrap().to_owned())
        .collect()
}

mod call_lines;
mod calls_and_diagnostics;
mod deadlines;
mod declarations;
mod export_facts;
mod go_facts;
mod heritage_edges;
mod language_facts;
mod references;
mod reflection;
mod rust_bodies;
mod rust_macro_calls;
mod rust_modules;
mod scripts;
mod term_bindings;

mod test_discovery;
mod validity;

mod adapter_repairs;

mod adapter_visibility;
mod grammar_parity;

mod namespaces;
mod nested_callers;

#[cfg(feature = "tree-sitter-scala")]
mod scala;
