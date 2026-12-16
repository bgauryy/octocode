use super::*;
use serde::Serialize;

fn reference_lean_units(row: &impl Serialize) -> usize {
    let mut value = serde_json::to_value(row).expect("serializable fixture");
    super::super::lean::project(&mut value);
    octocode_engine::json_size::utf16_units(&value).expect("utf16 size")
}

fn assert_exact_lean_parity(row: &impl Serialize) {
    let fast = lean_utf16_units(row).expect("LeanUtf16Sizer handles fixture without fallback");
    let expected = reference_lean_units(row);
    assert_eq!(fast, expected);
    let budget = RowBudget {
        chars: 10_000,
        lean: true,
        shared: false,
    };
    assert_eq!(budget.delivered(row), expected);
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TypedNodeRow<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<&'a str>,
    file: &'a str,
    name: &'a str,
    line: u32,
    confidence: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_range: Option<ByteSpan>,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_origin: Option<OriginTag>,
    #[serde(skip_serializing_if = "Option::is_none")]
    selection_byte_range: Option<ByteSpan>,
    #[serde(skip_serializing_if = "Option::is_none")]
    selection_origin: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    binding_source_range: Option<ByteSpan>,
    #[serde(skip_serializing_if = "Option::is_none")]
    binding_origin: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_digest: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    occurrence_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    parse_assessment: Option<Assessment<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    recipient: Option<Recipient<'a>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ByteSpan {
    start_byte: u64,
    end_byte: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum OriginTag {
    Identity,
    MacroExpanded,
}

#[derive(Serialize)]
struct Assessment<'a> {
    status: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Recipient<'a> {
    symbol: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_origin: Option<&'a str>,
}

#[test]
fn lean_utf16_sizer_matches_projected_value_across_diverse_json_rows() {
    let control_and_unicode = "\u{0000}\u{0007}\u{0008}\t\n\u{000c}\r\u{001f}\"\\ café 🦀🧪👩‍💻";
    let cases = [
        // Node row (`id` present) with plain origins -> strips all spans, origins, digest, occurrenceId, recipient, and parsed assessment.
        json!({
            "sourceRange": {"startByte": 10, "endByte": 42},
            "selectionByteRange": {"startByte": 14, "endByte": 20},
            "bindingSourceRange": {"startByte": 10, "endByte": 42},
            "id": "node:rust:src/lib.rs:run",
            "name": control_and_unicode,
            "line": 12,
            "sourceOrigin": "identity",
            "selectionOrigin": null,
            "bindingOrigin": "identity",
            "sourceDigest": "a".repeat(64),
            "occurrenceId": "occ:1",
            "recipient": {"name": "callee", "sourceOrigin": "identity"},
            "parseAssessment": {"status": "parsed"}
        }),
        // Site row (no `id`, `sourceRange` is an object) with plain origins -> keeps `sourceRange`, strips everything else.
        json!({
            "sourceRange": {"startByte": 100, "endByte": 145},
            "selectionByteRange": {"startByte": 104, "endByte": 112},
            "file": "src/site.ts",
            "line": 8,
            "sourceOrigin": "identity",
            "sourceDigest": "b".repeat(64),
            "occurrenceId": "occ:site:8",
            "recipient": {"name": "target", "sourceOrigin": null},
            "parseAssessment": {"status": "parsed"}
        }),
        // Site row where `sourceRange` is `null` -> null span places nothing, so `sourceRange` is stripped.
        json!({
            "file": "src/null_span.ts",
            "sourceRange": null,
            "sourceOrigin": "identity"
        }),
        // Row with `id: null` -> `contains_key("id")` is true in JSON object, so `sourceRange` is stripped.
        json!({
            "id": null,
            "sourceRange": {"startByte": 0, "endByte": 4},
            "sourceOrigin": "identity"
        }),
        // Non-plain `sourceOrigin` appearing AFTER `sourceRange` and `parseAssessment` -> keeps ALL provenance fields!
        json!({
            "sourceRange": {"startByte": 1, "endByte": 9},
            "selectionByteRange": {"startByte": 2, "endByte": 5},
            "bindingSourceRange": {"startByte": 1, "endByte": 9},
            "parseAssessment": {"status": "parsed"},
            "sourceDigest": "deadbeef",
            "occurrenceId": "occ:macro",
            "recipient": {"name": "expanded", "sourceOrigin": "identity"},
            "id": "node:macro",
            "sourceOrigin": "macro_expanded"
        }),
        // Non-plain `recipient.sourceOrigin` -> keeps all provenance, and does NOT project inside `recipient` (`OWN_EVIDENCE`).
        json!({
            "id": "node:call",
            "sourceRange": {"startByte": 5, "endByte": 25},
            "sourceOrigin": "identity",
            "recipient": {
                "name": "generated_target",
                "sourceOrigin": "generated",
                "sourceDigest": "kept-inside-own-evidence",
                "parseAssessment": {"status": "parsed"}
            },
            "parseAssessment": {"status": "parsed"}
        }),
        // Plain origins, but `parseAssessment.status != "parsed"` -> keeps `parseAssessment` (and projects children inside `parseAssessment`).
        json!({
            "id": "node:partial",
            "sourceOrigin": "identity",
            "parseAssessment": {
                "status": "partial",
                "reason": "syntaxError",
                "sourceDigest": "stripped-inside-assessment",
                "sourceOrigin": "identity"
            }
        }),
        // `sourceEvidence` is `OWN_EVIDENCE` -> never projected internally even when outer row has plain origins.
        json!({
            "id": "node:with_evidence",
            "sourceOrigin": "identity",
            "sourceDigest": "outer-stripped",
            "sourceEvidence": [
                {
                    "id": "ev:1",
                    "sourceRange": {"startByte": 0, "endByte": 10},
                    "sourceOrigin": "identity",
                    "sourceDigest": "kept-verbatim-in-evidence",
                    "parseAssessment": {"status": "parsed"}
                }
            ]
        }),
        // Nested arrays, nested objects, numbers, floats, booleans, nulls, and object reduced to `{}`.
        json!({
            "emptyAfterProject": {
                "sourceOrigin": "identity",
                "sourceDigest": "gone",
                "occurrenceId": "gone",
                "parseAssessment": {"status": "parsed"}
            },
            "children": [
                {"sourceRange": {"startByte": 0, "endByte": 2}, "sourceOrigin": "identity"},
                {"id": "c2", "sourceRange": {"startByte": 0, "endByte": 2}, "sourceOrigin": "identity"}
            ],
            "numbers": [0, -1, i64::MIN, i64::MAX, u64::MAX, 0.0, -0.0, 123.45678901234567, 1e-12],
            "flags": [true, false, null],
            "recipient": "non-object-recipient-is-plain"
        }),
        // Top-level array and scalars.
        json!([
            {"id": "a", "sourceDigest": "x", "sourceOrigin": "identity"},
            {"sourceRange": {"startByte": 1, "endByte": 3}}
        ]),
        json!("🦀\n\t\"escaped\""),
        json!(null),
        json!(true),
        json!(false),
        json!(18_446_744_073_709_551_615_u64),
    ];

    for case in &cases {
        assert_exact_lean_parity(case);
    }
}

#[test]
fn lean_utf16_sizer_matches_typed_structs_and_enums() {
    let plain_node = TypedNodeRow {
        id: Some("node:1"),
        file: "src/main.rs",
        name: "launch_🚀",
        line: 42,
        confidence: 0.1_f32,
        source_range: Some(ByteSpan {
            start_byte: 10,
            end_byte: 88,
        }),
        source_origin: Some(OriginTag::Identity),
        selection_byte_range: Some(ByteSpan {
            start_byte: 14,
            end_byte: 24,
        }),
        selection_origin: Some("identity"),
        binding_source_range: None,
        binding_origin: None,
        source_digest: Some("0123456789abcdef"),
        occurrence_id: Some("occ:42"),
        parse_assessment: Some(Assessment {
            status: "parsed",
            reason: None,
        }),
        recipient: Some(Recipient {
            symbol: "callee",
            source_origin: Some("identity"),
        }),
    };
    assert_exact_lean_parity(&plain_node);

    let site_macro = TypedNodeRow {
        id: None,
        file: "src/macros.rs",
        name: "expanded!\n\t\"quote\"",
        line: 7,
        confidence: 0.875_f32,
        source_range: Some(ByteSpan {
            start_byte: 100,
            end_byte: 200,
        }),
        source_origin: Some(OriginTag::MacroExpanded),
        selection_byte_range: Some(ByteSpan {
            start_byte: 105,
            end_byte: 120,
        }),
        selection_origin: Some("identity"),
        binding_source_range: Some(ByteSpan {
            start_byte: 100,
            end_byte: 200,
        }),
        binding_origin: None,
        source_digest: Some("fedcba9876543210"),
        occurrence_id: Some("occ:7"),
        parse_assessment: Some(Assessment {
            status: "partial",
            reason: Some("unclosed delimiter"),
        }),
        recipient: Some(Recipient {
            symbol: "inner",
            source_origin: None,
        }),
    };
    assert_exact_lean_parity(&site_macro);

    let site_plain = TypedNodeRow {
        source_origin: Some(OriginTag::Identity),
        parse_assessment: Some(Assessment {
            status: "parsed",
            reason: None,
        }),
        ..site_macro
    };
    assert_exact_lean_parity(&site_plain);
}
