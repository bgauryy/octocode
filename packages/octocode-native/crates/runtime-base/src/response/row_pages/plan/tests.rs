use super::fields::insert_field;
use super::{PreparedRows, ROW_UTF16_PASSES};
use crate::id::ToolId;
use octocode_io::cancellation::Cancellation;
use serde_json::{Map, Value, json};

type OracleTuple = (Vec<Value>, Vec<Map<String, Value>>, Vec<usize>, Vec<usize>);

fn two_pass_oracle(mut rows: Vec<Value>, tool: ToolId) -> OracleTuple {
    let first_names = tool.first_fragment_fields();
    let before = rows
        .iter()
        .map(|row| octocode_engine::json_size::utf16_units(row).unwrap_or(0))
        .collect::<Vec<_>>();
    let first_fields = rows
        .iter_mut()
        .map(|row| {
            let mut fields = Map::new();
            for pointer in first_names {
                let Some((parent, name)) = pointer.rsplit_once('/') else {
                    continue;
                };
                let key = crate::json_pointer::unescape(name);
                let Some(value) = row
                    .pointer_mut(parent)
                    .and_then(Value::as_object_mut)
                    .and_then(|object| object.shift_remove(&key))
                else {
                    continue;
                };
                let segments = parent
                    .split('/')
                    .skip(1)
                    .map(crate::json_pointer::unescape)
                    .chain(std::iter::once(key))
                    .collect::<Vec<_>>();
                insert_field(&mut fields, &segments, value);
            }
            fields
        })
        .collect::<Vec<_>>();
    let chars: Vec<usize> = rows
        .iter()
        .map(|row| octocode_engine::json_size::utf16_units(row).unwrap_or(0))
        .collect();
    let reserves = chars
        .iter()
        .zip(&before)
        .map(|(after, whole)| whole.saturating_sub(*after))
        .collect::<Vec<_>>();
    let sizes = chars
        .iter()
        .zip(&reserves)
        .map(|(after, reserve)| after + 1 + reserve)
        .collect::<Vec<_>>();
    (rows, first_fields, reserves, sizes)
}

#[test]
fn full_rows_without_first_fragment_fields_run_one_utf16_pass_each() {
    let rows: Vec<Value> = (0..50)
        .map(|index| {
            json!({
                "index": index,
                "data": {
                    "files": [
                        {
                            "path": format!("crates/mod_{index}/lib.rs"),
                            "matches": [{"line": index + 1, "value": "fn check(\"😀\\n\") {}"}]
                        }
                    ]
                }
            })
        })
        .collect();
    let expected = two_pass_oracle(rows.clone(), ToolId::LocalSearch);

    ROW_UTF16_PASSES.with(|passes| passes.set(0));
    let prepared = PreparedRows::new(rows.clone(), ToolId::LocalSearch);
    let measured = ROW_UTF16_PASSES.with(std::cell::Cell::get);

    assert_eq!(
        measured,
        rows.len(),
        "each unchanged full row must run utf16_units once instead of twice"
    );
    assert_eq!(prepared.rows, expected.0);
    assert_eq!(prepared.first_fields, expected.1);
    assert_eq!(prepared.reserves, expected.2);
    assert_eq!(prepared.sizes, expected.3);
    assert_eq!(prepared.size(), expected.3.iter().sum::<usize>());
}

#[test]
fn first_fragment_field_deltas_match_two_pass_sizes_and_page_splits() {
    let clasify_rows = vec![
        // Removed fields first, middle, and last alongside Unicode & escapes.
        json!({
            "index": 0,
            "data": {
                "questions": {"q0": {"type": "boolean", "prompt": "is \"safe\"? 😀\n"}},
                "operation": "sections",
                "warnings": ["line\t1", "ctrl\u{0001}char"],
                "resources": {
                    "r0": {
                        "status": "ready",
                        "sections": (0..12)
                            .map(|n| json!({
                                "id": format!("s{n}"),
                                "kind": "function",
                                "name": format!("item_{n}"),
                                "target": {"lines": {"startLine": n + 1, "endLine": n + 2}},
                                "answers": {"q0": {"status": "answered", "answer": true}}
                            }))
                            .collect::<Vec<_>>()
                    }
                },
                "filesScanned": 987
            }
        }),
        // `/data` holding ONLY first-fragment fields so `object` empties to `{}` (`comma == 0`).
        json!({
            "index": 1,
            "data": {
                "warnings": ["only warning 😀"],
                "filesScanned": 1
            }
        }),
        // Sibling key with `/` and `~` characters alongside one removed field.
        json!({
            "index": 2,
            "data": {
                "a~b/c": "kept",
                "filesScanned": 42
            }
        }),
    ];

    for (tool, rows) in [
        (ToolId::Clasify, clasify_rows.clone()),
        (ToolId::LocalSearch, clasify_rows),
    ] {
        let expected = two_pass_oracle(rows.clone(), tool);
        ROW_UTF16_PASSES.with(|passes| passes.set(0));
        let prepared = PreparedRows::new(rows.clone(), tool);
        let passes = ROW_UTF16_PASSES.with(std::cell::Cell::get);

        let removed_count: usize = prepared
            .first_fields
            .iter()
            .filter_map(|map| map.get("data").and_then(Value::as_object))
            .map(Map::len)
            .sum();
        assert_eq!(passes, rows.len() + removed_count);
        assert_eq!(prepared.rows, expected.0, "{tool:?}: stripped rows");
        assert_eq!(
            prepared.first_fields, expected.1,
            "{tool:?}: extracted first_fields"
        );
        assert_eq!(prepared.reserves, expected.2, "{tool:?}: reserves");
        assert_eq!(prepared.sizes, expected.3, "{tool:?}: sizes");

        // Verify identical page splits and materialized pages across budgets.
        for budget in [240, 600, 1_500] {
            let cancel = Cancellation::new();
            let plan = prepared.clone().plan(budget, &cancel).expect("plan");
            let pages: Vec<Vec<Value>> = (0..plan.total_pages)
                .map(|page| {
                    plan.build_page(page, &[None, None, None], &cancel)
                        .expect("page")
                })
                .collect();
            assert!(!pages.is_empty());
            assert_eq!(
                pages[0][0]["data"].get("filesScanned"),
                rows[0]["data"].get("filesScanned")
            );
        }
    }
}
