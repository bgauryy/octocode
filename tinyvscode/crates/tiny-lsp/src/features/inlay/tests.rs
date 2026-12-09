use serde_json::{Value, json};

use super::*;
use crate::features::Position;

#[test]
fn inlay_hints_parse_string_and_multipart_labels_sorted_by_position() {
    let payload = json!([
        {
            "position": { "line": 4, "character": 18 },
            "label": "radix:",
            "kind": 2,
            "paddingRight": true
        },
        {
            "position": { "line": 2, "character": 9 },
            "label": [
                { "value": ": " },
                { "value": "Vec", "location": { "uri": "file:///std/vec.rs" } },
                { "value": "<String>" }
            ],
            "kind": 1,
            "paddingLeft": false
        },
        {
            "position": { "line": 1, "character": 0 },
            "label": "   "
        }
    ]);
    let parsed = inlay_hints_of(&payload);
    assert_eq!(
        parsed,
        vec![
            InlayHintItem {
                position: Position {
                    line: 2,
                    character: 9,
                },
                label: ": Vec<String>".into(),
                kind: InlayHintKind::Type,
                padding_left: false,
                padding_right: false,
            },
            InlayHintItem {
                position: Position {
                    line: 4,
                    character: 18,
                },
                label: "radix:".into(),
                kind: InlayHintKind::Parameter,
                padding_left: false,
                padding_right: true,
            },
        ]
    );
    assert!(inlay_hints_of(&Value::Null).is_empty());
}
