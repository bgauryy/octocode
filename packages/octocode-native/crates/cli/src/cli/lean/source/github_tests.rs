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
