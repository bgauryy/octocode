//! A failed row's text agrees with its own usage.
use super::*;

fn content_row() -> Row {
    super::super::rows::parse_rows(
        &[json!({
            "operation": "evaluate",
            "content": "one entry",
            "questions": {"keep": {"type": "noul", "instructions": "Is it fine?"}}
        })],
        None,
    )
    .pop()
    .expect("one row")
}

/// A row its request ceiling stopped after it sent requests that returned no
/// answer says those requests were sent, as its usage counts them; one that
/// sent none keeps saying nothing was sent.
#[test]
fn an_over_budget_row_that_billed_says_what_it_sent() {
    let row = content_row();
    for calls in [0_u64, 1, 4] {
        let mut error = crate::judgment::cap::spent();
        error.provider_calls = calls;
        let failed = failed(&row, &error, None, false);
        let text = failed["error"].as_str().expect("an error text");
        assert_eq!(
            failed["usage"]["calls"].as_u64().unwrap_or(0),
            calls,
            "{failed}"
        );
        let sent = octocode_engine::text::counted(calls, "provider request", "provider requests");
        if calls == 0 {
            assert!(!text.contains("Before it"), "{text}");
        } else {
            assert!(
                text.contains(&format!("Before it, {sent}")) && text.contains("usage counts"),
                "{calls}: {text}"
            );
        }
    }
}

/// A resources row refused at its packed price names the split that fits
/// it, as a `scopeTooBroad` refusal does: fewer resources per row, or the
/// `maxRequests` the whole row needs. Narrowing one source is no way out of
/// a price the resources share.
#[test]
fn a_refused_resources_row_names_the_split() {
    let resources = (0..37)
        .map(|index| {
            let path = format!("src/r{index}.rs");
            (
                path.clone(),
                json!({"tool": "localFetch", "query": {"path": path}}),
            )
        })
        .collect::<Map<String, Value>>();
    let row = super::super::rows::parse_rows(
        &[json!({
            "operation": "evaluate",
            "maxRequests": 1,
            "resources": resources,
            "predicates": ["The value is propagated to the caller."]
        })],
        None,
    )
    .pop()
    .expect("one row");
    let (planned, ceiling) = (3_u64, 5_u64);
    let over = OverBudget {
        units: 37,
        price: Price {
            planned,
            ceiling: Some(ceiling),
            room: 2,
            tokens: Some(9_000),
        },
        limit: Limit::Max(1),
        room: 2,
        spent: 0,
        whole_windows: None,
        learned: 0,
    };
    for can_resume in [true, false] {
        let out = over_budget(&row, &over, can_resume);
        let hint = out["hints"][0].as_str().expect("a hint");
        assert!(!hint.contains("narrow the source"), "{hint}");
        assert!(hint.contains("fewer resources per row"), "{hint}");
        assert!(hint.contains(&format!("maxRequests {ceiling}")), "{hint}");
        let error = out["error"].as_str().expect("an error");
        assert!(error.starts_with("These 37 resources"), "{error}");
    }
}
