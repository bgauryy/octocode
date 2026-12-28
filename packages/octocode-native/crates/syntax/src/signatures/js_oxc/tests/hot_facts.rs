//! Tests for single-parse Oxc fallback diagnostics and bounded `HOT_OXC_FACTS` reuse.

use octocode_engine::graph::{GraphFactCode, GraphPosition};

use super::super::dialect::oxc_parse_count_of;

#[test]
fn oxc_fallback_parses_failing_source_at_most_once() {
    // Unique source so parallel tests never collide on its digest.
    let source = "))) /* unique-b177-fallback-probe-1 */\n";
    assert_eq!(oxc_parse_count_of(source), 0);

    let facts = crate::signatures::extract_graph_facts(source, "broken.ts")
        .expect("tree-sitter fallback produces facts");
    assert_eq!(
        oxc_parse_count_of(source),
        1,
        "fallback must reuse the carried Oxc diagnostic instead of re-parsing"
    );
    let fallback = facts
        .diagnostics
        .iter()
        .find(|d| d.code == GraphFactCode::ParserFallback)
        .expect("ParserFallback diagnostic expected");
    assert!(
        fallback.message.contains("oxc reported:"),
        "carried Oxc diagnostic message must be preserved: {}",
        fallback.message
    );
    assert_eq!(fallback.line, Some(1));
}

#[test]
fn hot_oxc_facts_reuses_one_parse_across_reference_sites_and_local_binding() {
    let source = "export function computeB177(alpha: number): number {\n  const beta = alpha + 1;\n  return beta;\n}\n";
    assert_eq!(oxc_parse_count_of(source), 0);

    let first_sites = crate::signatures::reference_sites(
        source,
        "hot.ts",
        &[GraphPosition {
            line: 1,
            character: 15,
        }],
    )
    .expect("reference_sites parsed");
    assert_eq!(first_sites.len(), 1);
    assert_eq!(oxc_parse_count_of(source), 1);

    let second_sites = crate::signatures::reference_sites(
        source,
        "hot.ts",
        &[GraphPosition {
            line: 2,
            character: 9,
        }],
    )
    .expect("reference_sites cache hit");
    assert_eq!(second_sites.len(), 1);
    assert_eq!(
        oxc_parse_count_of(source),
        1,
        "second reference_sites call on unchanged source must hit HOT_OXC_FACTS"
    );

    let beta_offset = source.find("beta").expect("beta offset");
    let scope = super::super::local_binding_scope(source, "hot.ts", "beta", beta_offset);
    assert!(scope.is_some(), "local binding scope expected for beta");
    assert_eq!(
        oxc_parse_count_of(source),
        1,
        "local_binding_scope on same source must share HOT_OXC_FACTS without re-parsing"
    );
}
