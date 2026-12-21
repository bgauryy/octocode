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
fn context_windows_recover_only_explicit_gaps() {
    let read = json!({"matchString":["match"],"contextLines":{"before":1,"after":1}});
    let lead = "[hits]\n2-9:λ\n--\n";
    let first = "1-before\r\n2:match\n3-after\n";
    let last = "8-before\n9:match\n10-after";
    let original = json!({"content":format!("{lead}{first}--\n{last}")});
    let local = grouped(original.clone(), read.clone());
    assert_eq!(local, json!({"hits":format!("{lead}{first}{last}")}));
    assert!(local.to_string().len() < original.to_string().len());

    for content in [
        "1-before\n2:match\n--\n8-after",
        "1-before\n--\n8:match\n9-after",
        "1-before\n3:match\n--\n8:match",
        "1-2:span\n2:match\n--\n8:match",
    ] {
        let data = json!({"content":content});
        assert_eq!(grouped(data.clone(), read.clone()), data);
    }
}

#[test]
fn context_mask_keeps_plain_and_ineligible_siblings_distinct() {
    let read = json!({"matchString":["match"],"contextLines":{"before":1,"after":1}});
    let plain = json!({"matchString":["match"]});
    let selectors = mask(&[plain, read.clone(), json!({"view":"symbols"})]);
    let data = json!({"content":"[hits]\n2-9:λ\n--\n1-before\n2:match\n--\n9:match\n10-after"});
    let mut reply = json!({"results":[{"index":1,"data":data},{"index":2,"data":data},{"index":0,"data":data}]});
    batch(
        reply.as_object_mut().unwrap(),
        selectors.as_array().unwrap(),
        true,
    );
    assert_eq!(
        reply["results"][0]["data"],
        json!({"scopes":"2-9:λ","hits":"1-before\n2:match\n9:match\n10-after"})
    );
    for i in [1, 2] {
        assert_eq!(reply["results"][i]["data"], data);
    }
    for key in [
        "pagination",
        "maskedSpans",
        "coverage",
        "redacted",
        "next",
        "rowPart",
    ] {
        let mut guarded = data.clone();
        guarded[key] = json!(true);
        assert_eq!(grouped(guarded.clone(), read.clone()), guarded);
    }
}
