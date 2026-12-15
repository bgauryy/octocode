use super::*;
use serde_json::json;

fn grouped(mut data: Value, read: Value) -> Value {
    group(data.as_object_mut().unwrap(), &read);
    data
}

#[test]
fn hit_gaps_are_recoverable_from_jump_coordinates() {
    let preface = "[hits]\n2-12:scope\n--\n";
    let first = "2:λ --\r\n3:--\n";
    let last = "12:x";
    let data = json!({
        "content":format!("{preface}{first}--\n{last}"),
        "selectedMatchCount":4,"matchKeys":{"2":"k"},"totalLines":12,
        "warnings":["limited"],"commitSha":"abc"
    });
    for read in [
        json!({"matchString":["x"]}),
        json!({"matchString":["x"], "contextLines":{"before":0, "after":0}}),
    ] {
        let mut expected = data.clone();
        expected.as_object_mut().unwrap().shift_remove("content");
        expected["hits"] = json!(format!("{preface}{first}{last}"));
        let published = grouped(data.clone(), read);
        assert_eq!(published, expected);
        assert!(published.to_string().len() < data.to_string().len());
    }
}

#[test]
fn only_unambiguous_zero_context_hits_lose_window_separators() {
    for content in [
        "1:x\n--\n3-x\n",
        "1:x\n3:x\n--\n8:x\n",
        "1:x\n--\n2:x\n",
        "1:x\n--\n--\n8:x\n",
        "1:x\n--\n1:x\n",
        "1:x\n--\n",
        "--\n1:x\n",
        "1:x\n--\n3-5:f\n",
        "1:x\n--\n4:x\n3:x\n",
    ] {
        let data = json!({"content":content});
        assert_eq!(grouped(data.clone(), json!({"matchString":["x"]})), data);
    }
    let data = json!({"content":"1:x\n--\n3:x\n"});
    for read in [
        json!({}),
        json!({"matchString":[]}),
        json!({"matchString":["x"],"block":true}),
        json!({"matchString":["x"],"contextLines":{"after":2,"before":0}}),
    ] {
        assert_eq!(grouped(data.clone(), read), data);
    }
    for mut row in [
        json!({"hits":"already here"}),
        json!({"selection":{}}),
        json!({"redacted":true}),
        json!({"continuesLine":1}),
        json!({"pagination":{"unit":"bytes"}}),
    ] {
        row["content"] = data["content"].clone();
        assert_eq!(grouped(row.clone(), json!({"matchString":["x"]})), row);
    }
}

#[test]
fn keep_inline_citations_if_restoring_blanks_saves_less_than_one_coordinate() {
    let text = (1..=18)
        .filter(|n| !matches!(n, 7 | 9))
        .map(|n| format!("{n}:line\n"))
        .collect::<String>();
    let data = json!({"content":text,"totalLines":18});
    assert_eq!(grouped(data.clone(), json!({})), data);
}
