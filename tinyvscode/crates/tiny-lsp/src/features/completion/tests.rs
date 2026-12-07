use serde_json::json;

use super::*;
use crate::features::Position;

fn at(line: u32, character: u32) -> Position {
    Position { line, character }
}

#[test]
fn completion_items_of_every_shape_parse() {
    let range =
        json!({ "start": { "line": 0, "character": 4 }, "end": { "line": 0, "character": 6 } });
    let list = completions_of(&json!({ "isIncomplete": true, "items": [
        { "label": "HashMap", "kind": 22, "detail": "struct", "sortText": "0",
          "documentation": { "kind": "markdown", "value": "A *map*." },
          "textEdit": { "range": range, "newText": "HashMap" },
          "additionalTextEdits": [{ "range": { "start": { "line": 0, "character": 0 },
              "end": { "line": 0, "character": 0 } }, "newText": "use std::collections::HashMap;\n" }] },
        { "label": "push", "insertTextFormat": 2, "insertText": "push(${1:value})$0",
          "filterText": "push", "documentation": "plain docs" },
        { "label": "replace", "textEdit": { "newText": "replaced", "insert": range, "replace": range } },
        { "label": "bare" },
        { "no": "label" }
    ]}));
    assert!(list.incomplete);
    assert_eq!(list.items.len(), 4, "the item without a label is skipped");
    let map = &list.items[0];
    assert_eq!(
        (map.kind, map.detail.as_deref(), map.sort_text.as_deref()),
        (Some(22), Some("struct"), Some("0"))
    );
    assert_eq!(map.documentation.as_deref(), Some("A *map*."));
    let Insert::Edit(edit) = &map.insert else {
        panic!("{:?}", map.insert)
    };
    assert_eq!(
        (edit.range.start, edit.new_text.as_str()),
        (at(0, 4), "HashMap")
    );
    assert_eq!(
        map.additional_edits[0].new_text,
        "use std::collections::HashMap;\n"
    );
    let push = &list.items[1];
    assert_eq!(push.insert, Insert::Text("push(value)".into()));
    assert_eq!(push.caret, Some(5));
    assert_eq!(
        push.documentation.as_deref(),
        Some("```text\nplain docs\n```")
    );
    assert_eq!(push.filter_text.as_deref(), Some("push"));
    assert!(matches!(&list.items[2].insert, Insert::Edit(edit) if edit.new_text == "replaced"));
    assert_eq!(list.items[3].insert, Insert::Text("bare".into()));
    assert_eq!(list.items[3].caret, None);

    // A bare array is a complete list; no answer is an empty one.
    let array = completions_of(&json!([{ "label": "a" }]));
    assert!(!array.incomplete && array.items.len() == 1);
    assert_eq!(completions_of(&Value::Null), Completions::default());

    // A resolve answer that leaves fields out keeps the sent ones.
    let resolved = resolved_of(
        list.items[0].raw(),
        &json!({ "label": "HashMap", "documentation": "more" }),
    )
    .unwrap();
    assert_eq!(
        resolved.documentation.as_deref(),
        Some("```text\nmore\n```")
    );
    assert_eq!(resolved.detail.as_deref(), Some("struct"));
    assert_eq!(resolved.additional_edits.len(), 1);
    assert_eq!(Completion::new("x").insert, Insert::Text("x".into()));

    // `insertTextFormat` applies to `insertText` and `textEdit`, never to the label: a
    // label used as the insert text is plain.
    let label_only = completion_of(&json!({ "label": "$emit", "insertTextFormat": 2 })).unwrap();
    assert_eq!(
        (label_only.insert, label_only.caret),
        (Insert::Text("$emit".into()), None)
    );
    let edited = completion_of(&json!({ "label": "$emit", "insertTextFormat": 2,
        "textEdit": { "newText": "\\$emit($1)", "range": range } }))
    .unwrap();
    assert!(matches!(&edited.insert, Insert::Edit(edit) if edit.new_text == "$emit()"));
}
