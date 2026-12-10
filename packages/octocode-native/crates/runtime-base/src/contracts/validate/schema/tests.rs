use super::validate_schema;
use serde_json::json;
mod audit_contract;
mod composition;
mod messages;
mod private_source;

/// A `$defs` reference resolves to what its JSON pointer names, escaped or
/// not, in a schema and in the parsed contract alike.
#[test]
fn a_definition_is_what_its_pointer_names() {
    let document = json!({"$defs": {
        "Plain": {"type": "string"},
        "a/b": {"type": "integer"},
        "a~b": {"type": "boolean"},
    }});
    for pointer in [
        "/$defs/Plain",
        "/$defs/a~1b",
        "/$defs/a~0b",
        "/$defs/Missing",
        "/$defs/Plain/type",
        "/$defs/",
    ] {
        assert_eq!(
            super::definition(&document, pointer),
            document.pointer(pointer),
            "{pointer}"
        );
    }
    let contract = crate::contracts::parsed_contract().expect("contract");
    let defs = contract["$defs"].as_object().expect("contract $defs");
    assert!(!defs.is_empty());
    for name in defs.keys() {
        let pointer = format!("/$defs/{}", name.replace('~', "~0").replace('/', "~1"));
        assert!(
            std::ptr::eq(
                super::definition(contract, &pointer).expect("found"),
                contract.pointer(&pointer).expect("found")
            ),
            "{pointer}"
        );
    }
}
