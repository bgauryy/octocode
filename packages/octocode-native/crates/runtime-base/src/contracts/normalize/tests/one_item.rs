//! A list of one where a field takes a single value reads as that value, for
//! every such field the contract has; any other list stays and is refused.
use super::misplaced::{forms, unfit};
use super::*;
use std::collections::{BTreeMap, BTreeSet};

/// The request the example beside a refusal shows.
fn example(tool: ToolId, sent: &Value) -> Option<Value> {
    let error = match prepare_rows(tool.as_str(), sent.clone()) {
        Err(error) => error,
        Ok(rows) => rows.into_iter().find_map(Result::err)?,
    };
    let shown = format_input_error(tool.as_str(), &error, sent);
    shown["details"]
        .as_array()?
        .iter()
        .find_map(|line| line.as_str()?.strip_prefix("Example: "))
        .map(|shown| serde_json::from_str(shown).expect("an example is a request"))
}

/// Every field of a row, and every member of the objects it holds, that takes
/// a single value: sent as the one item of a list, the same request as the
/// value sent alone, made silently as the mirror reading is (one value for a
/// declared list). No item, two items and an item of another kind are
/// refused as sent, and the example beside a refusal shows the item the field
/// takes, never another value. What was checked is counted per tool: a field
/// a row drops, or no row holds, has to be checked on another row of its
/// tool, so no skip hides one.
#[test]
fn a_list_of_one_reads_as_the_value_its_field_takes() {
    // By tool: the fields checked, those whose example was too, those that
    // take a list, and those some row said nothing of.
    let mut found: BTreeMap<&str, [BTreeSet<String>; 4]> = BTreeMap::new();
    let mut wrong = Vec::new();
    let by_tool = on_each_tool(
        forms(),
        |form| form.tool,
        |forms| {
            let tool = forms[0].tool.as_str();
            let (mut found, mut wrong) = (<[BTreeSet<String>; 4]>::default(), Vec::new());
            let [checked, exampled, lists, skipped] = &mut found;
            for form in forms {
                let own = form.fields.iter().map(|(field, schemas)| {
                    let value = form.value(schemas, field);
                    let held = form.row.get(*field).cloned();
                    let row = [held, value]
                        .into_iter()
                        .flatten()
                        .map(|value| with(&form.row, field, value))
                        .find(|row| form.runs(row));
                    (format!("/{field}"), row)
                });
                let members = form.objects.iter().flat_map(|(object, (members, listed))| {
                    let inside = if *listed { "/0" } else { "" };
                    members.keys().map({
                        let form = &form;
                        move |member| {
                            (
                                format!("/{object}{inside}/{member}"),
                                form.with_member(object, member),
                            )
                        }
                    })
                });
                for (at, row) in own.chain(members) {
                    let Some(row) = row else {
                        skipped.insert(at);
                        continue;
                    };
                    let value = row.pointer(&at).expect("set").clone();
                    let sent = |value: Value| {
                        let mut row = row.clone();
                        *row.pointer_mut(&at).expect("set") = value;
                        request(&row)
                    };
                    let one = sent(json!([value]));
                    // The field takes a list, of these or of anything.
                    if value.is_array() || runs(form.tool, &one) {
                        lists.insert(at);
                        continue;
                    }
                    let placed = normalized_input(tool, request(&row));
                    let read = normalized_input(tool, one.clone());
                    // A row that takes no meaning from the field drops it whole, in
                    // any form: the request is the same, and nothing was read.
                    if placed.0["queries"][0].pointer(&at).is_none() {
                        assert_eq!(read.0, placed.0, "{one}");
                        skipped.insert(at);
                        continue;
                    }
                    if read != placed || !runs(form.tool, &placed.0) {
                        wrong.push(format!("{one} reads as {} {:?}", read.0, read.1));
                    }
                    for other in [json!([]), json!([value, value]), json!([unfit()])] {
                        let sent = sent(other);
                        let (input, _) = normalized_readings(tool, sent.clone());
                        // Two items may be a range's two ends (`ordered_pair`).
                        let left = input["queries"][0].pointer(&at);
                        if left.is_none_or(|left| *left == value) || runs(form.tool, &input) {
                            wrong.push(format!("{sent} is not refused: {input}"));
                        }
                    }
                    let mixed = sent(json!([unfit(), value]));
                    if let Some(shown) = example(form.tool, &mixed) {
                        if shown["queries"][0].pointer(&at) != Some(&value) {
                            wrong.push(format!("{mixed} is shown as {shown}"));
                        }
                        exampled.insert(at.clone());
                    }
                    checked.insert(at);
                }
            }
            (tool, found, wrong)
        },
    );
    for (tool, fields, findings) in by_tool {
        found.insert(tool, fields);
        wrong.extend(findings);
    }
    let takes_fields =
        |tool: &ToolId| !bills(*tool) && crate::contracts::text_query::field(*tool).is_none();
    for tool in ToolId::ALL.into_iter().filter(takes_fields) {
        let [checked, exampled, lists, skipped] = found.entry(tool.as_str()).or_default();
        println!(
            "{tool:?}: {} fields checked, {} with an example; {} take a list",
            checked.len(),
            exampled.len(),
            lists.len()
        );
        if checked.is_empty() || exampled.is_empty() {
            wrong.push(format!("{tool:?}: nothing was checked"));
        }
        for at in skipped
            .iter()
            .filter(|at| !checked.contains(*at) && !lists.contains(*at))
        {
            wrong.push(format!("{tool:?} {at}: no row it was checked on"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The calls a small model sent (2026-12-12), and the refusals beside them: an
/// example shows the first value sent that the field takes, never another.
#[test]
fn a_status_sent_as_a_list_keeps_the_value_sent() {
    let run = |status: Value| {
        request(
            &json!({"operation": "workflowRun", "owner": "a", "repo": "b",
            "filters": {"status": status}}),
        )
    };
    let tool = ToolId::GhSearchHistory;
    assert_eq!(
        normalized_input("ghSearchHistory", run(json!(["failure"]))),
        (run(json!("failure")), Vec::new())
    );
    for (status, shown) in [
        (json!(["failure", "success"]), "failure"),
        (json!(["broken", "success"]), "success"),
        (json!(["Failure", "broken"]), "failure"),
    ] {
        let sent = run(status);
        assert_eq!(normalized_input("ghSearchHistory", sent.clone()).0, sent);
        assert_eq!(example(tool, &sent), Some(run(json!(shown))), "{sent}");
    }
    let listed =
        |operation: Value| request(&json!({"operation": operation, "owner": "a", "repo": "b"}));
    assert_eq!(
        example(tool, &listed(json!(["issue", "commit"]))),
        Some(listed(json!("issue")))
    );
    let sized = json!({"queries": [{"path": "a.rs"}], "responseChars": [2000]});
    let (input, _) = normalized_input("localFetch", sized);
    assert_eq!(input["responseChars"], json!(2000));
    let text = json!({"queries": [{"rgCommand": ["rg -n x src"]}]});
    let (input, _) = normalized_input("localSearch", text);
    assert_eq!(input["queries"][0]["rgCommand"], json!("rg -n x src"));
    // A call that bills runs only as sent.
    let billed = json!({"queries": [{"questions": ["x"], "source": ["y"]}], "mainGoal": ["z"]});
    assert_eq!(normalized_input("clasify", billed.clone()).0, billed);
}
