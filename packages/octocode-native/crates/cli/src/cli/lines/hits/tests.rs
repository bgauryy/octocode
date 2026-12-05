use super::*;
use octocode_runtime_base::response::numbered::fixture_rows;

fn reference_attach_span_declarations(
    matches: &mut [Value],
    declarations: Option<&Value>,
    file_matched: Option<&[u64]>,
) -> Option<Value> {
    let Some(Value::Array(items)) = declarations else {
        return declarations.cloned();
    };
    if items.is_empty() {
        return None;
    }
    let spans: Vec<Option<(u64, u64, bool)>> = items.iter().map(declaration_span).collect();
    let mut used = vec![false; items.len()];
    for row in matches.iter_mut() {
        let Some(line) = row.get("line").and_then(Value::as_u64) else {
            continue;
        };
        if file_matched.is_some_and(|matched| !matched.contains(&line)) {
            continue;
        }
        let mut declared_at = Vec::new();
        for (idx, span) in spans.iter().enumerate() {
            if let Some((start, _, is_section)) = *span
                && !is_section
                && start == line
            {
                used[idx] = true;
                declared_at.push(items[idx].clone());
            }
        }
        let enclosing = spans
            .iter()
            .enumerate()
            .filter_map(|(idx, span)| {
                let (start, end, is_section) = (*span)?;
                if !is_section && start == line {
                    return None;
                }
                (start <= line && line <= end).then_some((
                    end - start,
                    std::cmp::Reverse(start),
                    idx,
                ))
            })
            .min()
            .map(|(_, _, idx)| {
                used[idx] = true;
                items[idx].clone()
            });
        if let Some(obj) = row.as_object_mut() {
            match declared_at.len() {
                0 => {}
                1 => {
                    obj.insert(
                        "declaration".into(),
                        declared_at.pop().unwrap_or(Value::Null),
                    );
                }
                _ => {
                    obj.insert("declaration".into(), Value::Array(declared_at));
                }
            }
            if let Some(enclosing) = enclosing {
                obj.insert("enclosing".into(), enclosing);
            }
        }
    }
    let remaining: Vec<Value> = items
        .iter()
        .zip(used)
        .filter(|(_, claimed)| !claimed)
        .map(|(item, _)| item.clone())
        .collect();
    (!remaining.is_empty()).then_some(Value::Array(remaining))
}

fn assert_attach_parity(
    initial_matches: &[Value],
    declarations: Option<&Value>,
    file_matched: Option<&[u64]>,
) {
    let mut actual_matches = initial_matches.to_vec();
    let mut expected_matches = initial_matches.to_vec();
    let actual_rem = attach_span_declarations(&mut actual_matches, declarations, file_matched);
    let expected_rem =
        reference_attach_span_declarations(&mut expected_matches, declarations, file_matched);
    assert_eq!(actual_matches, expected_matches);
    assert_eq!(actual_rem, expected_rem);
}

#[test]
fn attach_span_declarations_preserves_tie_breakers_sections_and_edge_cases() {
    let declarations = json!([
        fixture_rows("1-100\tsection Overview"),
        fixture_rows("10-60\tmod outer"),
        fixture_rows("10-40\tmacro generated_first"),
        fixture_rows("10-40\tmacro generated_second"),
        fixture_rows("15-35\tfn span_a"),
        fixture_rows("20-40\tfn span_b"),
        fixture_rows("20-40\tfn span_c"),
        {"line": 25, "endLine": 25, "kind": "const", "name": "SINGLE_LINE"},
        {"line": 30, "endLine": 30, "kind": "section", "name": "SingleLineSection"},
        {"line": 80, "endLine": 90, "kind": "fn", "name": "unclaimed"},
        "malformed-entry-kept-in-remaining"
    ]);

    // Unsorted hits, duplicate lines, boundary lines, non-hit rows, and section starts.
    let matches = vec![
        json!({"line": 30, "value": "on single-line section"}),
        json!({"line": 10, "value": "multiple declarations at line 10, enclosed by section 1..100"}),
        json!({"line": 25, "value": "single-line const + overlapping 15..35 vs 20..40 (both len 20, Reverse(start) picks 20, idx picks span_b)"}),
        json!({"value": "missing line field"}),
        json!("raw string row"),
        json!({"line": 1, "value": "section start line"}),
        json!({"line": 25, "value": "duplicate hit at line 25"}),
        json!({"line": 60, "value": "exact end boundary of outer mod"}),
        json!({"line": 999, "value": "outside every span"}),
    ];

    assert_attach_parity(&matches, Some(&declarations), None);
    assert_attach_parity(&matches, Some(&declarations), Some(&[60, 10, 25, 10]));
    assert_attach_parity(&matches, Some(&declarations), Some(&[]));
    assert_attach_parity(&[], Some(&declarations), None);
    assert_attach_parity(&matches, Some(&json!([])), None);
    assert_attach_parity(&matches, Some(&json!("non-array")), None);
    assert_attach_parity(&matches, None, None);
}

#[test]
fn attach_span_declarations_thousand_hits_by_thousand_spans_matches_reference() {
    let mut decl_items = Vec::with_capacity(1_000);
    for i in 0..1_000_u64 {
        let start = (i * 7) % 800 + 1;
        let width = (i * 13) % 120;
        let end = start + width;
        if i % 11 == 0 {
            decl_items.push(json!(fixture_rows(&format!(
                "{start}-{end}\tsection sec_{i}"
            ))));
        } else if i % 3 == 0 {
            decl_items.push(json!({
                "line": start,
                "endLine": end,
                "kind": "function",
                "name": format!("fn_{i}")
            }));
        } else {
            decl_items.push(json!(fixture_rows(&format!(
                "{start}-{end}\tfunction sym_{i}"
            ))));
        }
    }
    let declarations = Value::Array(decl_items);

    let mut matches = Vec::with_capacity(1_000);
    let mut matched_filter = Vec::with_capacity(750);
    for m in 0..1_000_u64 {
        // Scramble line order deterministically across 1..=950.
        let line = ((m * 397 + 43) % 950) + 1;
        matches.push(json!({
            "line": line,
            "value": format!("hit_{m}")
        }));
        if m % 4 != 0 {
            matched_filter.push(line);
        }
    }

    assert_attach_parity(&matches, Some(&declarations), None);
    assert_attach_parity(&matches, Some(&declarations), Some(&matched_filter));
}
