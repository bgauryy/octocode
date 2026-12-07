use serde_json::json;

use super::*;

#[test]
fn signature_parameters_by_label_or_utf16_offsets() {
    let answer = json!({
        "activeSignature": 1, "activeParameter": 0,
        "signatures": [
            { "label": "fn bar(a: u8)", "parameters": [{ "label": "a: u8" }] },
            { "label": "fn 😀(a: u8, b: &str)", "documentation": { "kind": "markdown", "value": "doc" },
              "parameters": [{ "label": [6, 11] }, { "label": [13, 20] }], "activeParameter": 1 }
        ]
    });
    let help = signatures_of(&answer).unwrap();
    assert_eq!(help.active_signature, 1);
    assert_eq!(help.active_parameter, Some(1), "the signature's own wins");
    let emoji = &help.signatures[1];
    let chars: Vec<char> = emoji.label.chars().collect();
    let text = |r: &std::ops::Range<usize>| chars[r.clone()].iter().collect::<String>();
    assert_eq!(text(&emoji.parameters[0]), "a: u8");
    assert_eq!(text(&emoji.parameters[1]), "b: &str");
    assert_eq!(emoji.documentation.as_deref(), Some("doc"));
    // By label, a whole word: not the `a` inside `bar`.
    let bar = &help.signatures[0].parameters;
    assert_eq!((bar.len(), bar.first()), (1, Some(&(7..12))));

    let by_name = signatures_of(&json!({ "signatures": [{
        "label": "f(x, x, missing)",
        "parameters": [{ "label": "x" }, { "label": "x" }, { "label": "y" }]
    }]}))
    .unwrap();
    assert_eq!(by_name.signatures[0].parameters, [2..3, 5..6, 0..0]);
    assert_eq!(by_name.active_parameter, Some(0), "omitted: the first");

    let out_of_range = signatures_of(&json!({ "activeSignature": 5, "activeParameter": 9,
        "signatures": [{ "label": "f(a)", "parameters": [{ "label": "a" }] }] }))
    .unwrap();
    assert_eq!(
        (out_of_range.active_signature, out_of_range.active_parameter),
        (0, Some(0))
    );
    let none_active = signatures_of(&json!({ "activeParameter": null,
        "signatures": [{ "label": "f(a)", "parameters": [{ "label": "a" }] }] }))
    .unwrap();
    assert_eq!(none_active.active_parameter, None);
    // A parameter named like the function is found inside the parentheses.
    let same_name = signatures_of(&json!({ "signatures": [{
        "label": "fn a(a: u8)", "parameters": [{ "label": "a" }]
    }]}))
    .unwrap();
    assert_eq!(
        same_name.signatures[0].parameters,
        [std::ops::Range { start: 5, end: 6 }]
    );
    let no_params = signatures_of(&json!({ "signatures": [{ "label": "f()" }] })).unwrap();
    assert_eq!(no_params.active_parameter, None);
    assert_eq!(signatures_of(&json!({ "signatures": [] })), None);
    assert_eq!(signatures_of(&Value::Null), None);
}
