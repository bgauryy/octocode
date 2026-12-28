use super::*;
use crate::contracts::validate;

const TOOL: &str = "ghGetFileContent";

#[test]
fn shared_scope_is_canonical_before_cache_and_cursor_admission() {
    let input = json!({"owner":"o","repo":"r","ref":"topic","responseChars":2048,
        "queries":[{"path":"a.rs"},{"path":"b.rs","view":"auto"}]});
    let expected = json!({"responseChars":2048,"queries":[
        {"owner":"o","repo":"r","ref":"topic","path":"a.rs"},
        {"owner":"o","repo":"r","ref":"topic","path":"b.rs","view":"auto"}]});
    assert_eq!(
        normalized_input(TOOL, input.clone()),
        (expected.clone(), vec![])
    );
    assert_eq!(
        validate(TOOL, input.clone()),
        validate(TOOL, expected.clone())
    );
    assert_eq!(
        prepare_rows(TOOL, input).unwrap(),
        prepare_rows(TOOL, expected).unwrap()
    );
}

#[test]
fn shared_scope_allows_row_revisions_and_isolates_path_errors() {
    let input = json!({"owner":"o","repo":"r","queries":[
        {"path":"f","ref":"before"},{"ref":"after"},{"path":"f","ref":"after"}]});
    let rows = prepare_rows(TOOL, input).unwrap();
    assert_eq!(rows[0].as_ref().unwrap()["ref"], "before");
    assert!(rows[1].is_err());
    assert_eq!(rows[2].as_ref().unwrap()["ref"], "after");
}

#[test]
fn shared_scope_never_overrides_a_row_or_cursor() {
    let input = json!({"owner":"o","repo":"r","ref":"topic","queries":[{"path":"a"},{"path":"b"}]});
    for key in ["owner", "repo", "ref"] {
        let mut invalid = input.clone();
        invalid["queries"][1][key] = json!("different");
        assert!(
            prepare_rows(TOOL, normalized_input(TOOL, invalid).0).is_err(),
            "{key}"
        );
    }
    for invalid in [
        json!({"owner":"o","repo":"r","cursor":"issued"}),
        json!({"owner":"o","repo":"r","ref":"","queries":[{"path":"f"}]}),
        json!({"owner":"o","queries":[{"path":"a"},{"path":"b"}]}),
    ] {
        assert!(validate(TOOL, normalized_input(TOOL, invalid).0).is_err());
    }
}
