use super::*;
use crate::contracts::schema_facts::{child_schemas, property_names, schema_keyword};
use crate::id::ToolId;

/// Every schema of the contract that refuses a date and takes a date-time
/// is an end named here, of a range that orders them so: a range declared
/// under other names would be refused for a plain date, unseen.
#[test]
fn every_time_range_of_the_contract_has_these_two_ends() {
    fn visit(schema: &Value, defs: &Value, depth: usize, seen: &mut Vec<String>) {
        if depth > 4 {
            return;
        }
        for name in property_names(schema, defs) {
            for child in child_schemas(schema, defs, name) {
                let pattern = schema_keyword(child, defs, "pattern").and_then(Value::as_str);
                if pattern.is_some_and(|pattern| {
                    !pattern_matches(pattern, "2026-03-31")
                        && pattern_matches(pattern, "2026-03-31T00:00:00Z")
                }) {
                    assert!(ENDS.iter().any(|(end, _)| *end == name), "{name}: {child}");
                    seen.push(name.to_owned());
                }
                if let Some(order) = schema_keyword(child, defs, "x-order")
                    .filter(|order| order["kind"] == "timestamp")
                {
                    assert_eq!(
                        (order["lower"].as_str(), order["upper"].as_str()),
                        (Some(ENDS[0].0), Some(ENDS[1].0))
                    );
                }
                visit(child, defs, depth + 1, seen);
            }
        }
    }
    let mut tools = Vec::new();
    for tool in ToolId::ALL {
        let query = &crate::contracts::tool_contract(tool).expect("contract")["querySchema"];
        let mut seen = Vec::new();
        visit(query, &query["$defs"], 0, &mut seen);
        if !seen.is_empty() {
            tools.push(tool);
        }
    }
    for tool in [
        ToolId::GhSearchRepo,
        ToolId::GhSearchHistory,
        ToolId::StructureSearch,
    ] {
        assert!(
            tools.contains(&tool),
            "{tool:?} takes a time range: {tools:?}"
        );
    }
}
