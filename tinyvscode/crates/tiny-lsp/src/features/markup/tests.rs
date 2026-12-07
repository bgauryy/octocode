use serde_json::json;

use super::*;
use crate::features::Position;

fn at(line: u32, character: u32) -> Position {
    Position { line, character }
}

#[test]
fn hover_contents_of_every_shape_become_markdown() {
    let markdown = |answer: Value| hover_of(&answer).map(|hover| hover.markdown);
    assert_eq!(
        markdown(json!({ "contents": { "kind": "markdown", "value": "**x**" } })),
        Some("**x**".into())
    );
    // Plain text renders literally, even with backticks in it.
    assert_eq!(
        markdown(json!({ "contents": { "kind": "plaintext", "value": "a *b* ```c```\n" } })),
        Some("````text\na *b* ```c```\n````".into())
    );
    assert_eq!(
        markdown(json!({ "contents": "*marked*" })),
        Some("*marked*".into())
    );
    assert_eq!(
        markdown(json!({ "contents": [
            { "language": "rust", "value": "fn f()" }, "", "docs"
        ]})),
        Some("```rust\nfn f()\n```\n\n---\n\ndocs".into())
    );
    assert_eq!(markdown(json!({ "contents": [] })), None);
    assert_eq!(
        markdown(json!({ "contents": { "kind": "markdown", "value": " " } })),
        None
    );
    assert_eq!(markdown(Value::Null), None);
    let ranged = hover_of(&json!({
        "contents": "x",
        "range": { "start": { "line": 1, "character": 2 }, "end": { "line": 1, "character": 5 } }
    }))
    .unwrap();
    assert_eq!(
        ranged.range,
        Some(Range {
            start: at(1, 2),
            end: at(1, 5)
        })
    );
}
