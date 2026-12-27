use super::*;
use octocode_native::runtime::error::mcp_result;
use octocode_runtime_base::security::Sanitized;
use octocode_test_support::json_fixture;

#[test]
fn a_paged_fixture_is_byte_identical_on_cli_and_mcp() {
    let fixture = json_fixture(
        r#"{
            "results": [{"index": 0, "data": {"files": []}}],
            "next": {
                "tool": "localSearch",
                "input": {"cursor": "stable"}
            },
            "expiresAt": "2026-11-02T00:00:00.000Z"
        }"#,
    );
    let outcome = || ToolOutcome {
        structured_content: Sanitized::scrubbed(fixture.clone()),
        failure: Some(ErrorClass::Unservable),
        all_failed: false,
        continued: None,
    };
    let cli = Printed::finish("localSearch", Ok(outcome()), true, &Value::Null, None);
    let mcp = mcp_result("localSearch", Ok(outcome())).expect("MCP result");
    assert_eq!(cli.body.as_bytes(), mcp.text.as_bytes());
}

#[test]
fn pretty_serialized_json_matches_serde_value_round_trip_byte_for_byte() {
    let samples = [
        json!({}),
        json!([]),
        json!(null),
        json!(true),
        json!(false),
        json!(0),
        json!(-42),
        json!(3.5),
        json!("escaped \"quotes\" \\ backslash\nnewline\t\u{0007}emoji🦀"),
        json!({
            "emptyObj": {},
            "emptyArr": [],
            "nested": [
                1,
                -2,
                3.25,
                null,
                true,
                {"z": "first", "a": ["second", {"deep": [false]}]}
            ]
        }),
        json_fixture(
            r#"{
                "results": [{"index": 0, "data": {"files": [{"path": "src/lib.rs", "matches": 3}]}}],
                "next": {"tool": "localSearch", "input": {"cursor": "abc123"}},
                "expiresAt": "2026-11-02T00:00:00.000Z"
            }"#,
        ),
    ];

    for sample in samples {
        let compact = serde_json::to_string(&sample).expect("compact");
        let expected = serde_json::to_string_pretty(&sample).expect("expected pretty");
        let actual = pretty_serialized_json(&compact).expect("streaming pretty");
        assert_eq!(
            actual.as_bytes(),
            expected.as_bytes(),
            "mismatch for {compact}"
        );
    }

    assert!(pretty_serialized_json("{not valid").is_err());
    assert!(pretty_serialized_json(r#"{"a":1} trailing"#).is_err());
}
