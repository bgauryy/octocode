use super::{CodeShape, Engine, ListingRow};
use octocode_contract_types::StructureSearchQuery;
use serde_json::json;

#[test]
fn every_operation_parses_for_its_own_engine_only() {
    for (row, listing) in [
        (json!({"operation": "tree"}), true),
        (json!({"operation": "files"}), true),
        (
            json!({"operation": "match", "rule": {"kind": "identifier"}}),
            false,
        ),
        (
            json!({"operation": "match", "rule": {"kind": "identifier"}, "view": "paths"}),
            false,
        ),
        (json!({"operation": "syntaxTree", "path": "a.rs"}), false),
        (
            json!({"operation": "syntaxTree", "content": "fn a() {}", "parser": "rust"}),
            false,
        ),
        (json!({"operation": "symbols"}), false),
    ] {
        let parsed: StructureSearchQuery =
            serde_json::from_value(row.clone()).expect("a structureSearch row");
        let generated = serde_json::to_value(&parsed).expect("generated row");
        assert_eq!(
            matches!(Engine::from(parsed), Engine::Listing(_)),
            listing,
            "{row}"
        );
        assert_eq!(
            serde_json::from_value::<ListingRow>(row.clone()).is_ok(),
            listing,
            "{row}"
        );
        assert_eq!(
            serde_json::from_value::<CodeShape>(row.clone()).is_ok(),
            !listing,
            "{row}"
        );
        // Each half writes the row as the generated type writes it.
        let written = if listing {
            serde_json::to_value(serde_json::from_value::<ListingRow>(row).expect("listing"))
        } else {
            serde_json::to_value(serde_json::from_value::<CodeShape>(row).expect("code shape"))
        }
        .expect("written row");
        assert_eq!(written, generated);
    }
}
