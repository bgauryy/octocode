use super::*;
use octocode_engine::text::analysis::{AnalysisOperation as Op, SourceError};

fn provider(capabilities: octocode_engine::types::GrammarFactCapabilities) -> FactProvider {
    FactProvider {
        id: "fixture-provider",
        version: "1",
        name: "Fixture provider",
        extensions: &["fixture"],
        capabilities,
        extract: |_, _, _| Ok(None),
    }
}

#[test]
fn provider_admission_and_catalog_are_the_same_independent_operation_inventory() {
    let providers = [provider(octocode_engine::types::GrammarFactCapabilities {
        declarations: false,
        calls: false,
        imports: true,
        exports: false,
        heritage: false,
    })];
    let registry = RegistryView::new(&[], &providers).unwrap();
    let entry = registry.find("fixture").unwrap();
    assert!(entry.admits(Op::GraphFacts));
    for operation in [
        Op::Declarations,
        Op::SyntaxTree,
        Op::StructuralSearch,
        Op::SignatureOutline,
    ] {
        assert!(!entry.admits(operation));
        assert!(registry.extensions(operation).is_empty());
    }
    assert_eq!(registry.extensions(Op::GraphFacts), vec!["fixture"]);
    let capability = registry.capabilities().remove(0);
    assert!(capability.graph_facts && capability.facts.imports);
    assert!(
        !capability.facts.declarations
            && !capability.signature_outline
            && !capability.syntax_tree
            && !capability.structural_search
    );
    assert!(capability.region_adapters.is_empty());
    assert!(!capability.argument_references.supported);
    assert_eq!(
        registry.parser_for_path("Fixture provider", "a.fixture"),
        Some("fixture")
    );
    assert_eq!(
        registry.select_one("fixture").unwrap().name(),
        "Fixture provider"
    );
}

#[test]
fn provider_admission_rejects_ambiguous_extensions_and_empty_capability() {
    let capabilities = octocode_engine::types::GrammarFactCapabilities {
        declarations: true,
        calls: false,
        imports: false,
        exports: false,
        heritage: false,
    };
    let providers = [provider(capabilities), provider(capabilities)];
    assert!(matches!(
        RegistryView::new(&[], &providers),
        Err(SourceError::InvalidMap("ambiguous registry extension"))
    ));
    let providers = [provider(octocode_engine::types::GrammarFactCapabilities {
        declarations: false,
        ..capabilities
    })];
    assert!(matches!(
        RegistryView::new(&[], &providers),
        Err(SourceError::InvalidMap("invalid facts provider"))
    ));
}

#[cfg(feature = "tree-sitter-javascript")]
#[test]
fn component_script_regions_preserve_lines_and_ignore_template_code() {
    let registry = RegistryView::installed();
    for ext in ["vue", "svelte"] {
        let Some(RegistryEntry::Facts(provider)) = registry.find(ext) else {
            panic!("missing component graph provider for {ext}");
        };
        let source = "<!-- <script>function fake() {}</script> -->\n<template>☃ leaf()</template>\r\n<script setup lang=\"ts\">\nfunction leaf(): number {return 1}\nfunction entry(){return leaf()}\n</script>\n";
        let file = format!("component.{ext}");
        let facts = (provider.extract)(source, &file, Op::GraphFacts)
            .unwrap()
            .unwrap();
        assert_eq!(
            facts.source_digest,
            octocode_engine::digest::sha256(source.as_bytes())
        );
        assert_eq!(facts.declarations.len(), 2);
        assert_eq!(facts.calls.len(), 1);
        assert_eq!(facts.calls[0].line, 5);
        for outside in [
            "<script type=\"application/json\">{}</script>",
            "<script src='a.js'></script>",
            "<script>bad()",
            "<script>function a(){}</script><script>function b(){a()}</script>",
        ] {
            assert!(
                (provider.extract)(outside, &file, Op::GraphFacts)
                    .unwrap()
                    .is_none()
            );
        }
    }
}

#[cfg(feature = "tree-sitter-sql")]
#[test]
fn sql_provider_keeps_ddl_locations_and_does_not_invent_calls() {
    let Some(RegistryEntry::Facts(provider)) = RegistryView::installed().find("sql") else {
        panic!("missing SQL facts provider");
    };
    let source = "-- CREATE TABLE fake (x int);\nCREATE TABLE app.accounts(id int);\nCREATE VIEW active AS SELECT id FROM app.accounts;";
    let facts = (provider.extract)(source, "schema.sql", Op::GraphFacts)
        .unwrap()
        .unwrap();
    assert!(facts.calls.is_empty());
    assert_eq!(
        facts
            .declarations
            .iter()
            .map(|d| (d.name.as_str(), d.kind.as_str(), d.line))
            .collect::<Vec<_>>(),
        [("app.accounts", "table", 2), ("active", "view", 3)]
    );
    assert_eq!(
        facts
            .edges
            .iter()
            .filter(|e| e.relation == "reads_from")
            .count(),
        1
    );
}
