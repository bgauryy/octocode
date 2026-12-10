use super::*;

const ANTHROPIC: Wire = Wire::AnthropicMessages {
    adaptive_thinking: false,
};

fn body(note: &str, tools: &Value) -> Value {
    json!({
        "system": [{"type":"text","text":"agent"}],
        "tools": tools,
        "messages": [
            {"role":"user","content":note},
            {"role":"user","content":"task"},
            {"role":"assistant","content":[
                {"type":"thinking","thinking":"","signature":"s1"},
                {"type":"tool_use","id":"a","name":"read","input":{}}
            ]},
            {"role":"user","content":[{"type":"tool_result","tool_use_id":"a","content":"ok"}]},
        ]
    })
}

fn tools() -> Value {
    json!([{"name":"read","input_schema":{}},{"name":"edit","input_schema":{}}])
}

fn change(previous: &Value, now: &Value) -> Option<usize> {
    let previous = Sent::of(ANTHROPIC, previous).unwrap();
    previous.first_change(&Sent::of(ANTHROPIC, now).unwrap())
}

#[test]
fn only_what_the_history_check_binds_counts_as_a_change() {
    let sent = body("notes v1", &tools());
    let mut marked = sent.clone();
    marked["messages"][1]["content"] =
        json!([{"type":"text","text":"task","cache_control":{"type":"ephemeral"}}]);
    marked["tools"] = json!([tools()[1].clone(), tools()[0].clone()]);
    marked["max_tokens"] = json!(1);
    assert_eq!(change(&sent, &marked), None);
    let mut longer = sent.clone();
    longer["messages"]
        .as_array_mut()
        .unwrap()
        .push(json!({"role":"user","content":"next"}));
    assert_eq!(change(&sent, &longer), None);
    assert_eq!(change(&sent, &body("notes v2", &tools())), Some(0));
    let mut retooled = sent.clone();
    retooled["tools"][1]["description"] = json!("changed");
    assert_eq!(change(&sent, &retooled), Some(0));
    let mut resystem = sent.clone();
    resystem["system"][0]["text"] = json!("other");
    assert_eq!(change(&sent, &resystem), Some(0));
    let mut history = sent.clone();
    history["messages"][3]["content"][0]["content"] = json!("pruned");
    assert_eq!(change(&sent, &history), Some(3));
    assert!(Sent::of(Wire::GeminiGenerateContent, &sent).is_none());
}

#[test]
fn a_cut_drops_later_thinking_and_the_journal_drops_the_same_blocks() {
    let previous = Sent::of(ANTHROPIC, &body("notes v1", &tools())).unwrap();
    let mut now = body("notes v2", &tools());
    let journal = now["messages"].as_array().unwrap().clone();
    let cut = cut_stale(ANTHROPIC, &mut now, &previous);
    assert_eq!(cut.len(), 1);
    assert!(!now.to_string().contains("\"s1\""));
    let mut journal = journal;
    let cut: BTreeSet<_> = cut.into_iter().collect();
    assert_eq!(strip_ids(&mut journal, &cut), 1);
    assert_eq!(Value::Array(journal), now["messages"]);
    let mut same = body("notes v1", &tools());
    assert!(cut_stale(ANTHROPIC, &mut same, &previous).is_empty());
    assert!(same.to_string().contains("\"s1\""));
}
