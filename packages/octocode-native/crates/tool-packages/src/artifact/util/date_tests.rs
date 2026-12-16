//! Release times from registry timestamps: UTC whole seconds, else a day.
use super::*;

#[test]
fn dates_from_millis_and_timestamps() {
    assert_eq!(
        octocode_runtime_base::civil_date::date_millis(1_789_341_914_484),
        "2026-09-13"
    );
    // An instant states its whole second in UTC, whatever its offset or
    // fraction; a day alone stays a day.
    assert_eq!(
        release_time(Some(&Value::from("2019-09-08T01:56:06.955881Z"))).as_deref(),
        Some("2019-09-08T01:56:06Z")
    );
    assert_eq!(
        release_time(Some(&Value::from("2019-09-08T03:56:06+02:00"))).as_deref(),
        Some("2019-09-08T01:56:06Z")
    );
    assert_eq!(
        release_time(Some(&Value::from("2019-09-08"))).as_deref(),
        Some("2019-09-08")
    );
    assert_eq!(release_time(Some(&Value::from("soon"))), None);
    // A millisecond instant states the second it falls in, on its own day.
    let millis = 1_789_341_914_484;
    let time = millis_time(millis);
    assert_eq!(
        time,
        octocode_runtime_base::civil_date::iso8601_secs(millis / 1_000)
    );
    assert!(time.starts_with(&octocode_runtime_base::civil_date::date_millis(millis)));
}
