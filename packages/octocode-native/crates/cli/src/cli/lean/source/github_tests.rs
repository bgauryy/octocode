use super::*;
use serde_json::json;

fn render(mut data: Value, read: &Value, complete: bool) -> Value {
    github(data.as_object_mut().unwrap(), read, complete);
    data
}

#[test]
fn github_keeps_scope_coordinates_separate_from_hit_rows() {
    let hits = "4:write()\r\n--\n22:--\n";
    let scope = "2-5:writer\n20-23:λ";
    let content = format!("[hits]\n{scope}\n--\n{hits}");
    let read = json!({"matchString":["write","--"]});
    let data = json!({"content":content,"totalLines":90,"selectedMatchCount":3,"commitSha":"abc"});
    let actual = render(data.clone(), &read, true);
    assert_eq!(
        actual,
        json!({"scopes":scope,"hits":"4:write()\r\n22:--\n","totalLines":90,"selectedMatchCount":3,"commitSha":"abc"})
    );
    assert!(actual.to_string().len() < data.to_string().len());
    for guard in [
        json!({"scopes":"other"}),
        json!({"partialReasons":["limited"]}),
        json!({"pagination":{"unit":"lines"}}),
    ] {
        let mut guarded = data.clone();
        guarded
            .as_object_mut()
            .unwrap()
            .extend(guard.as_object().unwrap().clone());
        let kept = render(guarded, &read, true);
        assert!(kept["hits"].as_str().unwrap().starts_with("[hits]"));
        assert_eq!(kept.get("scopes"), guard.get("scopes"));
    }
    assert!(
        render(data, &read, false)["hits"]
            .as_str()
            .unwrap()
            .starts_with("[hits]")
    );
}

#[test]
fn github_disjoint_ranges_preserve_blank_lines_and_final_line_ending() {
    let ranges = json!({"ranges":[{"startLine":2,"endLine":4},{"startLine":40,"endLine":78}]});
    let other = (40..78)
        .filter(|i| *i != 60)
        .map(|i| format!("{i}:x\n"))
        .collect::<String>();
    let content = format!("2:--\n3:three\n4:four\n--\n{other}78:last");
    let data = json!({"content":content,"totalLines":78});
    let packed = render(data.clone(), &ranges, true);
    assert_eq!(
        packed["sources"],
        json!([
            {"startLine":2,"endLine":4,"text":"--\nthree\nfour\n"},
            {"startLine":40,"endLine":78,"text":format!("{}\n{}last","x\n".repeat(20),"x\n".repeat(17))}
        ])
    );
    assert!(packed.to_string().len() < data.to_string().len());
    assert_eq!(packed["totalLines"], 78);
    assert_eq!(render(data.clone(), &ranges, false), data);
    for bad in [
        content.replace("40:x", "39:x"),
        content.replace("78:last", "79:last"),
        content.replace("3:three", "3-three"),
        format!("{content}\n--\n"),
    ] {
        let guarded = json!({"content":bad});
        assert_eq!(render(guarded.clone(), &ranges, true), guarded);
    }
    let short = json!({"content":"2:x\n--\n4:y\n"});
    let small = json!({"ranges":[{"startLine":2,"endLine":2},{"startLine":4,"endLine":4}]});
    assert_eq!(render(short.clone(), &small, true), short);
}
