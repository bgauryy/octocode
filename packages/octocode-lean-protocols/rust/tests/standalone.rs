use octocode_lean_protocols::{
    LeanSchemaOptions, SimplifyMode, strip_strict_nulls, to_lean_schema,
};
use serde_json::json;

#[test]
fn preserve_retains_constraints_and_metadata_without_rmcp() {
    let mut options = LeanSchemaOptions::default();
    options.json.mode = SimplifyMode::Preserve;
    let raw = json!({"title":"Team","type":"object","additionalProperties":false,
      "properties":{"email":{"type":"string","format":"email","pattern":"^team@"},"n":{"type":"integer","minimum":2}},
      "required":["email"]});
    let projected = to_lean_schema(&raw, &options);
    assert_eq!(projected.json, raw);
    assert!(projected.signature.contains("str<email,/^team@/>"));
    assert_eq!(projected.stats.json_reduction_pct, 0.0);
}

#[test]
fn clean_nulls_recursively_without_eating_real_nulls_or_unknown_tags() {
    let raw = json!({"type":"object","properties":{"children":{"type":"array","items":{"$ref":"#"}},
      "value":{"type":"integer","default":1},"nullable":{"type":["string","null"]},
      "choice":{"oneOf":[{"type":"object","properties":{"by":{"const":"a"},"opt":{"type":"string"}}},
      {"type":"object","properties":{"by":{"const":"b"},"opt":{"type":"null"}}}]}}});
    let args = json!({"children":[{"value":null,"nullable":null},{"choice":{"by":"a","opt":null}},
        {"choice":{"by":"b","opt":null}},{"choice":{"by":"c","opt":null}}]});
    assert_eq!(
        strip_strict_nulls(&raw, args),
        json!({"children":[{"nullable":null},{"choice":{"by":"a"}},
        {"choice":{"by":"b","opt":null}},{"choice":{"by":"c","opt":null}}]})
    );
}

#[test]
fn wire_numbers_match_javascript_without_rounding_native_integers() {
    let values = json!([
        -0.0,
        1.0,
        1e-7,
        1e-6,
        1e20,
        1e21,
        f64::from_bits(1),
        u64::MAX
    ]);
    assert_eq!(
        octocode_lean_protocols::stringify_schema(&values),
        "[0,1,1e-7,0.000001,100000000000000000000,1e+21,5e-324,18446744073709551615]"
    );
}
