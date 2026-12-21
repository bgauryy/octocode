use super::*;
use serde_json::json;

fn render(mut data: Value) -> Value {
    project(data.as_object_mut().unwrap());
    data
}

#[test]
fn repeated_hits_keep_order_and_duplicate_coordinates() {
    let a = "🦀: \"quoted\" (col 12, role import)";
    let b = "--: another hit (in 0)";
    let rows = [(1, a), (1, a), (1, b), (2, b), (9, a), (9, b)];
    let matches: Vec<_> = rows
        .iter()
        .map(|(line, text)| format!("{line}:{text}"))
        .collect();
    let original = json!({"files":[{"path":"x","matches":matches,"declarations":["1:s"]},{"path":"y","matches":["1:A"]}],"next":{"input":{"cursor":"keep"}}});
    let mut output = render(original.clone());
    assert!(output.to_string().len() < original.to_string().len());
    let file = output["files"][0].as_object_mut().unwrap();
    let groups = file.shift_remove("matchGroups").unwrap();
    assert_eq!(
        groups,
        json!([{"text":a,"lines":[1,1,9]},{"text":b,"lines":[1,2,9]}])
    );
    let mut decoded = Vec::new();
    for group in groups.as_array().unwrap() {
        for line in group["lines"].as_array().unwrap() {
            decoded.push((line.as_u64().unwrap(), group["text"].as_str().unwrap()));
        }
    }
    decoded.sort_by_key(|&(line, _)| line);
    let restored: Vec<_> = decoded
        .iter()
        .map(|(line, text)| format!("{line}:{text}"))
        .collect();
    assert!(file.insert("matches".into(), json!(restored)).is_none());
    assert_eq!(output, original);
}

#[test]
fn unsuitable_lists_remain_verbatim() {
    let a = "a".repeat(120);
    let first = json!(format!("1:{a}"));
    let second = json!(format!("2:{a}"));
    for bad in [
        json!("02:b"),
        json!("0:b"),
        json!("+3:b"),
        json!("9007199254740993:b"),
        json!("18446744073709551616:b"),
        json!("2-body"),
        json!("2:b\n3:c"),
        json!("2:b\r"),
        json!({"line":2}),
        json!(null),
        json!("1:earlier"),
    ] {
        let data = json!({"files":[{"path":"x","matches":[first,second,bad]}]});
        assert_eq!(render(data.clone()), data);
    }
    for file in [
        json!({"path":"x","matches":[first,"1:B",first]}),
        json!({"path":"x","matches":[first,second],"matchGroups":null}),
        json!({"matches":[first,second]}),
        json!({"path":"x","matches":["1:A","2:A"]}),
        json!({"path":"x","matches":[first,"2:B"]}),
    ] {
        let data = json!({"files":[file]});
        assert_eq!(render(data.clone()), data);
    }
}
