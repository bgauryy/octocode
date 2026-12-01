use super::*;

/// Every line belongs to exactly one kind, and a kind is named by the
/// first line it appears on: lines whose number varies widely are one
/// kind, a blank line is none.
#[test]
fn lines_that_differ_only_in_a_widely_varying_number_are_one_kind() {
    let many = DISTINCT_VALUES * 3;
    let mut text = String::from("start\n\n");
    for id in 0..many {
        text.push_str(&format!("ok {id}\n"));
    }
    text.push_str("fail at 7\n");
    let kinds = kinds(&text);
    let lines = text.lines().filter(|line| !line.trim().is_empty()).count();
    let counted: u64 = kinds
        .iter()
        .map(|kind| kind.state["lines"].as_u64().unwrap_or(1))
        .sum();
    assert_eq!(counted as usize, lines, "every line is counted once");
    // start (line 1), the ok lines (first on line 3), the failure.
    assert_eq!(
        kinds.iter().map(|kind| kind.line).collect::<Vec<_>>(),
        [1, 3, many + 3]
    );
    assert_eq!(kinds[1].state["lines"], json!(many));
}

/// A number with few distinct values tells kinds apart, so a rare value
/// is its own kind, named by the line it sits on; a number with many
/// values (an id) never splits one.
#[test]
fn a_rare_value_of_a_number_is_its_own_kind_with_its_line() {
    let (rare, total) = (31, 40);
    let mut text = String::new();
    for request in 0..total {
        let status = if request == rare { 500 } else { 200 };
        text.push_str(&format!("GET /item/{request} -> {status}\n"));
    }
    let kinds = kinds(&text);
    assert_eq!(kinds.len(), 2, "the common status and the rare one");
    let odd = kinds
        .iter()
        .find(|kind| kind.line == rare + 1)
        .expect("the rare line is a kind");
    assert!(odd.state["text"].as_str().unwrap().ends_with("500"));
    assert!(odd.state.get("lines").is_none(), "it stands for itself");
    let counted: u64 = kinds
        .iter()
        .map(|kind| kind.state["lines"].as_u64().unwrap_or(1))
        .sum();
    assert_eq!(counted as usize, total);
}
