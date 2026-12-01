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
