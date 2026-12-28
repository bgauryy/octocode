use super::*;
use serde_json::json;

#[test]
fn signature_preserves_single_allowed_values_through_references() {
    let schema = json!({
        "$defs": {"flag":{"const":true}},
        "properties":{
            "filter":{"$ref":"#/$defs/flag"},
            "selector":{"const":"pinned"}
        },
        "required":["selector"]
    });
    let text = object(&schema, schema.get("$defs"), &mut Vec::new()).unwrap();
    assert!(text.contains("filter?:true"), "{text}");
    assert!(text.contains("selector:pinned"), "{text}");
}
