use super::*;

#[test]
fn durations_back_from_now_name_their_seconds() {
    for (text, seconds) in [
        ("-P1D", 86_400),
        ("-P2W", 14 * 86_400),
        ("-P1W2D", 9 * 86_400),
        ("-PT6H", 6 * 3_600),
        ("-PT90M", 90 * 60),
        ("-PT30S", 30),
        ("-P1DT1H1M1S", 86_400 + 3_661),
        ("-P0D", 0),
    ] {
        assert_eq!(seconds_back(text), Some(seconds), "{text}");
    }
    for text in [
        "P1D",
        "-P",
        "-PT",
        "-P1Y",
        "-P1M",
        "-PD",
        "-P1DT",
        "-PT1D",
        "-P1D2W",
        "-P1H",
        "yesterday",
        "2026-10-01T00:00:00Z",
        "-P1.5D",
        "-P1D1D",
    ] {
        assert_eq!(seconds_back(text), None, "{text}");
    }
}

#[test]
fn a_duration_resolves_against_one_now_and_a_date_time_stays() {
    let now = 1_800_000_000;
    assert_eq!(
        resolved("-P1D", now),
        (
            octocode_runtime_base::civil_date::iso8601_secs(now - 86_400),
            true
        )
    );
    assert_eq!(
        resolved("2026-10-01T00:00:00Z", now),
        ("2026-10-01T00:00:00Z".to_owned(), false)
    );
}

/// A bound the calendar lacks is refused, never left out: without it the
/// listing would hold every file and read as filtered.
#[test]
fn a_bound_that_names_no_instant_is_refused() {
    let resolve = |range: serde_json::Value| {
        let query = serde_json::json!({"operation": "files", "path": ".", "modifiedAt": range});
        resolve_query(
            &serde_json::from_value(query).expect("query"),
            1_800_000_000,
        )
    };
    for (bound, value) in [
        ("from", "2026-02-30T00:00:00Z"),
        ("to", "2026-13-01T00:00:00Z"),
        ("to", "2026-01-01T25:00:00Z"),
    ] {
        let refused = resolve(serde_json::json!({ bound: value })).expect_err(value);
        assert!(
            refused.message.contains(&format!("modifiedAt.{bound}"))
                && refused.message.contains(value),
            "{}",
            refused.message
        );
    }
    let day =
        serde_json::json!({"from": "2024-02-29T00:00:00Z", "to": "2024-02-29T23:59:59.999999999Z"});
    assert!(resolve(day).expect("a leap day").1.is_none());
}
